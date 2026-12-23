//! What can be done to a picture's colours, as PowerPoint's 图片格式 has
//! it: 校正 (亮度 and 对比度), 颜色 (重新着色) and 透明度. Each tile is the
//! picture itself, looking as picking the tile makes it.
//!
//! Its line and its effects are a shape's: [`LineMenu`](super::LineMenu)
//! and [`EffectsMenu`](super::EffectsMenu).

use super::previews::Previews;
use super::{Change, LooksTheme, OnChange, numbered};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_drawing::Bitmap;
use kernova_editor::slide_view::SlidePictures;
use kernova_slides::{
    Color, ImageId, PictureColors, PictureLook, Recolor, Share, ThemeColor, ThemeSlot,
};
use neo_ui::Button;
use std::rc::Rc;
use std::sync::Arc;

/// How large a tile's picture is, in points.
const TILE: (f32, f32) = (52.0, 40.0);

/// The steps 亮度 and 对比度 are offered in.
const TONES: [f32; 5] = [-0.4, -0.2, 0.0, 0.2, 0.4];

/// 透明度's steps, from a picture nothing shows through.
const CLEAR: [f32; 7] = [0.0, 0.15, 0.3, 0.5, 0.65, 0.8, 0.95];

const ACCENTS: [ThemeSlot; 6] = [
    ThemeSlot::Accent1,
    ThemeSlot::Accent2,
    ThemeSlot::Accent3,
    ThemeSlot::Accent4,
    ThemeSlot::Accent5,
    ThemeSlot::Accent6,
];

/// Which of 图片格式's menus one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PicturePage {
    /// 校正.
    Corrections,
    /// 颜色.
    Colour,
    /// 透明度.
    Transparency,
}

/// 重设图片: the picture as it was put in, uncropped by its form, with no
/// line, no effects and its own colours.
pub(crate) fn reset_picture(look: &mut PictureLook) {
    *look = PictureLook::default();
}

/// A picture in the shades from one colour to another.
fn duotone(dark: Color, light: Color) -> Option<Recolor> {
    Some(Recolor::Duotone { dark, light })
}

/// 重新着色's first row: its name, and what the picture is recoloured with.
/// 冲蚀 is no recolouring but a brightness and a contrast.
fn modes() -> Vec<(String, PictureColors)> {
    let with = |recolor| PictureColors {
        recolor,
        ..PictureColors::default()
    };
    let sepia = Color::rgb(0xEC, 0xDB, 0xC4);
    let mut modes = vec![
        ("不重新着色".to_owned(), PictureColors::default()),
        ("灰度".to_owned(), with(Some(Recolor::Grayscale))),
        ("褐色".to_owned(), with(duotone(Color::BLACK, sepia))),
        ("冲蚀".to_owned(), PictureColors::WASHOUT),
    ];
    modes.extend([0.25, 0.5, 0.75].map(|threshold| {
        let name = format!("黑白：{}%", threshold * 100.0);
        (name, with(Some(Recolor::BlackAndWhite { threshold })))
    }));
    modes
}

/// 深色变体 and 浅色变体: from black to an accent, and from an accent to
/// white, as PowerPoint mixes them.
fn variants(light: bool) -> Vec<(String, PictureColors)> {
    let accents = ACCENTS.into_iter().enumerate();
    accents
        .map(|(at, slot)| {
            let (name, recolor) = match light {
                false => {
                    let accent = Color::theme(ThemeColor {
                        tint: Share::of(0.45),
                        sat_mod: Share::of(4.0),
                        ..slot.into()
                    });
                    ("深色", duotone(Color::BLACK, accent))
                }
                true => {
                    let accent = Color::theme(ThemeColor {
                        shade: Share::of(0.45),
                        sat_mod: Share::of(1.35),
                        ..slot.into()
                    });
                    ("浅色", duotone(accent, Color::WHITE))
                }
            };
            let colors = PictureColors {
                recolor,
                ..PictureColors::default()
            };
            (format!("着色 {}，{name}", at + 1), colors)
        })
        .collect()
}

/// Whether two pictures' colours are changed alike.
fn alike(a: &PictureColors, b: &PictureColors) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 0.005;
    near(a.brightness, b.brightness) && near(a.contrast, b.contrast) && a.recolor == b.recolor
}

/// Whether a picture is washed out, as 冲蚀 makes it.
fn is_washed(colors: &PictureColors) -> bool {
    let washed = PictureColors {
        recolor: colors.recolor,
        ..PictureColors::WASHOUT
    };
    alike(colors, &washed)
}

/// A percentage, with a sign unless it is none.
fn signed(share: f32) -> String {
    let percent = (share * 100.0).round() as i32;
    match percent {
        0 => "0%".to_owned(),
        _ => format!("{percent:+}%"),
    }
}

/// One of 图片格式's menus, for the picture `look` is the look of.
#[derive(IntoElement)]
pub(crate) struct PictureMenu {
    id: SharedString,
    page: PicturePage,
    look: PictureLook,
    /// The file's pictures, and which of them it is.
    of: (Rc<SlidePictures>, ImageId),
    theme: LooksTheme,
    on_change: Option<OnChange<PictureLook>>,
}

/// A tile: its name, whether it is what there is now, how the picture
/// looks on it, and what picking it does.
struct Tile {
    name: String,
    chosen: bool,
    shown: PictureLook,
    edit: Rc<dyn Fn(&mut PictureLook)>,
}

impl PictureMenu {
    /// The menu for a picture of the file whose pictures `of` has first.
    pub(crate) fn new(
        id: impl Into<SharedString>,
        page: PicturePage,
        look: PictureLook,
        of: (Rc<SlidePictures>, ImageId),
        theme: LooksTheme,
    ) -> Self {
        PictureMenu {
            id: id.into(),
            page,
            look,
            of,
            theme,
            on_change: None,
        }
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<PictureLook>) -> Self {
        self.on_change = Some(on_change);
        self
    }

    /// The menu's galleries: a heading, how many tiles are in a row, and
    /// the tiles.
    fn galleries(&self) -> Vec<(&'static str, u16, Vec<Tile>)> {
        let now = &self.look;
        // The tile shows the picture's colours alone, not its line.
        let plain = |colors: PictureColors, alpha: f32| PictureLook {
            colors,
            alpha,
            ..PictureLook::default()
        };
        match self.page {
            PicturePage::Corrections => {
                let tile = |contrast: f32, brightness: f32| {
                    let colors = PictureColors {
                        brightness,
                        contrast,
                        ..now.colors
                    };
                    let name = format!("亮度 {}，对比度 {}", signed(brightness), signed(contrast));
                    Tile {
                        name,
                        chosen: alike(&now.colors, &colors),
                        shown: plain(colors, 1.0),
                        edit: Rc::new(move |look| {
                            look.colors.brightness = brightness;
                            look.colors.contrast = contrast;
                        }),
                    }
                };
                let rows = TONES.into_iter();
                let tiles = rows.flat_map(|contrast| TONES.map(|bright| tile(contrast, bright)));
                vec![("亮度和对比度", 5, tiles.collect())]
            }
            PicturePage::Colour => {
                // A picture made lighter or darker stays so, but 冲蚀 is
                // itself a brightness and a contrast.
                let recoloured =
                    move |own: PictureColors, picked: PictureColors| match is_washed(&own)
                        || is_washed(&picked)
                    {
                        true => picked,
                        false => PictureColors {
                            recolor: picked.recolor,
                            ..own
                        },
                    };
                let tile = |(name, picked): (String, PictureColors)| {
                    let colors = recoloured(now.colors, picked);
                    Tile {
                        name,
                        chosen: alike(&now.colors, &colors),
                        shown: plain(colors, 1.0),
                        edit: Rc::new(move |look| {
                            look.colors = recoloured(look.colors, picked);
                        }),
                    }
                };
                vec![
                    ("重新着色", 7, modes().into_iter().map(tile).collect()),
                    (
                        "深色变体",
                        7,
                        variants(false).into_iter().map(tile).collect(),
                    ),
                    (
                        "浅色变体",
                        7,
                        variants(true).into_iter().map(tile).collect(),
                    ),
                ]
            }
            PicturePage::Transparency => {
                let tiles = CLEAR.into_iter().map(|clear| {
                    let alpha = 1.0 - clear;
                    Tile {
                        name: format!("透明度：{}%", (clear * 100.0).round()),
                        chosen: (now.alpha - alpha).abs() < 0.005,
                        shown: plain(now.colors, alpha),
                        edit: Rc::new(move |look| look.alpha = alpha),
                    }
                });
                vec![("透明度", 7, tiles.collect())]
            }
        }
    }

    /// `sample` is the picture made small, once it is decoded.
    fn tile(&self, at: usize, tile: Tile, sample: Option<&Arc<Bitmap>>, cx: &mut App) -> Button {
        let picture =
            sample.and_then(|sample| Previews::picture(sample, &tile.shown, &self.theme, TILE, cx));
        let look = cx.theme();
        let edge = if tile.chosen {
            look.primary
        } else {
            look.border
        };
        let on_change = self.on_change.clone();
        let (name, edit) = (SharedString::from(tile.name), tile.edit);
        let empty = sample.is_none().then(|| div().w(px(TILE.0)).h(px(TILE.1)));
        Button::new(numbered(&self.id, "picture", at))
            .ghost()
            .xsmall()
            .p_0p5()
            // A button is lower than the picture by itself.
            .h(px(TILE.1 + 6.0))
            .tooltip(name.clone())
            .accessibility_label(name)
            .selected(tile.chosen)
            .border_1()
            .border_color(edge)
            .children(picture.map(|picture| img(picture).w(px(TILE.0)).h(px(TILE.1))))
            .children(empty)
            .on_click(move |_, window, cx| {
                if let Some(on_change) = &on_change {
                    let edit = edit.clone();
                    on_change(Change::new(move |look| edit(look), true), window, cx);
                }
            })
    }
}

impl RenderOnce for PictureMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (pictures, image) = &self.of;
        let sample = pictures.sample(*image, window, cx);
        let muted = cx.theme().muted_foreground;
        let mut at = 0;
        let mut sections = Vec::new();
        for (heading, columns, tiles) in self.galleries() {
            let mut buttons = Vec::new();
            for tile in tiles {
                buttons.push(self.tile(at, tile, sample.as_ref(), cx));
                at += 1;
            }
            sections.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(heading))
                    .child(div().grid().grid_cols(columns).gap_1().children(buttons)),
            );
        }
        div()
            .id(super::part(&self.id, "picture-panel"))
            .flex()
            .flex_col()
            .gap_2()
            .children(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::{Color, LooksTheme, PictureColors, PictureLook, Recolor, Tile};
    use super::{ImageId, PictureMenu, PicturePage, reset_picture};

    fn menu(page: PicturePage, look: &PictureLook) -> Vec<Tile> {
        let theme = LooksTheme {
            palette: kernova_slides::Palette::default(),
            dark: false,
            page: Color::WHITE,
        };
        let of = (Default::default(), ImageId(1));
        let menu = PictureMenu::new("test", page, look.clone(), of, theme);
        let galleries = menu.galleries().into_iter();
        galleries.flat_map(|(_, _, tiles)| tiles).collect()
    }

    #[test]
    fn every_tile_is_the_one_chosen_once_it_is_picked() {
        use PicturePage::*;
        for (page, count) in [(Corrections, 25), (Colour, 19), (Transparency, 7)] {
            let tiles = menu(page, &PictureLook::default());
            assert_eq!(tiles.len(), count, "{page:?}");
            for (at, tile) in tiles.iter().enumerate() {
                let mut look = PictureLook::default();
                (tile.edit)(&mut look);
                let after = menu(page, &look);
                let chosen: Vec<usize> = (0..count).filter(|at| after[*at].chosen).collect();
                assert_eq!(chosen, [at], "{page:?}: {}", tile.name);
            }
        }
    }

    #[test]
    fn colours_and_corrections_leave_the_rest_of_the_look() {
        let mut look = PictureLook {
            outline: Some(super::super::line::default_line()),
            ..PictureLook::default()
        };
        look.colors.brightness = 0.2;
        (menu(PicturePage::Colour, &look)[1].edit)(&mut look);
        assert_eq!(look.colors.recolor, Some(Recolor::Grayscale));
        assert_eq!(look.colors.brightness, 0.2);
        let tiles = menu(PicturePage::Corrections, &look);
        assert_eq!(tiles[0].name, "亮度 -40%，对比度 -40%");
        (tiles[0].edit)(&mut look);
        assert_eq!(look.colors.recolor, Some(Recolor::Grayscale));
        assert_eq!((look.colors.brightness, look.colors.contrast), (-0.4, -0.4));
        // 冲蚀 is a brightness itself, and goes with the next one picked.
        (menu(PicturePage::Colour, &look)[3].edit)(&mut look);
        assert_eq!(look.colors, PictureColors::WASHOUT);
        (menu(PicturePage::Colour, &look)[0].edit)(&mut look);
        assert!(look.colors.is_none());
        (menu(PicturePage::Transparency, &look)[3].edit)(&mut look);
        assert_eq!(look.alpha, 0.5);
        assert!(look.outline.is_some());
        reset_picture(&mut look);
        assert!(look.is_plain());
    }
}
