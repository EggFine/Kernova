//! 设计's 主题 and 变体: Kernova's own themes to pick from, each drawn as a
//! small slide in its colours and fonts, and 颜色 and 字体, which take only
//! a theme's colours or only its fonts. A theme goes to every slide: what
//! was coloured in the old theme's colours, or set in its fonts, takes the
//! new theme's, and slides without a background of their own show the new
//! theme's.

use super::PresentationWindow;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_slides::{Color, Fill, FontPair, Gradient, Theme, ThemeColors, ThemeFonts};
use neo_ui::DropdownMenu as _;
use neo_ui::MenuItem;
use neo_ui::ribbon::{RibbonButton, RibbonGallery, RibbonGalleryItem, RibbonGroup};

fn hex(hex: &str) -> Color {
    Color::from_hex(hex).unwrap_or(Color::BLACK)
}

/// A theme's colours from their hex codes: the two darks and lights, six
/// accents and the two link colours.
fn colors(dark: [&str; 2], light: [&str; 2], accents: [&str; 6], links: [&str; 2]) -> ThemeColors {
    ThemeColors {
        dark1: hex(dark[0]),
        light1: hex(light[0]),
        dark2: hex(dark[1]),
        light2: hex(light[1]),
        accents: accents.map(hex),
        link: hex(links[0]),
        followed_link: hex(links[1]),
    }
}

fn fonts(heading: (&str, &str), body: (&str, &str)) -> ThemeFonts {
    ThemeFonts {
        heading: FontPair::new(heading.0, heading.1),
        body: FontPair::new(body.0, body.1),
    }
}

/// Kernova's themes, with the names 主题 shows them by. The first is the
/// one presentations start with.
///
/// The first three accents of each are dark enough that the theme's light
/// text reads better on them than its dark text, as in Office's own themes,
/// so a shape or a table's header row filled with one takes light text. A
/// pale yellow or orange among them stays as it is and takes dark text.
pub(super) fn gallery() -> Vec<(&'static str, Theme)> {
    let theme = |name: &str, colors, fonts, dark, background| Theme {
        name: name.to_owned(),
        colors,
        fonts,
        dark,
        background,
    };
    vec![
        ("默认", Theme::default()),
        (
            "海洋",
            theme(
                "Kernova 海洋",
                colors(
                    ["1B2A3A", "1F4E79"],
                    ["FFFFFF", "E3EEF7"],
                    ["1F77B4", "F4A259", "BC4B51", "0C8D9A", "089079", "5B8E7D"],
                    ["1F77B4", "7F5A83"],
                ),
                fonts(("Arial", "微软雅黑"), ("Arial", "微软雅黑")),
                false,
                Some(Gradient::linear(hex("FFFFFF"), hex("E3EEF7"), 90.0).into()),
            ),
        ),
        (
            "森林",
            theme(
                "Kernova 森林",
                colors(
                    ["1E2B1E", "2E4A2E"],
                    ["FFFFFF", "EEF3E6"],
                    ["4E7D3A", "D9A441", "46778E", "74873C", "7A5C3E", "C26D3A"],
                    ["3E7C7A", "7A5C3E"],
                ),
                fonts(("Georgia", "宋体"), ("Calibri", "等线")),
                false,
                Some(hex("F7F9F2").into()),
            ),
        ),
        (
            "日落",
            theme(
                "Kernova 日落",
                colors(
                    ["3B1F1F", "5A2A27"],
                    ["FFFFFF", "FDF0E6"],
                    ["DD5027", "F3A712", "8E6C88", "669BBC", "6C884B", "D95D39"],
                    ["669BBC", "8E6C88"],
                ),
                fonts(("Cambria", "宋体"), ("Calibri", "等线")),
                false,
                Some(Gradient::linear(hex("FFF6EC"), hex("FFE1C7"), 45.0).into()),
            ),
        ),
        (
            "薰衣草",
            theme(
                "Kernova 薰衣草",
                colors(
                    ["2D2440", "4B3F72"],
                    ["FFFFFF", "F1EDF8"],
                    ["7B61FF", "C36085", "F2C14E", "5DA9E9", "6CC5A0", "9A6FB5"],
                    ["5DA9E9", "B084CC"],
                ),
                fonts(("Segoe UI", "微软雅黑"), ("Segoe UI", "微软雅黑")),
                false,
                Some(hex("FAF8FD").into()),
            ),
        ),
        (
            "暖沙",
            theme(
                "Kernova 暖沙",
                colors(
                    ["3E3428", "6B5B45"],
                    ["FFFFFF", "F3ECE0"],
                    ["B47A47", "DDA15E", "7F5539", "8C6E54", "BC6C25", "606C38"],
                    ["BC6C25", "7F5539"],
                ),
                fonts(("Georgia", "楷体"), ("Calibri", "等线")),
                false,
                Some(hex("F7F1E8").into()),
            ),
        ),
        (
            "石墨",
            theme(
                "Kernova 石墨",
                colors(
                    ["20232A", "3A3F4B"],
                    ["F2F2F2", "D9DCE1"],
                    ["0282AF", "FFB74D", "438848", "D06061", "FFD54F", "A756B4"],
                    ["80D8FF", "CE93D8"],
                ),
                fonts(("Segoe UI", "微软雅黑"), ("Segoe UI", "微软雅黑")),
                true,
                None,
            ),
        ),
        (
            "夜空",
            theme(
                "Kernova 夜空",
                colors(
                    ["0B1026", "1B2450"],
                    ["EEF2FF", "C7D2FE"],
                    ["007BA8", "FBBF24", "C9494A", "01BF87", "C14389", "7E60CB"],
                    ["7DD3FC", "C4B5FD"],
                ),
                fonts(("Segoe UI", "微软雅黑"), ("Segoe UI", "微软雅黑")),
                true,
                Some(Gradient::linear(hex("0B1026"), hex("1B2450"), 90.0).into()),
            ),
        ),
    ]
}

/// A colour for the screen.
fn hsla(color: Color) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: 1.0,
    }
    .into()
}

/// A theme drawn as a small slide: its background, "Aa" in its heading
/// colour and a bar of each of its first four accents.
fn preview(theme: &Theme) -> AnyElement {
    let background = theme.slide_background();
    let base = div()
        .relative()
        .flex_none()
        .w(px(60.))
        .h(px(34.))
        .rounded_sm()
        .overflow_hidden()
        .border_1()
        .border_color(hsla(Color::rgb(0xBF, 0xBF, 0xBF)));
    let base = match &background {
        Fill::Gradient(gradient) => {
            let (first, last) = (
                gradient.stops.first().map_or(Color::BLACK, |s| s.color),
                gradient.stops.last().map_or(Color::BLACK, |s| s.color),
            );
            base.bg(linear_gradient(
                (gradient.angle().unwrap_or(0.0) + 90.0).rem_euclid(360.0),
                linear_color_stop(hsla(first), 0.0),
                linear_color_stop(hsla(last), 1.0),
            ))
        }
        other => {
            let paper = theme.background_color();
            base.bg(hsla(other.ground(paper, &theme.palette()).unwrap_or(paper)))
        }
    };
    let bars = theme
        .colors
        .accents
        .iter()
        .take(4)
        .map(|accent| div().w(px(8.)).h(px(4.)).bg(hsla(*accent)));
    base.child(
        div()
            .absolute()
            .left(px(5.))
            .top(px(3.))
            .text_size(px(13.))
            .font_family(SharedString::from(theme.fonts.heading.latin.clone()))
            .text_color(hsla(theme.text_color()))
            .child("Aa"),
    )
    .child(
        div()
            .absolute()
            .left(px(5.))
            .bottom(px(4.))
            .flex()
            .flex_row()
            .gap(px(2.))
            .children(bars),
    )
    .into_any_element()
}

/// A swatch row for 颜色's menu: the theme's accents side by side.
fn colour_row(theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .gap(px(1.))
        .children(
            [theme.colors.dark1, theme.colors.light2]
                .into_iter()
                .chain(theme.colors.accents)
                .map(|color| {
                    div()
                        .w(px(12.))
                        .h(px(12.))
                        .border_1()
                        .border_color(hsla(Color::rgb(0xBF, 0xBF, 0xBF)))
                        .bg(hsla(color))
                }),
        )
        .into_any_element()
}

/// The gallery's tile for a theme that is none of Kernova's own.
const CURRENT: &str = "current";

impl PresentationWindow {
    /// 主题 and 变体.
    pub(super) fn theme_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let current = self.presentation.theme().clone();
        let themes = gallery();
        let own = themes
            .iter()
            .position(|(_, theme)| theme.name == current.name);
        // The theme in use comes first, as PowerPoint shows it, so that it
        // is always in sight; one that is none of these, as from a file,
        // shows as 此演示文稿.
        let mut order: Vec<usize> = own.into_iter().collect();
        order.extend((0..themes.len()).filter(|at| Some(*at) != own));
        let mut items: Vec<RibbonGalleryItem> = Vec::new();
        if own.is_none() {
            let theme = current.clone();
            items.push(
                RibbonGalleryItem::new(CURRENT, "此演示文稿").preview(move |_, _| preview(&theme)),
            );
        }
        items.extend(order.into_iter().map(|at| {
            let (label, theme) = &themes[at];
            let theme = theme.clone();
            RibbonGalleryItem::new(format!("{at}"), *label).preview(move |_, _| preview(&theme))
        }));
        let selected = Some(own.map_or(CURRENT.to_owned(), |at| format!("{at}")));
        let shown = cx.entity().downgrade();
        let picker = RibbonGallery::new("design-themes", "主题")
            .items(items)
            .selected(selected)
            .visible(5)
            .on_select(move |id, window, cx| {
                let Some(theme) = id
                    .parse::<usize>()
                    .ok()
                    .and_then(|at| gallery().into_iter().nth(at))
                    .map(|(_, theme)| theme)
                else {
                    return;
                };
                let _ = shown.update(cx, |this, cx| this.apply_theme(theme, window, cx));
            });
        let shown = cx.entity().downgrade();
        let colours_now = current.colors.clone();
        let colours = RibbonButton::new("theme-colours", IconName::Palette, "颜色")
            .caret()
            .tooltip("颜色：只换主题的颜色，字体不变")
            .dropdown_menu(move |menu, _, _| {
                gallery().into_iter().fold(menu, |menu, (label, theme)| {
                    let shown = shown.clone();
                    let checked = theme.colors == colours_now;
                    let row = theme.clone();
                    menu.item(
                        MenuItem::element(move |_, _| {
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(colour_row(&row))
                                .child(label)
                        })
                        .accessibility_label(label)
                        .checked(checked)
                        .on_click(move |_, window, cx| {
                            let _ = shown.update(cx, |this, cx| {
                                let mut next = this.presentation.theme().clone();
                                next.colors = theme.colors.clone();
                                next.dark = theme.dark;
                                next.background = theme.background.clone();
                                this.apply_theme(next, window, cx)
                            });
                        }),
                    )
                })
            });
        let shown = cx.entity().downgrade();
        let fonts_now = current.fonts.clone();
        let fonts = RibbonButton::new("theme-fonts", IconName::Type, "字体")
            .caret()
            .tooltip("字体：只换标题和正文的字体，颜色不变")
            .dropdown_menu(move |menu, _, _| {
                let mut seen: Vec<ThemeFonts> = Vec::new();
                gallery().into_iter().fold(menu, |menu, (_, theme)| {
                    if seen.contains(&theme.fonts) {
                        return menu;
                    }
                    seen.push(theme.fonts.clone());
                    let shown = shown.clone();
                    let label = format!(
                        "{} / {}",
                        theme.fonts.heading.east_asian, theme.fonts.body.east_asian
                    );
                    let description =
                        format!("{} / {}", theme.fonts.heading.latin, theme.fonts.body.latin);
                    menu.item(
                        MenuItem::new(label)
                            .description(description)
                            .checked(theme.fonts == fonts_now)
                            .on_click(move |_, window, cx| {
                                let _ = shown.update(cx, |this, cx| {
                                    let mut next = this.presentation.theme().clone();
                                    next.fonts = theme.fonts.clone();
                                    this.apply_theme(next, window, cx)
                                });
                            }),
                    )
                })
            });
        let page = self
            .presentation
            .slides()
            .get(self.current)
            .map(|s| (s.id, s.layout_master));
        let target = cx.entity().downgrade();
        let master = RibbonButton::new("layout-master", IconName::PanelTop, "版式母版")
            .caret()
            .tooltip("沿用当前页的背景、占位符位置和外观。同步到已有幻灯片后可撤销。")
            .disabled(page.is_none())
            .dropdown_menu(move |menu, _, _| {
                let Some((id, active)) = page else {
                    return menu;
                };
                [
                    ("将此页设为同版式新页的母版", true, false),
                    ("设为母版并同步到同版式页面", true, true),
                    ("取消此页的母版身份", false, false),
                ]
                .into_iter()
                .fold(menu, |menu, (label, enabled, apply)| {
                    let target = target.clone();
                    menu.item(
                        MenuItem::new(label)
                            .checked(enabled && !apply && active)
                            .disabled(!enabled && !active)
                            .on_click(move |_, window, cx| {
                                let _ = target.update(cx, |this, cx| {
                                    this.try_edit(window, cx, move |tx| {
                                        tx.layout_master(id, enabled, apply)
                                    })
                                });
                            }),
                    )
                })
            });
        vec![
            RibbonGroup::new("design-theme-gallery", "主题")
                .icon(IconName::Palette)
                .fold_order(2)
                .child(picker),
            RibbonGroup::new("design-variants", "变体")
                .icon(IconName::Palette)
                .fold_order(3)
                .child(colours)
                .child(fonts),
            RibbonGroup::new("master", "母版")
                .icon(IconName::PanelTop)
                .child(master),
        ]
    }

    /// Changes the theme of every slide, in one step to undo.
    pub(super) fn apply_theme(
        &mut self,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.try_edit(window, cx, move |tx| tx.apply_theme(theme));
    }
}

#[cfg(test)]
mod tests {
    use super::gallery;
    use kernova_slides::Color;

    fn contrast(a: Color, b: Color) -> f64 {
        let linear = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let luminance =
            |c: Color| 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn light_text_reads_best_on_the_first_three_accents() {
        // The pale yellows and oranges, which take dark text.
        let pale = [
            ("海洋", 1),
            ("森林", 1),
            ("日落", 1),
            ("薰衣草", 2),
            ("暖沙", 1),
            ("石墨", 1),
            ("夜空", 1),
        ];
        for (name, theme) in gallery().into_iter().skip(1) {
            let colors = &theme.colors;
            for (at, accent) in colors.accents.iter().take(3).enumerate() {
                let light = contrast(*accent, colors.light1);
                let dark = contrast(*accent, colors.dark1);
                if pale.contains(&(name, at)) {
                    assert!(dark > light, "{name} {at}");
                } else {
                    assert!(light > dark && light >= 3.0, "{name} {at}: {light:.2}");
                }
            }
        }
    }

    /// A colour in Oklab, as someone with `vision` sees it: normal, or with
    /// no red or no green cones (Machado, Oliveira and Fernandes, 2009).
    fn seen(color: Color, vision: usize) -> [f64; 3] {
        const VISIONS: [[[f64; 3]; 3]; 3] = [
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            [
                [0.152286, 1.052583, -0.204868],
                [0.114503, 0.786281, 0.099216],
                [-0.003882, -0.048116, 1.051998],
            ],
            [
                [0.367322, 0.860646, -0.227968],
                [0.280085, 0.672501, 0.047413],
                [-0.011820, 0.042940, 0.968881],
            ],
        ];
        let linear = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let rgb = [linear(color.r), linear(color.g), linear(color.b)];
        let m = VISIONS[vision];
        let [r, g, b] =
            m.map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0.0, 1.0));
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        [
            0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
        ]
    }

    #[test]
    fn the_first_three_accents_stay_apart_for_colour_blind_eyes_too() {
        // Office's own theme is the measure: its blue, orange and grey are
        // 0.13 apart at the closest.
        for (name, theme) in gallery() {
            let accents = &theme.colors.accents[..3];
            for vision in 0..3 {
                for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                    let (x, y) = (seen(accents[a], vision), seen(accents[b], vision));
                    let apart = (0..3).map(|i| (x[i] - y[i]).powi(2)).sum::<f64>().sqrt();
                    assert!(
                        apart >= 0.12,
                        "{name}: {a} and {b} for vision {vision}: {apart:.3}"
                    );
                }
            }
        }
    }
}
