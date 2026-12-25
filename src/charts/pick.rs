//! A picked part of a chart in a window: the press that picks it and may
//! drag it, and the frame and the dots that show it. What a click picks is
//! `kernova-chart`'s to say; this puts it on the screen.

use crate::frame_edit::{
    FrameBox, Gesture, HANDLE_RADIUS, Hit, Item, Kind, Look, Mods, Pt, View, handle_hitboxes,
    paint_circle, paint_selection,
};
use gpui_kit::{CursorStyle, Hitbox, Pixels, Point, Window};
use kernova_chart::pick::Around;
use kernova_chart::{Part, Picture};
use kernova_drawing::Rect;
use kernova_editor::layout::PX_PER_PT;

/// How near a line the pointer has to be to catch it, in pixels.
const REACH: f32 = 4.0;
/// A plot area or a legend is never pulled smaller than this, in points.
const SMALLEST: f32 = 12.0;
/// The dots on a series' points.
const DOT: f32 = HANDLE_RADIUS - 1.0;

/// Where a chart's points are on the screen: its top left corner is at
/// `origin`, and it is `zoom` times its size.
pub(crate) fn chart_view(origin: Point<Pixels>, zoom: f32) -> View {
    View {
        origin,
        scale: zoom * PX_PER_PT,
    }
}

fn item(frame: Rect) -> Item {
    Item {
        key: 0,
        frame: FrameBox {
            x: frame.x.into(),
            y: frame.y.into(),
            width: frame.width.into(),
            height: frame.height.into(),
            ..FrameBox::default()
        },
        kind: Kind::Upright,
    }
}

/// A part being dragged to another place, or pulled to another size.
#[derive(Clone, Debug)]
pub(crate) struct PartDrag {
    pub(crate) part: Part,
    gesture: Gesture,
    /// Where its frame was.
    pub(crate) from: Rect,
    resizes: bool,
}

/// What a press on a chart does besides picking a part.
#[derive(Clone, Debug)]
pub(crate) enum Press {
    /// The chart as a whole follows the pointer.
    Chart,
    /// The part follows it, if it can go elsewhere.
    Part(Option<PartDrag>),
}

/// The part under the pointer, for what is said of it.
pub(crate) fn under(picture: &Picture, at: Point<Pixels>, view: &View) -> Part {
    let at = view.page(at);
    picture.part_under(at.x as f32, at.y as f32, REACH / view.scale)
}

/// What a press at a place picks while `picked` is, and what a drag from
/// there takes along. The plot area is dragged only once it is picked: a
/// press on it moves the chart, as one beside it does.
pub(crate) fn press(
    picture: &Picture,
    picked: Part,
    at: Point<Pixels>,
    view: &View,
) -> (Part, Press) {
    let place = view.page(at);
    let around = picture.around(picked);
    if let (true, Some(frame)) = (around.sizes, around.frames.first()) {
        let item = item(*frame);
        if let Hit::Handle(_, handle) = crate::frame_edit::hit(&[item], &[0], at, view) {
            let drag = PartDrag {
                part: picked,
                gesture: Gesture::resizing(place, 0, handle, vec![item]),
                from: *frame,
                resizes: true,
            };
            return (picked, Press::Part(Some(drag)));
        }
    }
    let inside = (picked != Part::Area).then_some(picked);
    let (x, y) = (place.x as f32, place.y as f32);
    let part = picture.click(inside, x, y, REACH / view.scale);
    let whole = part == Part::Area || (part == Part::PlotArea && picked != Part::PlotArea);
    if whole {
        return (part, Press::Chart);
    }
    // An entry takes the whole legend along.
    let goes = match part {
        Part::LegendEntry(_) => Part::Legend,
        part => part,
    };
    let from = goes.moves().then(|| picture.frame_of(goes)).flatten();
    let drag = from.map(|from| PartDrag {
        part: goes,
        gesture: Gesture::moving(place, vec![item(from)], &[], Default::default()),
        from,
        resizes: false,
    });
    (part, Press::Part(drag))
}

impl PartDrag {
    /// Where the part is with the pointer at `at`: always on the chart,
    /// which is `size` large.
    pub(crate) fn to(&self, at: Point<Pixels>, mods: Mods, view: &View, size: (f32, f32)) -> Rect {
        let mods = Mods { alt: true, ..mods };
        let preview = self.gesture.update(view.page(at), mods, view);
        let Some((_, to)) = preview.frames.first() else {
            return self.from;
        };
        let to = to.bounds();
        let (x, y) = (to.x as f32, to.y as f32);
        if !self.resizes {
            let within = |at: f32, long: f32, whole: f32| at.min(whole - long).max(0.0);
            return Rect {
                x: within(x, self.from.width, size.0),
                y: within(y, self.from.height, size.1),
                ..self.from
            };
        }
        let (left, top) = (x.max(0.0), y.max(0.0));
        let right = (to.right() as f32).min(size.0).max(left + SMALLEST);
        let bottom = (to.bottom() as f32).min(size.1).max(top + SMALLEST);
        Rect::new(left, top, right - left, bottom - top)
    }

    /// Whether it pulls the part to another size.
    pub(crate) fn resizes(&self) -> bool {
        self.resizes
    }
}

/// The places over the handles of what is picked, where the pointer becomes
/// a resize arrow.
pub(crate) fn hitboxes(
    around: &Around,
    view: &View,
    window: &mut Window,
) -> Vec<(Hitbox, CursorStyle)> {
    let sized = around.frames.iter().filter(|_| around.sizes);
    let items: Vec<Item> = sized.map(|frame| item(*frame)).collect();
    handle_hitboxes(&items, view, window)
}

/// Draws what shows that a part is picked.
pub(crate) fn paint(
    around: &Around,
    hitboxes: &[(Hitbox, CursorStyle)],
    view: &View,
    look: &Look,
    window: &mut Window,
) {
    let items: Vec<Item> = around.frames.iter().map(|frame| item(*frame)).collect();
    paint_selection(&items, around.sizes, hitboxes, view, look, window);
    let mut dots: Vec<Pt> = Vec::new();
    if !around.sizes && items.len() == 1 {
        dots.extend(items[0].frame.corners());
    }
    let own = around.dots.iter();
    dots.extend(own.map(|(x, y)| Pt::new(f64::from(*x), f64::from(*y))));
    for dot in dots {
        paint_circle(view.screen(dot), DOT, look.handle, look.accent, window);
    }
}
