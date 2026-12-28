//! Concrete locations to inspect before exchanging a copy with Office.
//! Keep the list bounded even when a sheet has a million populated cells.
use gpui_kit::{component::v_flex, *};
use kernova_format::Format;
use neo_ui::{Dialog, DialogFooter};

#[derive(Default)]
pub(crate) struct Report {
    items: Vec<String>,
    extra: usize,
}

impl Report {
    fn add(&mut self, line: impl FnOnce() -> String) {
        if self.items.len() < 100 {
            self.items.push(line());
        } else {
            self.extra += 1;
        }
    }

    pub(crate) fn include(&mut self, target: &str, other: Report) {
        for note in other.items {
            self.add(|| format!("{target} · {note}"));
        }
        self.extra += other.extra;
    }

    pub(crate) fn summary(&self) -> Vec<String> {
        let mut lines: Vec<_> = self.items.iter().take(4).cloned().collect();
        let rest = self.items.len() - lines.len() + self.extra;
        if rest > 0 {
            lines.push(format!(
                "还有 {rest} 项。请在「文件 → 兼容性检查」中查看详情。"
            ));
        }
        lines
    }

    pub(crate) fn show(
        mut self,
        title: &'static str,
        dropped: Option<&[String]>,
        w: &mut Window,
        cx: &mut App,
    ) {
        if let Some(dropped) = dropped {
            self.items
                .splice(..0, dropped.iter().map(|s| format!("导入提示　{s}")));
        }
        if self.items.is_empty() {
            self.items
                .push("没有发现已知的转换风险。复杂排版请在目标程序复核。".into());
        }
        if self.extra > 0 {
            self.items.push(format!(
                "另有 {} 项未列出。建议先保留原格式副本。",
                self.extra
            ));
        }
        Dialog::open(w, cx, move |d, _, _| {
            d.title(title)
                .w(px(530.))
                .child(
                    v_flex()
                        .id("file-preflight")
                        .max_h(px(340.))
                        .overflow_y_scroll()
                        .gap(px(10.))
                        .children(self.items.iter().map(|s| div().text_sm().child(s.clone()))),
                )
                .footer(DialogFooter::new().cancel("preflight-close"))
        });
    }
}

pub(crate) fn word(doc: &kernova_document::Document, format: Format) -> Report {
    let mut report = Report::default();
    for (number, (_, p)) in doc.paragraphs().enumerate() {
        for (index, run) in p.runs.iter().enumerate() {
            let mut add = |note: &str| {
                report.add(|| format!("第 {} 段 · 第 {} 项　{note}", number + 1, index + 1))
            };
            if let Some(pic) = run.props.image.as_deref()
                && let Some(data) = doc.image(pic.image)
            {
                if format == Format::Docx {
                    if !data.effects().word_native() {
                        add("图片效果会合入像素，无法单独调回。");
                    }
                    if let Some(pos) = pic.placement
                        && pos.group != 0
                        && (pos.wrap.uses_contour() || data.effects().degrees != 0.)
                    {
                        add("旋转或轮廓环绕的组合图可能在 Word 中分开。");
                    }
                } else if matches!(format, Format::Doc | Format::Markdown) {
                    if data.figure.is_some() {
                        add("图形或图表将失去可编辑数据。");
                    }
                    if pic.placement.is_some() {
                        add("浮动图片的位置或文字环绕可能改变。");
                    }
                    if data.editing.is_some() {
                        add("图片将只保留处理后的外观。");
                    }
                }
            }
            if matches!(format, Format::Doc | Format::Markdown) {
                if let Some(content) = run.props.content() {
                    if content.equation().is_some() {
                        add("公式可能仅保留文字，无法作为 Office 公式编辑。");
                    } else {
                        add("注释或引文可能失去关联。");
                    }
                }
                if run
                    .props
                    .typography
                    .as_ref()
                    .is_some_and(|t| t.ruby.is_some() || t.vertical || t.drop_cap)
                {
                    add("拼音、段落竖排或首字下沉可能改变。");
                }
            }
        }
    }
    report
}

pub(crate) fn sheet(book: &kernova_sheet::Workbook, csv: bool) -> Report {
    let mut report = Report::default();
    for sheet in book.sheets() {
        let name = sheet.name();
        for (at, cell) in sheet.cells() {
            if let Some(f) = cell.formula_text() {
                if csv {
                    report.add(|| format!("{name}!{at}　CSV 只写入公式结果。"));
                } else if f.contains("GROUPBY(") || f.contains("PIVOTBY(") {
                    report
                        .add(|| format!("{name}!{at}　交叉汇总公式需要支持动态数组函数的 Excel。"));
                }
            }
        }
        if csv {
            for rule in &sheet.props().highlights {
                report.add(|| format!("{name}!{}　CSV 不包含条件格式。", rule.range));
            }
            for (i, _) in sheet.objects().iter().enumerate() {
                report.add(|| format!("{name} · 对象 {}　CSV 不包含图表或插图。", i + 1));
            }
            if !sheet.props().comments.is_empty() || !sheet.props().notes.is_empty() {
                report.add(|| format!("{name}　CSV 不包含批注和备注。"));
            }
        }
    }
    report
}

pub(crate) fn slides(deck: &kernova_slides::Presentation) -> Report {
    let mut report = Report::default();
    for (index, s) in deck.slides().iter().enumerate() {
        if s.layout_master {
            report.add(|| format!("第 {} 页　请复核版式母版和占位符。", index + 1));
        }
        if s.entrance.is_some() {
            report.add(|| format!("第 {} 页　请在放映中核对对象动画顺序。", index + 1));
        }
        if s.hidden {
            report.add(|| format!("第 {} 页　已隐藏，常规放映会跳过此页。", index + 1));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::{Format, word};
    #[test]
    fn losses_are_specific_to_an_object_and_target() {
        use kernova_document::{Document, Paragraph, Run, RunProps, scholar::Equation};
        let c = Equation::parse("x_i").unwrap().content();
        let mut p = RunProps::default();
        p.typography_mut().content = Some(c.clone());
        let mut b = Document::builder();
        b.push(Paragraph::with_text("第一段"));
        b.push(Paragraph::new().with_run(Run::styled(c.label(0), p)));
        let d = b.build();
        assert!(word(&d, Format::Docx).items.is_empty());
        assert!(word(&d, Format::Doc).items[0].contains("第 2 段"));
    }
}
