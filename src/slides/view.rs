//! 视图: PowerPoint's 普通 view (the slide pane, the slide and its notes),
//! 幻灯片浏览 (every slide in rows, to pick, move and delete them: a drag
//! takes a slide to where it is let go, Delete deletes the chosen ones,
//! Enter or a double click opens one in 普通) and 备注页 (the slide over its
//! notes on a page, as 打印 prints it, the notes typed in place). 显示's
//! 网格线 (Shift+F9) lay a centimetre grid over the slide, and 参考线
//! (Alt+F9) an up-and-down and an across line through the middle, which a
//! drag moves and moved shapes snap to. The status bar has 普通 and
//! 幻灯片浏览 too.

use super::{PresentationWindow, SLIDE_CONTEXT};
use crate::frame_edit::{FrameBox, Item, Kind};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::layout::PX_PER_PT;
use kernova_editor::slide_view::{paint_print_page, paint_slide, slide_points};
use kernova_editor::slides_print::{A4, NOTES_SIZE, notes_page_layout};
use kernova_slides::SlideId;
use neo_ui::Button;
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use std::cell::Cell;
use std::rc::Rc;

actions!(
    kernova_presentation,
    [
        NormalView,
        SorterView,
        NotesPageView,
        ToggleGridlines,
        ToggleGuides,
        SorterLeft,
        SorterRight,
        SorterUp,
        SorterDown,
        SorterExtendLeft,
        SorterExtendRight,
        SorterExtendUp,
        SorterExtendDown,
        SorterFirst,
        SorterLast,
        SorterOpen,
        SorterDelete,
        SorterSelectAll,
    ]
);

/// The 视图 tab's id in the ribbon.
pub(super) const VIEW: &str = "view";

/// The key context of 幻灯片浏览.
const SORTER_CONTEXT: &str = "SlideSorter";

/// How far apart 网格线 are, in points: a centimetre.
pub(super) const GRID_STEP: f64 = 72.0 / 2.54;

/// How wide a thumbnail in 幻灯片浏览 is at 100%, in pixels.
const SORTER_WIDTH: f32 = 220.;
/// The room between thumbnails in 幻灯片浏览, and round them.
const SORTER_GAP: f32 = 28.;
/// How near a guide a press has to be to take it, in pixels.
const GUIDE_REACH: f32 = 4.;

/// Which view the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ViewMode {
    #[default]
    Normal,
    Sorter,
    NotesPage,
}

/// One of the two 参考线: the up-and-down one, at an x, or the across one,
/// at a y.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GuideLine {
    Upright,
    Across,
}

/// What 视图 shows and how.
pub(super) struct ViewState {
    pub(super) mode: ViewMode,
    pub(super) gridlines: bool,
    pub(super) guides: bool,
    /// Where the guides are, in points from the slide's top left corner:
    /// the up-and-down one's x and the across one's y. `None` keeps them in
    /// the middle of the slide, whatever its size.
    pub(super) guide_at: Option<(f64, f64)>,
    /// The guide a drag moves.
    pub(super) guide_drag: Option<GuideLine>,
    /// 幻灯片浏览's zoom, in percent, apart from the slide's.
    pub(super) sorter_zoom: f32,
    /// 备注页's zoom, in percent: `None` fits the page to the window.
    pub(super) notes_zoom: Option<f32>,
    /// How wide 幻灯片浏览's rows are, as last drawn, for Up and Down.
    pub(super) sorter_width: Rc<Cell<f32>>,
    pub(super) sorter_focus: FocusHandle,
    pub(super) sorter_scroll: ScrollHandle,
    /// Where Shift+click and Shift with an arrow choose a run from.
    pub(super) anchor: Option<usize>,
}

impl ViewState {
    pub(super) fn new(cx: &mut App) -> Self {
        ViewState {
            mode: ViewMode::Normal,
            gridlines: false,
            guides: false,
            guide_at: None,
            guide_drag: None,
            sorter_zoom: 100.,
            notes_zoom: None,
            sorter_width: Rc::new(Cell::new(0.)),
            sorter_focus: cx.focus_handle(),
            sorter_scroll: ScrollHandle::new(),
            anchor: None,
        }
    }
}

/// What a drag in 幻灯片浏览 carries: the slides it moves.
#[derive(Clone)]
pub(super) enum SorterDrag {
    Single(u64),
    Selection(Rc<[u64]>),
}

impl SorterDrag {
    fn keys(&self) -> &[u64] {
        match self {
            Self::Single(key) => std::slice::from_ref(key),
            Self::Selection(keys) => keys,
        }
    }
}

/// What follows the pointer while slides are dragged.
struct SorterDragView {
    count: usize,
}

impl Render for SorterDragView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .text_sm()
            .child(if self.count == 1 {
                "1 张幻灯片".to_owned()
            } else {
                format!("{} 张幻灯片", self.count)
            })
    }
}

impl PresentationWindow {
    /// Shows `mode`, keeping the slide shown.
    pub(super) fn set_view(&mut self, mode: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(cx);
        self.context_menu = None;
        self.view.guide_drag = None;
        self.view.mode = mode;
        match mode {
            ViewMode::Sorter => {
                self.view.anchor = Some(self.current);
                window.focus(&self.view.sorter_focus, cx);
                self.scroll_sorter_to(self.current);
            }
            ViewMode::Normal | ViewMode::NotesPage => {
                self.select_shapes(Vec::new(), cx);
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn normal_view(
        &mut self,
        _: &NormalView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_view(ViewMode::Normal, window, cx);
    }

    pub(super) fn sorter_view(
        &mut self,
        _: &SorterView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_view(ViewMode::Sorter, window, cx);
    }

    pub(super) fn notes_page_view(
        &mut self,
        _: &NotesPageView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_view(ViewMode::NotesPage, window, cx);
    }

    pub(super) fn toggle_gridlines(
        &mut self,
        _: &ToggleGridlines,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.gridlines = !self.view.gridlines;
        cx.notify();
    }

    pub(super) fn toggle_guides(
        &mut self,
        _: &ToggleGuides,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.guides = !self.view.guides;
        self.view.guide_drag = None;
        cx.notify();
    }

    // ----- 参考线 ------------------------------------------------------------

    /// Where the guides are, in points, kept on the slide.
    pub(super) fn guides_at(&self) -> (f64, f64) {
        let (width, height) = slide_points(&self.presentation);
        let (width, height) = (f64::from(width), f64::from(height));
        let (x, y) = self.view.guide_at.unwrap_or((width / 2.0, height / 2.0));
        (x.clamp(0.0, width), y.clamp(0.0, height))
    }

    /// The guides as items a moved shape lines up on, when they show.
    pub(super) fn guide_items(&self) -> Vec<Item> {
        if !self.view.guides || self.view.mode != ViewMode::Normal {
            return Vec::new();
        }
        let (width, height) = slide_points(&self.presentation);
        let (x, y) = self.guides_at();
        let line = |key: u64, x: f64, y: f64, width: f64, height: f64| Item {
            key,
            frame: FrameBox {
                x,
                y,
                width,
                height,
                rotation: 0.0,
                flip_h: false,
                flip_v: false,
            },
            kind: Kind::Box,
        };
        vec![
            line(u64::MAX, x, 0.0, 0.0, f64::from(height)),
            line(u64::MAX - 1, 0.0, y, f64::from(width), 0.0),
        ]
    }

    /// The guide a press at `position` takes, if one is that near.
    fn guide_under(&self, position: Point<Pixels>) -> Option<GuideLine> {
        if !self.view.guides || self.view.mode != ViewMode::Normal {
            return None;
        }
        let view = self.view_of_slide()?;
        let (x, y) = self.guides_at();
        let on = view.screen(crate::frame_edit::Pt::new(x, y));
        let slide = self.objects.bounds.get();
        if !slide.contains(&position) {
            return None;
        }
        if (f32::from(position.x - on.x)).abs() <= GUIDE_REACH {
            Some(GuideLine::Upright)
        } else if (f32::from(position.y - on.y)).abs() <= GUIDE_REACH {
            Some(GuideLine::Across)
        } else {
            None
        }
    }

    /// A press on a guide starts moving it; anything else is for the
    /// shapes. Says whether it took the press.
    pub(super) fn guide_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if event.button != MouseButton::Left || self.placing().is_some() {
            return false;
        }
        let Some(line) = self.guide_under(event.position) else {
            return false;
        };
        self.stop_editing(cx);
        self.view.guide_at = Some(self.guides_at());
        self.view.guide_drag = Some(line);
        cx.notify();
        true
    }

    pub(super) fn guide_move(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(line), Some(view)) = (self.view.guide_drag, self.view_of_slide()) else {
            return;
        };
        let at = view.page(position);
        let (width, height) = slide_points(&self.presentation);
        let (mut x, mut y) = self.guides_at();
        // To a tenth of a centimetre, as PowerPoint's guides go.
        let step = GRID_STEP / 10.0;
        match line {
            GuideLine::Upright => x = ((at.x / step).round() * step).clamp(0.0, f64::from(width)),
            GuideLine::Across => y = ((at.y / step).round() * step).clamp(0.0, f64::from(height)),
        }
        self.view.guide_at = Some((x, y));
        cx.notify();
    }

    fn guide_up(&mut self, cx: &mut Context<Self>) {
        if self.view.guide_drag.take().is_some() {
            cx.notify();
        }
    }

    /// 网格线 and 参考线 over the slide in `bounds`, the guide being moved
    /// with how far it is from the middle, and the pointer's look over the
    /// guides. While a guide moves, the window's moves and the button's
    /// release go to it.
    pub(super) fn view_marks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (gridlines, guides) = (self.view.gridlines, self.view.guides);
        if !gridlines && !guides {
            return None;
        }
        let theme = cx.theme();
        // A mid grey, the same in light and dark: the lines lie on the
        // slide, whose colours are the presentation's, not the window's.
        let grid_colour = hsla(0., 0., 0.45, 0.28);
        let guide_colour = hsla(0., 0., 0.35, 0.9);
        let label_ground = theme.popover;
        let label_ink = theme.popover_foreground;
        let (width, height) = slide_points(&self.presentation);
        let (width, height) = (f64::from(width), f64::from(height));
        let at = self.guides_at();
        let dragging = self.view.guide_drag;
        let shown = cx.entity().downgrade();
        Some(
            canvas(
                move |bounds, window, _| {
                    if !guides {
                        return None;
                    }
                    let per_point = f32::from(bounds.size.width) / width as f32;
                    let x = bounds.origin.x + px(at.0 as f32 * per_point);
                    let y = bounds.origin.y + px(at.1 as f32 * per_point);
                    let reach = px(GUIDE_REACH);
                    let upright = Bounds::new(
                        point(x - reach, bounds.origin.y),
                        size(reach * 2., bounds.size.height),
                    );
                    let across = Bounds::new(
                        point(bounds.origin.x, y - reach),
                        size(bounds.size.width, reach * 2.),
                    );
                    Some((
                        window.insert_hitbox(upright, HitboxBehavior::Normal),
                        window.insert_hitbox(across, HitboxBehavior::Normal),
                    ))
                },
                move |bounds, hitboxes, window, cx| {
                    let per_point = f32::from(bounds.size.width) / width as f32;
                    let line = |from: Point<Pixels>, to: Point<Pixels>| {
                        let mut path = PathBuilder::stroke(px(1.));
                        path.move_to(from);
                        path.line_to(to);
                        path.build()
                    };
                    if gridlines {
                        let mut step = 1.0;
                        while step * GRID_STEP < width {
                            let x = bounds.origin.x + px((step * GRID_STEP) as f32 * per_point);
                            if let Ok(path) = line(
                                point(x, bounds.origin.y),
                                point(x, bounds.origin.y + bounds.size.height),
                            ) {
                                window.paint_path(path, grid_colour);
                            }
                            step += 1.0;
                        }
                        let mut step = 1.0;
                        while step * GRID_STEP < height {
                            let y = bounds.origin.y + px((step * GRID_STEP) as f32 * per_point);
                            if let Ok(path) = line(
                                point(bounds.origin.x, y),
                                point(bounds.origin.x + bounds.size.width, y),
                            ) {
                                window.paint_path(path, grid_colour);
                            }
                            step += 1.0;
                        }
                    }
                    if !guides {
                        return;
                    }
                    let x = bounds.origin.x + px(at.0 as f32 * per_point);
                    let y = bounds.origin.y + px(at.1 as f32 * per_point);
                    // Dashed, as PowerPoint draws them.
                    let dash = 6.0;
                    let mut along = 0.0;
                    while along < f32::from(bounds.size.height) {
                        let from = bounds.origin.y + px(along);
                        let to =
                            bounds.origin.y + px((along + dash).min(f32::from(bounds.size.height)));
                        if let Ok(path) = line(point(x, from), point(x, to)) {
                            window.paint_path(path, guide_colour);
                        }
                        along += dash * 2.0;
                    }
                    let mut along = 0.0;
                    while along < f32::from(bounds.size.width) {
                        let from = bounds.origin.x + px(along);
                        let to =
                            bounds.origin.x + px((along + dash).min(f32::from(bounds.size.width)));
                        if let Ok(path) = line(point(from, y), point(to, y)) {
                            window.paint_path(path, guide_colour);
                        }
                        along += dash * 2.0;
                    }
                    if let Some((upright, across)) = &hitboxes {
                        window.set_cursor_style(CursorStyle::ResizeLeftRight, upright);
                        window.set_cursor_style(CursorStyle::ResizeUpDown, across);
                    }
                    let Some(moving) = dragging else {
                        return;
                    };
                    // How far from the middle, in centimetres, beside it.
                    let (from_middle, place) = match moving {
                        GuideLine::Upright => (
                            (at.0 - width / 2.0) / GRID_STEP,
                            point(x + px(6.), bounds.origin.y + px(6.)),
                        ),
                        GuideLine::Across => (
                            (at.1 - height / 2.0) / GRID_STEP,
                            point(bounds.origin.x + px(6.), y + px(6.)),
                        ),
                    };
                    let said: SharedString = format!("{:.2}", from_middle.abs()).into();
                    let style = window.text_style();
                    let font_size = px(12.);
                    let run = TextRun {
                        len: said.len(),
                        font: style.font(),
                        color: label_ink,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window
                        .text_system()
                        .shape_line(said, font_size, &[run], None);
                    let label = Bounds::new(place, size(shaped.width + px(8.), px(18.)));
                    window.paint_quad(fill(label, label_ground).corner_radii(px(3.)));
                    let _ = shaped.paint(
                        place + point(px(4.), px(2.)),
                        px(14.),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    let moving = shown.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            let _ = moving.update(cx, |this, cx| {
                                if event.pressed_button == Some(MouseButton::Left) {
                                    this.guide_move(event.position, cx);
                                } else {
                                    this.guide_up(cx);
                                }
                            });
                        }
                    });
                    let letting_go = shown.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                            let _ = letting_go.update(cx, |this, cx| this.guide_up(cx));
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    // ----- 幻灯片浏览 ----------------------------------------------------------

    /// How many thumbnails a row of 幻灯片浏览 holds.
    fn sorter_columns(&self) -> usize {
        let width = self.view.sorter_width.get();
        let cell = self.sorter_cell_width() + SORTER_GAP;
        (((width - SORTER_GAP) / cell).floor() as usize).max(1)
    }

    fn sorter_cell_width(&self) -> f32 {
        SORTER_WIDTH * self.view.sorter_zoom / 100.
    }

    fn scroll_sorter_to(&self, index: usize) {
        self.view.sorter_scroll.scroll_to_item(index);
    }

    /// The slides chosen in 幻灯片浏览, by key: those of the slide pane.
    fn sorter_chosen(&self, cx: &App) -> Vec<u64> {
        self.chosen(cx).map(|slide| slide.id.0).collect()
    }

    /// Chooses the slides from `from` to `to` and shows `to`.
    fn choose_run(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let (low, high) = (from.min(to), from.max(to));
        let ids: Vec<SlideId> = self.presentation.slides()[low..=high]
            .iter()
            .map(|slide| slide.id)
            .collect();
        let shown = self.presentation.slides()[to].id;
        self.choose_slides(&ids, shown, cx);
    }

    /// A click on the thumbnail at `index`: it alone, or Ctrl adds it or
    /// takes it away, or Shift a run to it. Two clicks open it in 普通.
    fn sorter_click(
        &mut self,
        index: usize,
        modifiers: &Modifiers,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.view.sorter_focus, cx);
        let Some(slide) = self.presentation.slides().get(index) else {
            return;
        };
        let id = slide.id;
        if clicks >= 2 {
            self.sorter_open_at(index, window, cx);
            return;
        }
        if modifiers.shift {
            let from = self.view.anchor.unwrap_or(self.current);
            self.choose_run(from, index, cx);
        } else if modifiers.secondary(cx) {
            let mut chosen = self.chosen_slides(cx);
            if let Some(place) = chosen.iter().position(|each| *each == id) {
                if chosen.len() > 1 {
                    chosen.remove(place);
                }
            } else {
                chosen.push(id);
            }
            self.choose_slides(&chosen, id, cx);
            self.view.anchor = Some(index);
        } else {
            self.choose_slides(&[id], id, cx);
            self.view.anchor = Some(index);
        }
    }

    fn sorter_open_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(ViewMode::Normal, window, cx);
        self.show_slide(index, cx);
    }

    /// A drop on the thumbnail at `index`: the dragged slides take its
    /// place, before it from behind and after it from in front.
    pub(super) fn sorter_drop(
        &mut self,
        drag: &SorterDrag,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slides = self.presentation.slides();
        let Some(target) = slides.get(index).map(|slide| slide.id.0) else {
            return;
        };
        let keys = drag.keys();
        if keys.contains(&target) {
            return;
        }
        let first = keys
            .first()
            .and_then(|id| self.presentation.slide_index(SlideId(*id)))
            .unwrap_or(0);
        let before = if first < index {
            slides.get(index + 1).map(|slide| slide.id.0)
        } else {
            Some(target)
        };
        self.move_slides(keys, before, window, cx);
        window.focus(&self.view.sorter_focus, cx);
    }

    /// The arrow keys in 幻灯片浏览: `by` places on, with `extend` (Shift)
    /// choosing the run from where it started.
    fn sorter_step(&mut self, by: isize, extend: bool, cx: &mut Context<Self>) {
        let count = self.slide_count();
        if count == 0 {
            return;
        }
        let to = (self.current as isize + by).clamp(0, count as isize - 1) as usize;
        self.sorter_go(to, extend, cx);
    }

    fn sorter_go(&mut self, to: usize, extend: bool, cx: &mut Context<Self>) {
        if extend {
            let from = self.view.anchor.unwrap_or(self.current);
            self.choose_run(from, to, cx);
        } else {
            let id = self.presentation.slides()[to].id;
            self.choose_slides(&[id], id, cx);
            self.view.anchor = Some(to);
        }
        self.scroll_sorter_to(to);
    }

    fn sorter_left(&mut self, _: &SorterLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(-1, false, cx);
    }

    fn sorter_right(&mut self, _: &SorterRight, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(1, false, cx);
    }

    fn sorter_up(&mut self, _: &SorterUp, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(-(self.sorter_columns() as isize), false, cx);
    }

    fn sorter_down(&mut self, _: &SorterDown, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(self.sorter_columns() as isize, false, cx);
    }

    fn sorter_extend_left(&mut self, _: &SorterExtendLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(-1, true, cx);
    }

    fn sorter_extend_right(
        &mut self,
        _: &SorterExtendRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sorter_step(1, true, cx);
    }

    fn sorter_extend_up(&mut self, _: &SorterExtendUp, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(-(self.sorter_columns() as isize), true, cx);
    }

    fn sorter_extend_down(&mut self, _: &SorterExtendDown, _: &mut Window, cx: &mut Context<Self>) {
        self.sorter_step(self.sorter_columns() as isize, true, cx);
    }

    fn sorter_first(&mut self, _: &SorterFirst, _: &mut Window, cx: &mut Context<Self>) {
        if self.slide_count() > 0 {
            self.sorter_go(0, false, cx);
        }
    }

    fn sorter_last(&mut self, _: &SorterLast, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.slide_count().checked_sub(1) {
            self.sorter_go(last, false, cx);
        }
    }

    fn sorter_open(&mut self, _: &SorterOpen, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide_count() > 0 {
            self.sorter_open_at(self.current, window, cx);
        }
    }

    fn sorter_delete(&mut self, _: &SorterDelete, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.sorter_chosen(cx);
        self.delete_slides(&keys, window, cx);
        self.view.anchor = Some(self.current);
        window.focus(&self.view.sorter_focus, cx);
    }

    fn sorter_select_all(&mut self, _: &SorterSelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<SlideId> = self.presentation.slides().iter().map(|s| s.id).collect();
        if let Some(shown) = self.presentation.slides().get(self.current).map(|s| s.id) {
            self.choose_slides(&ids, shown, cx);
        }
    }

    /// Sets 幻灯片浏览's zoom, kept within the zoom control's range.
    pub(super) fn set_sorter_zoom(&mut self, percent: f32, cx: &mut Context<Self>) {
        self.view.sorter_zoom = percent.clamp(SORTER_LEAST, SORTER_MOST);
        cx.notify();
    }

    /// 幻灯片浏览: every slide in rows, its number and, for a hidden one,
    /// the mark under it.
    pub(super) fn sorter(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (work, border, muted, chosen_ring, ink) = (
            theme.muted,
            theme.border,
            theme.muted_foreground,
            theme.primary,
            theme.foreground,
        );
        // Both sequences are in slide order. Walk them once and share
        // the same immutable selection across all selected drag handles.
        let chosen: Rc<[u64]> = self.sorter_chosen(cx).into();
        let mut remaining = chosen.iter().copied().peekable();
        let (width, height) = slide_points(&self.presentation);
        let cell = self.sorter_cell_width();
        let cell_height = cell * height / width.max(1.);
        let measured = self.view.sorter_width.clone();
        let cells: Vec<AnyElement> = self
            .presentation
            .slides()
            .iter()
            .enumerate()
            .map(|(index, slide)| {
                let key = slide.id.0;
                let picked = remaining.next_if_eq(&key).is_some();
                let current = index == self.current;
                let hidden = slide.hidden;
                let (presentation, fonts, pictures) = (
                    self.presentation.clone(),
                    self.fonts.clone(),
                    self.pictures.clone(),
                );
                let dragged = if picked {
                    SorterDrag::Selection(chosen.clone())
                } else {
                    SorterDrag::Single(key)
                };
                let label = format!("幻灯片 {}", index + 1);
                v_flex()
                    .id(("sorter-slide", index))
                    .gap_1()
                    .child(
                        div()
                            .id(("sorter-thumb", index))
                            .w(px(cell))
                            .h(px(cell_height))
                            .rounded_sm()
                            .border(if picked { px(3.) } else { px(1.) })
                            .border_color(if picked { chosen_ring } else { border })
                            .when(hidden, |thumb| thumb.opacity(0.55))
                            .shadow_sm()
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, window, cx| {
                                        paint_slide(
                                            &presentation,
                                            index,
                                            bounds,
                                            &fonts,
                                            &pictures,
                                            window,
                                            cx,
                                        )
                                    },
                                )
                                .size_full(),
                            )
                            .drag_over::<SorterDrag>(move |thumb, _, _, _| {
                                thumb.border_color(chosen_ring).border(px(3.))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(if current { ink } else { muted })
                            .child(
                                div()
                                    .when(hidden, |number| {
                                        number.line_through().px_1().border_1().border_color(muted)
                                    })
                                    .child((index + 1).to_string()),
                            )
                            .when(hidden, |row| row.child("隐藏")),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.sorter_click(
                            index,
                            &event.modifiers(),
                            event.click_count(),
                            window,
                            cx,
                        )
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            let picked = this.sorter_chosen(cx);
                            let keys = if picked.contains(&key) {
                                picked
                            } else {
                                this.sorter_click(index, &Modifiers::default(), 1, window, cx);
                                vec![key]
                            };
                            let position = event.position;
                            cx.defer_in(window, move |this, window, cx| {
                                this.open_slide_menu(keys, position, window, cx)
                            });
                        }),
                    )
                    .on_drag(dragged, |drag, _, _, cx| {
                        let count = drag.keys().len();
                        cx.new(|_| SorterDragView { count })
                    })
                    .on_drop(cx.listener(move |this, drag: &SorterDrag, window, cx| {
                        this.sorter_drop(drag, index, window, cx)
                    }))
                    .aria_label(label)
                    .test_support()
                    .into_any_element()
            })
            .collect();
        div()
            .id("slide-sorter")
            .key_context(SORTER_CONTEXT)
            .track_focus(&self.view.sorter_focus)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(work)
            .child(
                div()
                    .id("slide-sorter-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.view.sorter_scroll)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_start()
                            .gap(px(SORTER_GAP))
                            .p(px(SORTER_GAP))
                            .children(cells),
                    ),
            )
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width);
                        if (measured.get() - width).abs() > 0.5 {
                            measured.set(width);
                            window.refresh();
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_action(cx.listener(Self::sorter_left))
            .on_action(cx.listener(Self::sorter_right))
            .on_action(cx.listener(Self::sorter_up))
            .on_action(cx.listener(Self::sorter_down))
            .on_action(cx.listener(Self::sorter_extend_left))
            .on_action(cx.listener(Self::sorter_extend_right))
            .on_action(cx.listener(Self::sorter_extend_up))
            .on_action(cx.listener(Self::sorter_extend_down))
            .on_action(cx.listener(Self::sorter_first))
            .on_action(cx.listener(Self::sorter_last))
            .on_action(cx.listener(Self::sorter_open))
            .on_action(cx.listener(Self::sorter_delete))
            .on_action(cx.listener(Self::sorter_select_all))
            .test_support()
            .into_any_element()
    }

    // ----- 备注页 -------------------------------------------------------------

    /// How many pixels a point of 备注页's page takes when it fits the
    /// window.
    fn notes_fitted(&self) -> f32 {
        let area = self.area.get().size;
        let room = (
            (f32::from(area.width) - 2. * SORTER_GAP).max(120.),
            (f32::from(area.height) - 2. * SORTER_GAP).max(160.),
        );
        (room.0 / A4.0).min(room.1 / A4.1)
    }

    /// 备注页's zoom as the status bar shows it, in percent.
    pub(super) fn notes_zoom_shown(&self) -> f32 {
        self.view
            .notes_zoom
            .unwrap_or_else(|| self.notes_fitted() / PX_PER_PT * 100.)
    }

    /// Sets 备注页's zoom; `None` fits the page to the window again.
    pub(super) fn set_notes_zoom(&mut self, percent: Option<f32>, cx: &mut Context<Self>) {
        self.view.notes_zoom = percent.map(|percent| percent.clamp(NOTES_LEAST, NOTES_MOST));
        cx.notify();
    }

    /// 备注页: the slide shown over its notes on an upright A4 page, fitted
    /// to the window until zoomed, the notes typed in place. Page Up and
    /// Page Down, the arrow keys and, while it fits, the wheel go through
    /// the slides.
    pub(super) fn notes_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (work, border, muted) = (theme.muted, theme.border, theme.muted_foreground);
        let fits = self.view.notes_zoom.is_none();
        let per_point = match self.view.notes_zoom {
            Some(percent) => percent / 100. * PX_PER_PT,
            None => self.notes_fitted(),
        };
        let page_size = size(px(A4.0 * per_point), px(A4.1 * per_point));
        let area = self.area.get().size;
        let room = size(
            area.width.max(page_size.width + px(2. * SORTER_GAP)),
            area.height.max(page_size.height + px(2. * SORTER_GAP)),
        );
        let index = self.current;
        let page = (index < self.slide_count()).then(|| {
            let (page, notes) = notes_page_layout(index, slide_points(&self.presentation), A4);
            let (presentation, fonts, pictures) = (
                self.presentation.clone(),
                self.fonts.clone(),
                self.pictures.clone(),
            );
            div()
                .id("notes-page")
                .relative()
                .flex_shrink_0()
                .w(page_size.width)
                .h(page_size.height)
                .border_1()
                .border_color(border)
                .shadow_md()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            paint_print_page(
                                &presentation,
                                &page,
                                bounds,
                                &fonts,
                                &pictures,
                                window,
                                cx,
                            )
                        },
                    )
                    .size_full(),
                )
                .child(
                    div()
                        .id("notes-page-notes")
                        .absolute()
                        .left(px(notes.0 * per_point))
                        .top(px(notes.1 * per_point))
                        .w(px(notes.2 * per_point))
                        .h(px(notes.3 * per_point))
                        .text_size(px(NOTES_SIZE * PX_PER_PT * per_point / PX_PER_PT))
                        .text_color(gpui_kit::black())
                        .child(
                            div()
                                .size_full()
                                .child(gpui_kit::base::Textarea::new(&self.notes.input)),
                        )
                        .test_support(),
                )
                .test_support()
        });
        let shown = cx.entity().downgrade();
        div()
            .id("notes-page-area")
            .key_context(SLIDE_CONTEXT)
            .track_focus(&self.focus)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(work)
            .overflow_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .on_scroll(move |event, _, cx| {
                if fits {
                    let _ = shown.update(cx, |this, cx| this.wheel_pages(event, cx));
                }
            })
            .child(
                div()
                    .w(room.width)
                    .h(room.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(SORTER_GAP))
                    .map(|centre| match page {
                        Some(page) => centre.child(page),
                        None => centre.child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child("演示文稿中没有幻灯片"),
                        ),
                    }),
            )
            .test_support()
            .into_any_element()
    }

    // ----- The ribbon and the status bar ---------------------------------------

    /// 视图's groups: 演示文稿视图, 显示 and 缩放.
    pub(super) fn view_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let mode = self.view.mode;
        let view_button = |id: &'static str,
                           icon: IconName,
                           label: &'static str,
                           tip: &'static str,
                           of: ViewMode| {
            RibbonButton::new(id, icon, label)
                .tooltip(tip)
                .selected(mode == of)
        };
        let views =
            RibbonGroup::new("view-modes", "演示文稿视图")
                .icon(IconName::LayoutPanelLeft)
                .fold_order(3)
                .child(
                    view_button(
                        "view-normal",
                        IconName::LayoutPanelLeft,
                        "普通",
                        "普通：一次编辑一张幻灯片",
                        ViewMode::Normal,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_view(ViewMode::Normal, window, cx)
                    })),
                )
                .child(
                    view_button(
                        "view-sorter",
                        IconName::LayoutGrid,
                        "幻灯片浏览",
                        "幻灯片浏览：看到所有幻灯片，拖动来调整顺序",
                        ViewMode::Sorter,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_view(ViewMode::Sorter, window, cx)
                    })),
                )
                .child(
                    view_button(
                        "view-notes-page",
                        IconName::NotebookText,
                        "备注页",
                        "备注页：像打印出来那样，在幻灯片下面编辑备注",
                        ViewMode::NotesPage,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_view(ViewMode::NotesPage, window, cx)
                    })),
                );
        let normal = mode == ViewMode::Normal;
        let show = RibbonGroup::new("view-show", "显示")
            .icon(IconName::Grid3x3)
            .fold_order(1)
            .child(
                ribbon_rows()
                    .child(
                        neo_ui::Checkbox::new("show-gridlines")
                            .label("网格线")
                            .checked(self.view.gridlines)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.view.gridlines = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        neo_ui::Checkbox::new("show-guides")
                            .label("参考线")
                            .checked(self.view.guides)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.view.guides = *on;
                                this.view.guide_drag = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        neo_ui::Checkbox::new("show-notes-pane")
                            .label("备注")
                            .checked(self.notes.shown)
                            .disabled(!normal)
                            .on_click(cx.listener(|this, _: &bool, window, cx| {
                                this.toggle_notes(window, cx)
                            })),
                    ),
            );
        let small = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .tooltip(tip)
        };
        let zoom = RibbonGroup::new("view-zoom", "缩放")
            .icon(IconName::ZoomIn)
            .fold_order(2)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(
                        small("view-zoom-100", IconName::Percent, "100%", "缩放到 100%").on_click(
                            cx.listener(|this, _, window, cx| {
                                match this.view.mode {
                                    ViewMode::Normal => this.set_zoom(100., cx),
                                    ViewMode::Sorter => this.set_sorter_zoom(100., cx),
                                    ViewMode::NotesPage => this.set_notes_zoom(Some(100.), cx),
                                }
                                window.focus(&this.focus, cx);
                            }),
                        ),
                    ))
                    .child(
                        ribbon_row().child(
                            small(
                                "view-fit",
                                IconName::Maximize,
                                "适应窗口大小",
                                "使幻灯片适应当前窗口",
                            )
                            .disabled(mode == ViewMode::Sorter)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    if this.view.mode == ViewMode::NotesPage {
                                        this.set_notes_zoom(None, cx);
                                    } else {
                                        this.fit_to_window(cx);
                                    }
                                    window.focus(&this.focus, cx);
                                },
                            )),
                        ),
                    ),
            );
        vec![views, show, zoom]
    }

    /// The status bar's 普通 and 幻灯片浏览.
    pub(super) fn view_switches(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let mode = self.view.mode;
        [
            Button::new("status-normal")
                .ghost()
                .small()
                .icon(IconName::LayoutPanelLeft)
                .accessibility_label("普通")
                .tooltip("普通")
                .selected(mode == ViewMode::Normal)
                .on_click(
                    cx.listener(|this, _, window, cx| this.set_view(ViewMode::Normal, window, cx)),
                )
                .into_any_element(),
            Button::new("status-sorter")
                .ghost()
                .small()
                .icon(IconName::LayoutGrid)
                .accessibility_label("幻灯片浏览")
                .tooltip("幻灯片浏览")
                .selected(mode == ViewMode::Sorter)
                .on_click(
                    cx.listener(|this, _, window, cx| this.set_view(ViewMode::Sorter, window, cx)),
                )
                .into_any_element(),
        ]
    }

    /// The view's own actions, on the window.
    pub(super) fn view_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::normal_view))
            .on_action(cx.listener(Self::sorter_view))
            .on_action(cx.listener(Self::notes_page_view))
            .on_action(cx.listener(Self::toggle_gridlines))
            .on_action(cx.listener(Self::toggle_guides))
    }
}

/// 幻灯片浏览's zoom range, in percent.
pub(super) const SORTER_LEAST: f32 = 40.;
pub(super) const SORTER_MOST: f32 = 200.;
/// 备注页's zoom range, in percent.
pub(super) const NOTES_LEAST: f32 = 25.;
pub(super) const NOTES_MOST: f32 = 300.;

pub(super) fn bind_keys(cx: &mut App) {
    let window = Some(super::CONTEXT);
    let sorter = Some(SORTER_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("shift-f9", ToggleGridlines, window),
        KeyBinding::new("alt-f9", ToggleGuides, window),
        KeyBinding::new("left", SorterLeft, sorter),
        KeyBinding::new("right", SorterRight, sorter),
        KeyBinding::new("up", SorterUp, sorter),
        KeyBinding::new("down", SorterDown, sorter),
        KeyBinding::new("shift-left", SorterExtendLeft, sorter),
        KeyBinding::new("shift-right", SorterExtendRight, sorter),
        KeyBinding::new("shift-up", SorterExtendUp, sorter),
        KeyBinding::new("shift-down", SorterExtendDown, sorter),
        KeyBinding::new("home", SorterFirst, sorter),
        KeyBinding::new("end", SorterLast, sorter),
        KeyBinding::new("enter", SorterOpen, sorter),
        KeyBinding::new("delete", SorterDelete, sorter),
        KeyBinding::new("backspace", SorterDelete, sorter),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            SorterSelectAll,
            sorter,
        ),
    ]);
}
