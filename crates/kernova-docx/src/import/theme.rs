//! Reading the fonts of the document's theme, which `w:rFonts` can name
//! instead of a typeface: `w:asciiTheme="minorHAnsi"` is the theme's body
//! font for Latin text.

use crate::xml::Element;

/// The major (heading) and minor (body) fonts of a theme's font scheme.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ThemeFonts {
    major: ScriptFonts,
    minor: ScriptFonts,
}

/// The typefaces of one of a theme's fonts.
#[derive(Clone, Debug, Default, PartialEq)]
struct ScriptFonts {
    latin: Option<String>,
    east_asia: Option<String>,
}

impl ThemeFonts {
    /// The fonts of an `a:theme` part.
    pub fn parse(root: &Element) -> Self {
        let scheme = root
            .child("a:themeElements")
            .and_then(|elements| elements.child("a:fontScheme"));
        let fonts = |name: &str| {
            scheme
                .and_then(|scheme| scheme.child(name))
                .map(ScriptFonts::parse)
                .unwrap_or_default()
        };
        ThemeFonts {
            major: fonts("a:majorFont"),
            minor: fonts("a:minorFont"),
        }
    }

    /// The typeface a theme font such as `minorHAnsi` or `majorEastAsia`
    /// stands for, if the theme gives one.
    pub fn typeface(&self, theme_font: &str) -> Option<&str> {
        let theme_font = theme_font.trim();
        let (fonts, script) = if let Some(script) = theme_font.strip_prefix("major") {
            (&self.major, script)
        } else {
            (&self.minor, theme_font.strip_prefix("minor")?)
        };
        match script {
            "Ascii" | "HAnsi" => fonts.latin.as_deref(),
            "EastAsia" => fonts.east_asia.as_deref(),
            _ => None,
        }
    }
}

impl ScriptFonts {
    fn parse(font: &Element) -> Self {
        let typeface = |element: Option<&Element>| {
            element
                .and_then(|element| element.attr("typeface"))
                .map(str::trim)
                .filter(|typeface| !typeface.is_empty())
                .map(str::to_owned)
        };
        // Office themes leave `a:ea` empty and give the East Asian font per
        // script; Kernova's text is Simplified Chinese.
        let hans = font
            .children_named("a:font")
            .find(|font| font.attr("script").map(str::trim) == Some("Hans"));
        ScriptFonts {
            latin: typeface(font.child("a:latin")),
            east_asia: typeface(font.child("a:ea")).or_else(|| typeface(hans)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn office_theme_fonts() {
        let theme = parse(
            r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:font script="Jpan" typeface="游ゴシック Light"/><a:font script="Hans" typeface="等线 Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface="宋体"/><a:font script="Hans" typeface="等线"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#
                .as_bytes(),
        )
        .unwrap();
        let fonts = ThemeFonts::parse(&theme);
        assert_eq!(fonts.typeface("majorHAnsi"), Some("Calibri Light"));
        assert_eq!(fonts.typeface("majorAscii"), Some("Calibri Light"));
        assert_eq!(fonts.typeface("majorEastAsia"), Some("等线 Light"));
        assert_eq!(fonts.typeface("minorHAnsi"), Some("Calibri"));
        // A typeface in `a:ea` wins over the one for the script.
        assert_eq!(fonts.typeface("minorEastAsia"), Some("宋体"));
        assert_eq!(fonts.typeface("minorBidi"), None);
        assert_eq!(fonts.typeface("bogus"), None);
        assert_eq!(ThemeFonts::default().typeface("minorHAnsi"), None);
    }
}
