//! A chart shown on the sheet before it is put in, or before the one
//! selected is changed: only drawn, never in the workbook.

use super::super::WorkbookWindow;
use super::emu;
use super::pane::Pane;
use crate::frame_edit::{FrameBox, Item, Kind, Pt};
use gpui_kit::*;
use kernova_editor::chart_view::ChartSketch;
use kernova_editor::fonts::FontBook;
use kernova_sheet::{Frame, ObjectId};

#[derive(Clone)]
pub(in crate::workbook) struct Trial {
    pub(in crate::workbook) sketch: ChartSketch,
    /// Where a new one goes.
    pub(in crate::workbook) frame: Frame,
    /// The chart it is shown in place of, where that is.
    pub(in crate::workbook) instead: Option<ObjectId>,
}

impl Trial {
    pub(super) fn paint(
        &self,
        frame: &FrameBox,
        pane: &Pane,
        fonts: &FontBook,
        window: &mut Window,
        cx: &mut App,
    ) {
        let item = Item {
            key: 0,
            frame: *frame,
            kind: Kind::Upright,
        };
        if pane.shows(&item) {
            let local = pane.local(&item).frame;
            let origin = pane.view.screen(Pt::new(local.x, local.y));
            self.sketch
                .paint(origin, pane.view.scale, fonts, window, cx);
        }
    }
}

impl WorkbookWindow {
    /// A frame of a size in pixels, in the middle of what is in view.
    pub(in crate::workbook) fn in_view(&self, (width, height): (f64, f64)) -> Frame {
        let panes = self.objects.panes.borrow();
        let centre = panes
            .last()
            .map(|pane| pane.on_sheet(pane.clip.center()))
            .unwrap_or(Pt::new(width, height));
        let at = |centre: f64, size: f64| (centre - size / 2.0).max(0.0).round();
        let (x, y) = (at(centre.x, width), at(centre.y, height));
        Frame::new(emu(x), emu(y), emu(width), emu(height))
    }
}
