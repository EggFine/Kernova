use super::*;
use kernova_document::scholar::{Content, NoteSpan};
const MATH: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const FOOT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
const END: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes";

#[derive(Default)]
pub(crate) struct Notes([Vec<Vec<NoteSpan>>; 2]);
impl Notes {
    pub(crate) fn write(&mut self, w: &mut Writer, run: &Run) -> bool {
        let Some(content) = run.props.content() else {
            return false;
        };
        match content {
            Content::Note { end, spans } => {
                let notes = &mut self.0[usize::from(*end)];
                notes.push(spans.clone());
                let tag = if *end {
                    "w:endnoteReference"
                } else {
                    "w:footnoteReference"
                };
                w.open("w:r", &[]);
                w.open("w:rPr", &[]);
                w.empty("w:vertAlign", &[("w:val", "superscript")]);
                w.close("w:rPr");
                w.empty(tag, &[("w:id", &notes.len().to_string())]);
                w.close("w:r");
            }
            Content::Reference {
                title,
                author,
                year,
            } => {
                let key = [author, title, year]
                    .map(|s| kernova_document::base64::encode(s.as_bytes()))
                    .join(".");
                w.open(
                    "w:fldSimple",
                    &[
                        ("w:instr", &format!(" CITATION K_{key} ")),
                        ("w:fldLock", "true"),
                    ],
                );
                w.open("w:r", &[]);
                w.text_element("w:t", &[], &run.text);
                w.close("w:r");
                w.close("w:fldSimple");
            }
            math => {
                if run.text != math.label(0) {
                    return false;
                }
                w.open("m:oMath", &[("xmlns:m", MATH)]);
                let mut term = |tag: &str, first: (&str, &str), last: (&str, &str)| {
                    w.open(tag, &[]);
                    if tag == "m:rad" {
                        w.open("m:radPr", &[]);
                        w.empty("m:degHide", &[("m:val", "1")]);
                        w.close("m:radPr");
                    }
                    for (part, value) in [first, last] {
                        w.open(part, &[]);
                        if !value.is_empty() {
                            w.open("m:r", &[]);
                            w.text_element("m:t", &[], value);
                            w.close("m:r");
                        }
                        w.close(part);
                    }
                    w.close(tag);
                };
                match math {
                    Content::Fraction { top, bottom } => {
                        term("m:f", ("m:num", top), ("m:den", bottom))
                    }
                    Content::Power { base, exponent } => {
                        term("m:sSup", ("m:e", base), ("m:sup", exponent))
                    }
                    Content::Radical(s) => term("m:rad", ("m:deg", ""), ("m:e", s)),
                    _ => unreachable!(),
                }
                w.close("m:oMath");
            }
        }
        true
    }
    pub(super) fn parts(&self) -> Vec<SidePart> {
        let mut parts = vec![];
        for (n, notes) in self.0.iter().enumerate() {
            if notes.is_empty() {
                continue;
            }
            let (content, relation, tag, reference) = if n == 0 {
                ("footnotes", FOOT, "w:footnote", "w:footnoteRef")
            } else {
                ("endnotes", END, "w:endnote", "w:endnoteRef")
            };
            let mut w = Writer::new();
            let root = format!("w:{content}");
            w.open(
                &root,
                &[(
                    "xmlns:w",
                    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                )],
            );
            for (id, kind) in [("-1", "separator"), ("0", "continuationSeparator")] {
                w.open(tag, &[("w:type", kind), ("w:id", id)]);
                w.open("w:p", &[]);
                w.open("w:r", &[]);
                w.empty(&format!("w:{kind}"), &[]);
                w.close("w:r");
                w.close("w:p");
                w.close(tag);
            }
            for (i, spans) in notes.iter().enumerate() {
                w.open(tag, &[("w:id", &(i + 1).to_string())]);
                w.open("w:p", &[]);
                w.open("w:r", &[]);
                w.empty(reference, &[]);
                w.empty("w:tab", &[]);
                w.close("w:r");
                for span in spans {
                    w.open("w:r", &[]);
                    w.open("w:rPr", &[]);
                    if span.bold {
                        w.empty("w:b", &[])
                    }
                    if span.italic {
                        w.empty("w:i", &[])
                    }
                    if span.underline {
                        w.empty("w:u", &[("w:val", "single")])
                    }
                    w.close("w:rPr");
                    w.text_element("w:t", &[("xml:space", "preserve")], &span.text);
                    w.close("w:r");
                }
                w.close("w:p");
                w.close(tag);
            }
            w.close(&root);
            parts.push(SidePart {
                id: format!("rIdK{content}"),
                name: format!("{content}.xml"),
                content,
                relation,
                xml: w.finish(),
                rels: None,
            });
        }
        parts
    }
}

impl Notes {
    /// Add to an existing part without rewriting any old note content or
    /// relationships. New marks share an id allocator with copied marks.
    pub(crate) fn put(
        &self,
        editor: &mut kernova_ooxml::edit::Editor<'_>,
        main: &str,
        ids: &[Vec<i64>; 2],
        strict: bool,
    ) -> Result<(), DocxError> {
        use kernova_ooxml::tree::Tree;
        for part in self.parts() {
            let end = part.content == "endnotes";
            let ids = &ids[usize::from(end)];
            let suffix = format!("/{}", part.content);
            let mut tree = Tree::parse(part.xml.as_bytes(), &[]).map_err(DocxError::Invalid)?;
            for (note, id) in tree.root.elements_mut().skip(2).zip(ids) {
                note.set_attr("w:id", id.to_string());
            }
            if let Some(path) = editor.related(main, &suffix)?
                && let Some(mut base) = editor.tree(&path, &[])?
            {
                for node in tree.root.elements().skip(2) {
                    let item = node.portable(base.root.scope());
                    base.root.push(item);
                }
                editor.put_tree(&path, &base)?;
            } else {
                let mut markup = tree.write();
                let mut relation = part.relation.to_owned();
                if strict {
                    markup =
                        markup.replace(NS_W, "http://purl.oclc.org/ooxml/wordprocessingml/main");
                    relation =
                        format!("http://purl.oclc.org/ooxml/officeDocument/relationships{suffix}");
                }
                let content = format!(
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.{}+xml",
                    part.content
                );
                let path = editor.add(
                    &format!("word/{}", part.name),
                    &content,
                    markup.into_bytes(),
                )?;
                editor.relate(main, &relation, &path, false)?;
            }
        }
        Ok(())
    }
}
