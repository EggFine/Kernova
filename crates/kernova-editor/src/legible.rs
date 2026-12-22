//! Colours that can be read on what they are shown on.

use gpui_kit::{Hsla, Rgba};

/// The least contrast text is read at, WCAG's AA.
const LEAST: f32 = 4.5;

/// How bright a colour is to the eye, from 0 to 1, as WCAG counts it.
fn luminance(color: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = color.into();
    let linear = |part: f32| match part <= 0.04045 {
        true => part / 12.92,
        false => ((part + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG's contrast between two colours, from 1 to 21.
pub fn contrast(one: Hsla, other: Hsla) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// `color`, a style's or a font's, as it can be read on `ground`: itself if
/// it can, else lighter on a dark ground and darker on a light one, in its
/// own hue and only as far as it takes.
///
/// Such a colour is made for white paper. Previews in the ribbon and in
/// menus show it on the window's surface, which may be nearly black, and a
/// dark blue would be all but invisible there. The document keeps its own.
pub fn legible(color: Hsla, ground: Hsla) -> Hsla {
    if contrast(color, ground) >= LEAST {
        return color;
    }
    // Whichever of black and white stands out more is where to go.
    let end = match luminance(ground) < 0.18 {
        true => 1.,
        false => 0.,
    };
    let at = |share: f32| Hsla {
        l: color.l + (end - color.l) * share,
        a: 1.,
        ..color
    };
    // The nearest that will do: contrast only grows on the way.
    let (mut low, mut high) = (0., 1.);
    for _ in 0..12 {
        let middle = (low + high) / 2.;
        match contrast(at(middle), ground) >= LEAST {
            true => high = middle,
            false => low = middle,
        }
    }
    at(high)
}

/// What to write in on `ground`: `ink` if it can be read there, else white,
/// or else black.
pub fn ink_on(ground: Hsla, ink: Hsla) -> Hsla {
    [ink, gpui_kit::white()]
        .into_iter()
        .find(|ink| contrast(*ink, ground) >= LEAST)
        .unwrap_or(gpui_kit::black())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    #[test]
    fn colours_are_shown_so_that_they_can_be_read() {
        let (night, paper) = (Hsla::from(rgb(0x081213)), Hsla::from(rgb(0xF6FCFC)));
        // Word's title and headings, a link, and the standard colours.
        let colors = [
            0x17365D, 0x365F91, 0x4F81BD, 0x0563C1, 0xC00000, 0xFFFF00, 0x92D050, 0x00B0F0,
            0x002060, 0x7030A0, 0xD9D9D9, 0x000000, 0xFFFFFF,
        ];
        for color in colors {
            let color = Hsla::from(rgb(color));
            for ground in [night, paper] {
                let shown = legible(color, ground);
                let reached = contrast(shown, ground);
                assert!(reached >= LEAST, "{color:?} on {ground:?}: {reached}");
                match contrast(color, ground) >= LEAST {
                    true => assert_eq!(shown, color),
                    // No further than it takes, and in the same hue.
                    false => assert!(reached < LEAST + 0.1 && shown.h == color.h),
                }
            }
        }
    }

    #[test]
    fn a_dark_blue_stays_blue_on_the_night() {
        let title = legible(rgb(0x17365D).into(), rgb(0x081213).into());
        let Rgba { r, g, b, .. } = title.into();
        assert!(b > g && g > r, "{title:?}");
    }

    #[test]
    fn a_tag_in_the_accent_can_be_read() {
        // The accents of the light and the dark look, on paper.
        for accent in [0x00808A, 0x22D3D3, 0x3B82F6, 0xF59E0B] {
            let tag = legible(rgb(accent).into(), gpui_kit::white());
            for ink in [0xFFFFFF, 0x04201F] {
                let ink = ink_on(tag, rgb(ink).into());
                assert!(contrast(ink, tag) >= LEAST, "{accent:x}");
            }
        }
    }
}
