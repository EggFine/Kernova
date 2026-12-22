//! Changing a text body (`p:txBody`, `a:txBody`) into what it says now.
//!
//! The letters of the text as the file has it are matched with those it has
//! now. A letter that stayed keeps the run it is in, with all the file says
//! of that run; a new one joins the run before it. Paragraphs are found by
//! their letters as well, so it does not matter how the text came to be what
//! it is.

use crate::PptxError;
use crate::export::slide::anchor_value;
use crate::import::Warnings;
use crate::import::styles::{StyleLevel, bake_format, bake_paragraph};
use crate::import::text::TextContext;
use crate::import::theme::ColorContext;
use crate::xml::Element;
use kernova_ooxml::diff::{Same, common, meant};
use kernova_ooxml::tree::{Elem, Item, Scope};
use kernova_slides::{
    Alignment, Bullet, Color, RunFormat, Spacing, TextBody, TextParagraph, TextRun, VerticalAlign,
};
use std::ops::Range;
use std::sync::Arc;

/// The children of `a:pPr`, in the schema's order.
const PARAGRAPH_ORDER: &[&str] = &[
    "a:lnSpc",
    "a:spcBef",
    "a:spcAft",
    "a:buClrTx",
    "a:buClr",
    "a:buSzTx",
    "a:buSzPct",
    "a:buSzPts",
    "a:buFontTx",
    "a:buFont",
    "a:buNone",
    "a:buAutoNum",
    "a:buChar",
    "a:buBlip",
    "a:tabLst",
    "a:defRPr",
    "a:extLst",
];
/// The children of `a:rPr`.
const RUN_ORDER: &[&str] = &[
    "a:ln",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:effectLst",
    "a:effectDag",
    "a:highlight",
    "a:uLnTx",
    "a:uLn",
    "a:uFillTx",
    "a:uFill",
    "a:latin",
    "a:ea",
    "a:cs",
    "a:sym",
    "a:hlinkClick",
    "a:hlinkMouseOver",
    "a:rtl",
    "a:extLst",
];
const FILLS: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
];
const BULLETS: &[&str] = &["a:buNone", "a:buAutoNum", "a:buChar", "a:buBlip"];

/// What changing text takes beside the text.
pub(super) struct TextPatch<'t> {
    pub context: &'t TextContext<'t>,
    /// The colour the shape's style gives its text.
    pub font_color: Option<Color>,
    /// What text takes at a level where it sets nothing: from the file, and
    /// from Kernova's own master.
    pub inherited: &'t dyn Fn(usize) -> (StyleLevel, StyleLevel),
    /// Gives the relationship id of an address.
    pub link: &'t mut dyn FnMut(&str) -> Result<String, PptxError>,
    /// Bulleted paragraphs get a hanging indent of their own: outside
    /// placeholders, where no master gives them one.
    pub indent: bool,
}

/// One letter of a text, or something else that keeps its place in it.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Char(char),
    /// A field, by its type.
    Field(String),
    /// The end of a paragraph.
    End,
}

/// A run, line break or field of the file.
struct Piece {
    /// The element itself.
    elem: Elem,
    /// How it looks, with what its layout gives it.
    format: RunFormat,
    /// What it says itself of how it looks.
    own: RunFormat,
    /// Its letters: tokens of the file's text.
    tokens: Range<usize>,
    /// The level of its paragraph.
    level: usize,
}

impl Piece {
    /// Whether it has to say itself how it looks on a level.
    fn needs(&self, level: &StyleLevel) -> bool {
        format_at_level(&self.format, &self.own, level, &self.format) != self.format
    }

    /// Whether it leads somewhere the model does not know: to another slide
    /// or to a macro.
    fn leads_elsewhere(&self) -> bool {
        self.format.link.is_none()
            && self
                .elem
                .child("a:rPr")
                .is_some_and(|props| props.child("a:hlinkClick").is_some())
    }
}

/// Something between the pieces of a paragraph that the model does not
/// know, such as a formula.
struct Unknown {
    item: Item,
    paragraph: usize,
    /// The letter it stands after, counted in the file's text, or where it
    /// would be.
    at: usize,
}

/// A paragraph of the file.
struct Source {
    elem: Elem,
    /// The same as the model has it, with what its layout gives it.
    paragraph: TextParagraph,
    /// What it says itself of its alignment and its bullet.
    own: (Option<Alignment>, Option<Bullet>),
}

/// What text that goes to a level looked like, for finding out what has to
/// be said there for it to look like `now`. What its layout gave it is left
/// to the level it is on now, as long as that has something to say.
fn at_level<T: Clone + PartialEq>(
    was: &Option<T>,
    own: &Option<T>,
    level: &Option<T>,
    now: &Option<T>,
) -> Option<T> {
    if own.is_some() {
        was.clone()
    } else if now == level {
        now.clone()
    } else {
        was.clone().filter(|_| level.is_some())
    }
}

fn format_at_level(
    was: &RunFormat,
    own: &RunFormat,
    level: &StyleLevel,
    now: &RunFormat,
) -> RunFormat {
    RunFormat {
        bold: at_level(&was.bold, &own.bold, &level.bold, &now.bold),
        italic: at_level(&was.italic, &own.italic, &level.italic, &now.italic),
        size: at_level(&was.size, &own.size, &level.size, &now.size),
        color: at_level(&was.color, &own.color, &level.color, &now.color),
        font: at_level(&was.font, &own.font, &level.font, &now.font),
        font_east_asian: at_level(
            &was.font_east_asian,
            &own.font_east_asian,
            &level.font_east_asian,
            &now.font_east_asian,
        ),
        ..was.clone()
    }
}

/// A stretch of the new text that comes from one piece and looks one way.
struct Stretch<'n> {
    /// The piece it takes after, if there is one.
    piece: Option<usize>,
    format: &'n RunFormat,
    text: String,
    field: Option<&'n str>,
    is_break: bool,
    /// The letters of the file it holds, from the first to the last.
    kept: Option<Range<usize>>,
    /// Whether it is just those.
    whole: bool,
    /// New letters at the end of a piece that is a link, or beside it: they
    /// are not part of the link.
    beside: bool,
}

/// The text of some paragraphs of the file that changed.
struct Changed {
    pieces: Vec<Piece>,
    unknown: Vec<Unknown>,
    tokens: Vec<Token>,
    /// The paragraph each token is in.
    paragraph_of: Vec<usize>,
}

impl TextPatch<'_> {
    /// Makes `body` say what `now` does, where `was` is what it was read
    /// as. Gives the new place of each paragraph the file had.
    pub fn body(
        &mut self,
        body: &mut Elem,
        was: &TextBody,
        now: &TextBody,
    ) -> Result<Vec<Option<usize>>, PptxError> {
        if was.anchor != now.anchor || was.wrap != now.wrap {
            let props = body.child_or_insert("a:bodyPr", &["a:bodyPr", "a:lstStyle", "a:p"]);
            if was.anchor != now.anchor {
                props.put_attr("anchor", now.anchor.map(anchor_value));
            }
            if was.wrap != now.wrap {
                props.set_attr("wrap", if now.wrap { "square" } else { "none" });
            }
        }
        self.paragraphs(body, &now.paragraphs)
    }

    /// The same for the paragraphs alone.
    pub fn paragraphs(
        &mut self,
        body: &mut Elem,
        now: &[TextParagraph],
    ) -> Result<Vec<Option<usize>>, PptxError> {
        let sources: Vec<Source> = body
            .children_named("a:p")
            .map(|elem| {
                let mut quiet = Warnings::default();
                let xml = elem.to_xml();
                let mut paragraph = self.context.paragraph(&xml, self.font_color, &mut quiet);
                let own = (paragraph.alignment, paragraph.bullet.clone());
                let (theirs, ours) = (self.inherited)(usize::from(paragraph.level));
                bake_paragraph(&mut paragraph, &theirs, &ours);
                Source {
                    elem: elem.clone(),
                    paragraph,
                    own,
                }
            })
            .collect();
        let was: Vec<&TextParagraph> = sources.iter().map(|source| &source.paragraph).collect();
        let new: Vec<&TextParagraph> = now.iter().collect();
        let mut places = vec![None; sources.len()];
        let mut made: Vec<Item> = Vec::with_capacity(new.len());
        let (mut a, mut b) = (0, 0);
        let mut same = common(&was, &new);
        same.push(Same {
            a: was.len(),
            b: new.len(),
            length: 0,
        });
        let blank = Source {
            elem: Elem::new(body.scope(), "a:p"),
            paragraph: TextParagraph::default(),
            own: (None, None),
        };
        for stretch in same {
            if b < stretch.b {
                let before = a..stretch.a;
                let after = b..stretch.b;
                made.extend(self.between(&sources, &blank, before, now, after, &mut places)?);
            }
            for n in 0..stretch.length {
                places[stretch.a + n] = Some(stretch.b + n);
                made.push(sources[stretch.a + n].elem.clone().into());
            }
            (a, b) = (stretch.a + stretch.length, stretch.b + stretch.length);
        }
        let items = body.items_mut();
        let first = items.iter().position(|item| item.is("a:p"));
        let mut rest = items.split_off(first.unwrap_or(items.len()));
        rest.retain(|item| !item.is("a:p"));
        items.extend(made);
        items.extend(rest);
        Ok(places)
    }

    /// The paragraphs `after`, which took the place of the paragraphs
    /// `before` of the file.
    fn between(
        &mut self,
        sources: &[Source],
        blank: &Source,
        before: Range<usize>,
        now: &[TextParagraph],
        after: Range<usize>,
        places: &mut [Option<usize>],
    ) -> Result<Vec<Item>, PptxError> {
        let changed = self.changed(sources, before.clone());
        let mut tokens = Vec::new();
        let mut starts = Vec::new();
        for paragraph in &now[after.clone()] {
            starts.push(tokens.len());
            for run in &paragraph.runs {
                push_tokens(&mut tokens, run);
            }
            tokens.push(Token::End);
        }
        starts.push(tokens.len());

        let old = &changed.tokens;
        let mut found = vec![None; tokens.len()];
        let mut stayed = vec![false; old.len()];
        for same in meant(common(old, &tokens), old.len(), tokens.len()) {
            for n in 0..same.length {
                found[same.b + n] = Some(same.a + n);
                stayed[same.a + n] = true;
            }
        }

        // Which paragraph of the file each takes after.
        let mut takes_after = Vec::new();
        for n in 0..after.len() {
            let own = (starts[n]..starts[n + 1])
                .find_map(|token| found[token])
                .map(|token| changed.paragraph_of[token]);
            if let Some(own) = own {
                places[own] = places[own].or(Some(after.start + n));
            }
            // A new one, the one before it.
            let from = own
                .or_else(|| *takes_after.last()?)
                .or_else(|| before.start.checked_sub(1).filter(|_| before.is_empty()))
                .or_else(|| (before.start < sources.len()).then_some(before.start))
                .or_else(|| sources.len().checked_sub(1));
            takes_after.push(from);
        }

        // What the model does not know goes after the last letter before it
        // that is still there, or else to the start of its paragraph.
        let mut unknown: Vec<(Option<usize>, usize, Item)> = changed
            .unknown
            .iter()
            .filter_map(|unknown| {
                let place = places[unknown.paragraph]?;
                let letter = (0..unknown.at)
                    .rev()
                    .take_while(|token| changed.paragraph_of[*token] == unknown.paragraph)
                    .find(|token| stayed[*token]);
                Some((letter, place, unknown.item.clone()))
            })
            .collect();

        let mut made = Vec::new();
        for (n, paragraph) in now[after.clone()].iter().enumerate() {
            let source = takes_after[n].map_or(blank, |from| &sources[from]);
            let tokens = starts[n]..starts[n + 1];
            let stretches = stretches(paragraph, &found[tokens], &changed);

            let mut elem = source.elem.clone();
            let items = std::mem::take(elem.items_mut());
            let of = |name: &str| {
                items
                    .iter()
                    .filter_map(Item::as_elem)
                    .find(|elem| elem.is(name))
                    .cloned()
            };
            let mut children: Vec<Item> = Vec::new();
            let (theirs, _) = (self.inherited)(usize::from(paragraph.level));
            let was = TextParagraph {
                runs: Vec::new(),
                alignment: at_level(
                    &source.paragraph.alignment,
                    &source.own.0,
                    &theirs.alignment,
                    &paragraph.alignment,
                ),
                bullet: at_level(
                    &source.paragraph.bullet,
                    &source.own.1,
                    &theirs.bullet,
                    &paragraph.bullet,
                ),
                ..source.paragraph.clone()
            };
            let own = source.own.1.as_ref();
            if let Some(props) =
                self.paragraph_props(of("a:pPr"), &was, own, paragraph, elem.scope())
            {
                children.push(props.into());
            }
            let place = after.start + n;
            unknown.retain(|(letter, at, item)| {
                let here = letter.is_none() && *at == place;
                if here {
                    children.push(item.clone());
                }
                !here
            });
            let end = of("a:endParaRPr");
            for stretch in &stretches {
                let usual = Usual {
                    end: end.as_ref(),
                    level: usize::from(paragraph.level),
                    elem: &elem,
                };
                children.push(self.stretch(stretch, &changed, &usual)?.into());
                unknown.retain(|(letter, _, item)| {
                    let here = letter.is_some_and(|letter| {
                        stretch
                            .kept
                            .as_ref()
                            .is_some_and(|kept| kept.contains(&letter))
                    });
                    if here {
                        children.push(item.clone());
                    }
                    !here
                });
            }
            let end = end.or_else(|| {
                // An empty paragraph is as high as the text that was in it.
                let first = changed.pieces.iter().find(|piece| {
                    takes_after[n] == Some(changed.paragraph_of[piece.tokens.start])
                })?;
                stretches.is_empty().then_some(())?;
                Some(renamed(first.elem.child("a:rPr")?, "a:endParaRPr"))
            });
            if let Some(mut end) = end {
                end.remove("a:hlinkClick");
                end.remove("a:hlinkMouseOver");
                children.push(end.into());
            }
            *elem.items_mut() = children;
            made.push(elem.into());
        }
        Ok(made)
    }

    /// The text of the paragraphs `range` of the file, letter by letter.
    fn changed(&self, sources: &[Source], range: Range<usize>) -> Changed {
        let mut changed = Changed {
            pieces: Vec::new(),
            unknown: Vec::new(),
            tokens: Vec::new(),
            paragraph_of: Vec::new(),
        };
        for index in range {
            let elem = &sources[index].elem;
            let mut runs = self.pieces(&elem.to_xml(), sources[index].paragraph.level);
            for (place, child) in elem.elements().enumerate() {
                if matches!(child.name(), "a:pPr" | "a:endParaRPr") {
                    continue;
                }
                let run = runs.iter().position(|(at, _)| *at == place);
                let start = changed.tokens.len();
                let run = run.map(|run| runs.swap_remove(run).1);
                if let Some((run, _)) = &run {
                    push_tokens(&mut changed.tokens, run);
                }
                match run {
                    Some((run, own)) if changed.tokens.len() > start => {
                        changed.pieces.push(Piece {
                            elem: child.clone(),
                            format: run.format,
                            own,
                            tokens: start..changed.tokens.len(),
                            level: usize::from(sources[index].paragraph.level),
                        })
                    }
                    _ => changed.unknown.push(Unknown {
                        item: child.clone().into(),
                        paragraph: index,
                        at: start,
                    }),
                }
                changed.paragraph_of.resize(changed.tokens.len(), index);
            }
            changed.tokens.push(Token::End);
            changed.paragraph_of.push(index);
        }
        changed
    }

    /// The runs, breaks and fields of a paragraph of the file as they look,
    /// and what they say of that themselves.
    fn pieces(&self, paragraph: &Element, level: u8) -> Vec<(usize, (TextRun, RunFormat))> {
        let mut quiet = Warnings::default();
        let (theirs, ours) = (self.inherited)(usize::from(level));
        let pieces = self.context.pieces(paragraph, self.font_color, &mut quiet);
        let mut pieces: Vec<(usize, (TextRun, RunFormat))> = pieces
            .into_iter()
            .map(|(place, run)| {
                let own = run.format.clone();
                (place, (run, own))
            })
            .collect();
        for (_, (run, _)) in &mut pieces {
            bake_format(&mut run.format, &theirs, &ours);
            // The model keeps text without what XML has no place for.
            let mut alone = TextParagraph {
                runs: vec![run.clone()],
                ..TextParagraph::default()
            };
            alone.normalize();
            run.text = alone.text();
        }
        pieces
    }

    /// The element for a stretch of text.
    fn stretch(
        &mut self,
        stretch: &Stretch<'_>,
        changed: &Changed,
        usual: &Usual<'_>,
    ) -> Result<Elem, PptxError> {
        let piece = stretch.piece.map(|piece| &changed.pieces[piece]);
        if let Some(piece) = piece
            && stretch.whole
            && stretch.kept.as_ref() == Some(&piece.tokens)
            && piece.format == *stretch.format
            && (piece.level == usual.level || !piece.needs(&(self.inherited)(usual.level).0))
        {
            return Ok(piece.elem.clone());
        }
        let name = if stretch.field.is_some() {
            "a:fld"
        } else if stretch.is_break {
            "a:br"
        } else {
            "a:r"
        };
        let mut elem = match piece {
            Some(piece) if piece.elem.is(name) => piece.elem.clone(),
            _ => Elem::new(usual.elem.scope(), name),
        };
        let (props, was) = match piece {
            Some(piece) => {
                let (theirs, _) = (self.inherited)(usual.level);
                let was = format_at_level(&piece.format, &piece.own, &theirs, stretch.format);
                (piece.elem.child("a:rPr").cloned(), was)
            }
            None => self.usual_props(usual),
        };
        let mut props = props.unwrap_or_else(|| {
            Elem::new(elem.scope(), "a:rPr")
                .with("lang", "zh-CN")
                .with("altLang", "en-US")
        });
        if stretch.beside {
            props.remove("a:hlinkClick");
        }
        self.run_props(&mut props, &was, stretch.format)?;
        elem.put(props, &["a:rPr", "a:pPr", "a:t"]);
        if let Some(field) = stretch.field
            && elem.attr("type") != Some(field)
        {
            elem.set_attr("id", field_id(field));
            elem.set_attr("type", field);
        }
        if !stretch.is_break {
            elem.child_or_insert("a:t", &["a:rPr", "a:pPr", "a:t"])
                .set_text(&stretch.text);
        }
        Ok(elem)
    }

    /// What text looks like that takes after no run: what the end of its
    /// paragraph says.
    fn usual_props(&self, usual: &Usual<'_>) -> (Option<Elem>, RunFormat) {
        let props = usual.end.map(|end| {
            let mut props = renamed(end, "a:rPr");
            props.remove("a:hlinkClick");
            props
        });
        let mut quiet = Warnings::default();
        let mut format = props.as_ref().map_or_else(RunFormat::default, |props| {
            self.context.run_format(&props.to_xml(), &mut quiet)
        });
        if format.color.is_none() {
            format.color = self.font_color;
        }
        let (theirs, ours) = (self.inherited)(usual.level);
        bake_format(&mut format, &theirs, &ours);
        (props, format)
    }

    /// Changes `a:rPr` from what it was read as to what it is now.
    fn run_props(
        &mut self,
        props: &mut Elem,
        was: &RunFormat,
        now: &RunFormat,
    ) -> Result<(), PptxError> {
        let flag = |value: Option<bool>| value.map(|value| if value { "1" } else { "0" });
        if was.bold != now.bold {
            props.put_attr("b", flag(now.bold));
        }
        if was.italic != now.italic {
            props.put_attr("i", flag(now.italic));
        }
        if was.underline != now.underline {
            let value = now.underline.map(|on| if on { "sng" } else { "none" });
            props.put_attr("u", value);
        }
        if was.strike != now.strike {
            let value = now
                .strike
                .map(|on| if on { "sngStrike" } else { "noStrike" });
            props.put_attr("strike", value);
        }
        if was.size != now.size {
            let size = now.size.map(|size| hundredths(size).to_string());
            props.put_attr("sz", size.as_deref());
        }
        if was.vertical_align != now.vertical_align {
            let value = now.vertical_align.map(|align| match align {
                VerticalAlign::Superscript => "30000",
                VerticalAlign::Subscript => "-25000",
                VerticalAlign::Baseline => "0",
            });
            props.put_attr("baseline", value);
        }
        if was.color != now.color {
            for fill in FILLS {
                props.remove(fill);
            }
            if let Some(color) = now.color {
                props.insert_ordered(solid(props, color, &self.context.colors), RUN_ORDER);
            }
        }
        for (name, was, now) in [
            ("a:latin", &was.font, &now.font),
            ("a:ea", &was.font_east_asian, &now.font_east_asian),
        ] {
            if was != now {
                props.remove(name);
                if let Some(font) = now {
                    let font = self.context.colors.spell_font(font);
                    let font = Elem::new(props.scope(), name).with("typeface", font);
                    props.insert_ordered(font, RUN_ORDER);
                }
            }
        }
        if was.link != now.link {
            props.remove("a:hlinkClick");
            if let Some(target) = &now.link {
                let id = (self.link)(target)?;
                let link = Elem::new(props.scope(), "a:hlinkClick").with("r:id", id);
                props.insert_ordered(link, RUN_ORDER);
            }
        }
        Ok(())
    }

    /// Changes `a:pPr` from what its paragraph was read as to what it is
    /// now; `None` for one that says nothing. `own` is the bullet it says
    /// itself it has.
    fn paragraph_props(
        &self,
        props: Option<Elem>,
        was: &TextParagraph,
        own: Option<&Bullet>,
        now: &TextParagraph,
        scope: &Arc<Scope>,
    ) -> Option<Elem> {
        let had = props.is_some();
        let mut props = props.unwrap_or_else(|| Elem::new(scope, "a:pPr"));
        if was.alignment != now.alignment {
            let value = now.alignment.map(|alignment| match alignment {
                Alignment::Left => "l",
                Alignment::Center => "ctr",
                Alignment::Right => "r",
                Alignment::Justify => "just",
            });
            props.put_attr("algn", value);
        }
        if was.level != now.level {
            let level = (now.level > 0).then(|| now.level.to_string());
            props.put_attr("lvl", level.as_deref());
            // A margin of its own moves along, a tab stop for each level.
            if let Some(margin) = props
                .attr("marL")
                .and_then(|m| m.trim().parse::<i64>().ok())
            {
                let levels = i64::from(now.level) - i64::from(was.level);
                let margin = (margin + levels * LEVEL_INDENT).clamp(0, 51_206_400);
                props.set_attr("marL", margin.to_string());
            }
        }
        for (name, was, now) in [
            ("a:lnSpc", was.line_spacing, now.line_spacing),
            ("a:spcBef", was.space_before, now.space_before),
            ("a:spcAft", was.space_after, now.space_after),
        ] {
            if was != now {
                props.remove(name);
                if let Some(spacing) = now {
                    let (element, value) = match spacing {
                        Spacing::Lines(lines) => {
                            ("a:spcPct", (f64::from(lines) * 100_000.0).round() as i64)
                        }
                        Spacing::Points(points) => {
                            ("a:spcPts", (f64::from(points) * 100.0).round() as i64)
                        }
                    };
                    let value = Elem::new(props.scope(), element).with("val", value.to_string());
                    let spacing = Elem::new(props.scope(), name).holding(value);
                    props.insert_ordered(spacing, PARAGRAPH_ORDER);
                }
            }
        }
        if was.bullet != now.bullet {
            self.bullet(&mut props, was.bullet.as_ref(), own, now);
        }
        let says = props.attrs().next().is_some() || props.elements().next().is_some();
        (had || says).then_some(props)
    }

    fn bullet(
        &self,
        props: &mut Elem,
        was: Option<&Bullet>,
        own: Option<&Bullet>,
        now: &TextParagraph,
    ) {
        for name in BULLETS {
            props.remove(name);
        }
        let font = |bullet: Option<&Bullet>| match bullet {
            Some(Bullet::Char { font, .. }) => font.clone(),
            _ => None,
        };
        if font(own) != font(now.bullet.as_ref()) {
            props.remove("a:buFont");
            props.remove("a:buFontTx");
            if let Some(font) = font(now.bullet.as_ref()) {
                let font = Elem::new(props.scope(), "a:buFont").with("typeface", font);
                props.insert_ordered(font, PARAGRAPH_ORDER);
            }
        }
        let bullet = match &now.bullet {
            None => None,
            Some(Bullet::None) => Some(Elem::new(props.scope(), "a:buNone")),
            Some(Bullet::Char { char, .. }) => {
                Some(Elem::new(props.scope(), "a:buChar").with("char", char))
            }
            Some(Bullet::Numbered { scheme, start }) => {
                let mut elem = Elem::new(props.scope(), "a:buAutoNum").with("type", scheme);
                if *start != 1 {
                    elem.set_attr("startAt", start.to_string());
                }
                Some(elem)
            }
        };
        if let Some(bullet) = bullet {
            props.insert_ordered(bullet, PARAGRAPH_ORDER);
        }
        // Bullets hang; text that lost its bullet does not.
        let hangs = |bullet: Option<&Bullet>| !matches!(bullet, None | Some(Bullet::None));
        let (hung, hang) = (hangs(was), hangs(now.bullet.as_ref()));
        let level = i64::from(now.level) * LEVEL_INDENT;
        if self.indent && hang && !hung {
            props.set_attr("marL", (285_750 + level).to_string());
            props.set_attr("indent", "-285750");
        } else if self.indent && hung && !hang {
            props.remove_attr("marL");
            props.remove_attr("indent");
        } else if !self.indent && now.bullet == Some(Bullet::None) {
            props.set_attr("marL", level.to_string());
            props.set_attr("indent", "0");
        } else if !self.indent && was == Some(&Bullet::None) {
            props.remove_attr("marL");
            props.remove_attr("indent");
        }
    }
}

/// What text without a run to take after looks like.
struct Usual<'e> {
    /// The paragraph's `a:endParaRPr`.
    end: Option<&'e Elem>,
    level: usize,
    /// The paragraph, for its scope.
    elem: &'e Elem,
}

/// How far a level is indented, in EMU.
const LEVEL_INDENT: i64 = 457_200;

fn hundredths(points: f32) -> i64 {
    (points * 100.0).round() as i64
}

/// `a:solidFill` with a colour, to put into `near`, as a slide with these
/// colours writes it.
pub(super) fn solid(near: &Elem, color: Color, colors: &ColorContext<'_>) -> Elem {
    Elem::new(near.scope(), "a:solidFill").holding(colors.spell(color).element(near))
}

/// An element with the content of another under another name.
fn renamed(elem: &Elem, name: &str) -> Elem {
    let mut new = Elem::new(elem.scope(), name);
    for (name, value) in elem.attrs() {
        new.set_attr(name, value);
    }
    *new.items_mut() = elem.items().to_vec();
    new
}

/// An id for a new field: a GUID, as `a:fld` wants, the same for fields of
/// one type, as PowerPoint gives the fields of a presentation.
fn field_id(kind: &str) -> String {
    let sum = kind.bytes().fold(0xcbf2_9ce4_8422_2325u64, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{{5C1D2B2A-6F3E-4D8B-9A1D-{:012X}}}", sum >> 16)
}

fn push_tokens(tokens: &mut Vec<Token>, run: &TextRun) {
    match &run.field {
        Some(field) if !run.text.is_empty() => tokens.push(Token::Field(field.clone())),
        Some(_) => {}
        None => tokens.extend(run.text.chars().map(Token::Char)),
    }
}

/// Divides the text of a paragraph by the pieces of the file it comes from.
/// `found` says which of the file's letters each of its is.
fn stretches<'n>(
    paragraph: &'n TextParagraph,
    found: &[Option<usize>],
    changed: &Changed,
) -> Vec<Stretch<'n>> {
    let piece_of = |token: usize| {
        changed
            .pieces
            .partition_point(|piece| piece.tokens.end <= token)
    };
    let mut list: Vec<Stretch<'n>> = Vec::new();
    let mut at = 0;
    for run in &paragraph.runs {
        let mut new_run = true;
        let mut add = |text: &str, is_break: bool| {
            let letter = found[at];
            at += 1;
            let piece = letter.map(piece_of);
            let goes_on = !new_run
                && !is_break
                && run.field.is_none()
                && list.last().is_some_and(|last| {
                    !last.is_break
                        && last.piece == piece
                        && last.kept.as_ref().map(|kept| kept.end) == letter
                });
            new_run = false;
            if goes_on && let Some(last) = list.last_mut() {
                last.text.push_str(text);
                if let Some(kept) = &mut last.kept {
                    kept.end += 1;
                }
                return;
            }
            list.push(Stretch {
                piece,
                format: &run.format,
                text: text.to_owned(),
                field: run.field.as_deref(),
                is_break,
                kept: letter.map(|letter| letter..letter + 1),
                whole: true,
                beside: false,
            });
        };
        if run.field.is_some() {
            add(&run.text, false);
        } else {
            let mut letter = [0; 4];
            for ch in run.text.chars() {
                add(ch.encode_utf8(&mut letter), ch == '\n');
            }
        }
    }
    // New letters take after the piece before or after them that looks like
    // them.
    let known: Vec<Option<usize>> = list.iter().map(|stretch| stretch.piece).collect();
    for n in 0..list.len() {
        if known[n].is_some() {
            continue;
        }
        let before = known[..n].iter().rev().find_map(|piece| *piece);
        let after = known[n..].iter().find_map(|piece| *piece);
        let looks = |piece: &Option<usize>| {
            piece.is_some_and(|piece| changed.pieces[piece].format == *list[n].format)
        };
        let piece = [before, after]
            .into_iter()
            .find(looks)
            .unwrap_or(before.or(after));
        list[n].piece = piece;
        list[n].whole = false;
        list[n].beside =
            before != after && piece.is_some_and(|piece| changed.pieces[piece].leads_elsewhere());
    }
    // Neighbours from one piece are one run again.
    let mut joined: Vec<Stretch<'n>> = Vec::new();
    for stretch in list {
        if let Some(last) = joined.last_mut()
            && !last.is_break
            && !stretch.is_break
            && last.field.is_none()
            && stretch.field.is_none()
            && last.piece == stretch.piece
            && last.format == stretch.format
            && last.beside == stretch.beside
        {
            last.text.push_str(&stretch.text);
            last.whole &= stretch.whole
                && match (&last.kept, &stretch.kept) {
                    (Some(last), Some(next)) => last.end == next.start,
                    _ => false,
                };
            last.kept = match (last.kept.take(), stretch.kept) {
                (Some(last), Some(next)) => {
                    Some(last.start.min(next.start)..last.end.max(next.end))
                }
                (last, next) => last.or(next),
            };
            continue;
        }
        joined.push(stretch);
    }
    joined
}
