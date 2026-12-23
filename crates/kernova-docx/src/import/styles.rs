//! Reading `styles.xml` into the model's style sheet.
//!
//! Word identifies built-in styles by name, not id: Chinese-locale Word
//! writes `Normal` as id `a` and `heading 1` as id `1`, and WPS may write
//! localized names such as `标题 1`. Built-in styles are mapped to the
//! model's built-in ids by name, and every reference is rewritten through
//! that map. Other styles keep their ids.

use super::props::{NumPr, RawParagraph, RawRun, on_off};
use super::theme::ThemeFonts;
use crate::vocab::{builtin_for_name, usual_listing};
use crate::xml::Element;
use kernova_document::{
    LineSpacing, ParagraphProps, RunProps, Style, StyleId, StyleKind, StyleListing, Styles,
};
use std::collections::{HashMap, HashSet};

/// Word's own fallbacks when neither the styles nor the document defaults
/// set a value: 10 point text, single spacing, nothing after paragraphs.
const WORD_FONT_SIZE: f32 = 10.0;

/// A style as written in `styles.xml`.
struct RawStyle {
    id: String,
    kind: StyleKind,
    is_default: bool,
    name: String,
    based_on: Option<String>,
    next: Option<String>,
    listing: StyleListing,
    /// Whether the file says anything of that, and whether of the priority.
    has_listing: bool,
    has_priority: bool,
    paragraph: RawParagraph,
    run: RawRun,
}

impl RawStyle {
    fn parse(element: &Element, theme: &ThemeFonts) -> Option<Self> {
        let kind = match element.attr("w:type").map(str::trim) {
            None | Some("paragraph") => StyleKind::Paragraph,
            Some("character") => StyleKind::Character,
            // Table and numbering styles have no place in the model.
            Some(_) => return None,
        };
        let id = element.attr("w:styleId")?.trim().to_owned();
        if id.is_empty() {
            return None;
        }
        let value = |name: &str| {
            element
                .child(name)
                .and_then(|child| child.attr("w:val"))
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        Some(RawStyle {
            kind,
            is_default: element
                .attr("w:default")
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "on")),
            name: value("w:name").unwrap_or_else(|| id.clone()),
            based_on: value("w:basedOn"),
            next: value("w:next"),
            listing: {
                let is_on = |name: &str| element.child(name).and_then(on_off) == Some(true);
                let priority = value("w:uiPriority").and_then(|value| value.parse::<u32>().ok());
                StyleListing {
                    quick: is_on("w:qFormat"),
                    priority: priority.unwrap_or_default().min(99) as u8,
                    hidden: is_on("w:semiHidden"),
                    until_used: is_on("w:unhideWhenUsed"),
                }
            },
            has_listing: [
                "w:qFormat",
                "w:semiHidden",
                "w:unhideWhenUsed",
                "w:uiPriority",
            ]
            .iter()
            .any(|name| element.child(name).is_some()),
            has_priority: value("w:uiPriority").is_some(),
            paragraph: element
                .child("w:pPr")
                .map(RawParagraph::parse)
                .unwrap_or_default(),
            run: element
                .child("w:rPr")
                .map(|rpr| RawRun::parse(rpr, theme))
                .unwrap_or_default(),
            id,
        })
    }
}

/// The imported style sheet and how to translate the file's style ids.
pub(crate) struct StyleSheet {
    pub styles: Styles,
    /// The file's style ids and the model ids they became.
    ids: HashMap<String, StyleId>,
    /// List membership that paragraph styles carry.
    numbering: HashMap<StyleId, NumPr>,
    /// The spacing each paragraph style sets itself, not taking it from
    /// the document defaults.
    own_spacing: HashMap<StyleId, Spacing>,
    /// Table styles by the file's id.
    tables: HashMap<String, TableStyle>,
    /// The table style of tables that name none.
    default_table: Option<String>,
    /// The fonts of the document's theme.
    pub theme: ThemeFonts,
}

/// Which of a paragraph's spacing a style sets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spacing {
    before: bool,
    after: bool,
    line: bool,
}

/// What Kernova takes from a table style.
#[derive(Clone, Debug, Default, PartialEq)]
struct TableStyle {
    based_on: Option<String>,
    /// The spacing it gives the paragraphs in its cells.
    paragraph: ParagraphProps,
    /// Whether it draws borders, if it says.
    borders: Option<bool>,
}

/// Whether a `w:tblBorders` draws any line: `None` if it names no side.
pub(crate) fn borders_drawn(borders: &Element) -> Option<bool> {
    let mut any = None;
    for side in borders.elements() {
        let value = side.attr("w:val").map(str::trim).unwrap_or("single");
        let drawn = !matches!(value, "nil" | "none");
        any = Some(any.unwrap_or(false) || drawn);
    }
    any
}

impl StyleSheet {
    /// The style sheet of a document without `styles.xml`.
    pub fn fallback(theme: ThemeFonts) -> Self {
        StyleSheet::build(
            Vec::new(),
            RawParagraph::default(),
            RunProps::default(),
            12.0,
            theme,
        )
    }

    pub fn parse(root: &Element, line_pitch: f32, theme: ThemeFonts) -> Self {
        let mut defaults_paragraph = RawParagraph::default();
        let mut defaults_run = RunProps::default();
        if let Some(defaults) = root.child("w:docDefaults") {
            if let Some(ppr) = defaults
                .child("w:pPrDefault")
                .and_then(|d| d.child("w:pPr"))
            {
                defaults_paragraph = RawParagraph::parse(ppr);
            }
            if let Some(rpr) = defaults
                .child("w:rPrDefault")
                .and_then(|d| d.child("w:rPr"))
            {
                defaults_run = RawRun::parse(rpr, &theme).props;
            }
        }
        let mut seen = HashSet::new();
        let raw: Vec<RawStyle> = root
            .children_named("w:style")
            .filter_map(|style| RawStyle::parse(style, &theme))
            .filter(|style| seen.insert(style.id.clone()))
            .collect();
        let mut sheet = StyleSheet::build(raw, defaults_paragraph, defaults_run, line_pitch, theme);
        for style in root.children_named("w:style") {
            if style.attr("w:type").map(str::trim) != Some("table") {
                continue;
            }
            let Some(id) = style
                .attr("w:styleId")
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            let spacing = style.child("w:pPr").map(RawParagraph::parse);
            let paragraph = spacing
                .map(|raw| {
                    let props = raw.resolve(WORD_FONT_SIZE, line_pitch);
                    ParagraphProps {
                        space_before: props.space_before,
                        space_after: props.space_after,
                        line_spacing: props.line_spacing,
                        ..ParagraphProps::default()
                    }
                })
                .unwrap_or_default();
            let borders = style
                .child("w:tblPr")
                .and_then(|pr| pr.child("w:tblBorders"))
                .and_then(borders_drawn);
            let based_on = style
                .child("w:basedOn")
                .and_then(|b| b.attr("w:val"))
                .map(|v| v.trim().to_owned());
            if style
                .attr("w:default")
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "on"))
            {
                sheet.default_table = Some(id.to_owned());
            }
            sheet.tables.entry(id.to_owned()).or_insert(TableStyle {
                based_on,
                paragraph,
                borders,
            });
        }
        sheet
    }

    fn build(
        raw: Vec<RawStyle>,
        defaults_paragraph: RawParagraph,
        defaults_run: RunProps,
        line_pitch: f32,
        theme: ThemeFonts,
    ) -> Self {
        // Word's "Default Paragraph Font" means "no character style".
        let default_character = raw
            .iter()
            .find(|style| style.is_default && style.kind == StyleKind::Character)
            .map(|style| style.id.clone());
        let raw: Vec<RawStyle> = raw
            .into_iter()
            .filter(|style| Some(&style.id) != default_character.as_ref())
            .collect();
        let ids = map_ids(&raw);
        let kinds: HashMap<StyleId, StyleKind> = raw
            .iter()
            .map(|style| (ids[&style.id].clone(), style.kind))
            .collect();

        // A file that says of no style that it is quick says nothing of it.
        let has_listings = raw.iter().any(|style| style.listing.quick);
        let builtin = Styles::builtin();
        let mut imported = Styles::empty();
        let mut numbering = HashMap::new();
        let mut relative = Vec::new();
        let mut own_spacing = HashMap::new();
        for style in &raw {
            let id = ids[&style.id].clone();
            if style.kind == StyleKind::Paragraph {
                let raw = &style.paragraph;
                own_spacing.insert(
                    id.clone(),
                    Spacing {
                        before: raw.props.space_before.is_some() || raw.before_lines.is_some(),
                        after: raw.props.space_after.is_some() || raw.after_lines.is_some(),
                        line: raw.props.line_spacing.is_some(),
                    },
                );
            }
            let builtin_style = builtin.get(&id).filter(|b| b.kind == style.kind);
            let mapped = builtin_style.is_some()
                && builtin_for_name(&style.name, style.kind) == Some(id.clone())
                || (style.is_default && id == StyleId::NORMAL);
            let name = match builtin_style {
                Some(builtin) if mapped => builtin.name.clone(),
                _ => style.name.clone(),
            };
            // References to styles the file lacks or to styles of another
            // kind are dropped, as is a style based on itself.
            let reference = |target: &Option<String>, may_be_self: bool| {
                let target = ids.get(target.as_deref()?)?;
                (kinds.get(target) == Some(&style.kind) && (may_be_self || *target != id))
                    .then(|| target.clone())
            };
            let mut outline_level = style.paragraph.outline_level;
            if outline_level.is_none() && mapped && id.as_str().starts_with("Heading") {
                outline_level = builtin_style.and_then(|b| b.outline_level);
            }
            // What the file leaves out of a built-in style is as Word has it.
            let known = match mapped {
                true => Some(StyleListing::usual(&id)),
                false => usual_listing(&style.name),
            };
            let listing = match known {
                Some(known) if !has_listings => known,
                Some(known) if !style.has_listing => StyleListing {
                    quick: false,
                    ..known
                },
                Some(known) if !style.has_priority => StyleListing {
                    priority: known.priority,
                    ..style.listing
                },
                None if !has_listings => StyleListing::usual(&id),
                _ => style.listing,
            };
            let mut model = Style {
                id: id.clone(),
                name,
                kind: style.kind,
                based_on: if id == StyleId::NORMAL {
                    None
                } else {
                    reference(&style.based_on, false)
                },
                next: match style.kind {
                    StyleKind::Paragraph => reference(&style.next, true),
                    StyleKind::Character => None,
                },
                outline_level: match style.kind {
                    StyleKind::Paragraph => outline_level,
                    StyleKind::Character => None,
                },
                listing: (listing != StyleListing::usual(&id)).then_some(listing),
                paragraph: ParagraphProps::default(),
                run: style.run.props.clone(),
            };
            if style.kind == StyleKind::Paragraph {
                model.paragraph = style.paragraph.props.clone();
                if let Some(num) = style.paragraph.num {
                    numbering.insert(id.clone(), num);
                }
                if style.paragraph.has_relative_lengths() {
                    relative.push((id.clone(), style.paragraph.clone()));
                }
            }
            imported.insert(model);
        }

        // The document defaults apply where Normal is silent.
        let mut normal = imported.remove(&StyleId::NORMAL).unwrap_or_else(|| {
            let mut normal = Style::paragraph(StyleId::NORMAL, "Normal");
            normal.based_on = None;
            normal
        });
        let mut paragraph = defaults_paragraph.props.clone();
        paragraph.merge(&normal.paragraph);
        // Word has it on unless the file says otherwise; Kernova does not.
        paragraph.widow_control = match paragraph.widow_control {
            None | Some(true) => Some(true),
            Some(false) => None,
        };
        let mut run = defaults_run;
        run.merge(&normal.run);
        run.font_size.get_or_insert(WORD_FONT_SIZE);
        normal.paragraph = paragraph;
        normal.run = run;
        // Normal's lengths in characters and lines, with those of the
        // defaults where Normal gives no length of its own.
        let mut normal_raw = raw
            .iter()
            .find(|style| style.kind == StyleKind::Paragraph && ids[&style.id] == StyleId::NORMAL)
            .map(|style| style.paragraph.clone())
            .unwrap_or_default();
        normal_raw.inherit_relative(&defaults_paragraph);
        relative.retain(|(id, _)| *id != StyleId::NORMAL);
        if normal_raw.has_relative_lengths() {
            relative.push((StyleId::NORMAL, normal_raw));
        }
        imported.insert(normal);

        // Lengths in characters need the style's font size, which is known
        // only now that inheritance can be resolved.
        let sizes: Vec<(StyleId, f32)> = relative
            .iter()
            .map(|(id, _)| (id.clone(), font_size(&imported, id)))
            .collect();
        for ((id, raw), (_, size)) in relative.iter().zip(sizes) {
            if let Some(mut style) = imported.get(id).cloned() {
                let resolved = raw.resolve(size, line_pitch);
                // Only the lengths given relatively are taken from `resolved`,
                // so the merge with document defaults above is kept.
                if raw.left_chars.is_some() {
                    style.paragraph.indent_left = resolved.indent_left;
                }
                if raw.right_chars.is_some() {
                    style.paragraph.indent_right = resolved.indent_right;
                }
                if raw.first_line_chars.is_some() {
                    style.paragraph.first_line_indent = resolved.first_line_indent;
                }
                if raw.before_lines.is_some() {
                    style.paragraph.space_before = resolved.space_before;
                }
                if raw.after_lines.is_some() {
                    style.paragraph.space_after = resolved.space_after;
                }
                imported.insert(style);
            }
        }

        // Word's own fallbacks where neither Normal nor the defaults say.
        if let Some(mut normal) = imported.remove(&StyleId::NORMAL) {
            normal.paragraph.space_after.get_or_insert(0.0);
            normal
                .paragraph
                .line_spacing
                .get_or_insert(LineSpacing::Multiple(1.0));
            imported.insert(normal);
        }

        let mut styles = builtin;
        for style in imported.iter() {
            styles.insert(style.clone());
        }
        StyleSheet {
            styles,
            ids,
            numbering,
            own_spacing,
            tables: HashMap::new(),
            default_table: None,
            theme,
        }
    }

    /// The file's ids of the styles by the ids they have in the document.
    pub fn file_ids(&self) -> HashMap<StyleId, String> {
        let ids = self.ids.iter();
        ids.map(|(file, id)| (id.clone(), file.clone())).collect()
    }

    /// The spacing a table style gives the paragraphs in its cells where
    /// their paragraph style sets none: Word ranks a table style above the
    /// document defaults and below paragraph styles. `table` is the style
    /// the table names, if any.
    pub fn table_paragraph(&self, table: Option<&str>, paragraph: &StyleId) -> ParagraphProps {
        let mut props = ParagraphProps::default();
        for style in self.table_chain(table) {
            let own = &style.paragraph;
            props.space_before = props.space_before.or(own.space_before);
            props.space_after = props.space_after.or(own.space_after);
            props.line_spacing = props.line_spacing.or(own.line_spacing);
        }
        let mut set = Spacing::default();
        let mut current = Some(paragraph.clone());
        let mut seen = HashSet::new();
        while let Some(id) = current.filter(|id| seen.insert(id.clone())) {
            if let Some(own) = self.own_spacing.get(&id) {
                set.before |= own.before;
                set.after |= own.after;
                set.line |= own.line;
            }
            current = self.styles.get(&id).and_then(|s| s.based_on.clone());
        }
        ParagraphProps {
            space_before: props.space_before.filter(|_| !set.before),
            space_after: props.space_after.filter(|_| !set.after),
            line_spacing: props.line_spacing.filter(|_| !set.line),
            ..ParagraphProps::default()
        }
    }

    /// Whether a table style draws borders, if it or a style it is based
    /// on says.
    pub fn table_borders(&self, table: Option<&str>) -> Option<bool> {
        self.table_chain(table).find_map(|style| style.borders)
    }

    /// A table style and the ones it is based on, nearest first.
    fn table_chain<'a>(&'a self, table: Option<&'a str>) -> impl Iterator<Item = &'a TableStyle> {
        let mut current = table.or(self.default_table.as_deref());
        let mut seen = HashSet::new();
        std::iter::from_fn(move || {
            let id = current.filter(|id| seen.insert(*id))?;
            let style = self.tables.get(id)?;
            current = style.based_on.as_deref();
            Some(style)
        })
    }

    /// The model id of a paragraph style reference; Normal for none, for an
    /// unknown id, or for a style of another kind.
    pub fn paragraph_style(&self, id: Option<&str>) -> StyleId {
        id.and_then(|id| self.lookup(id, StyleKind::Paragraph))
            .unwrap_or(StyleId::NORMAL)
    }

    /// The model id of a character style reference.
    pub fn character_style(&self, id: &str) -> Option<StyleId> {
        self.lookup(id, StyleKind::Character)
    }

    fn lookup(&self, id: &str, kind: StyleKind) -> Option<StyleId> {
        // An id the file does not define may still name one of the model's
        // built-in styles, as files from simple generators do, but not one
        // that the file defines under another id.
        let id = match self.ids.get(id) {
            Some(known) => known.clone(),
            None => {
                let named = StyleId::new(id);
                if self.ids.values().any(|known| *known == named) {
                    return None;
                }
                named
            }
        };
        self.styles
            .get(&id)
            .filter(|style| style.kind == kind)
            .map(|style| style.id.clone())
    }

    /// The model id a style id of the file stands for, if it is defined.
    pub fn mapped(&self, id: &str) -> Option<&StyleId> {
        self.ids.get(id)
    }

    /// The list membership a paragraph style gives, through its `based_on`
    /// chain.
    pub fn numbering(&self, id: &StyleId) -> Option<NumPr> {
        let mut current = Some(id.clone());
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id.clone()) {
                break;
            }
            if let Some(num) = self.numbering.get(&id) {
                return Some(*num);
            }
            current = self
                .styles
                .get(&id)
                .and_then(|style| style.based_on.clone());
        }
        None
    }

    /// The font size a paragraph style resolves to, in points.
    pub fn font_size(&self, id: &StyleId) -> f32 {
        font_size(&self.styles, id)
    }
}

fn font_size(styles: &Styles, id: &StyleId) -> f32 {
    styles
        .resolve_paragraph(id)
        .run
        .font_size
        .or_else(|| styles.resolve_paragraph(&StyleId::NORMAL).run.font_size)
        .unwrap_or(WORD_FONT_SIZE)
}

/// Decides the model id of each style. A built-in id goes to at most one
/// style: first the default paragraph style for Normal, then a style that
/// already uses the id with a matching name, then the first style by name.
/// Styles left over keep their own ids, made unique if a built-in style
/// took them.
fn map_ids(raw: &[RawStyle]) -> HashMap<String, StyleId> {
    let mut chosen: Vec<Option<StyleId>> = vec![None; raw.len()];
    let mut claimed: HashSet<StyleId> = HashSet::new();
    let mut claim = |index: usize, target: StyleId, chosen: &mut Vec<Option<StyleId>>| {
        if chosen[index].is_none() && claimed.insert(target.clone()) {
            chosen[index] = Some(target);
        }
    };
    if let Some(index) = raw
        .iter()
        .position(|style| style.is_default && style.kind == StyleKind::Paragraph)
    {
        claim(index, StyleId::NORMAL, &mut chosen);
    }
    let candidates: Vec<Option<StyleId>> = raw
        .iter()
        .map(|style| builtin_for_name(&style.name, style.kind))
        .collect();
    for (index, candidate) in candidates.iter().enumerate() {
        if let Some(target) = candidate
            && target.as_str() == raw[index].id
        {
            claim(index, target.clone(), &mut chosen);
        }
    }
    for (index, candidate) in candidates.iter().enumerate() {
        if let Some(target) = candidate {
            claim(index, target.clone(), &mut chosen);
        }
    }
    let claimed: HashSet<StyleId> = chosen.iter().flatten().cloned().collect();
    let mut used = claimed.clone();
    let mut ids = HashMap::new();
    for (index, style) in raw.iter().enumerate() {
        let id = match chosen[index].clone() {
            Some(id) => id,
            None => {
                let mut id = StyleId::new(style.id.clone());
                let mut n = 2;
                while used.contains(&id) {
                    id = StyleId::new(format!("{}-{n}", style.id));
                    n += 1;
                }
                used.insert(id.clone());
                id
            }
        };
        ids.insert(style.id.clone(), id);
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn sheet(styles: &str) -> StyleSheet {
        let xml = format!(
            "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{styles}</w:styles>"
        );
        StyleSheet::parse(&parse(xml.as_bytes()).unwrap(), 15.6, ThemeFonts::default())
    }

    #[test]
    fn chinese_word_ids_map_to_builtin_ids() {
        let sheet = sheet(
            r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="宋体"/>
                 <w:sz w:val="21"/></w:rPr></w:rPrDefault>
                 <w:pPrDefault><w:pPr><w:jc w:val="both"/></w:pPr></w:pPrDefault></w:docDefaults>
               <w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/>
                 <w:pPr><w:ind w:firstLineChars="200"/></w:pPr></w:style>
               <w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:basedOn w:val="a"/>
                 <w:next w:val="a"/><w:link w:val="10"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr>
                 <w:rPr><w:b/><w:sz w:val="44"/></w:rPr></w:style>
               <w:style w:type="paragraph" w:styleId="2"><w:name w:val="标题 2"/><w:basedOn w:val="a"/></w:style>
               <w:style w:type="character" w:default="1" w:styleId="a0"><w:name w:val="Default Paragraph Font"/></w:style>
               <w:style w:type="character" w:styleId="10"><w:name w:val="标题 1 字符"/><w:basedOn w:val="a0"/>
                 <w:rPr><w:b/></w:rPr></w:style>
               <w:style w:type="character" w:styleId="a5"><w:name w:val="Hyperlink"/><w:basedOn w:val="a0"/></w:style>
               <w:style w:type="table" w:default="1" w:styleId="a1"><w:name w:val="Normal Table"/></w:style>"#,
        );
        assert_eq!(sheet.paragraph_style(Some("a")), StyleId::NORMAL);
        assert_eq!(sheet.paragraph_style(Some("1")), StyleId::heading(1));
        assert_eq!(sheet.paragraph_style(Some("2")), StyleId::heading(2));
        assert_eq!(sheet.paragraph_style(Some("10")), StyleId::NORMAL);
        assert_eq!(sheet.paragraph_style(Some("nope")), StyleId::NORMAL);
        assert_eq!(sheet.character_style("a5"), Some(StyleId::HYPERLINK));
        assert_eq!(sheet.character_style("a0"), None);
        assert_eq!(sheet.character_style("10"), Some(StyleId::new("10")));

        let normal = sheet.styles.get(&StyleId::NORMAL).unwrap();
        assert_eq!(normal.name, "Normal");
        assert_eq!(normal.based_on, None);
        assert_eq!(normal.run.font_size, Some(10.5));
        assert_eq!(normal.run.font_family.as_deref(), Some("Times New Roman"));
        assert_eq!(normal.run.font_family_east_asia.as_deref(), Some("宋体"));
        assert_eq!(
            normal.paragraph.alignment,
            Some(kernova_document::Alignment::Justify)
        );
        assert_eq!(normal.paragraph.first_line_indent, Some(21.0));
        assert_eq!(
            normal.paragraph.line_spacing,
            Some(LineSpacing::Multiple(1.0))
        );

        let h1 = sheet.styles.get(&StyleId::heading(1)).unwrap();
        assert_eq!(h1.name, "Heading 1");
        assert_eq!(h1.based_on, Some(StyleId::NORMAL));
        assert_eq!(h1.next, Some(StyleId::NORMAL));
        assert_eq!(h1.outline_level, Some(0));
        assert_eq!(h1.run.font_size, Some(22.0));
        let h2 = sheet.styles.get(&StyleId::heading(2)).unwrap();
        assert_eq!(h2.outline_level, Some(1));
        assert_eq!(h2.run, RunProps::default());

        let char_style = sheet.styles.get(&StyleId::new("10")).unwrap();
        assert_eq!(char_style.kind, StyleKind::Character);
        assert_eq!(char_style.based_on, None);
        assert!(sheet.styles.get(&StyleId::new("a1")).is_none());
        // Built-in styles the file lacks are still available.
        assert!(sheet.styles.contains(&StyleId::CODE_BLOCK));
    }

    #[test]
    fn conflicting_ids_are_made_unique() {
        let sheet = sheet(
            r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="Fancy"/></w:style>
               <w:style w:type="paragraph" w:styleId="x"><w:name w:val="heading 1"/></w:style>
               <w:style w:type="paragraph" w:styleId="y"><w:name w:val="heading 1"/></w:style>"#,
        );
        assert_eq!(sheet.paragraph_style(Some("x")), StyleId::heading(1));
        assert_eq!(
            sheet.paragraph_style(Some("Heading1")),
            StyleId::new("Heading1-2")
        );
        assert_eq!(sheet.paragraph_style(Some("y")), StyleId::new("y"));
        assert_eq!(
            sheet.styles.get(&StyleId::new("Heading1-2")).unwrap().name,
            "Fancy"
        );
        // Without a default style, Normal gets Word's fallbacks.
        let normal = sheet.styles.get(&StyleId::NORMAL).unwrap();
        assert_eq!(normal.run.font_size, Some(10.0));
        assert_eq!(normal.paragraph.space_after, Some(0.0));
    }

    #[test]
    fn style_numbering_is_inherited() {
        let sheet = sheet(
            r#"<w:style w:type="paragraph" w:styleId="a"><w:name w:val="Normal"/></w:style>
               <w:style w:type="paragraph" w:styleId="L"><w:name w:val="List"/>
                 <w:pPr><w:numPr><w:numId w:val="3"/></w:numPr></w:pPr></w:style>
               <w:style w:type="paragraph" w:styleId="L2"><w:name w:val="List 2"/><w:basedOn w:val="L"/></w:style>"#,
        );
        let num = sheet.numbering(&StyleId::new("L2")).unwrap();
        assert_eq!(num.num_id, Some(3));
        assert_eq!(num.level, None);
        assert_eq!(sheet.numbering(&StyleId::NORMAL), None);
    }

    #[test]
    fn widow_control_is_on_unless_the_file_says_otherwise() {
        let normal = |props: &str| {
            let sheet = sheet(&format!(
                r#"<w:docDefaults><w:pPrDefault>{props}</w:pPrDefault></w:docDefaults>"#
            ));
            let normal = sheet.styles.get(&StyleId::NORMAL).unwrap();
            normal.paragraph.widow_control
        };
        assert_eq!(normal(""), Some(true));
        assert_eq!(
            normal(r#"<w:pPr><w:widowControl w:val="0"/></w:pPr>"#),
            None
        );
    }
}
