//! Where the parts of the grid that scroll by themselves are, and the
//! sheet in each of them.

use super::super::grid::SheetGrid;
use crate::frame_edit::{FrameBox, Item, Pt, View};
use gpui_kit::base::{ScrollbarMode, Theme as BaseTheme};
use gpui_kit::*;
use neo_ui::grid::{DataGrid, GridHit};
use std::time::Instant;

/// Shadows and thick lines reach this far out of an object's frame, for
/// whether any of it is in view.
const REACH: f64 = 200.0;
/// How wide the grid's scroll bars are, which lie over its right and its
/// bottom edge.
const SCROLL_BAR: Pixels = px(16.0);

/// A part of the grid that scrolls by itself, or does not: the frozen rows
/// and columns and the rest. The sheet is measured in pixels at 100% from
/// its top left corner; what is drawn is measured from `base`, a corner of
/// a cell in view, since a window's own numbers are too coarse a million
/// rows down.
#[derive(Clone, Copy, Debug)]
pub(in crate::workbook) struct Pane {
    pub(in crate::workbook) clip: Bounds<Pixels>,
    pub(super) base: Pt,
    /// Where `base` is on the screen, and how large a pixel is there.
    pub(super) view: View,
}

impl Pane {
    /// Where a point of the screen is on the sheet.
    pub(in crate::workbook) fn on_sheet(&self, at: Point<Pixels>) -> Pt {
        let at = self.view.page(at);
        Pt::new(at.x + self.base.x, at.y + self.base.y)
    }

    /// Where a point of the sheet is on the screen.
    pub(in crate::workbook) fn on_screen(&self, x: f64, y: f64) -> Point<Pixels> {
        self.view.screen(Pt::new(x - self.base.x, y - self.base.y))
    }

    pub(super) fn local(&self, item: &Item) -> Item {
        let frame = item.frame;
        Item {
            frame: FrameBox {
                x: frame.x - self.base.x,
                y: frame.y - self.base.y,
                ..frame
            },
            ..*item
        }
    }

    /// Whether any of an object `item` stands for may be seen here.
    pub(super) fn shows(&self, item: &Item) -> bool {
        let frame = self.local(item).frame.bounds();
        let (from, to) = (
            self.view.page(self.clip.origin),
            self.view.page(self.clip.bottom_right()),
        );
        frame.x - REACH < to.x
            && frame.y - REACH < to.y
            && frame.right() + REACH > from.x
            && frame.bottom() + REACH > from.y
    }
}

/// The panes of the grid as it was last drawn over `area`, those in front
/// first, on a screen of `dots` to a pixel.
pub(super) fn panes_of(grid: &DataGrid<SheetGrid>, area: Bounds<Pixels>, dots: f32) -> Vec<Pane> {
    let zoom = grid.zoom();
    let cell_at = |x: Pixels, y: Pixels| match grid.hit_test(point(x, y)) {
        Some(GridHit::Cell(cell) | GridHit::CellButton(cell)) => Some(cell),
        _ => None,
    };
    let (right, bottom) = (area.right() - px(1.0), area.bottom() - px(1.0));
    if zoom <= 0.0 || cell_at(right, bottom).is_none() {
        return Vec::new();
    }
    // Where the headers end: the grid says what is at a point, not how
    // large they are.
    let edge = |from: Pixels, to: Pixels, is_cell: &dyn Fn(Pixels) -> bool| {
        if is_cell(from) {
            return from;
        }
        let (mut header, mut cell) = (from, to);
        for _ in 0..16 {
            let middle = (header + cell) / 2.0;
            match is_cell(middle) {
                true => cell = middle,
                false => header = middle,
            }
        }
        cell
    };
    let left = edge(area.left(), right, &|x| cell_at(x, bottom).is_some());
    let top = edge(area.top(), bottom, &|y| cell_at(right, y).is_some());
    let (rows, cols) = (grid.rows(), grid.columns());
    let frozen = grid.frozen();
    let own = |start: f64| px((start * f64::from(zoom)) as f32);
    let free = point(
        left + own(cols.start(frozen.1)),
        top + own(rows.start(frozen.0)),
    );
    let pane = |from: Point<Pixels>, to: Point<Pixels>, base: Pt, origin: Point<Pixels>| Pane {
        // On whole dots, so that what lies over two panes has no seam.
        clip: Bounds::from_corners(from, to).map(|at| px((f32::from(at) * dots).round() / dots)),
        base,
        view: View {
            origin,
            scale: zoom,
        },
    };
    let corner = point(left, top);
    let end = area.bottom_right();
    // The line where the frozen part ends is its last dot.
    let line = point(
        free.x - px(if frozen.1 > 0 { 1.0 } else { 0.0 }),
        free.y - px(if frozen.0 > 0 { 1.0 } else { 0.0 }),
    );
    let mut panes = Vec::new();
    if frozen.0 > 0 && frozen.1 > 0 {
        panes.push(pane(corner, line.min(&end), Pt::default(), corner));
    }
    // What scrolls: where one of its cells is says where all are.
    let known = [0.02f32, 0.5, 0.98, 0.25, 0.75].into_iter().find_map(|at| {
        let cell = cell_at(
            free.x + (right - free.x) * at,
            free.y + (bottom - free.y) * at,
        )?;
        let merge = grid.merges().iter().find(|merge| merge.contains(cell));
        let start = merge.map_or(cell, |merge| merge.start);
        let scrolls = start.row >= frozen.0 && start.col >= frozen.1;
        let bounds = scrolls.then(|| grid.cell_bounds(cell)).flatten()?;
        Some((
            Pt::new(cols.start(start.col), rows.start(start.row)),
            bounds.origin,
        ))
    });
    let Some((base, origin)) = known.filter(|_| free.x < end.x && free.y < end.y) else {
        return panes;
    };
    if frozen.0 > 0 {
        panes.push(pane(
            point(free.x, top),
            point(end.x, line.y),
            Pt::new(base.x, 0.0),
            point(origin.x, top),
        ));
    }
    if frozen.1 > 0 {
        panes.push(pane(
            point(left, free.y),
            point(line.x, end.y),
            Pt::new(0.0, base.y),
            point(left, origin.y),
        ));
    }
    panes.push(pane(free, end, base, origin));
    panes
}

/// When the grid's scroll bars show. Objects go up to the grid's edges, but
/// not over a bar that is there.
#[derive(Default)]
pub(super) struct ScrollBars {
    /// Where the grid was scrolled to when it was last drawn.
    scrolled: Option<Pt>,
    /// The bars show until then, unless they always do.
    until: Option<Instant>,
    /// Draws the sheet again once they have gone.
    redraw: Option<Task<()>>,
}

impl ScrollBars {
    /// Cuts the panes back from the bars, if they show.
    pub(super) fn make_room(
        &mut self,
        panes: &mut Vec<Pane>,
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.show(panes, area, window, cx) {
            return;
        }
        let room = Bounds::from_corners(
            area.origin,
            area.bottom_right() - point(SCROLL_BAR, SCROLL_BAR),
        );
        for pane in panes.iter_mut() {
            pane.clip = pane.clip.intersect(&room);
        }
        let is_there =
            |pane: &Pane| pane.clip.size.width > px(0.0) && pane.clip.size.height > px(0.0);
        panes.retain(is_there);
    }

    /// Whether the bars show, which the grid does not tell: as gpui-kit's
    /// have it, while the sheet is scrolled and a little longer, or under
    /// the pointer, or always.
    fn show(
        &mut self,
        panes: &[Pane],
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let bars = BaseTheme::global(cx).scrollbar;
        let Some(pane) = panes.last() else {
            return false;
        };
        let corner = pane.view.page(area.origin);
        let at = Pt::new(corner.x + pane.base.x, corner.y + pane.base.y);
        let was = self.scrolled.replace(at);
        let moved = was.is_some_and(|was| (was.x - at.x).abs().max((was.y - at.y).abs()) > 0.01);
        if bars.mode() == ScrollbarMode::Always {
            return true;
        }
        let now = cx.background_executor().now();
        let shown = self.until.is_some_and(|until| now < until);
        let pointer = window.mouse_position();
        let near = area.contains(&pointer)
            && (pointer.x > area.right() - SCROLL_BAR || pointer.y > area.bottom() - SCROLL_BAR);
        if moved || near && (shown || bars.mode() == ScrollbarMode::Hover) {
            // They fade away after that.
            let stays = bars.motion().idle() + bars.motion().exit();
            self.until = Some(now + stays);
            let view = window.current_view();
            self.redraw = Some(cx.spawn(async move |cx| {
                cx.background_executor().timer(stays).await;
                cx.update(|cx| cx.notify(view));
            }));
            return true;
        }
        shown
    }
}
