//! Layer changes affect drawing order, never the order of the text anchors.
use super::*;
use kernova_document::{PicturePlacement, PictureWrap, Range};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PictureOrder {
    Front,
    Back,
    Forward,
    Backward,
}

impl Editor {
    /// Positions in paint order on the same page and side of the text.
    /// Use the occurrence, since several drawings can share one bitmap.
    pub(super) fn picture_stack(&self) -> Option<(Vec<Position>, usize)> {
        let behind = self.selected_picture()?.placement?.wrap == PictureWrap::Behind;
        let (page, _) = self.picture_rect()?;
        let text = self.text_view()?;
        let layout = text.layout();
        let stack: Vec<_> = text
            .sheet(page)?
            .floating
            .iter()
            .filter(|pic| pic.behind() == behind)
            .map(|pic| layout.position_of(pic.block, pic.offset))
            .filter(|&at| self.picture_at(at).is_some())
            .collect();
        let current = self.ordered_selection().0;
        let index = stack.iter().position(|&at| at == current)?;
        Some((stack, index))
    }

    pub fn reorder_picture(
        &mut self,
        order: PictureOrder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_float_picture() {
            return;
        }
        self.lay_out(window);
        let Some((mut stack, index)) = self.picture_stack() else {
            return;
        };
        let last = stack.len() - 1;
        let target = match order {
            PictureOrder::Front => last,
            PictureOrder::Back => 0,
            PictureOrder::Forward => (index + 1).min(last),
            PictureOrder::Backward => index.saturating_sub(1),
        };
        if target == index {
            return;
        }
        let selected = stack.remove(index);
        stack.insert(target, selected);
        // Imported drawings can all have the same relativeHeight, or even
        // u32::MAX. Renumber this plane in one reversible transaction.
        let base = PicturePlacement::default_layer();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for (i, start) in stack.into_iter().enumerate() {
                let end = Position::new(start.block, start.offset + IMAGE_CHAR.len_utf8());
                let layer = base.saturating_add(i as u32);
                tx.format_text(Range::new(start, end), |props| {
                    if let Some(pos) = props.image.as_mut().and_then(|pic| pic.placement.as_mut()) {
                        pos.layer = layer;
                    }
                })?;
            }
            Ok(selection)
        });
        self.autoscroll = false;
    }

    /// Reach a drawing obscured by another, including across the text layer.
    pub(super) fn overlapping_picture(&self) -> Option<Position> {
        let (page, bounds) = self.picture_rect()?;
        let text = self.text_view()?;
        let layout = text.layout();
        let bounds = Bounds::new(bounds.origin - text.corner(), bounds.size);
        let current = self.ordered_selection().0;
        let stack = &text.sheet(page)?.floating;
        let at = |pic: &crate::layout::FloatingPicture| layout.position_of(pic.block, pic.offset);
        let index = stack.iter().position(|pic| at(pic) == current)?;
        stack[..index]
            .iter()
            .rev()
            .chain(stack[index + 1..].iter().rev())
            .filter(|pic| pic.bounds.intersects(&bounds))
            .map(at)
            .find(|&pos| self.picture_at(pos).is_some())
    }

    /// Left, top, right and bottom clearances in points.
    pub fn set_picture_distances(
        &mut self,
        distances: [f32; 4],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_float_picture() || distances.iter().any(|d| !d.is_finite() || *d < 0.) {
            return;
        }
        let Some(mut picture) = self.selected_picture() else {
            return;
        };
        let Some(pos) = &mut picture.placement else {
            return;
        };
        if pos.distances == distances || !pos.wrap.wraps_text() {
            return;
        }
        pos.distances = distances;
        self.update_picture(picture, None, window, cx);
    }
}
