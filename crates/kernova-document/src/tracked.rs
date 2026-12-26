//! Tracked changes: who put text in or took it out, when, and what it was
//! formatted like before.
//!
//! What was taken out stays in the text, marked as deleted, until someone
//! accepts that. The marks are settings of what they are on, as comments
//! are: of text ([`RunProps::tracked`](crate::RunProps::tracked)), and of a
//! paragraph for the mark that ends it and for its formatting
//! ([`Paragraph::tracked`]). So they move with it, and undoing, taking back a
//! request and edits made at once need nothing new.

use crate::{
    Block, BlockId, Document, LineId, ListRef, Paragraph, ParagraphProps, RunProps, SectionId,
    Stamp, StyleId, TableId, TableRow, View,
};
use kernova_history::{Attribute, Change, attributes};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use std::collections::HashMap;

/// Something nearly nothing has, so that not to have it takes next to no
/// room: it is as its default then.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Rare<T>(Option<Box<T>>);

impl<T: Default + PartialEq> Rare<T> {
    pub fn new(value: T) -> Self {
        Rare((value != T::default()).then(|| Box::new(value)))
    }

    /// `None` if it is as its default.
    pub fn get(&self) -> Option<&T> {
        self.0.as_deref()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn change<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut value = self.0.take().map_or_else(T::default, |value| *value);
        let result = f(&mut value);
        *self = Rare::new(value);
        result
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Rare<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: Serialize + Default> Serialize for Rare<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Some(value) => value.serialize(serializer),
            None => T::default().serialize(serializer),
        }
    }
}

impl<'de, T: Deserialize<'de> + Default + PartialEq> Deserialize<'de> for Rare<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Rare::new)
    }
}

/// A setting of something [`Rare`].
#[derive(Clone, Debug, PartialEq)]
pub struct RareAttribute<A>(pub A);

impl<A: Attribute> Attribute for RareAttribute<A>
where
    A::Owner: Default + PartialEq,
{
    type Owner = Rare<A::Owner>;

    fn compare(old: &Self::Owner, new: &Self::Owner, changes: &mut Vec<Change<Self>>) {
        if old == new {
            return;
        }
        let nothing = A::Owner::default();
        let (old, new) = (old.get(), new.get());
        let inner = A::changes(old.unwrap_or(&nothing), new.unwrap_or(&nothing));
        let wrap =
            |change: Change<A>| Change::new(RareAttribute(change.old), RareAttribute(change.new));
        changes.extend(inner.into_iter().map(wrap));
    }

    fn of(&self, owner: &Self::Owner) -> Self {
        RareAttribute(match owner.get() {
            Some(owner) => self.0.of(owner),
            None => self.0.of(&A::Owner::default()),
        })
    }

    fn put(&self, owner: &mut Self::Owner) {
        owner.change(|owner| self.0.put(owner));
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        self.0.is_same_setting(&other.0)
    }
}

/// Names the two ends of text that was moved, where it was and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MoveId(pub u64);

/// Who put something in or took it out, and when.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackedEdit {
    #[serde(flatten)]
    pub by: Stamp,
    /// Set if it was moved, from or to here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<MoveId>,
}

impl From<Stamp> for Box<TrackedEdit> {
    fn from(by: Stamp) -> Self {
        Box::new(TrackedEdit { by, moved: None })
    }
}

/// The tracked changes of a stretch of text. One may have put it in and
/// another taken it out again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackedText {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted: Option<Box<TrackedEdit>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Box<TrackedEdit>>,
    /// Set if it was formatted anew.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<Box<TextWas>>,
}

/// Who formatted text anew, and how it was formatted before the first who
/// did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextWas {
    #[serde(flatten)]
    pub by: Stamp,
    /// The [formatting](RunProps::formatting) alone.
    #[serde(default, skip_serializing_if = "RunProps::is_empty")]
    pub props: RunProps,
}

/// What goes with the mark that ends a paragraph, not with its text. Where a
/// paragraph is split, it stays with the second half; where two are joined,
/// what the first had goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParagraphMark {
    /// The section that ends there.
    pub section: Option<SectionId>,
    /// Set if the mark was put in.
    pub inserted: Option<Box<TrackedEdit>>,
    /// Set if it was taken out.
    pub deleted: Option<Box<TrackedEdit>>,
}

/// The tracked changes of a paragraph as a whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackedParagraph {
    /// Set if the mark that ends it was put in: without it, the paragraph
    /// goes on in the next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted: Option<Box<TrackedEdit>>,
    /// Set if the mark that ends it was taken out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Box<TrackedEdit>>,
    /// Set if the paragraph was formatted anew.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<Box<ParagraphWas>>,
}

/// Who formatted a paragraph anew, and how it was formatted before the first
/// who did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParagraphWas {
    #[serde(flatten)]
    pub by: Stamp,
    #[serde(flatten)]
    pub format: ParagraphFormat,
}

/// The tracked changes of a row of a table. All of the row was put in or
/// taken out, whatever is in it, which has no marks of that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackedRow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted: Option<Box<TrackedEdit>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Box<TrackedEdit>>,
}

/// The formatting of a paragraph as a whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParagraphFormat {
    pub style: StyleId,
    #[serde(default, skip_serializing_if = "ParagraphProps::is_empty")]
    pub props: ParagraphProps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListRef>,
}

impl Default for ParagraphFormat {
    fn default() -> Self {
        ParagraphFormat::of(&Paragraph::new())
    }
}

impl ParagraphFormat {
    pub fn of(paragraph: &Paragraph) -> Self {
        ParagraphFormat {
            style: paragraph.style.clone(),
            props: paragraph.props.clone(),
            list: paragraph.list,
        }
    }

    pub fn put(self, paragraph: &mut Paragraph) {
        paragraph.style = self.style;
        paragraph.props = self.props;
        paragraph.list = self.list;
    }
}

attributes! {
    /// A setting of [`TrackedText`].
    TrackedTextAttribute of TrackedText, all TrackedText { inserted, deleted, was } =>
    Inserted(Option<Box<TrackedEdit>>) = inserted;
    Deleted(Option<Box<TrackedEdit>>) = deleted;
    Was(Option<Box<TextWas>>) = was;
}

attributes! {
    /// A setting of [`TrackedParagraph`].
    TrackedParagraphAttribute of TrackedParagraph,
    all TrackedParagraph { inserted, deleted, was } =>
    Inserted(Option<Box<TrackedEdit>>) = inserted;
    Deleted(Option<Box<TrackedEdit>>) = deleted;
    Was(Option<Box<ParagraphWas>>) = was;
}

attributes! {
    /// A setting of [`TrackedRow`].
    TrackedRowAttribute of TrackedRow, all TrackedRow { inserted, deleted } =>
    Inserted(Option<Box<TrackedEdit>>) = inserted;
    Deleted(Option<Box<TrackedEdit>>) = deleted;
}

impl TableRow {
    /// Who put the row in, if that is tracked.
    pub fn inserted(&self) -> Option<&TrackedEdit> {
        self.tracked.get()?.inserted.as_deref()
    }

    /// Who took the row out, if that is tracked.
    pub fn deleted(&self) -> Option<&TrackedEdit> {
        self.tracked.get()?.deleted.as_deref()
    }

    /// Whether a view shows it.
    pub fn is_shown(&self, view: View) -> bool {
        match view {
            View::Final => self.deleted().is_none(),
            View::Original => self.inserted().is_none(),
        }
    }
}

impl RunProps {
    /// Who put the text in, if that is tracked.
    pub fn inserted(&self) -> Option<&TrackedEdit> {
        self.tracked.get()?.inserted.as_deref()
    }

    /// Who took the text out, if that is tracked.
    pub fn deleted(&self) -> Option<&TrackedEdit> {
        self.tracked.get()?.deleted.as_deref()
    }

    /// Who formatted the text anew, if that is tracked.
    pub fn formatted(&self) -> Option<&TextWas> {
        self.tracked.get()?.was.as_deref()
    }

    /// What tracked changes keep of it: how the text looks, not what it is
    /// or leads to.
    pub fn formatting(&self) -> RunProps {
        RunProps {
            link: None,
            image: None,
            wrap_polygon: None,
            field: None,
            comments: Default::default(),
            tracked: Default::default(),
            ..self.clone()
        }
    }

    /// The same with the [formatting](Self::formatting) of others.
    pub(crate) fn formatted_as(&self, formatting: &RunProps) -> RunProps {
        RunProps {
            link: self.link.clone(),
            image: self.image.clone(),
            wrap_polygon: self.wrap_polygon.clone(),
            field: self.field,
            comments: self.comments.clone(),
            tracked: self.tracked.clone(),
            ..formatting.clone()
        }
    }
}

impl Paragraph {
    /// Who put the mark that ends it in, if that is tracked.
    pub fn mark_inserted(&self) -> Option<&TrackedEdit> {
        self.tracked.get()?.inserted.as_deref()
    }

    /// Who took the mark that ends it out, if that is tracked.
    pub fn mark_deleted(&self) -> Option<&TrackedEdit> {
        self.tracked.get()?.deleted.as_deref()
    }

    /// What was moved here or away is only put in or taken out.
    pub(crate) fn forget_moves(&mut self) {
        if !self.has_tracked() {
            return;
        }
        let forget = |edit: &mut Option<Box<TrackedEdit>>| {
            if let Some(edit) = edit {
                edit.moved = None;
            }
        };
        self.tracked.change(|tracked| {
            forget(&mut tracked.inserted);
            forget(&mut tracked.deleted);
        });
        for run in &mut self.runs {
            run.props.tracked.change(|tracked| {
                forget(&mut tracked.inserted);
                forget(&mut tracked.deleted);
            });
        }
        self.normalize();
    }

    /// What goes with the mark that ends it.
    pub(crate) fn mark(&self) -> Rare<ParagraphMark> {
        if self.section.is_none() && self.tracked.is_empty() {
            return Rare::default();
        }
        Rare::new(ParagraphMark {
            section: self.section,
            inserted: self.mark_inserted().cloned().map(Box::new),
            deleted: self.mark_deleted().cloned().map(Box::new),
        })
    }

    pub(crate) fn put_mark(&mut self, mark: &Rare<ParagraphMark>) {
        if mark.is_empty() && self.tracked.is_empty() {
            self.section = None;
            return;
        }
        let mark = mark.get().cloned().unwrap_or_default();
        self.section = mark.section;
        self.tracked.change(|tracked| {
            tracked.inserted = mark.inserted;
            tracked.deleted = mark.deleted;
        });
    }

    /// Who formatted the paragraph anew, if that is tracked.
    pub fn formatted(&self) -> Option<&ParagraphWas> {
        self.tracked.get()?.was.as_deref()
    }

    /// Whether anything of it is a tracked change.
    pub fn has_tracked(&self) -> bool {
        !self.tracked.is_empty() || self.runs.iter().any(|run| !run.props.tracked.is_empty())
    }
}

/// Who did something, in a file without personal information. Word writes it
/// so in its own language.
pub const NO_ONE: &str = "作者";

fn no_one() -> Stamp {
    Stamp {
        author: NO_ONE.into(),
        at: None,
    }
}

impl RunProps {
    /// Takes out who changed the text, and when.
    pub fn unname(&mut self) {
        if self.tracked.is_empty() {
            return;
        }
        self.tracked.change(|tracked| {
            let edits = [&mut tracked.inserted, &mut tracked.deleted];
            for edit in edits.into_iter().flatten() {
                edit.by = no_one();
            }
            if let Some(was) = &mut tracked.was {
                was.by = no_one();
            }
        });
    }
}

impl Document {
    /// The document as a file is to say it. If it is to hold [no personal
    /// information](crate::Settings::remove_personal_information), everyone
    /// who commented on something or changed it has the same name and no
    /// time, and the document has no author.
    pub fn for_file(&self) -> Cow<'_, Document> {
        if !self.settings().remove_personal_information {
            return Cow::Borrowed(self);
        }
        let no_one = no_one();
        let unnamed = |edit: &mut Option<Box<TrackedEdit>>| {
            if let Some(edit) = edit {
                edit.by = no_one.clone();
            }
        };
        let mut doc = self.clone();
        doc.meta_mut().author = None;
        for comment in doc.comments_mut().values_mut() {
            comment.by = no_one.clone();
            comment.initials = no_one.author.initials();
        }
        for table in doc.tables_mut().values_mut() {
            for row in table.rows.iter_mut().filter(|row| !row.tracked.is_empty()) {
                row.tracked.change(|tracked| {
                    unnamed(&mut tracked.inserted);
                    unnamed(&mut tracked.deleted);
                });
            }
        }
        let paragraphs = doc.all_blocks_mut().iter_mut();
        for paragraph in paragraphs.filter_map(Block::as_paragraph_mut) {
            if !paragraph.has_tracked() {
                continue;
            }
            paragraph.tracked.change(|tracked| {
                unnamed(&mut tracked.inserted);
                unnamed(&mut tracked.deleted);
                if let Some(was) = &mut tracked.was {
                    was.by = no_one.clone();
                }
            });
            for run in &mut paragraph.runs {
                run.props.unname();
            }
            paragraph.normalize();
        }
        Cow::Owned(doc)
    }

    /// The document with the text in rows of tables that were put in or taken
    /// out marked as that too. Here a row says so for all that is in it, but
    /// Word says it of the text as well. `is_picked` tells of a paragraph and
    /// the row it is in whether to do so.
    pub fn with_rows_marked(
        &self,
        is_picked: impl Fn(BlockId, &Paragraph, &TableRow) -> bool,
    ) -> Cow<'_, Document> {
        let tables = self.tables().iter();
        let rows: HashMap<(TableId, LineId), &TableRow> = tables
            .flat_map(|(id, table)| table.rows.iter().map(|row| ((*id, row.id), row)))
            .filter(|(_, row)| !row.tracked.is_empty())
            .collect();
        if rows.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut doc = self.clone();
        for block in doc.all_blocks_mut() {
            let id = block.id;
            let Some(paragraph) = block.as_paragraph_mut() else {
                continue;
            };
            let row = paragraph
                .cell
                .and_then(|cell| rows.get(&(cell.table, cell.row)));
            let Some(row) = row.filter(|row| is_picked(id, paragraph, row)) else {
                continue;
            };
            let says = row.tracked.get().cloned().unwrap_or_default();
            let say = |inserted: &mut Option<Box<TrackedEdit>>,
                       deleted: &mut Option<Box<TrackedEdit>>| {
                if inserted.is_none() {
                    inserted.clone_from(&says.inserted);
                }
                if deleted.is_none() {
                    deleted.clone_from(&says.deleted);
                }
            };
            paragraph
                .tracked
                .change(|mark| say(&mut mark.inserted, &mut mark.deleted));
            for run in &mut paragraph.runs {
                let tracked = &mut run.props.tracked;
                tracked.change(|text| say(&mut text.inserted, &mut text.deleted));
            }
            paragraph.normalize();
        }
        Cow::Owned(doc)
    }
}
