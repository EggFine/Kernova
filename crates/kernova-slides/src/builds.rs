//! Simple on-click builds. Use the live stacking order rather than storing
//! references that would go stale when slides are copied or shapes removed.
use crate::{EditError, Effect, PlaceholderKind, Shape, ShapeKind, Side, Slide, SlideId, Tx};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Entrance {
    Appear,
    Fade,
    Wipe,
}

impl Entrance {
    pub fn effect(self) -> Option<Effect> {
        match self {
            Self::Appear => None,
            Self::Fade => Some(Effect::Fade {
                through_black: false,
            }),
            Self::Wipe => Some(Effect::Wipe { from: Side::Left }),
        }
    }
}
impl Shape {
    /// Keep titles, header/footer fields and empty placeholders visible.
    pub fn builds(&self) -> bool {
        let Some(place) = self.placeholder else {
            return true;
        };
        if place.kind.is_title()
            || matches!(
                place.kind,
                PlaceholderKind::Header
                    | PlaceholderKind::Footer
                    | PlaceholderKind::Date
                    | PlaceholderKind::SlideNumber
            )
        {
            return false;
        }
        self.text().is_none_or(|body| {
            body.paragraphs
                .iter()
                .any(|p| p.runs.iter().any(|run| !run.text.trim().is_empty()))
        })
    }
}
impl Slide {
    pub fn steps(&self) -> usize {
        if self.entrance.is_none() {
            0
        } else {
            self.shapes.iter().filter(|s| s.builds()).count()
        }
    }
    pub fn visible_at(&self, mut step: usize) -> impl DoubleEndedIterator<Item = &Shape> {
        // Keep an ordinary slice for the common non-animated case. For
        // reverse hit testing the order of evaluation must not affect which
        // shapes are visible.
        let boundary = if self.entrance.is_none() || step == usize::MAX {
            self.shapes.len()
        } else {
            self.shapes
                .iter()
                .position(|s| {
                    if !s.builds() {
                        false
                    } else if step == 0 {
                        true
                    } else {
                        step -= 1;
                        false
                    }
                })
                .unwrap_or(self.shapes.len())
        };
        self.shapes
            .iter()
            .enumerate()
            .filter_map(move |(at, s)| (at < boundary || !s.builds()).then_some(s))
    }
}

/// Do not transfer text, links, attached media or id to the destination.
pub(crate) fn apply_style(master: &Shape, shape: &mut Shape) {
    shape.frame = master.frame;
    if let (ShapeKind::Geometry(src), ShapeKind::Geometry(dst)) = (&master.kind, &mut shape.kind) {
        dst.fill.clone_from(&src.fill);
        dst.outline.clone_from(&src.outline);
        dst.effects.clone_from(&src.effects);
        dst.text.anchor = src.text.anchor;
        dst.text.wrap = src.text.wrap;
    }
}

impl Tx<'_> {
    pub fn set_entrance(&mut self, id: SlideId, effect: Option<Entrance>) -> Result<(), EditError> {
        self.update_props(id, |p| p.entrance = effect)
    }
    /// Snapshot into existing slides when requested. The source slide stays
    /// editable and supplies defaults to future slides of the same layout.
    pub fn layout_master(
        &mut self,
        id: SlideId,
        enable: bool,
        apply: bool,
    ) -> Result<(), EditError> {
        let master = self.presentation().slides()[self.slide_index(id)?].clone();
        let others: Vec<_> = self
            .presentation()
            .slides()
            .iter()
            .filter(|s| s.id != id && s.layout == master.layout)
            .map(|s| s.id)
            .collect();
        self.update_props(id, |p| p.layout_master = enable)?;
        if enable {
            for other in others {
                self.update_props(other, |p| p.layout_master = false)?;
                if !apply {
                    continue;
                }
                self.set_background(other, master.background.clone())?;
                let pairs: Vec<_> = self
                    .presentation()
                    .slide(other)
                    .unwrap()
                    .shapes
                    .iter()
                    .filter_map(|s| Some((s.id, s.placeholder?)))
                    .collect();
                for (shape, place) in pairs {
                    if let Some(source) =
                        master.shapes.iter().find(|s| s.placeholder == Some(place))
                    {
                        self.update_shape(shape, |s| apply_style(source, s))?;
                    }
                }
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use crate::*;
    #[test]
    fn inherited_frames_and_builds_undo_without_changing_text() {
        let mut deck = Presentation::new();
        let (_, edit) = deck
            .edit(Origin::User, |tx| {
                let first = tx.add_slide(0, Layout::TitleAndContent)?;
                let other = tx.add_slide(1, Layout::TitleAndContent)?;
                let title = tx.presentation().slide(first).unwrap().shapes[0].id;
                let body = tx.presentation().slide(other).unwrap().shapes[1].id;
                tx.set_text(body, "保留正文")?;
                tx.update_shape(title, |s| s.frame = Frame::new(1250, 500, 3000000, 500000))?;
                tx.layout_master(first, true, true)?;
                tx.set_entrance(other, Some(Entrance::Fade))?;
                tx.add_slide(2, Layout::TitleAndContent)?;
                Ok(())
            })
            .unwrap();
        let slide = &deck.slides()[1];
        assert_eq!(slide.steps(), 1);
        assert_eq!(slide.visible_at(0).count(), 1);
        assert_eq!(
            slide.visible_at(1).next_back().unwrap().plain_text(),
            "保留正文"
        );
        for page in &deck.slides()[1..] {
            assert_eq!(page.shapes[0].frame, deck.slides()[0].shapes[0].frame);
        }
        let copy: Slide = serde_json::from_str(&serde_json::to_string(slide).unwrap()).unwrap();
        assert_eq!(copy.entrance, Some(Entrance::Fade));
        deck.apply(&edit.inverted()).unwrap();
        assert!(deck.slides().is_empty());
    }
}
