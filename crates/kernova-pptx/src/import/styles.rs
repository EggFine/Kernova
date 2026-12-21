//! The text styles of masters and layouts, so that placeholder text keeps
//! its look when Kernova's master takes the place of the file's.
//!
//! A placeholder's text leaves what it does not set to its layout's and
//! master's styles. Kernova keeps no master of its own in the model, and
//! writes its own on export, so on import each paragraph and run of a
//! placeholder is given, explicitly, whatever its file's styles would give
//! it that Kernova's would give otherwise. A file Kernova wrote has
//! Kernova's styles, so nothing changes in a round trip.

use super::text::TextContext;
use super::theme::ColorContext;
use crate::package::Relationships;
use crate::units::{is_true, parse_number};
use crate::xml::Element;
use kernova_slides::{
    Alignment, Bullet, Color, MAX_FONT_SIZE, MIN_FONT_SIZE, PlaceholderKind, Shape, ShapeKind,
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

/// Gives a placeholder's text what `source`, the styles of its file, would
/// give it where `ours`, Kernova's, would give something else. Each is a
/// function from a paragraph level to the style the placeholder's text
/// has there.
pub(crate) fn bake(
    shape: &mut Shape,
    source: impl Fn(usize) -> StyleLevel,
    ours: impl Fn(usize) -> StyleLevel,
) {
    let ShapeKind::Geometry(geometry) = &mut shape.kind else {
        return;
    };
    for paragraph in &mut geometry.text.paragraphs {
        let level = usize::from(paragraph.level);
        let (source, ours) = (source(level), ours(level));
        if source == ours {
            continue;
        }
        fn fill<T: Clone + PartialEq>(field: &mut Option<T>, source: &Option<T>, ours: &Option<T>) {
            if field.is_none() && source.is_some() && source != ours {
                field.clone_from(source);
            }
        }
        fill(&mut paragraph.alignment, &source.alignment, &ours.alignment);
        fill(&mut paragraph.bullet, &source.bullet, &ours.bullet);
        for run in &mut paragraph.runs {
            let format = &mut run.format;
            fill(&mut format.size, &source.size, &ours.size);
            fill(&mut format.bold, &source.bold, &ours.bold);
            fill(&mut format.italic, &source.italic, &ours.italic);
            fill(&mut format.color, &source.color, &ours.color);
            fill(&mut format.font, &source.font, &ours.font);
            fill(
                &mut format.font_east_asian,
                &source.font_east_asian,
                &ours.font_east_asian,
            );
        }
        paragraph.normalize();
    }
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
