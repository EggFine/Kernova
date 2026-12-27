//! Same-page selection. Anchors identify occurrences even when the images
//! refer to the same media part. Commit all changes in one undo step.
use super::*;
use crate::layout::PX_PER_PT;
use kernova_document::{PictureOffset, PictureReference, Range};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arrange {
    Group,
    Ungroup,
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy)]
struct Item {
    at: Position,
    group: u64,
    bounds: Bounds<Pixels>,
}
impl Editor {
    fn picture_set(&self) -> Vec<Item> {
        let Some((page, _)) = self.picture_rect() else {
            return vec![];
        };
        let Some(text) = self.text_view() else {
            return vec![];
        };
        let primary = self.ordered_selection().0;
        let Some(pos) = self.selected_picture().and_then(|p| p.placement) else {
            return vec![];
        };
        text.pictures_on(page)
            .filter_map(|(at, bounds)| {
                let group = self.picture_at(at)?.placement?.group;
                (at == primary
                    || self.extra_pictures.contains(&at)
                    || (group != 0 && group == pos.group))
                    .then_some(Item { at, group, bounds })
            })
            .collect()
    }
    pub fn picture_count(&self) -> usize {
        self.picture_set().len()
    }
    pub(in crate::editor) fn toggle_picture(
        &mut self,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pos) = self.hit_picture(at) else {
            return false;
        };
        if self.selected_picture().and_then(|p| p.placement).is_none()
            || pos == self.ordered_selection().0
            || self.picture_at(pos).and_then(|p| p.placement).is_none()
        {
            return false;
        }
        let Some((page, _)) = self.picture_rect() else {
            return false;
        };
        if !self
            .text_view()
            .is_some_and(|text| text.pictures_on(page).any(|(p, _)| p == pos))
        {
            return false;
        }
        if let Some(i) = self.extra_pictures.iter().position(|p| *p == pos) {
            self.extra_pictures.remove(i);
        } else {
            self.extra_pictures.push(pos);
        }
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
        true
    }
    pub(in crate::editor) fn other_picture_frames(&self) -> Vec<Bounds<Pixels>> {
        if self.extra_pictures.is_empty()
            && self
                .selected_picture()
                .and_then(|p| p.placement)
                .is_none_or(|p| p.group == 0)
        {
            return vec![];
        }
        let Some(layout) = self.layout.as_ref() else {
            return vec![];
        };
        let Some((page, start)) = self.picture_rect() else {
            return vec![];
        };
        let origin = self.page_in_window(layout, page);
        let delta = if matches!(self.drag, Some(Drag::MovePicture(_))) {
            self.picture_frame()
                .map(|f| f.bounds.origin - origin - start.origin * self.zoom)
                .unwrap_or_default()
        } else {
            Point::default()
        };
        self.picture_set()
            .into_iter()
            .filter(|item| item.at != self.ordered_selection().0)
            .map(|i| {
                Bounds::new(
                    origin + i.bounds.origin * self.zoom + delta,
                    i.bounds.size.map(|v| v * self.zoom),
                )
            })
            .collect()
    }

    pub(super) fn translate_set(
        &mut self,
        delta: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut items = self.picture_set();
        if items.len() < 2 {
            return false;
        }
        let Some((page, _)) = self.picture_rect() else {
            return false;
        };
        let Some(layout) = self.layout.as_ref() else {
            return false;
        };
        let g = layout.pages[page].geometry;
        let mut delta = delta;
        for item in &items {
            let b = item.bounds;
            delta.x = delta.x.min(g.width - b.right()).max(-b.left());
            delta.y = delta.y.min(g.height - b.bottom()).max(-b.top());
        }
        for item in &mut items {
            item.bounds.origin += delta;
        }
        self.apply_set(items, None, window, cx);
        true
    }

    pub fn arrange_pictures(&mut self, op: Arrange, window: &mut Window, cx: &mut Context<Self>) {
        self.lay_out(window);
        let mut items = self.picture_set();
        if items.len() < 2 && op != Arrange::Ungroup {
            return;
        }
        let group = match op {
            Arrange::Group => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                std::time::SystemTime::now().hash(&mut h);
                Some(h.finish().max(1))
            }
            Arrange::Ungroup => Some(0),
            _ => {
                arrange(&mut items, op);
                None
            }
        };
        self.apply_set(items, group, window, cx)
    }

    fn apply_set(
        &mut self,
        items: Vec<Item>,
        group: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let others = items
            .iter()
            .map(|i| i.at)
            .filter(|p| *p != self.ordered_selection().0)
            .collect();
        let axis = |v: Pixels| {
            (
                PictureReference::Page,
                PictureOffset::Points(f32::from(v) / PX_PER_PT),
            )
        };
        self.edit(EditKind::Other, window, cx, |tx, s| {
            for Item {
                at,
                bounds,
                group: old,
            } in items
            {
                let end = Position::new(at.block, at.offset + IMAGE_CHAR.len_utf8());
                tx.format_text(Range::new(at, end), |props| {
                    if let Some(p) = props.image.as_mut().and_then(|p| p.placement.as_mut()) {
                        if let Some(id) = group {
                            p.group = id
                        } else {
                            p.horizontal = axis(bounds.left());
                            p.vertical = axis(bounds.top());
                            p.group = old;
                        }
                    }
                })?;
            }
            Ok(s)
        });
        self.extra_pictures = others;
        self.autoscroll = false;
    }
}

fn arrange(items: &mut [Item], op: Arrange) {
    use Arrange::*;
    let horizontal = matches!(op, Left | Right | Center | Horizontal);
    let start = |item: &Item| {
        if horizontal {
            item.bounds.left()
        } else {
            item.bounds.top()
        }
    };
    let length = |item: &Item| {
        if horizontal {
            item.bounds.size.width
        } else {
            item.bounds.size.height
        }
    };
    items.sort_by(|a, b| start(a).cmp(&start(b)));
    let Some(first) = items.first() else { return };
    let left = start(first);
    let right = items.iter().map(|i| start(i) + length(i)).max().unwrap();
    let total = items.iter().fold(px(0.), |v, i| v + length(i));
    let gap = (right - left - total) / (items.len().saturating_sub(1).max(1) as f32);
    let mut next = left;
    for i in items {
        let at = match op {
            Left | Top => left,
            Right | Bottom => right - length(i),
            Middle | Center => (right + left - length(i)) / 2.,
            Horizontal | Vertical => {
                let at = next;
                next += length(i) + gap;
                at
            }
            _ => return,
        };
        if horizontal {
            i.bounds.origin.x = at
        } else {
            i.bounds.origin.y = at
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distribution_preserves_outer_edges_and_equal_gaps() {
        let mut items = [(90., 10.), (0., 20.), (30., 30.)].map(|(x, w)| Item {
            at: Position::new(kernova_document::BlockId(1), 0),
            bounds: Bounds::new(point(px(x), px(1.)), size(px(w), px(3.))),
            group: 0,
        });
        arrange(&mut items, Arrange::Horizontal);
        assert_eq!(items.map(|i| i.bounds.left()), [px(0.), px(40.), px(90.)]);
        arrange(&mut items, Arrange::Right);
        assert!(items.iter().all(|i| i.bounds.right() == px(100.)));
    }
}
