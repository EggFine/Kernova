//! The text styles of masters and layouts, so that placeholder text keeps
//! its look when Kernova's master takes the place of the file's.
//!
//! A placeholder's text leaves what it does not set to its layout's and
//! master's styles. Kernova keeps no master of its own in the model, and
//! writes its own on export, so on import each paragraph and run of a
//! placeholder is given, explicitly, whatever its file's styles would give
//! it that Kernova's would give otherwise. A file Kernova wrote has
//! Kernova's styles, so nothing changes in a round trip.

use super::master::LayoutInfo;
use super::text::TextContext;
use super::theme::ColorContext;
use crate::package::Relationships;
use crate::units::{is_true, parse_number};
use crate::xml::Element;
use kernova_slides::{
    Alignment, Bullet, Color, MAX_FONT_SIZE, MIN_FONT_SIZE, Placeholder, PlaceholderKind,
    RunFormat, Shape, ShapeKind, TextParagraph,
};

/// What one level of a text style sets; `None` leaves it to the level
/// below.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StyleLevel {
    pub alignment: Option<Alignment>,
    pub bullet: Option<Bullet>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<Color>,
    pub font: Option<String>,
    pub font_east_asian: Option<String>,
}

/// The nine levels of a text style.
pub(crate) type Levels = [StyleLevel; 9];

impl StyleLevel {
    /// This level with what `over` sets put over it.
    fn over(mut self, over: &StyleLevel) -> StyleLevel {
        fn set<T: Clone>(field: &mut Option<T>, over: &Option<T>) {
            if over.is_some() {
                field.clone_from(over);
            }
        }
        set(&mut self.alignment, &over.alignment);
        set(&mut self.bullet, &over.bullet);
        set(&mut self.size, &over.size);
        set(&mut self.bold, &over.bold);
        set(&mut self.italic, &over.italic);
        set(&mut self.color, &over.color);
        set(&mut self.font, &over.font);
        set(&mut self.font_east_asian, &over.font_east_asian);
        self
    }
}

/// Reads the `a:lvl1pPr` to `a:lvl9pPr` of a list style, such as
/// `p:titleStyle` or a placeholder's `a:lstStyle`.
pub(crate) fn levels(list: &Element, colors: ColorContext<'_>) -> Levels {
    let rels = Relationships::default();
    let context = TextContext {
        colors,
        theme: colors.theme,
        rels: &rels,
    };
    std::array::from_fn(|level| {
        let Some(props) = list.child(&format!("a:lvl{}pPr", level + 1)) else {
            return StyleLevel::default();
        };
        let mut style = StyleLevel {
            alignment: match props.attr("algn") {
                Some("l") => Some(Alignment::Left),
                Some("ctr") => Some(Alignment::Center),
                Some("r") => Some(Alignment::Right),
                Some("just" | "dist" | "justLow" | "thaiDist") => Some(Alignment::Justify),
                _ => None,
            },
            bullet: context.bullet(props),
            ..StyleLevel::default()
        };
        if let Some(run) = props.child("a:defRPr") {
            style.size = run
                .attr("sz")
                .and_then(parse_number)
                .map(|sz| ((sz / 100.0) as f32).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE));
            style.bold = run.attr("b").map(is_true);
            style.italic = run.attr("i").map(is_true);
            style.color = run
                .child("a:solidFill")
                .and_then(|fill| colors.resolve_in(fill));
            let font = |name: &str| {
                run.child(name)
                    .and_then(|f| f.attr("typeface"))
                    .and_then(|f| colors.theme.font(f))
            };
            style.font = font("a:latin");
            style.font_east_asian = font("a:ea");
        }
        style
    })
}

/// A master's three text styles.
#[derive(Clone, Debug, Default)]
pub(crate) struct MasterStyles {
    pub title: Levels,
    pub body: Levels,
    pub other: Levels,
}

impl MasterStyles {
    pub fn parse(root: &Element, colors: ColorContext<'_>) -> MasterStyles {
        let styles = root.child("p:txStyles");
        let read = |name: &str| {
            styles
                .and_then(|s| s.child(name))
                .map(|list| levels(list, colors))
                .unwrap_or_default()
        };
        MasterStyles {
            title: read("p:titleStyle"),
            body: read("p:bodyStyle"),
            other: read("p:otherStyle"),
        }
    }

    /// The style a placeholder kind starts from.
    pub fn for_kind(&self, kind: PlaceholderKind) -> &Levels {
        use PlaceholderKind::*;
        match kind {
            Title | CenterTitle => &self.title,
            Date | Footer | SlideNumber | Header => &self.other,
            _ => &self.body,
        }
    }
}

/// What text takes at a level where it sets nothing: from its file, and
/// from Kernova's own master. `own` is the style the shape itself has for
/// its text.
pub(crate) fn inherited(
    placeholder: Option<Placeholder>,
    own: Option<&Levels>,
    level: usize,
    theirs: &LayoutInfo,
    ours: &LayoutInfo,
) -> (StyleLevel, StyleLevel) {
    let level = level.min(8);
    let (mut from_file, from_us) = match placeholder {
        Some(Placeholder { kind, index }) => (
            theirs.text_style(kind, index, level),
            ours.text_style(kind, index, level),
        ),
        None => {
            let us = ours.default_text(level).cloned().unwrap_or_default();
            let file = theirs.default_text(level).cloned();
            (file.unwrap_or_else(|| us.clone()), us)
        }
    };
    if let Some(own) = own {
        from_file = from_file.over(&own[level]);
    }
    (from_file, from_us)
}

/// Gives a shape's text what its file gives it where Kernova's master would
/// give something else. `inherited` says what each does for a placeholder
/// at a level.
pub(crate) fn bake(
    shape: &mut Shape,
    inherited: impl Fn(Option<Placeholder>, usize) -> (StyleLevel, StyleLevel),
) {
    let placeholder = shape.placeholder;
    let ShapeKind::Geometry(geometry) = &mut shape.kind else {
        return;
    };
    for paragraph in &mut geometry.text.paragraphs {
        let (theirs, ours) = inherited(placeholder, usize::from(paragraph.level));
        bake_paragraph(paragraph, &theirs, &ours);
    }
}

fn fill<T: Clone + PartialEq>(field: &mut Option<T>, theirs: &Option<T>, ours: &Option<T>) {
    if field.is_none() && theirs.is_some() && theirs != ours {
        field.clone_from(theirs);
    }
}

pub(crate) fn bake_paragraph(
    paragraph: &mut TextParagraph,
    theirs: &StyleLevel,
    ours: &StyleLevel,
) {
    if theirs == ours {
        return;
    }
    fill(&mut paragraph.alignment, &theirs.alignment, &ours.alignment);
    fill(&mut paragraph.bullet, &theirs.bullet, &ours.bullet);
    for run in &mut paragraph.runs {
        bake_format(&mut run.format, theirs, ours);
    }
    paragraph.normalize();
}

pub(crate) fn bake_format(format: &mut RunFormat, theirs: &StyleLevel, ours: &StyleLevel) {
    fill(&mut format.size, &theirs.size, &ours.size);
    fill(&mut format.bold, &theirs.bold, &ours.bold);
    fill(&mut format.italic, &theirs.italic, &ours.italic);
    fill(&mut format.color, &theirs.color, &ours.color);
    fill(&mut format.font, &theirs.font, &ours.font);
    fill(
        &mut format.font_east_asian,
        &theirs.font_east_asian,
        &ours.font_east_asian,
    );
}

/// The style at `level` of a stack of styles, the first at the bottom.
pub(crate) fn stack(styles: &[Option<&Levels>], level: usize) -> StyleLevel {
    let level = level.min(8);
    styles
        .iter()
        .flatten()
        .fold(StyleLevel::default(), |style, levels| {
            style.over(&levels[level])
        })
}
