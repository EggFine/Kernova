//! The small pictures of the kinds of charts in menus and dialogs: drawn by
//! the same code as the charts, in the file's own colours, and kept.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_chart::ChartKind;
use kernova_drawing::{Color, ThemeColors};
use kernova_editor::chart_view;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// A picture's size at the usual size of text, in pixels.
const WIDTH: f32 = 56.0;
const HEIGHT: f32 = 40.0;

/// What a picture was made for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    kind: ChartKind,
    colors: [Color; 8],
    /// Dots to a pixel, in hundredths.
    dots: u32,
}

/// The pictures made so far.
#[derive(Clone, Default)]
pub(crate) struct ChartTiles(Rc<RefCell<HashMap<Key, Option<Arc<RenderImage>>>>>);

fn color(of: Hsla) -> Color {
    let of = Rgba::from(of);
    let part = |part: f32| (part * 255.0).round() as u8;
    Color::rgb(part(of.r), part(of.g), part(of.b))
}

impl ChartTiles {
    /// The picture of a kind in a theme's colours, on the menus of the
    /// window as it looks now.
    pub(super) fn tile(
        &self,
        kind: ChartKind,
        colors: &ThemeColors,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        self.sized(kind, colors, 1.0, window, cx)
    }

    /// The same picture half as large, for a list.
    pub(super) fn small(
        &self,
        kind: ChartKind,
        colors: &ThemeColors,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        self.sized(kind, colors, 0.5, window, cx)
    }

    fn sized(
        &self,
        kind: ChartKind,
        colors: &ThemeColors,
        times: f32,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (ink, surface) = (color(theme.foreground), color(theme.popover));
        let [a, b, c, d, e, f] = colors.accents;
        let dots = window.scale_factor();
        let key = Key {
            kind,
            colors: [ink, surface, a, b, c, d, e, f],
            dots: (dots * 100.0).round() as u32,
        };
        let made = self.0.borrow().get(&key).cloned();
        let picture = made.unwrap_or_else(|| {
            let palette = chart_view::tile_palette(colors, ink, surface);
            // In points a little smaller, so that lines are not too thin.
            let size = (WIDTH * 0.75, HEIGHT * 0.75);
            let picture = chart_view::chart_tile(kind, &palette, size, dots / 0.75);
            self.0.borrow_mut().insert(key, picture.clone());
            picture
        });
        div()
            .w(px(WIDTH * times))
            .h(px(HEIGHT * times))
            .flex_none()
            .children(picture.map(|picture| img(picture).size_full()))
    }
}
