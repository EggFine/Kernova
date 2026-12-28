//! Build an editable, unsaved presentation locally. Do not send the document
//! to a model, modify its revision history, or include tracked deletions.
use super::{Toast, Workspace};
use gpui_kit::*;
use kernova_document::{Document, IMAGE_CHAR, ImageId};
use kernova_slides::{Frame, Layout, Origin, Presentation};

impl Workspace {
    pub(super) fn outline_slides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.editor.read(cx).document().clone();
        let name = self.pdf_stem();
        let work = cx.background_spawn(async move { convert(&doc, &name) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Err(e) => this.notify(Toast::error(e.to_string()), w, cx),
                Ok(deck) => {
                    let opening = crate::slides::open_window(cx);
                    cx.spawn(async move |_, cx| {
                        let (handle, host) = opening.await?;
                        handle.update(cx, |_, w, cx| {
                            host.update(cx, |host, cx| host.apply_template(deck, w, cx))
                        })?;
                        anyhow::Ok(())
                    })
                    .detach_and_log_err(cx);
                }
            });
        })
        .detach();
    }
}

struct Page {
    title: String,
    body: Vec<String>,
    image: Option<ImageId>,
}

fn brief(text: &str, max: usize) -> String {
    let mut n = 0;
    let mut out = String::new();
    for ch in text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        n += if ch.is_ascii() { 1 } else { 2 };
        if n > max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn convert(doc: &Document, name: &str) -> anyhow::Result<Presentation> {
    let seen;
    let doc = if doc.has_tracked_changes() {
        seen = doc.shown(kernova_document::View::Final);
        &seen
    } else {
        doc
    };
    let mut pages: Vec<Page> = vec![];
    let mut title = name.to_owned();
    for (_, p) in doc.paragraphs() {
        let text = p.text().replace(IMAGE_CHAR, "");
        let line = text.trim();
        if !line.is_empty() {
            if doc.heading_level(p).is_some() || p.style.as_str() == "Title" {
                title = line.to_owned();
                pages.push(Page {
                    title: title.clone(),
                    body: vec![],
                    image: None,
                });
            } else {
                if pages
                    .last()
                    .is_none_or(|page| page.image.is_some() || page.body.len() >= 5)
                {
                    pages.push(Page {
                        title: title.clone(),
                        body: vec![],
                        image: None,
                    });
                }
                pages.last_mut().unwrap().body.push(line.to_owned());
            }
        }
        for (_, image) in p.images() {
            if let Some(page) = pages.last_mut()
                && page.image.is_none()
                && page.body.is_empty()
            {
                page.image = Some(image.image);
            } else {
                pages.push(Page {
                    title: title.clone(),
                    body: vec![],
                    image: Some(image.image),
                });
            }
            anyhow::ensure!(pages.len() <= 500, "大纲超过 500 页，请分节转换。");
        }
        anyhow::ensure!(pages.len() <= 500, "大纲超过 500 页，请分节转换。");
    }
    anyhow::ensure!(!pages.is_empty(), "文档里还没有可转换的内容。");
    let mut deck = Presentation::new();
    deck.edit(Origin::System, |tx| {
        for (i, page) in pages.iter().enumerate() {
            let layout = if page.body.is_empty() {
                Layout::TitleOnly
            } else {
                Layout::TitleAndContent
            };
            let id = tx.add_slide(i, layout)?;
            let shapes = &tx.presentation().slide(id).unwrap().shapes;
            let (heading, content) = (shapes[0].id, shapes.get(1).map(|s| s.id));
            tx.set_text(heading, &brief(&page.title, 42))?;
            if let Some(body) = content {
                tx.set_text(
                    body,
                    &page
                        .body
                        .iter()
                        .map(|s| brief(s, 54))
                        .collect::<Vec<_>>()
                        .join("\n"),
                )?;
            }
            if let Some(image) = page.image {
                let data = doc
                    .image(image)
                    .ok_or(kernova_slides::EditError::NotAPicture)?;
                let (w, h) = data.natural_size();
                let size = tx.presentation().slide_size();
                let top = size.height / 4;
                let scale = (size.width as f32 * 0.88 / w.max(1.))
                    .min(size.height as f32 * 0.69 / h.max(1.));
                let width = ((w * scale) as i64).max(1);
                let height = ((h * scale) as i64).max(1);
                let rect = Frame::new(
                    (size.width - width) / 2,
                    top + (size.height - top - height) / 2,
                    width,
                    height,
                );
                tx.insert_picture(id, data.bytes.clone(), Some(rect))?;
            }
            let notes = std::iter::once(page.title.as_str())
                .chain(page.body.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            tx.set_notes(id, &notes)?;
        }
        Ok(())
    })?;
    Ok(deck)
}

#[cfg(test)]
mod tests {
    use super::{Document, convert};
    use kernova_format::{Format, PresentationFormat, import, presentation};
    #[test]
    fn outline_becomes_editable_slides_with_complete_notes() {
        let long = "验证".repeat(75);
        let text = format!("# 标题\n\n{long}\n\n二\n\n三\n\n四\n\n五\n\n六\n\n## 结论\n\n结束");
        let doc = import(Format::Markdown, text.as_bytes()).unwrap().document;
        let deck = convert(&doc, "测试").unwrap();
        let bytes = presentation::export(PresentationFormat::Pptx, &deck).unwrap();
        let read = presentation::import(PresentationFormat::Pptx, &bytes)
            .unwrap()
            .presentation;
        let pages = read.slides();
        assert_eq!(pages.len(), 3);
        assert!(pages[0].notes.contains(&long));
        assert!(pages[0].plain_text().contains('…'));
        assert!(pages[1].plain_text().contains('六'));
        assert_eq!(pages[2].title().as_deref(), Some("结论"));
        assert!(convert(&Document::new(), "空").is_err());
    }
}
