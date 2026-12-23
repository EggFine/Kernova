//! Making and changing styles, from what the selection looks like or from
//! what a dialog says, and where a document uses them.

use super::{EditKind, Editor, Selection};
use gpui_kit::{Context, Window};
use kernova_document::{
    Alignment, BlockId, Color, Document, LineSpacing, Paragraph, ParagraphProps, Position, Range,
    RunProps, Style, StyleId, StyleKind, Tx, VerticalAlign,
};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Makes `own`, what a style says, say so much more that the style looks as
/// `wanted`, where it now looks as `now`.
macro_rules! say_more {
    ($own:expr, $now:expr, $wanted:expr; $($field:ident: $unset:expr),* $(,)?) => {
        $(
            let unset = $unset;
            let wanted = $wanted.$field.clone().or_else(|| unset.clone());
            if $now.$field.clone().or(unset) != wanted {
                $own.$field = wanted;
            }
        )*
    };
}

fn match_paragraph(own: &mut ParagraphProps, now: &ParagraphProps, wanted: &ParagraphProps) {
    say_more!(own, now, wanted;
        alignment: Some(Alignment::Left),
        indent_left: Some(0.0),
        indent_right: Some(0.0),
        first_line_indent: Some(0.0),
        space_before: Some(0.0),
        space_after: Some(0.0),
        line_spacing: Some(LineSpacing::Multiple(1.0)),
        page_break_before: Some(false),
        keep_with_next: Some(false),
        keep_lines: Some(false),
        widow_control: Some(false),
    );
}

fn match_run(own: &mut RunProps, now: &RunProps, wanted: &RunProps) {
    say_more!(own, now, wanted;
        bold: Some(false),
        italic: Some(false),
        underline: Some(false),
        strikethrough: Some(false),
        vertical_align: Some(VerticalAlign::Baseline),
        font_family: None::<String>,
        font_family_east_asia: None::<String>,
        font_size: Some(crate::layout::DEFAULT_FONT_SIZE_PT),
        color: Some(Color::BLACK),
        highlight: None::<Color>,
    );
}

/// Takes out of text's own formatting what its styles say anyway.
fn drop_repeated(own: &mut RunProps, styles_say: &RunProps) {
    macro_rules! drop {
        ($($field:ident),*) => {
            $(if own.$field == styles_say.$field {
                own.$field = None;
            })*
        };
    }
    drop!(
        bold,
        italic,
        underline,
        strikethrough,
        vertical_align,
        font_family,
        font_family_east_asia,
        font_size,
        color,
        highlight
    );
}

/// How a style looks, all it is based on taken in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleLook {
    pub paragraph: ParagraphProps,
    pub run: RunProps,
}

impl StyleLook {
    pub fn of(doc: &Document, id: &StyleId) -> Self {
        let resolved = doc.styles().resolve_paragraph(id);
        StyleLook {
            paragraph: resolved.paragraph,
            run: resolved.run,
        }
    }

    /// How `style` would look in `doc`, whether or not it is there as it is.
    pub fn of_new(doc: &Document, style: &Style) -> Self {
        let base = style.based_on.as_ref();
        let mut look = base.map_or_else(StyleLook::default, |base| StyleLook::of(doc, base));
        look.paragraph.merge(&style.paragraph);
        look.run.merge(&style.run);
        look
    }
}

/// The formatting of `style` changed so that it looks as `wanted`: only what
/// has to differ from what it is based on, and what it says already.
pub fn style_to_look(doc: &Document, style: &mut Style, wanted: &StyleLook) {
    let now = StyleLook::of_new(doc, style);
    match_run(&mut style.run, &now.run, &wanted.run);
    if style.kind == StyleKind::Paragraph {
        match_paragraph(&mut style.paragraph, &now.paragraph, &wanted.paragraph);
    }
}

/// Whether basing `style` on `base` would make a style be based on itself.
pub fn goes_round(doc: &Document, style: &StyleId, base: &StyleId) -> bool {
    let mut seen = BTreeSet::new();
    let mut next = Some(base.clone());
    while let Some(id) = next {
        if id == *style {
            return true;
        }
        if !seen.insert(id.clone()) {
            return false;
        }
        let found = doc.styles().get(&id);
        next = found.and_then(|style| style.based_on.clone());
    }
    false
}

/// How much of a style's name its id has at most.
const MOST_LETTERS: usize = 60;

/// An id for a new style of a name: the letters and digits of it that any
/// program reads, as Word makes one.
pub fn new_style_id(doc: &Document, name: &str) -> StyleId {
    let letters = name.chars().filter(char::is_ascii_alphanumeric);
    let letters: String = letters.take(MOST_LETTERS).collect();
    let is_free = |id: &StyleId| !doc.styles().contains(id);
    let is_readable = name.is_ascii() && !letters.is_empty();
    let stem = match is_readable {
        true => letters,
        false => "Style".to_owned(),
    };
    let first = is_readable.then(|| StyleId::new(stem.clone()));
    let numbered = (1..).map(|number| StyleId::new(format!("{stem}{number}")));
    let mut ids = first.into_iter().chain(numbered);
    ids.find(is_free).unwrap_or(StyleId::NORMAL)
}

/// Whether a paragraph uses a style: is in it, or has text in it.
fn uses(paragraph: &Paragraph, id: &StyleId) -> bool {
    paragraph.style == *id
        || (paragraph.runs.iter()).any(|run| run.props.style.as_ref() == Some(id))
}

impl Editor {
    /// The paragraph at the start of the selection, and the formatting of
    /// the text there that is its own.
    fn sample(&self) -> (Paragraph, RunProps) {
        let (start, _) = self.ordered_selection();
        let paragraph = self.doc.paragraph(start.block).cloned().unwrap_or_default();
        (paragraph, self.own_props())
    }

    /// How the text at the start of the selection looks.
    pub fn look(&self) -> StyleLook {
        let (paragraph, props) = self.sample();
        let mut look = StyleLook::of(&self.doc, &paragraph.style);
        look.paragraph.merge(&paragraph.props);
        if let Some(style) = &props.style {
            look.run.merge(&self.doc.styles().resolve_character(style));
        }
        look.run.merge(&props);
        look.run = formatting_only(look.run);
        look
    }

    /// The character style of the text at the start of the selection.
    pub fn character_style(&self) -> Option<StyleId> {
        self.own_props().style
    }

    /// A style that looks as the start of the selection does, for a dialog
    /// to go on with. It is based on the style that is there.
    pub fn style_from_selection(&self, kind: StyleKind, name: String) -> Style {
        let (paragraph, props) = self.sample();
        let id = new_style_id(&self.doc, &name);
        match kind {
            StyleKind::Paragraph => {
                let mut style = Style::paragraph(id.clone(), name);
                style.based_on = Some(paragraph.style);
                style.next = Some(id);
                style_to_look(&self.doc, &mut style, &self.look());
                style
            }
            StyleKind::Character => {
                let mut style = Style::character(id, name);
                let mut run = props
                    .style
                    .as_ref()
                    .map_or_else(RunProps::default, |style| {
                        self.doc.styles().resolve_character(style)
                    });
                run.merge(&props);
                style.run = formatting_only(run);
                style
            }
        }
    }

    /// Adds a style or changes the one with its id, and with `apply` gives
    /// it to the selection, which loses the formatting that the style has
    /// taken over: one step to undo.
    pub fn put_style(
        &mut self,
        style: Style,
        apply: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let blocks = self.selected_blocks();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let (id, kind) = (style.id.clone(), style.kind);
            tx.set_style(style)?;
            if apply {
                match kind {
                    StyleKind::Paragraph => hand_over(tx, &blocks, &id)?,
                    StyleKind::Character => give_text(tx, selection.range(), &id)?,
                }
            }
            Ok(selection)
        })
    }

    /// 更新以匹配所选内容: makes a style look as the start of the selection
    /// does, everywhere it is used, and the selection be in it.
    pub fn match_style_to_selection(
        &mut self,
        id: &StyleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut style) = self.doc.styles().get(id).cloned() else {
            return;
        };
        match style.kind {
            StyleKind::Paragraph => {
                let look = self.look();
                style_to_look(&self.doc, &mut style, &look);
            }
            StyleKind::Character => {
                let seen = self.style_from_selection(StyleKind::Character, String::new());
                style.run.merge(&seen.run);
            }
        }
        self.put_style(style, true, window, cx);
    }

    /// Gives the selection a style: its paragraphs one of theirs, its text
    /// one of characters, or with a cursor the word it is in.
    pub fn use_style(&mut self, id: StyleId, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.doc.styles().get(&id).map(|style| style.kind);
        if kind != Some(StyleKind::Character) {
            self.apply_style(id, window, cx);
            return;
        }
        let range = self.text_or_word();
        if range.start == range.end {
            self.format_selection(window, cx, |props| {
                *props = RunProps {
                    style: Some(id.clone()),
                    ..props.clone()
                };
            });
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            give_text(tx, range, &id)?;
            Ok(selection)
        });
    }

    /// The selected text, or at a cursor the word it is in.
    fn text_or_word(&self) -> Range {
        let (start, end) = self.ordered_selection();
        if start != end {
            return Range::new(start, end);
        }
        let text = self.paragraph_text(start.block);
        let (first, last) = super::navigation::word_at(&text, start.offset);
        if text[first..last].trim().is_empty() {
            return Range::new(start, start);
        }
        let at = |offset| Position::new(start.block, offset);
        Range::new(at(first), at(last))
    }

    /// The styles that something in the document is in.
    pub fn styles_used(&self) -> Rc<BTreeSet<StyleId>> {
        let mut known = self.styles_used.borrow_mut();
        let known = known.get_or_insert_with(|| Rc::new(find_styles_used(&self.doc)));
        known.clone()
    }

    /// How many paragraphs a style is used in.
    pub fn count_uses(&self, id: &StyleId) -> usize {
        let paragraphs = self.doc.paragraphs();
        paragraphs
            .filter(|(_, paragraph)| uses(paragraph, id))
            .count()
    }

    /// Selects the next paragraph, or stretch of text, in a style: the first
    /// one after the last.
    pub fn go_to_style(&mut self, id: &StyleId, window: &mut Window, cx: &mut Context<Self>) {
        let mut places = Vec::new();
        for (block, paragraph) in self.doc.paragraphs() {
            let at = |offset| Position::new(block, offset);
            if paragraph.style == *id {
                let end = paragraph.runs.iter().map(|run| run.text.len()).sum();
                places.push(Range::new(at(0), at(end)));
                continue;
            }
            let mut offset = 0;
            for run in &paragraph.runs {
                let end = offset + run.text.len();
                if run.props.style.as_ref() == Some(id) {
                    match places.last_mut() {
                        Some(last) if last.end == at(offset) => last.end = at(end),
                        _ => places.push(Range::new(at(offset), at(end))),
                    }
                }
                offset = end;
            }
        }
        let (_, from) = self.ordered_selection();
        let here = |position: Position| {
            let index = self.doc.index_of(position.block);
            (index, position.offset)
        };
        let (start, _) = self.ordered_selection();
        let is_next =
            |place: &&Range| here(place.start) > here(start) && here(place.end) >= here(from);
        if let Some(place) = places.iter().find(is_next).or(places.first()) {
            self.select(Selection::from_range(*place), window, cx);
        }
    }
}

/// Formatting without what is not: the style, a link, a picture, a field
/// and comments.
fn formatting_only(props: RunProps) -> RunProps {
    RunProps {
        style: None,
        link: None,
        image: None,
        field: None,
        comments: Default::default(),
        ..props
    }
}

/// Puts whole paragraphs in a style that has taken over how they look, and
/// takes away what they said of their own that it says now.
fn hand_over(
    tx: &mut Tx<'_>,
    blocks: &[BlockId],
    id: &StyleId,
) -> Result<(), kernova_document::EditError> {
    let look = StyleLook::of(tx.doc(), id);
    for block in blocks {
        tx.update_paragraph(*block, |paragraph| {
            paragraph.style = id.clone();
            let own = std::mem::take(&mut paragraph.props);
            // What it shows that the style does not.
            let mut shown = look.paragraph.clone();
            shown.merge(&own);
            match_paragraph(&mut paragraph.props, &look.paragraph, &shown);
            for run in &mut paragraph.runs {
                if run.props.style.is_none() {
                    drop_repeated(&mut run.props, &look.run);
                }
            }
        })?;
    }
    Ok(())
}

/// Puts text in a character style, and takes away what it said of its own
/// that the style says.
fn give_text(
    tx: &mut Tx<'_>,
    range: Range,
    id: &StyleId,
) -> Result<(), kernova_document::EditError> {
    let look = tx.doc().styles().resolve_character(id);
    tx.format_text(range, |props| {
        props.style = Some(id.clone());
        drop_repeated(props, &look);
    })
}

fn find_styles_used(doc: &Document) -> BTreeSet<StyleId> {
    let mut used = BTreeSet::new();
    let (mut last, mut last_text) = (None, None);
    for (_, paragraph) in doc.all_paragraphs() {
        if last != Some(&paragraph.style) {
            last = Some(&paragraph.style);
            used.insert(paragraph.style.clone());
        }
        for style in paragraph
            .runs
            .iter()
            .filter_map(|run| run.props.style.as_ref())
        {
            if last_text != Some(style) {
                last_text = Some(style);
                used.insert(style.clone());
            }
        }
    }
    used
}
