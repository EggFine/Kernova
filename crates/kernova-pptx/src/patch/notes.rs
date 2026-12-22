//! Speaker notes, which the model has as plain text.

use super::text::TextPatch;
use super::{Out, Patch};
use crate::PptxError;
use crate::export::{slide as write, template};
use crate::import::Warnings;
use crate::import::master::LayoutInfo;
use crate::import::styles::StyleLevel;
use crate::import::text::TextContext;
use crate::package::Parts;
use crate::vocab::*;
use kernova_ooxml::diff::{common, meant};
use kernova_ooxml::tree::{Elem, Tree};
use kernova_slides::{RunFormat, TextParagraph, TextRun};

/// The body placeholder of a notes slide.
fn body(root: &mut Elem) -> Option<&mut Elem> {
    let tree = root.at_mut(&["p:cSld", "p:spTree"])?;
    tree.elements_mut()
        .find(|shape| {
            shape.is("p:sp")
                && shape
                    .at(&["p:nvSpPr", "p:nvPr", "p:ph"])
                    .is_some_and(|ph| ph.attr("type") == Some("body"))
        })?
        .child_mut("p:txBody")
}

/// A letter of text with formats, or what ends a line.
#[derive(Clone)]
struct Letter {
    ch: char,
    format: RunFormat,
    /// The field it is of, by its type, and how many letters that one
    /// shows.
    field: Option<(String, usize)>,
    /// The paragraph it is in; a line break that is not one's end is in it.
    paragraph: usize,
    ends: bool,
}

fn letters(paragraphs: &[TextParagraph]) -> Vec<Letter> {
    let mut letters = Vec::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        for run in &paragraph.runs {
            let count = run.text.chars().count();
            letters.extend(run.text.chars().map(|ch| Letter {
                ch,
                format: run.format.clone(),
                field: run.field.clone().map(|field| (field, count)),
                paragraph: index,
                ends: false,
            }));
        }
        letters.push(Letter {
            ch: '\n',
            format: RunFormat::default(),
            field: None,
            paragraph: index,
            ends: true,
        });
    }
    letters
}

/// The paragraphs that say `now`, where what stayed of `was` keeps its
/// looks and new letters look like those before them.
fn dressed(was: &[TextParagraph], now: &str) -> Vec<TextParagraph> {
    let old = letters(was);
    let mut new: Vec<char> = now.chars().collect();
    new.push('\n');
    let chars: Vec<char> = old.iter().map(|letter| letter.ch).collect();
    let mut from: Vec<Option<usize>> = vec![None; new.len()];
    for same in meant(common(&chars, &new), chars.len(), new.len()) {
        for n in 0..same.length {
            from[same.b + n] = Some(same.a + n);
        }
    }
    let mut made = Vec::new();
    let mut paragraph: Option<TextParagraph> = None;
    let mut last: Option<usize> = None;
    let mut n = 0;
    while n < new.len() {
        let letter = from[n].map(|at| &old[at]);
        last = letter.map(|letter| letter.paragraph).or(last);
        let current = paragraph.get_or_insert_with(|| {
            // What the letters in it say of the paragraph.
            let index = from[n..]
                .iter()
                .zip(&new[n..])
                .take_while(|(_, ch)| **ch != '\n')
                .find_map(|(at, _)| *at)
                .or(from[n])
                .map(|at| old[at].paragraph)
                .or(last);
            let mut paragraph = index
                .and_then(|index| was.get(index))
                .cloned()
                .unwrap_or_default();
            paragraph.runs.clear();
            paragraph
        });
        if new[n] == '\n' && letter.is_none_or(|letter| letter.ends) {
            made.extend(paragraph.take());
            n += 1;
            continue;
        }
        if let Some(Letter {
            field: Some((field, count)),
            format,
            ..
        }) = letter
        {
            // A field that is there whole stays one.
            let first = from[n].unwrap_or(0);
            let whole = (0..*count).all(|k| from.get(n + k) == Some(&Some(first + k)));
            let starts = first == 0 || old[first - 1].field.is_none();
            if whole && starts {
                current.runs.push(TextRun {
                    field: Some(field.clone()),
                    ..TextRun::with_format(
                        new[n..n + count].iter().collect::<String>(),
                        format.clone(),
                    )
                });
                n += count;
                continue;
            }
        }
        let format = match letter {
            Some(letter) => letter.format.clone(),
            None => current
                .runs
                .last()
                .map(|run| run.format.clone())
                .or_else(|| {
                    let next = from[n..].iter().zip(&new[n..]);
                    next.take_while(|(_, ch)| **ch != '\n')
                        .find_map(|(at, _)| Some(old[(*at)?].format.clone()))
                })
                .unwrap_or_default(),
        };
        current
            .runs
            .push(TextRun::with_format(new[n].to_string(), format));
        n += 1;
    }
    for paragraph in &mut made {
        paragraph.normalize();
    }
    made
}

impl Patch<'_, '_> {
    /// Gives the slide `part` other notes.
    pub(super) fn notes(
        &mut self,
        part: &str,
        layout: &LayoutInfo,
        now: &str,
    ) -> Result<(), PptxError> {
        let notes = self.editor.related(part, "/notesSlide")?;
        let notes = match notes.filter(|notes| self.editor.has_part(notes)) {
            Some(notes) => notes,
            None if now.is_empty() => return Ok(()),
            None => return self.new_notes(part, now),
        };
        let Some(mut tree) = self.editor.tree(&notes, &[])? else {
            return Ok(());
        };
        let rels = Parts::relationships(self.editor, &notes)?;
        let context = TextContext {
            colors: layout.colors(),
            theme: &layout.master.theme,
            rels: &rels,
        };
        if body(&mut tree.root).is_none() {
            // Somebody took the text off the page: it gets the one new
            // notes have.
            let markup = self.dialect(write::notes_part(now));
            let made = Tree::parse(markup.as_bytes(), &[]).expect("Kernova's own is well formed");
            let mut next = 1 + super::arrange::highest_id(&tree.root);
            let shape = made.root.at(&["p:cSld", "p:spTree"]).and_then(|tree| {
                tree.children_named("p:sp").find(|shape| {
                    shape
                        .at(&["p:nvSpPr", "p:nvPr", "p:ph"])
                        .is_some_and(|ph| ph.attr("type") == Some("body"))
                })
            });
            if let (Some(shape), Some(shapes)) = (shape, tree.root.at_mut(&["p:cSld", "p:spTree"]))
            {
                let mut shape = shape.portable(shapes.scope());
                super::arrange::renumber(&mut shape, &mut next);
                super::slides::append(shapes, shape);
            }
        } else if let Some(body) = body(&mut tree.root) {
            let mut quiet = Warnings::default();
            let was = context.body(&body.to_xml(), None, &mut quiet);
            let mut out = self.out(&notes);
            TextPatch {
                context: &context,
                font_color: None,
                inherited: &|_| (StyleLevel::default(), StyleLevel::default()),
                link: &mut |target| Out::link(&mut out, target),
                indent: true,
            }
            .paragraphs(body, &dressed(&was.paragraphs, now))?;
        }
        self.editor.put_tree(&notes, &tree)?;
        Ok(())
    }

    /// Adds notes to a slide that has none.
    fn new_notes(&mut self, part: &str, now: &str) -> Result<(), PptxError> {
        let master = self.notes_master()?;
        let markup = self.dialect(write::notes_part(now));
        let notes = self.editor.add(
            "ppt/notesSlides/notesSlide1.xml",
            CT_NOTES_SLIDE,
            markup.into_bytes(),
        )?;
        let kind = self.kind(REL_NOTES_MASTER);
        self.editor.relate(&notes, &kind, &master, false)?;
        let kind = self.kind(REL_SLIDE);
        self.editor.relate(&notes, &kind, part, false)?;
        let kind = self.kind(REL_NOTES_SLIDE);
        self.editor.relate(part, &kind, &notes, false)?;
        Ok(())
    }

    /// The part of the notes master, a new one if the file has none.
    fn notes_master(&mut self) -> Result<String, PptxError> {
        let main = self.origins.main().to_owned();
        if let Some(master) = self.editor.related(&main, "/notesMaster")?
            && self.editor.has_part(&master)
        {
            return Ok(master);
        }
        let markup = self.dialect(template::notes_master());
        let master = self.editor.add(
            "ppt/notesMasters/notesMaster1.xml",
            CT_NOTES_MASTER,
            markup.into_bytes(),
        )?;
        let markup = self.dialect(template::theme(
            &kernova_slides::Theme::default(),
            "Kernova Notes",
        ));
        let theme = self
            .editor
            .add("ppt/theme/theme1.xml", CT_THEME, markup.into_bytes())?;
        let kind = self.kind(REL_THEME);
        self.editor.relate(&master, &kind, &theme, false)?;
        let kind = self.kind(REL_NOTES_MASTER);
        let id = self.editor.relate(&main, &kind, &master, false)?;
        if let Some(mut tree) = self.editor.tree(&main, &[])? {
            let mut list = Elem::new(tree.root.scope(), "p:notesMasterIdLst");
            list.push(Elem::new(tree.root.scope(), "p:notesMasterId").with("r:id", id));
            tree.root.put(list, super::deck::PRESENTATION);
            self.editor.put_tree(&main, &tree)?;
        }
        Ok(master)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_keep_their_looks() {
        let bold = RunFormat {
            bold: Some(true),
            ..RunFormat::default()
        };
        let field = TextRun {
            field: Some("slidenum".into()),
            ..TextRun::new("12")
        };
        let was = [
            TextParagraph {
                runs: vec![
                    TextRun::new("Say "),
                    TextRun::with_format("hello", bold.clone()),
                    TextRun::new("\nto all on "),
                    field.clone(),
                ],
                level: 1,
                ..TextParagraph::default()
            },
            TextParagraph::plain("Then stop."),
        ];
        assert_eq!(dressed(&was, "Say hello\nto all on 12\nThen stop."), was);

        let now = dressed(&was, "Say hello there\nto all on 12\nWait.\nThen stop.");
        assert_eq!(now.len(), 3);
        assert_eq!(now[0].level, 1);
        assert_eq!(now[0].runs[1], TextRun::with_format("hello there", bold));
        assert_eq!(now[0].runs[3], field);
        assert_eq!(now[1].text(), "Wait.");
        assert_eq!(now[2], was[1]);

        // Half a number is no number.
        let now = dressed(&was, "Say hello\nto all on 1");
        assert_eq!(now.len(), 1);
        assert!(now[0].runs.iter().all(|run| run.field.is_none()));
        assert_eq!(
            dressed(&was, ""),
            [TextParagraph {
                runs: Vec::new(),
                ..was[1].clone()
            }]
        );
    }
}
