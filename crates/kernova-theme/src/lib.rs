//! Themes: the twelve colours and two pairs of fonts a file is made with,
//! and the colours and fonts that follow them.
//!
//! Documents, workbooks, presentations and the drawings in them all colour
//! with [`Color`]: a fixed one, or one of the theme's, perhaps lighter,
//! darker or see-through. It is described as Office Open XML describes it, so
//! that nothing is lost between the two.
//!
//! A colour of the theme also has what it looks like in the theme in use, in
//! its `r`, `g` and `b`, so whoever draws or measures need not know of
//! themes. The models see to it: a colour that goes into one, or that is in
//! one when its theme changes, is [resolved](Color::resolved) against its
//! theme. What a colour looks like is therefore no part of what it is: it is
//! not saved, and two colours of the same slot are equal.

mod color;
mod theme;

pub use color::{Color, Share, ThemeColor, ThemeSlot};
pub use theme::{DEFAULT_THEME_NAME, FontPair, Palette, Theme, ThemeColors, ThemeFonts};
