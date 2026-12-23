//! Which styles the pane lists, and in what order.

use crate::workspace::style_names::style_title;
use gpui_kit::SharedString;
use kernova_document::{Document, RunProps, Style, StyleId, StyleKind};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeSet;

/// Which styles the pane shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Listed {
    /// Those the document recommends.
    #[default]
    Recommended,
    /// Those something is in.
    InUse,
    All,
}

impl Listed {
    pub const ALL: [Listed; 3] = [Listed::Recommended, Listed::InUse, Listed::All];

    pub fn title(self) -> &'static str {
        match self {
            Listed::Recommended => "推荐的样式",
            Listed::InUse => "正在使用的样式",
            Listed::All => "所有样式",
        }
    }
}

/// How the person has set the pane up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct StylePaneLook {
    pub listed: Listed,
    /// In the order of their names, not the one that is recommended.
    pub by_name: bool,
    /// Whether each style's name shows in it.
    pub preview: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
}

/// A style in the pane.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub id: StyleId,
    pub title: SharedString,
    pub kind: StyleKind,
    /// How its text looks.
    pub run: RunProps,
    pub is_quick: bool,
}

/// The styles to list: those `look` asks for, and the ones the cursor is in
/// whatever they are.
pub(super) fn rows(
    doc: &Document,
    look: StylePaneLook,
    used: &BTreeSet<StyleId>,
    at_cursor: &[StyleId],
) -> Vec<Row> {
    let is_listed = |style: &&Style| {
        let listing = style.listing();
        at_cursor.contains(&style.id)
            || match look.listed {
                Listed::Recommended if listing.until_used => used.contains(&style.id),
                Listed::Recommended => !listing.hidden,
                Listed::InUse => used.contains(&style.id),
                Listed::All => true,
            }
    };
    let mut rows: Vec<(u8, Row)> = (doc.styles().iter())
        .filter(is_listed)
        .map(|style| {
            let run = match style.kind {
                StyleKind::Paragraph => doc.styles().resolve_paragraph(&style.id).run,
                StyleKind::Character => doc.styles().resolve_character(&style.id),
            };
            let listing = style.listing();
            let row = Row {
                id: style.id.clone(),
                title: style_title(style),
                kind: style.kind,
                run,
                is_quick: listing.quick,
            };
            (listing.priority, row)
        })
        .collect();
    let order = |(a_priority, a): &(u8, Row), (b_priority, b): &(u8, Row)| {
        let by_name = || by_name(&a.title, &b.title);
        if look.by_name {
            return by_name();
        }
        let is_normal = |row: &Row| row.id == StyleId::NORMAL;
        (is_normal(b).cmp(&is_normal(a)))
            .then(a_priority.cmp(b_priority))
            .then_with(by_name)
    };
    rows.sort_by(order);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// Names in order, with the numbers in them by their value: 标题 2 comes
/// before 标题 10.
fn by_name(a: &str, b: &str) -> Ordering {
    let split = |name: &str| {
        let stem = name.trim_end_matches(|ch: char| ch.is_ascii_digit());
        let number = name[stem.len()..].parse::<u64>().ok();
        (stem.trim_end().to_lowercase(), number)
    };
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}
