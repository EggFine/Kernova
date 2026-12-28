//! A part of a presentation by itself, for whoever may see only that part.

use crate::{Metadata, Presentation, ShapeId, Slide, SlideId};
use std::collections::BTreeMap;

impl Presentation {
    /// The presentation with only the slides `kept` picks, which keep their
    /// ids and their order, and with nothing the rest of it says: no title
    /// or author, nor a picture none of them shows. New slides and shapes
    /// get the ids they would get in the whole.
    pub fn only_slides(&self, kept: impl Fn(SlideId) -> bool) -> Presentation {
        let slides = self.slides().iter().filter(|slide| kept(slide.id));
        self.with_only(slides.cloned().collect())
    }

    /// [`Presentation::only_slides`] with one slide, and of that only the
    /// shapes `kept` picks: no others, and neither notes nor comments. `None`
    /// when there is no such slide.
    pub fn only_shapes(
        &self,
        slide: SlideId,
        kept: impl Fn(ShapeId) -> bool,
    ) -> Option<Presentation> {
        let slide = self.slide(slide)?;
        let shapes = slide.shapes.iter().filter(|shape| kept(shape.id));
        Some(self.with_only(vec![Slide {
            id: slide.id,
            layout: slide.layout,
            shapes: shapes.cloned().collect(),
            notes: String::new(),
            background: slide.background.clone(),
            hidden: slide.hidden,
            transition: slide.transition,
            advance: slide.advance,
            entrance: slide.entrance,
            timeline: slide.timeline,
            layout_master: false,
            comments: BTreeMap::new(),
            origin: slide.origin.clone(),
        }]))
    }

    fn with_only(&self, slides: Vec<Slide>) -> Presentation {
        let mut only = self.numbered_alike();
        only.set_meta_raw(Metadata::default());
        only.set_theme_raw(self.theme().clone());
        only.set_slide_size_raw(self.slide_size());
        *only.slides_mut() = slides;
        for id in only.referenced_images() {
            only.set_image_raw(id, self.image(id).cloned());
        }
        only
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layout, Origin};

    fn deck() -> Presentation {
        let mut deck = Presentation::new();
        deck.edit(Origin::User, |tx| {
            for (index, title) in ["开场", "机密", "结尾"].into_iter().enumerate() {
                let slide = tx.add_slide(index, Layout::TitleAndContent)?;
                let shapes: Vec<ShapeId> = shapes_of(tx.presentation(), slide);
                tx.set_text(shapes[0], title)?;
                tx.set_text(shapes[1], &format!("{title}的内容"))?;
                tx.set_notes(slide, &format!("{title}的备注"))?;
            }
            tx.set_meta(Metadata {
                title: Some("内部".into()),
                ..Metadata::default()
            })
        })
        .unwrap();
        deck
    }

    fn shapes_of(deck: &Presentation, slide: SlideId) -> Vec<ShapeId> {
        let slide = deck.slide(slide).unwrap();
        slide.shapes.iter().map(|shape| shape.id).collect()
    }

    #[test]
    fn some_slides_say_nothing_of_the_others() {
        let deck = deck();
        let ids: Vec<SlideId> = deck.slides().iter().map(|slide| slide.id).collect();
        let only = deck.only_slides(|id| id != ids[1]);
        assert_eq!(
            only.slides(),
            [deck.slides()[0].clone(), deck.slides()[2].clone()]
        );
        let all = serde_json::to_string(&only).unwrap();
        assert!(!all.contains("机密") && !all.contains("内部"), "{all}");
        // What is new gets the id it would get in the whole.
        let add = |deck: &Presentation| {
            let mut deck = deck.clone();
            let slide = deck
                .edit(Origin::Ai, |tx| tx.add_slide(1, Layout::Title))
                .unwrap()
                .0;
            (slide, shapes_of(&deck, slide))
        };
        assert_eq!(add(&only), add(&deck));
    }

    #[test]
    fn some_shapes_come_without_the_rest_of_their_slide() {
        let deck = deck();
        let slide = deck.slides()[1].id;
        let title = shapes_of(&deck, slide)[0];
        let only = deck.only_shapes(slide, |id| id == title).unwrap();
        assert_eq!(shapes_of(&only, slide), [title]);
        assert!(!only.plain_text().contains("内容"));
        assert_eq!(only.slides()[0].notes, "");
        assert!(deck.only_shapes(SlideId(99), |_| true).is_none());
    }
}
