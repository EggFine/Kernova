//! Comments on slides.
//!
//! A thread is on the whole slide, on a shape of it or at a point. It goes
//! where its shape goes, and stays at the place of one that is taken off the
//! slide: it is what someone wrote. It goes with its slide, and a copy of a
//! slide has none.

use crate::step::Step;
use crate::{EditError, Presentation, Shape, ShapeId, Slide, SlideId, Tx};
use kernova_review::{Comment, CommentChange, CommentId, Stamp, Thread, threads};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What a comment is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommentPlace {
    /// All of the slide. Replies say so too: they are on what the first of
    /// their thread is on.
    #[default]
    Slide,
    Shape(ShapeId),
    /// A point of the slide, in EMU from its top left corner.
    Point {
        x: i64,
        y: i64,
    },
}

impl CommentPlace {
    /// Where a comment on a shape is once that is taken off the slide.
    pub(crate) fn left_by(shape: &Shape) -> Self {
        CommentPlace::Point {
            x: shape.frame.x,
            y: shape.frame.y,
        }
    }
}

impl Slide {
    /// The threads of comments, in the order they were started.
    pub fn threads(&self) -> Vec<Thread<'_, CommentPlace>> {
        threads(&self.comments)
    }

    /// Makes what comments are on fit the slide: one on a shape that is not
    /// there is on the slide.
    pub(crate) fn normalize_comments(&mut self) {
        let shapes = &self.shapes;
        let is_there = |id: ShapeId| shapes.iter().any(|shape| shape.id == id);
        for comment in self.comments.values_mut() {
            if matches!(comment.on, CommentPlace::Shape(id) if !is_there(id)) {
                comment.on = CommentPlace::Slide;
            }
        }
    }

    /// Makes a change to the comments, or gives `false` if it is not the one
    /// it is for.
    pub(crate) fn make_comment(&mut self, change: &CommentChange<CommentPlace>) -> bool {
        if self.comments.get(&change.id) != change.old.as_deref() {
            return false;
        }
        match &change.new {
            Some(new) => self.comments.insert(change.id, (**new).clone()),
            None => self.comments.remove(&change.id),
        };
        true
    }

    /// The changes that take the comments off a shape before it goes.
    pub(crate) fn comments_left_by(&self, shape: &Shape) -> Vec<CommentChange<CommentPlace>> {
        let on = CommentPlace::Shape(shape.id);
        let on_it = self.comments.iter().filter(|(_, comment)| comment.on == on);
        let changes = on_it.map(|(id, comment)| CommentChange {
            id: *id,
            old: Some(Box::new(comment.clone())),
            new: Some(Box::new(Comment {
                on: CommentPlace::left_by(shape),
                ..comment.clone()
            })),
        });
        changes.collect()
    }

    /// Leaves the comments of a slide off that `are_there` already, where it
    /// is a copy, and lets the others name its shapes by the ids those have
    /// now.
    pub(crate) fn take_over_comments(
        &mut self,
        shapes: &HashMap<ShapeId, ShapeId>,
        are_there: impl Fn(CommentId) -> bool,
    ) {
        self.comments.retain(|id, _| !are_there(*id));
        for comment in self.comments.values_mut() {
            if let CommentPlace::Shape(id) = &mut comment.on {
                *id = shapes.get(id).copied().unwrap_or(*id);
            }
        }
    }
}

impl Presentation {
    /// A comment, and the slide it is on.
    pub fn comment(&self, id: CommentId) -> Option<(SlideId, &Comment<CommentPlace>)> {
        let mut slides = self.slides().iter();
        slides.find_map(|slide| Some((slide.id, slide.comments.get(&id)?)))
    }
}

impl Tx<'_> {
    fn comment(&self, id: CommentId) -> Result<(SlideId, Comment<CommentPlace>), EditError> {
        let comment = self.presentation().comment(id);
        let comment = comment.map(|(slide, comment)| (slide, comment.clone()));
        comment.ok_or(EditError::CommentNotFound)
    }

    fn change_comment(
        &mut self,
        slide: SlideId,
        id: CommentId,
        new: Option<Comment<CommentPlace>>,
    ) -> Result<(), EditError> {
        let on = self.presentation().slide(slide);
        let on = on.ok_or(EditError::SlideNotFound(slide))?;
        if let Some(CommentPlace::Shape(shape)) = new.as_ref().map(|new| new.on)
            && !on.shapes.iter().any(|one| one.id == shape)
        {
            return Err(EditError::ShapeNotFound(shape));
        }
        let old = on.comments.get(&id).cloned();
        if old == new {
            return Ok(());
        }
        let change = CommentChange {
            id,
            old: old.map(Box::new),
            new: new.map(Box::new),
        };
        self.push(Step::Comment { slide, change })
    }

    /// Starts a thread of comments, and returns its first.
    pub fn add_comment(
        &mut self,
        slide: SlideId,
        on: CommentPlace,
        by: Stamp,
        text: &str,
    ) -> Result<CommentId, EditError> {
        let id = CommentId::new();
        self.put_comment(slide, id, Comment::new(on, by, text))?;
        Ok(id)
    }

    pub(crate) fn put_comment(
        &mut self,
        slide: SlideId,
        id: CommentId,
        comment: Comment<CommentPlace>,
    ) -> Result<(), EditError> {
        self.change_comment(slide, id, Some(comment))
    }

    /// Replies to a thread, whichever of its comments is given, and returns
    /// the reply.
    pub fn reply_to_comment(
        &mut self,
        to: CommentId,
        by: Stamp,
        text: &str,
    ) -> Result<CommentId, EditError> {
        let id = CommentId::new();
        self.put_reply(to, id, Comment::new(CommentPlace::Slide, by, text))?;
        Ok(id)
    }

    pub(crate) fn put_reply(
        &mut self,
        to: CommentId,
        id: CommentId,
        mut reply: Comment<CommentPlace>,
    ) -> Result<(), EditError> {
        let slide = self.comment(to)?.0;
        let (first, number) = self.with_thread(to, |thread| (thread.id, thread.next_number()))?;
        reply.reply_to = Some(first);
        reply.number = number;
        self.change_comment(slide, id, Some(reply))
    }

    fn with_thread<T>(
        &self,
        id: CommentId,
        f: impl Fn(&Thread<'_, CommentPlace>) -> T,
    ) -> Result<T, EditError> {
        let (slide, _) = self.comment(id)?;
        let threads = self.presentation().slide(slide).map(Slide::threads);
        let mut threads = threads.into_iter().flatten();
        let thread = threads.find(|thread| thread.ids().any(|one| one == id));
        thread.as_ref().map(f).ok_or(EditError::CommentNotFound)
    }

    /// Changes what a comment says.
    pub fn set_comment_text(&mut self, id: CommentId, text: &str) -> Result<(), EditError> {
        let (slide, mut comment) = self.comment(id)?;
        comment.text = text.to_owned();
        self.change_comment(slide, id, Some(comment))
    }

    /// Says whether the thread a comment is in is resolved.
    pub fn resolve_comment(&mut self, id: CommentId, done: bool) -> Result<(), EditError> {
        let first = self.with_thread(id, |thread| thread.id)?;
        let (slide, mut comment) = self.comment(first)?;
        comment.done = done;
        self.change_comment(slide, first, Some(comment))
    }

    /// Puts the thread a comment is in on something else of its slide.
    pub fn move_comment(&mut self, id: CommentId, on: CommentPlace) -> Result<(), EditError> {
        let first = self.with_thread(id, |thread| thread.id)?;
        let (slide, mut comment) = self.comment(first)?;
        comment.on = on;
        self.change_comment(slide, first, Some(comment))
    }

    /// Removes a comment: a whole thread with its first one, or a reply
    /// alone.
    pub fn remove_comment(&mut self, id: CommentId) -> Result<(), EditError> {
        let (slide, _) = self.comment(id)?;
        let thread: Vec<CommentId> = self.with_thread(id, |thread| thread.ids().collect())?;
        let gone = if thread[0] == id { thread } else { vec![id] };
        // Replies go before what they are to.
        let mut gone = gone.into_iter().rev();
        gone.try_for_each(|id| self.change_comment(slide, id, None))
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn by(author: &str, minute: i64) -> Stamp {
        Stamp::new(author, Moment::new(minute * 60, 480))
    }

    /// What the comments of a slide are on, and what they say.
    fn said(pres: &Presentation, slide: SlideId) -> Vec<String> {
        let threads = pres.slide(slide).unwrap().threads();
        let threads = threads.iter().map(|thread| {
            let replies = thread.replies.iter().map(|(_, reply)| &*reply.text);
            let all: Vec<&str> = std::iter::once(&*thread.first.text)
                .chain(replies)
                .collect();
            let on = match thread.first.on {
                CommentPlace::Slide => "slide".to_owned(),
                CommentPlace::Shape(id) => format!("shape {id}"),
                CommentPlace::Point { x, y } => format!("{x},{y}"),
            };
            format!("{on}: {}", all.join("/"))
        });
        threads.collect()
    }

    fn edit<T>(
        pres: &mut Presentation,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> (T, Transaction) {
        pres.edit(Origin::User, f).unwrap()
    }

    /// A slide with a text box and a thread on it.
    fn deck() -> (Presentation, SlideId, ShapeId, CommentId) {
        let mut pres = Presentation::new();
        let ((slide, shape, id), _) = edit(&mut pres, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            let shape = tx.add_text_box(slide, Frame::new(20, 30, 400, 50), "3")?;
            let id = tx.add_comment(slide, CommentPlace::Shape(shape), by("Ada", 0), "why?")?;
            tx.reply_to_comment(id, by("Ben", 1), "so")?;
            Ok((slide, shape, id))
        });
        (pres, slide, shape, id)
    }

    #[test]
    fn a_comment_stays_where_its_shape_was() {
        let (mut pres, slide, shape, _) = deck();
        let start = pres.clone();
        let on_shape = format!("shape {shape}: why?/so");
        assert_eq!(said(&pres, slide), [on_shape.as_str()]);
        edit(&mut pres, |tx| {
            tx.set_frame(shape, Frame::new(70, 80, 400, 50))
        });
        let (_, gone) = edit(&mut pres, |tx| tx.remove_shape(shape));
        assert_eq!(said(&pres, slide), ["70,80: why?/so"]);
        pres.apply(&gone.inverted()).unwrap();
        assert_eq!(said(&pres, slide), [on_shape.as_str()]);

        // So it does when another puts it on a shape that goes meanwhile.
        let (mut one, mut two) = (start.clone(), start);
        let (_, a) = edit(&mut one, |tx| {
            let on = CommentPlace::Shape(shape);
            tx.add_comment(slide, on, by("Cid", 2), "wait").map(drop)
        });
        let (_, b) = edit(&mut two, |tx| tx.remove_shape(shape));
        let priority = Priority {
            left: kernova_history::Side::A,
            wins: kernova_history::Side::A,
        };
        let (a_after, b_after) = a.meet(&b, priority);
        one.apply(&b_after).unwrap();
        two.apply(&a_after).unwrap();
        assert!(one == two);
        assert_eq!(said(&one, slide), ["20,30: why?/so", "20,30: wait"]);
    }

    #[test]
    fn a_thread_is_resolved_moved_and_removed_as_one() {
        let (mut pres, slide, _, id) = deck();
        let reply = pres.slide(slide).unwrap().threads()[0].replies[0].0;
        edit(&mut pres, |tx| {
            tx.resolve_comment(reply, true)?;
            tx.move_comment(reply, CommentPlace::Point { x: 1, y: 2 })?;
            tx.set_comment_text(reply, "because")?;
            tx.reply_to_comment(reply, by("Ada", 0), "ah").map(drop)
        });
        assert!(pres.comment(id).unwrap().1.done);
        assert_eq!(said(&pres, slide), ["1,2: why?/because/ah"]);
        assert_eq!(pres.format_version(), 2);
        let json = serde_json::to_string(&pres).unwrap();
        assert!(serde_json::from_str::<Presentation>(&json).unwrap() == pres);

        edit(&mut pres, |tx| tx.remove_comment(reply));
        assert_eq!(said(&pres, slide), ["1,2: why?/ah"]);
        edit(&mut pres, |tx| tx.remove_comment(id));
        assert_eq!(said(&pres, slide), [""; 0]);
        let mut tried = |on| {
            let made = pres.edit(Origin::User, |tx| {
                tx.add_comment(slide, on, by("Ada", 0), "nowhere")
            });
            made.err()
        };
        let other = ShapeId(99);
        assert_eq!(
            tried(CommentPlace::Shape(other)),
            Some(EditError::ShapeNotFound(other))
        );
    }

    #[test]
    fn a_slide_takes_its_comments_along_and_a_copy_has_none() {
        let (mut pres, slide, _, id) = deck();
        let (copy, _) = edit(&mut pres, |tx| tx.duplicate_slide(slide));
        assert_eq!(said(&pres, copy), [""; 0]);
        let cut = pres.slide(slide).unwrap().clone();
        let (pasted, _) = edit(&mut pres, |tx| {
            tx.delete_slide(slide)?;
            tx.insert_slide(1, cut)
        });
        let shape = pres.slide(pasted).unwrap().shapes[0].id;
        assert_eq!(said(&pres, pasted), [format!("shape {shape}: why?/so")]);
        assert_eq!(pres.comment(id).unwrap().0, pasted);
        // Who sees only some shapes sees no comments.
        let part = pres.only_shapes(pasted, |_| true).unwrap();
        assert_eq!(said(&part, pasted), [""; 0]);
    }

    /// What someone said since keeps what an assistant did from being taken
    /// back from under it.
    #[test]
    fn a_reply_keeps_a_request_from_being_taken_back() {
        for (replies, state) in [(false, RequestState::Ready), (true, RequestState::Covered)] {
            let (mut pres, slide, ..) = deck();
            let mut history = History::default();
            let request = RequestId::new();
            let (said_first, made) = pres
                .edit(Origin::Ai, |tx| {
                    tx.add_comment(slide, CommentPlace::Slide, by("AI 助手", 5), "thin")
                })
                .unwrap();
            history.record_for(request, made);
            let (_, made) = edit(&mut pres, |tx| {
                if replies {
                    tx.reply_to_comment(said_first, by("Ada", 9), "mine")?;
                } else {
                    tx.add_comment(slide, CommentPlace::Slide, by("Ada", 9), "mine")?;
                }
                Ok(())
            });
            history.record(made);
            assert_eq!(history.request_state(request), state);
            let before = pres.clone();
            let taken = history.take_back(request, &mut pres).unwrap();
            assert_eq!(taken.is_some(), state == RequestState::Ready);
            assert_eq!(taken.is_none(), pres == before);
        }
    }
}
