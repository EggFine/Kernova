//! Comments and notes on cells.
//!
//! Excel has two: 批注, which people reply to and resolve, and 备注, the
//! yellow boxes there were before. They are kept apart, and a cell may have
//! both. Either goes where its cell goes: with rows and columns put in or
//! taken out, a sort, a cut. It goes when its cell does, and copies of the
//! cell have none.

use crate::objects::moved_by;
use crate::settings::SheetSetting;
use crate::trail::Change;
use crate::{Anchor, CellRef, EditError, Sheet, SheetId, SheetProps, Tx};
use kernova_history::Side;
use kernova_review::{Author, Comment, CommentId, Stamp, Thread, threads};
use kernova_shapes::{ShapeError, text::TextBody};
use serde::{Deserialize, Serialize};

/// 备注: what someone wrote in a box beside a cell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    #[serde(default)]
    pub author: Author,
    /// Excel starts it with the author's name on a line of its own.
    pub text: TextBody,
    /// Whether the box is always there, and not only while the pointer is
    /// on the cell.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shown: bool,
    /// Where the box is, if not where a new one comes up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Anchor>,
}

impl Note {
    /// What two who changed it at once make of it: each part that only one
    /// of them changed is as they left it.
    pub(crate) fn merged(&self, a: &Note, b: &Note, wins: Side) -> Note {
        fn pick<T: Clone + PartialEq>(old: &T, a: &T, b: &T, wins: Side) -> T {
            match wins {
                _ if a == old => b.clone(),
                _ if b == old => a.clone(),
                Side::A => a.clone(),
                Side::B => b.clone(),
            }
        }
        Note {
            author: pick(&self.author, &a.author, &b.author, wins),
            text: pick(&self.text, &a.text, &b.text, wins),
            shown: pick(&self.shown, &a.shown, &b.shown, wins),
            frame: pick(&self.frame, &a.frame, &b.frame, wins),
        }
    }

    fn check(&self) -> Result<(), ShapeError> {
        self.text.check()?;
        self.frame.as_ref().map_or(Ok(()), Anchor::check)
    }

    /// Makes [`Note::check`] pass by clamping or dropping what it would
    /// refuse.
    pub(crate) fn repair(&mut self) {
        self.text.repair();
        if let Some(frame) = &mut self.frame {
            frame.repair();
        }
    }

    /// The note once its cell is another.
    pub(crate) fn moved(&self, from: CellRef, to: CellRef) -> Note {
        let frame = self.frame.as_ref();
        Note {
            frame: frame.map(|frame| moved_by(frame, from, to)),
            ..self.clone()
        }
    }
}

impl Sheet {
    /// The threads of comments, in the order they were started. A cell has
    /// one: of two that were started there at once, the later goes on in the
    /// earlier.
    pub fn threads(&self) -> Vec<Thread<'_, CellRef>> {
        let mut all: Vec<Thread<'_, CellRef>> = Vec::new();
        for thread in threads(&self.props.comments) {
            let same = all
                .iter_mut()
                .find(|other| other.first.on == thread.first.on);
            match same {
                Some(other) => {
                    other.replies.push((thread.id, thread.first));
                    other.replies.extend(thread.replies);
                }
                None => all.push(thread),
            }
        }
        all
    }

    /// The thread on a cell.
    pub fn thread_at(&self, at: CellRef) -> Option<Thread<'_, CellRef>> {
        let mut comments = self.props.comments.values();
        comments.any(|comment| comment.on == at).then_some(())?;
        self.threads()
            .into_iter()
            .find(|thread| thread.first.on == at)
    }

    pub fn comment(&self, id: CommentId) -> Option<&Comment<CellRef>> {
        self.props.comments.get(&id)
    }

    pub fn note(&self, at: CellRef) -> Option<&Note> {
        self.props.notes.get(&at)
    }
}

impl SheetProps {
    /// Takes the comments and notes of cells that move along, and gives those
    /// that go to another sheet.
    pub(crate) fn take_comments(
        &mut self,
        sheet: SheetId,
        change: &Change,
    ) -> Vec<(SheetId, SheetSetting)> {
        if self.comments.is_empty() && self.notes.is_empty() {
            return Vec::new();
        }
        let comments = std::mem::take(&mut self.comments).into_iter();
        let comments = comments.map(|(id, comment)| (id, Some(Box::new(comment))));
        let notes = std::mem::take(&mut self.notes).into_iter();
        let settings = comments
            .map(|(id, comment)| SheetSetting::Comment(id, comment))
            .chain(notes.map(|(at, note)| SheetSetting::Note(at, Some(Box::new(note)))));
        let mut away = Vec::new();
        for setting in settings {
            match setting.follow(sheet, change) {
                Some((now, setting)) if now == sheet => setting.put(self),
                Some(gone) => away.push(gone),
                None => {}
            }
        }
        away
    }
}

impl Tx<'_> {
    fn comment(&self, sheet: SheetId, id: CommentId) -> Result<&Comment<CellRef>, EditError> {
        let comment = self
            .workbook()
            .sheet(sheet)
            .and_then(|sheet| sheet.comment(id));
        comment.ok_or(EditError::CommentNotFound)
    }

    /// Comments on a cell, in reply to what is said there already, and
    /// returns the comment. Merged cells are one, their first.
    pub fn add_comment(
        &mut self,
        sheet: SheetId,
        at: CellRef,
        by: Stamp,
        text: &str,
    ) -> Result<CommentId, EditError> {
        let id = CommentId::new();
        self.put_comment(sheet, id, at, Comment::new(at, by, text))?;
        Ok(id)
    }

    pub(crate) fn put_comment(
        &mut self,
        sheet: SheetId,
        id: CommentId,
        at: CellRef,
        mut comment: Comment<CellRef>,
    ) -> Result<(), EditError> {
        let on = self.workbook().sheet(sheet);
        let on = on.ok_or(EditError::SheetNotFound(sheet))?;
        if !at.is_valid() {
            return Err(EditError::OutOfRange(at));
        }
        let at = on.merge_at(at).map_or(at, |merge| merge.start);
        comment.on = at;
        if let Some(thread) = on.thread_at(at) {
            comment.reply_to = Some(thread.id);
            comment.number = thread.next_number();
        }
        self.set(sheet, SheetSetting::Comment(id, Some(Box::new(comment))))
    }

    /// Changes what a comment says.
    pub fn set_comment_text(
        &mut self,
        sheet: SheetId,
        id: CommentId,
        text: &str,
    ) -> Result<(), EditError> {
        let comment = Comment {
            text: text.to_owned(),
            ..self.comment(sheet, id)?.clone()
        };
        self.set(sheet, SheetSetting::Comment(id, Some(Box::new(comment))))
    }

    /// Says whether the thread a comment is in is resolved.
    pub fn resolve_comment(
        &mut self,
        sheet: SheetId,
        id: CommentId,
        done: bool,
    ) -> Result<(), EditError> {
        let id = self.thread_of(sheet, id)?[0];
        let comment = Comment {
            done,
            ..self.comment(sheet, id)?.clone()
        };
        self.set(sheet, SheetSetting::Comment(id, Some(Box::new(comment))))
    }

    /// Removes a comment: a whole thread with its first one, or a reply
    /// alone.
    pub fn remove_comment(&mut self, sheet: SheetId, id: CommentId) -> Result<(), EditError> {
        let thread = self.thread_of(sheet, id)?;
        let gone = if thread[0] == id { thread } else { vec![id] };
        // Replies go before what they are to.
        let mut gone = gone.into_iter().rev();
        gone.try_for_each(|id| self.set(sheet, SheetSetting::Comment(id, None)))
    }

    /// The comments of the thread one is in, the first one first.
    fn thread_of(&self, sheet: SheetId, id: CommentId) -> Result<Vec<CommentId>, EditError> {
        let at = self.comment(sheet, id)?.on;
        let sheet = self.workbook().sheet(sheet);
        let thread = sheet.and_then(|sheet| sheet.thread_at(at));
        let ids = thread.map(|thread| thread.ids().collect());
        ids.ok_or(EditError::CommentNotFound)
    }

    /// Puts a note on a cell in the place of any it has, or takes that off.
    /// Merged cells are one, their first.
    pub fn set_note(
        &mut self,
        sheet: SheetId,
        at: CellRef,
        note: Option<Note>,
    ) -> Result<(), EditError> {
        let mut note = note;
        if let Some(note) = &mut note {
            note.text.normalize();
            note.check()?;
        }
        let on = self.workbook().sheet(sheet);
        let on = on.ok_or(EditError::SheetNotFound(sheet))?;
        if !at.is_valid() {
            return Err(EditError::OutOfRange(at));
        }
        let at = on.merge_at(at).map_or(at, |merge| merge.start);
        self.set(sheet, SheetSetting::Note(at, note.map(Box::new)))
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use kernova_shapes::text::TextBody;

    fn at(text: &str) -> CellRef {
        text.parse().unwrap()
    }

    fn by(author: &str, minute: i64) -> Stamp {
        Stamp::new(author, Moment::new(minute * 60, 480))
    }

    fn note(text: &str) -> Note {
        Note {
            author: "Ada".into(),
            text: TextBody::from_text(text),
            frame: Some(Anchor::Cell {
                from: Corner {
                    cell: at("D2"),
                    ..Corner::default()
                },
                width: 100,
                height: 50,
            }),
            ..Note::default()
        }
    }

    /// Where the comments and notes of a sheet are, and what they say.
    fn said(book: &Workbook, sheet: SheetId) -> Vec<String> {
        let sheet = book.sheet(sheet).unwrap();
        let threads = sheet.threads();
        let threads = threads.iter().map(|thread| {
            let replies = thread.replies.iter().map(|(_, reply)| &*reply.text);
            let all: Vec<&str> = std::iter::once(&*thread.first.text)
                .chain(replies)
                .collect();
            format!("{} {}", thread.first.on, all.join("/"))
        });
        let notes = sheet.props().notes.iter();
        let notes = notes.map(|(at, note)| {
            let box_at = note.frame.and_then(|frame| frame.cell()).unwrap();
            format!("{at} [{}] {box_at}", note.text.plain_text())
        });
        threads.chain(notes).collect()
    }

    /// A book of three rows with a thread on `B2` and a note on `B3`.
    fn book() -> (Workbook, SheetId, CommentId) {
        let mut book = Workbook::new();
        let sheet = book.active();
        let (id, _) = book
            .edit(Origin::User, |tx| {
                for (cell, text) in [("A1", "3"), ("A2", "1"), ("A3", "2")] {
                    tx.set_input(sheet, at(cell), text)?;
                }
                let id = tx.add_comment(sheet, at("B2"), by("Ada", 0), "why?")?;
                tx.add_comment(sheet, at("B2"), by("Ben", 1), "so")?;
                tx.set_note(sheet, at("B3"), Some(note("old")))?;
                Ok(id)
            })
            .unwrap();
        (book, sheet, id)
    }

    #[test]
    fn comments_go_where_their_cells_go() {
        let (start, sheet, _) = book();
        assert_eq!(said(&start, sheet), ["B2 why?/so", "B3 [old] D2"]);
        type Edit = fn(&mut Tx<'_>, SheetId) -> Result<(), EditError>;
        let other = SheetId(2);
        let edits: [(Edit, &[&str], &[&str]); 6] = [
            (
                |tx, sheet| tx.insert_rows(sheet, 2, 2),
                &["B2 why?/so", "B5 [old] D4"],
                &[],
            ),
            (
                |tx, sheet| tx.insert_columns(sheet, 0, 1),
                &["C2 why?/so", "C3 [old] E2"],
                &[],
            ),
            (
                |tx, sheet| tx.delete_rows(sheet, 1, 1),
                &["B2 [old] D1"],
                &[],
            ),
            (
                |tx, sheet| {
                    let options = SortOptions {
                        keys: vec![SortKey {
                            line: 0,
                            descending: false,
                        }],
                        ..SortOptions::default()
                    };
                    tx.sort(sheet, "A1:B3".parse().unwrap(), &options)
                },
                &["B1 why?/so", "B2 [old] D1"],
                &[],
            ),
            (
                |tx, sheet| {
                    let other = tx.add_sheet(None, None)?;
                    tx.move_range(sheet, "A2:B2".parse().unwrap(), other, at("C5"))
                },
                &["B3 [old] D2"],
                &["D5 why?/so"],
            ),
            (
                // It lands on the note, and that goes. A copy has none.
                |tx, sheet| {
                    tx.move_range(sheet, "B2".parse().unwrap(), sheet, at("B3"))?;
                    tx.copy_range(sheet, "B3".parse().unwrap(), sheet, at("B8"))
                },
                &["B3 why?/so"],
                &[],
            ),
        ];
        for (edit, here, there) in edits {
            let mut book = start.clone();
            let (_, made) = book.edit(Origin::User, |tx| edit(tx, sheet)).unwrap();
            assert_eq!(said(&book, sheet), here);
            if !there.is_empty() {
                assert_eq!(said(&book, other), there);
            }
            let after = book.clone();
            book.apply(&made.inverted()).unwrap();
            assert_eq!(said(&book, sheet), said(&start, sheet));
            book.apply(&made).unwrap();
            assert!(book == after);
        }
    }

    #[test]
    fn a_thread_is_resolved_and_removed_as_one() {
        let (mut book, sheet, id) = book();
        let reply = book
            .sheet(sheet)
            .unwrap()
            .thread_at(at("B2"))
            .unwrap()
            .replies[0]
            .0;
        let mut edit = |f: &dyn Fn(&mut Tx<'_>) -> Result<(), EditError>| {
            book.edit(Origin::User, f).unwrap();
            book.clone()
        };
        let now = edit(&|tx| tx.resolve_comment(sheet, reply, true));
        assert!(now.sheet(sheet).unwrap().comment(id).unwrap().done);
        let now = edit(&|tx| tx.set_comment_text(sheet, reply, "because"));
        assert_eq!(said(&now, sheet)[0], "B2 why?/because");
        let now = edit(&|tx| {
            tx.add_comment(sheet, at("B2"), by("Ada", 0), "ah")?;
            tx.remove_comment(sheet, reply)
        });
        assert_eq!(said(&now, sheet)[0], "B2 why?/ah");
        let now = edit(&|tx| tx.remove_comment(sheet, id));
        assert_eq!(said(&now, sheet), ["B3 [old] D2"]);
        // Merged cells are one.
        let now = edit(&|tx| {
            tx.merge(sheet, "B5:C6".parse().unwrap())?;
            tx.add_comment(sheet, at("C6"), by("Ada", 0), "here")
                .map(drop)
        });
        assert_eq!(said(&now, sheet)[0], "B5 here");
        assert_eq!(now.format_version(), 2);
        let json = serde_json::to_string(&now).unwrap();
        assert!(serde_json::from_str::<Workbook>(&json).unwrap() == now);
    }

    /// What someone said since keeps what an assistant did from being taken
    /// back from under it.
    #[test]
    fn a_reply_keeps_a_request_from_being_taken_back() {
        for (cell, state) in [
            // Beside it, nothing is in the way.
            ("B6", RequestState::Ready),
            // In reply to what it said, and on a row it put in.
            ("A1", RequestState::Covered),
            ("B2", RequestState::Covered),
        ] {
            let (mut book, sheet, _) = book();
            let mut history = History::default();
            let request = RequestId::new();
            let (_, edit) = book
                .edit(Origin::Ai, |tx| {
                    tx.insert_rows(sheet, 0, 2)?;
                    tx.add_comment(sheet, at("A1"), by("AI 助手", 5), "two rows")
                })
                .unwrap();
            history.record_for(request, edit);
            let (_, edit) = book
                .edit(Origin::User, |tx| {
                    tx.add_comment(sheet, at(cell), by("Ada", 9), "mine")
                })
                .unwrap();
            history.record(edit);
            assert_eq!(history.request_state(request), state, "{cell}");
            let before = book.clone();
            let taken = history.take_back(request, &mut book).unwrap();
            assert_eq!(taken.is_some(), state == RequestState::Ready);
            match taken {
                Some(_) => assert_eq!(said(&book, sheet), ["B2 why?/so", "B4 mine", "B3 [old] D2"]),
                None => assert!(book == before),
            }
        }
    }
}
