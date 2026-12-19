//! Choosing an installed font for the font a document names.
//!
//! Documents name fonts as their author's system knows them: `宋体` or
//! `SimSun` from Chinese Windows, `Songti SC` from macOS. Each name is tried
//! as written, then through its group of equivalent fonts, then the
//! platform's default, so a document shows in the closest font the system
//! has instead of whatever the text system falls back to.

use gpui_kit::SharedString;
use std::collections::HashMap;

/// Families that stand in for one another, best first. A name in a group is
/// replaced by the first installed member.
const EQUIVALENTS: &[&[&str]] = &[
    &[
        "SimSun",
        "宋体",
        "NSimSun",
        "新宋体",
        "Songti SC",
        "STSong",
        "华文宋体",
        "Noto Serif CJK SC",
        "Source Han Serif SC",
        "思源宋体",
        "AR PL UMing CN",
    ],
    &[
        "SimHei",
        "黑体",
        "Heiti SC",
        "STHeiti",
        "华文黑体",
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "思源黑体",
        "WenQuanYi Zen Hei",
    ],
    &[
        "Microsoft YaHei",
        "微软雅黑",
        "PingFang SC",
        "苹方",
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "WenQuanYi Micro Hei",
    ],
    &[
        "DengXian",
        "等线",
        "Microsoft YaHei",
        "PingFang SC",
        "Noto Sans CJK SC",
        "Source Han Sans SC",
    ],
    &[
        "KaiTi",
        "楷体",
        "KaiTi_GB2312",
        "楷体_GB2312",
        "STKaiti",
        "华文楷体",
        "Kaiti SC",
        "AR PL UKai CN",
    ],
    &[
        "FangSong",
        "仿宋",
        "FangSong_GB2312",
        "仿宋_GB2312",
        "STFangsong",
        "华文仿宋",
    ],
    &[
        "Consolas",
        "Cascadia Mono",
        "Menlo",
        "SF Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Courier New",
    ],
    &[
        "Calibri",
        "Carlito",
        "Helvetica Neue",
        "Arial",
        "Liberation Sans",
    ],
    &[
        "Cambria",
        "Caladea",
        "Georgia",
        "Times New Roman",
        "Liberation Serif",
    ],
    &[
        "Times New Roman",
        "Liberation Serif",
        "Times",
        "Tinos",
        "DejaVu Serif",
    ],
    &[
        "Arial",
        "Liberation Sans",
        "Helvetica",
        "Arimo",
        "DejaVu Sans",
    ],
    &[
        "Courier New",
        "Liberation Mono",
        "Courier",
        "Cousine",
        "DejaVu Sans Mono",
    ],
];

#[cfg(target_os = "windows")]
const LATIN_DEFAULTS: &[&str] = &["DengXian", "Microsoft YaHei", "Segoe UI", "Arial"];
#[cfg(target_os = "windows")]
const EAST_ASIAN_DEFAULTS: &[&str] = &["DengXian", "Microsoft YaHei", "SimSun"];

#[cfg(target_os = "macos")]
const LATIN_DEFAULTS: &[&str] = &["Helvetica Neue", "PingFang SC", "Helvetica"];
#[cfg(target_os = "macos")]
const EAST_ASIAN_DEFAULTS: &[&str] = &["PingFang SC", "Hiragino Sans GB", "Songti SC"];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const LATIN_DEFAULTS: &[&str] = &[
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Noto Sans CJK SC",
];
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const EAST_ASIAN_DEFAULTS: &[&str] = &[
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "WenQuanYi Micro Hei",
    "Noto Serif CJK SC",
    "Droid Sans Fallback",
];

/// The installed font families and the choices made from them.
#[derive(Clone, Debug)]
pub struct FontBook {
    /// Installed family names by their lower-case form.
    installed: HashMap<String, SharedString>,
    latin_default: SharedString,
    east_asian_default: SharedString,
}

impl FontBook {
    /// Builds the book from the names the text system reports.
    pub fn new(installed_names: impl IntoIterator<Item = String>) -> Self {
        let installed: HashMap<String, SharedString> = installed_names
            .into_iter()
            .map(|name| (name.to_lowercase(), SharedString::from(name)))
            .collect();
        let pick = |candidates: &[&str]| {
            candidates
                .iter()
                .find_map(|name| installed.get(&name.to_lowercase()).cloned())
                .unwrap_or_else(|| SharedString::from(candidates[0]))
        };
        let latin_default = pick(LATIN_DEFAULTS);
        let east_asian_default = pick(EAST_ASIAN_DEFAULTS);
        FontBook {
            installed,
            latin_default,
            east_asian_default,
        }
    }

    /// The family to use for Latin text in the requested font.
    pub fn latin(&self, requested: Option<&str>) -> SharedString {
        requested
            .and_then(|name| self.find(name))
            .unwrap_or_else(|| self.latin_default.clone())
    }

    /// The family to use for Chinese, Japanese and Korean text in the
    /// requested font.
    pub fn east_asian(&self, requested: Option<&str>) -> SharedString {
        requested
            .and_then(|name| self.find(name))
            .unwrap_or_else(|| self.east_asian_default.clone())
    }

    fn find(&self, requested: &str) -> Option<SharedString> {
        let requested = requested.trim();
        if let Some(name) = self.installed.get(&requested.to_lowercase()) {
            return Some(name.clone());
        }
        EQUIVALENTS
            .iter()
            .filter(|group| {
                group
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(requested))
            })
            .flat_map(|group| group.iter())
            .find_map(|name| self.installed.get(&name.to_lowercase()).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(names: &[&str]) -> FontBook {
        FontBook::new(names.iter().map(|name| name.to_string()))
    }

    #[test]
    fn installed_names_match_without_case() {
        let fonts = book(&["SimSun", "Arial"]);
        assert_eq!(fonts.latin(Some("arial")).as_ref(), "Arial");
        assert_eq!(fonts.east_asian(Some("SimSun")).as_ref(), "SimSun");
    }

    #[test]
    fn chinese_names_find_their_english_family() {
        let fonts = book(&["SimSun", "Microsoft YaHei"]);
        assert_eq!(fonts.east_asian(Some("宋体")).as_ref(), "SimSun");
        assert_eq!(
            fonts.east_asian(Some("微软雅黑")).as_ref(),
            "Microsoft YaHei"
        );
    }

    #[test]
    fn missing_fonts_use_an_equivalent_or_the_default() {
        let fonts = book(&["Noto Serif CJK SC", "Noto Sans CJK SC", "DejaVu Sans Mono"]);
        assert_eq!(fonts.east_asian(Some("宋体")).as_ref(), "Noto Serif CJK SC");
        assert_eq!(fonts.latin(Some("Consolas")).as_ref(), "DejaVu Sans Mono");
        let fallback = fonts.east_asian(Some("Nonexistent"));
        assert_eq!(fallback, fonts.east_asian(None));
    }
}
