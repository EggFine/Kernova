//! Copying, cutting and pasting.

use super::{EditKind, Editor, Selection, input::delete_selection};
use crate::actions::*;
use gpui_kit::{ClipboardItem, Context, Window};
use kernova_document::{
    CopiedThread, EditError, IMAGE_CHAR, ImageData, ImageFormat, ImageId, Paragraph, StyleId, Tx,
    View,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize)]
struct ClipboardFragment {
    kernova: Vec<Paragraph>,
    /// The pictures the fragment's images show, so they paste into another
    /// document too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<ClipboardImage>,
    /// The comments on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    comments: Vec<CopiedThread>,
}

#[derive(Serialize, Deserialize)]
struct ClipboardImage {
    id: ImageId,
    format: ImageFormat,
    /// The picture's bytes in base64.
    data: String,
}

impl Editor {
    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        if self.selection.is_collapsed() {
            return false;
        }
        let Ok(fragment) = self.doc.copy_fragment(self.selection.range()) else {
            return false;
        };
        let fragment = as_shown(fragment, self.markup().view().unwrap_or(View::Final));
        // Other programs get the text without the image characters.
        let text = fragment
            .iter()
            .map(|paragraph| paragraph.text().replace(IMAGE_CHAR, ""))
            .collect::<Vec<_>>()
            .join("\n");
        let used: std::collections::BTreeSet<ImageId> = fragment
            .iter()
            .flat_map(|paragraph| paragraph.images().map(|(_, image)| image.image))
            .collect();
        let images = used
            .into_iter()
            .filter_map(|id| {
                let data = self.doc.image(id)?;
                Some(ClipboardImage {
                    id,
                    format: data.format,
                    data: kernova_document::base64::encode(&data.bytes),
                })
            })
            .collect();
        cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata(
            text,
            ClipboardFragment {
                comments: self.doc.copy_comments(&fragment),
                kernova: fragment,
                images,
            },
        ));
        true
    }

    /// Makes pasted paragraphs valid in this document: unknown styles become
    /// Normal and unknown lists are dropped.
    fn adopt(&self, mut fragment: Vec<Paragraph>) -> Vec<Paragraph> {
        let styles = self.doc.styles();
        for paragraph in &mut fragment {
            if styles.get(&paragraph.style).map(|s| s.kind)
                != Some(kernova_document::StyleKind::Paragraph)
            {
                paragraph.style = StyleId::NORMAL;
            }
            if paragraph
                .list
                .is_some_and(|list| self.doc.list(list.list).is_none())
            {
                paragraph.list = None;
            }
            for run in &mut paragraph.runs {
                let known = run.props.style.as_ref().is_none_or(|style| {
                    styles.get(style).map(|s| s.kind)
                        == Some(kernova_document::StyleKind::Character)
                });
                if !known {
                    run.props.style = None;
                }
            }
        }
        fragment
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }

    pub(super) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.copy_selection(cx) {
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                Ok(Selection::collapsed(delete_selection(tx, selection)?))
            });
        }
    }

    pub(super) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let fragment = item
            .metadata()
            .and_then(|json| serde_json::from_str::<ClipboardFragment>(json).ok())
            .filter(|fragment| !fragment.kernova.is_empty());
        let picture = item.entries().iter().find_map(|entry| match entry {
            gpui_kit::ClipboardEntry::Image(image) => ImageData::from_bytes(image.bytes().to_vec()),
            _ => None,
        });
        if let Some(fragment) = fragment {
            let (pictures, comments) = (fragment.images, fragment.comments);
            let fragment = self.adopt(fragment.kernova);
            self.edit(EditKind::Other, window, cx, |tx, selection| {
                let fragment = adopt_pictures(tx, fragment, pictures)?;
                let at = delete_selection(tx, selection)?;
                let end = tx.insert_fragment_with_comments(at, fragment, comments)?;
                Ok(Selection::collapsed(end))
            });
        } else if let Some(picture) = picture {
            self.insert_picture(picture, window, cx);
        } else if let Some(text) = item.text() {
            self.insert(&text, window, cx);
        }
    }

    pub fn cut_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cut(&Cut, window, cx);
    }

    pub fn copy_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
    }

    pub fn paste_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste(&Paste, window, cx);
    }
}

/// Copied paragraphs without tracked changes, as a view shows them. If it
/// shows nothing of them, as when only text that was taken out is copied,
/// they are all of what was.
pub(super) fn as_shown(fragment: Vec<Paragraph>, view: View) -> Vec<Paragraph> {
    if !fragment.iter().any(Paragraph::has_tracked) {
        return fragment;
    }
    let mut all: Vec<Paragraph> = Vec::with_capacity(fragment.len());
    let mut goes_on = false;
    for paragraph in &fragment {
        let shown = paragraph.shown(view).paragraph;
        match all
            .last_mut()
            .filter(|last| goes_on && last.cell == shown.cell)
        {
            None => all.push(shown),
            Some(last) if last.is_empty() => *last = shown,
            Some(last) => shown.runs.into_iter().for_each(|run| last.push(run)),
        }
        goes_on = match view {
            View::Final => paragraph.mark_deleted().is_some(),
            View::Original => paragraph.mark_inserted().is_some(),
        };
    }
    if !all.iter().all(Paragraph::is_empty) {
        return all;
    }
    let plain = fragment.into_iter().map(|mut paragraph| {
        paragraph.tracked = Default::default();
        for run in &mut paragraph.runs {
            run.props.tracked = Default::default();
        }
        paragraph.normalize();
        paragraph
    });
    plain.collect()
}

/// Gives pasted images pictures of this document: the same picture if the
/// document has it under the same id, else a copy added from the clipboard.
/// Images whose picture neither has are dropped.
fn adopt_pictures(
    tx: &mut Tx<'_>,
    mut fragment: Vec<Paragraph>,
    pictures: Vec<ClipboardImage>,
) -> Result<Vec<Paragraph>, EditError> {
    let mut ids: HashMap<ImageId, ImageId> = HashMap::new();
    for picture in pictures {
        let Some(bytes) = kernova_document::base64::decode(&picture.data) else {
            continue;
        };
        let same = tx
            .doc()
            .image(picture.id)
            .is_some_and(|data| data.bytes[..] == bytes[..]);
        let id = if same {
            picture.id
        } else {
            tx.add_image(ImageData::new(picture.format, bytes))?
        };
        ids.insert(picture.id, id);
    }
    for paragraph in &mut fragment {
        for run in &mut paragraph.runs {
            if let Some(image) = &mut run.props.image {
                match ids.get(&image.image) {
                    Some(id) => image.image = *id,
                    None if tx.doc().image(image.image).is_some() => {}
                    None => run.text.clear(),
                }
            }
        }
        paragraph.normalize();
    }
    Ok(fragment)
}
