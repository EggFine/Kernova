//! The galleries' pictures, kept while they look the same, for every
//! window.

use super::LooksTheme;
use gpui_kit::{App, Global, RenderImage};
use kernova_drawing::Bitmap;
use kernova_editor::style_preview;
use kernova_slides::{Color, Effects, Fill, Outline, PictureLook};
use std::collections::HashMap;
use std::sync::Arc;

/// Two dots to the point, so that the pictures are sharp on any screen.
const SCALE: f32 = 2.0;

#[derive(Default)]
pub(super) struct Previews {
    kept: HashMap<u64, Arc<RenderImage>>,
}

impl Global for Previews {}

impl Previews {
    /// The picture for `look`, made by `make` the first time.
    fn get(
        look: &impl std::fmt::Debug,
        cx: &mut App,
        make: impl FnOnce() -> Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        let key = style_preview::look_key(look);
        let previews = cx.default_global::<Previews>();
        if let Some(image) = previews.kept.get(&key) {
            return Some(image.clone());
        }
        let image = make()?;
        // A theme or a colour changed: what was kept is for the old one.
        if previews.kept.len() > 600 {
            previews.kept.clear();
        }
        previews.kept.insert(key, image.clone());
        Some(image)
    }

    /// A square of `fill`, `size` points large.
    pub(super) fn fill(
        fill: &Fill,
        theme: &LooksTheme,
        size: (f32, f32),
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let palette = theme.palette;
        Self::get(&("fill", fill, &palette, size), cx, || {
            style_preview::fill_image(fill, &palette, size, SCALE)
        })
    }

    /// A rectangle in the theme's first accent with `effects`, on the
    /// page's colour.
    pub(super) fn effect(
        effects: &Effects,
        theme: &LooksTheme,
        size: (f32, f32),
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let (palette, page) = (theme.palette, theme.page);
        let fill = Color::theme(kernova_slides::ThemeSlot::Accent1);
        Self::get(&("effect", effects, &palette, page, size), cx, || {
            style_preview::effect_image(fill, effects, &palette, page, size, SCALE)
        })
    }

    /// A picture looking as `look` says, on the page's colour.
    pub(super) fn picture(
        sample: &Arc<Bitmap>,
        look: &PictureLook,
        theme: &LooksTheme,
        size: (f32, f32),
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let (palette, page) = (theme.palette, theme.page);
        let shown = ("picture", sample.id(), look, &palette, page, size);
        Self::get(&shown, cx, || {
            style_preview::picture_image(sample, look, &palette, page, size, SCALE)
        })
    }

    /// A line across the page's colour.
    pub(super) fn line(
        outline: &Outline,
        theme: &LooksTheme,
        size: (f32, f32),
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let (palette, page) = (theme.palette, theme.page);
        Self::get(&("line", outline, &palette, page, size), cx, || {
            style_preview::line_image(outline, &palette, page, size, SCALE)
        })
    }
}
