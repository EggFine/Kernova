//! Choosing an installed font for the font a document names.
//!
//! Documents name fonts as their author's system knows them: `宋体` or
//! `SimSun` from Chinese Windows, `Songti SC` from macOS. Each name is tried
//! as written, then through its group of equivalent fonts, then the
//! platform's default, so a document shows in the closest font the system
//! has instead of whatever the text system falls back to.

use gpui_kit::{FontFallbacks, SharedString};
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
        "Songti TC",
        "PMingLiU",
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
        "Microsoft YaHei UI",
        "Microsoft YaHei Light",
    ],
    &[
        "DengXian",
        "等线",
        "Microsoft YaHei",
        "PingFang SC",
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "DengXian Light",
        "WenQuanYi Zen Hei",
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
        "AR PL KaitiM GB",
        "DFKai-SB",
        "BiauKai",
    ],
    &[
        "FangSong",
        "仿宋",
        "FangSong_GB2312",
        "仿宋_GB2312",
        "STFangsong",
        "华文仿宋",
        "FangSong SC",
        "Noto Serif CJK SC",
        "SimSun",
    ],
    &["STZhongsong", "Songti SC", "SimSun", "Noto Serif CJK SC"],
    &["STXihei", "Heiti SC", "SimHei", "Noto Sans CJK SC"],
    &["STXingkai", "STKaiti", "KaiTi", "AR PL UKai CN"],
    &["STXinwei", "STKaiti", "KaiTi", "AR PL UKai CN"],
    &["LiSu", "STLiti", "KaiTi", "Kaiti SC", "AR PL UKai CN"],
    &[
        "YouYuan",
        "Yuanti SC",
        "Microsoft YaHei",
        "Noto Sans CJK SC",
    ],
    &[
        "Microsoft JhengHei",
        "PingFang TC",
        "Noto Sans CJK TC",
        "Microsoft YaHei",
    ],
    &[
        "MingLiU",
        "PMingLiU",
        "Songti TC",
        "Noto Serif CJK TC",
        "SimSun",
    ],
    &[
        "MS Mincho",
        "Yu Mincho",
        "Hiragino Mincho ProN",
        "Noto Serif CJK JP",
    ],
    &[
        "MS Gothic",
        "Yu Gothic",
        "Meiryo",
        "Hiragino Sans",
        "Noto Sans CJK JP",
    ],
    &[
        "Malgun Gothic",
        "Gulim",
        "Apple SD Gothic Neo",
        "Noto Sans CJK KR",
    ],
    &["Batang", "AppleMyungjo", "Noto Serif CJK KR"],
    &[
        "Aptos",
        "Aptos Display",
        "Calibri",
        "Carlito",
        "Arial",
        "Liberation Sans",
    ],
    &[
        "Calibri Light",
        "Calibri",
        "Carlito",
        "Arial",
        "Liberation Sans",
    ],
    &[
        "Cambria Math",
        "Cambria",
        "STIX Two Math",
        "Latin Modern Math",
        "DejaVu Math TeX Gyre",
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
    &[
        "Arial Narrow",
        "Liberation Sans Narrow",
        "DejaVu Sans Condensed",
        "Arial",
        "Liberation Sans",
    ],
    &["Georgia", "Gelasio", "Times New Roman", "Liberation Serif"],
    &[
        "Verdana",
        "Tahoma",
        "DejaVu Sans",
        "Arial",
        "Liberation Sans",
    ],
    &[
        "Segoe UI",
        "Segoe UI Variable",
        "Noto Sans",
        "Arial",
        "Liberation Sans",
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
    "WenQuanYi Zen Hei",
    "Noto Serif CJK SC",
    "Droid Sans Fallback",
    "AR PL UMing CN",
    "AR PL UKai CN",
    "SimSun",
];

/// Chinese fonts by their English family name and their Chinese name, as
/// Chinese Word and WPS show them, the most used first. A system may report
/// either name, depending on its language.
const CHINESE_NAMES: &[(&str, &str)] = &[
    ("SimSun", "宋体"),
    ("SimHei", "黑体"),
    ("Microsoft YaHei", "微软雅黑"),
    ("KaiTi", "楷体"),
    ("FangSong", "仿宋"),
    ("DengXian", "等线"),
    ("NSimSun", "新宋体"),
    ("SimSun-ExtB", "宋体-ExtB"),
    ("Microsoft YaHei UI", "微软雅黑 UI"),
    ("Microsoft YaHei Light", "微软雅黑 Light"),
    ("DengXian Light", "等线 Light"),
    ("KaiTi_GB2312", "楷体_GB2312"),
    ("FangSong_GB2312", "仿宋_GB2312"),
    ("LiSu", "隶书"),
    ("YouYuan", "幼圆"),
    ("STSong", "华文宋体"),
    ("STZhongsong", "华文中宋"),
    ("STHeiti", "华文黑体"),
    ("STXihei", "华文细黑"),
    ("STKaiti", "华文楷体"),
    ("STFangsong", "华文仿宋"),
    ("STXinwei", "华文新魏"),
    ("STLiti", "华文隶书"),
    ("STXingkai", "华文行楷"),
    ("STCaiyun", "华文彩云"),
    ("STHupo", "华文琥珀"),
    ("FZShuTi", "方正舒体"),
    ("FZYaoti", "方正姚体"),
    ("Microsoft JhengHei", "微軟正黑體"),
    ("MingLiU", "細明體"),
    ("PMingLiU", "新細明體"),
    ("DFKai-SB", "標楷體"),
    ("PingFang TC", "苹方-繁"),
    ("Songti TC", "宋体-繁"),
    ("Yuanti SC", "圆体-简"),
    ("PingFang SC", "苹方-简"),
    ("Songti SC", "宋体-简"),
    ("Heiti SC", "黑体-简"),
    ("Kaiti SC", "楷体-简"),
    ("Source Han Sans SC", "思源黑体"),
    ("Source Han Serif SC", "思源宋体"),
    ("WenQuanYi Micro Hei", "文泉驿微米黑"),
    ("WenQuanYi Zen Hei", "文泉驿正黑"),
];

/// The name to show for a font family: its Chinese name if it is a common
/// Chinese font, otherwise the family name itself.
pub fn display_name(family: &str) -> &str {
    CHINESE_NAMES
        .iter()
        .find(|(english, chinese)| english.eq_ignore_ascii_case(family) || *chinese == family)
        .map_or(family, |(_, chinese)| chinese)
}

/// The family's other name in [`CHINESE_NAMES`], if it has one.
pub fn alias(family: &str) -> Option<&'static str> {
    CHINESE_NAMES.iter().find_map(|(english, chinese)| {
        if english.eq_ignore_ascii_case(family) {
            Some(*chinese)
        } else if *chinese == family {
            Some(*english)
        } else {
            None
        }
    })
}

/// Word may store the vertical GDI name or write the GB suffix using a
/// space or hyphen. These spellings do not change the font in the file.
fn family_name(name: &str) -> &str {
    let name = name.trim().trim_start_matches('@').trim();
    for (canonical, stem) in [
        ("KaiTi_GB2312", "KaiTi"),
        ("楷体_GB2312", "楷体"),
        ("FangSong_GB2312", "FangSong"),
        ("仿宋_GB2312", "仿宋"),
    ] {
        if name
            .get(..stem.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(stem))
            && name[stem.len()..]
                .trim_start_matches([' ', '-', '_'])
                .eq_ignore_ascii_case("gb2312")
        {
            return canonical;
        }
    }
    name
}

/// Where a family comes in the font list: common Chinese fonts in the order
/// of [`CHINESE_NAMES`], then other Chinese fonts, then the rest.
fn rank(family: &str) -> usize {
    let known = CHINESE_NAMES
        .iter()
        .position(|(english, chinese)| english.eq_ignore_ascii_case(family) || *chinese == family);
    match known {
        Some(ix) => ix,
        None if is_chinese_family(family) => CHINESE_NAMES.len(),
        None => CHINESE_NAMES.len() + 1,
    }
}

/// Whether a family is a Chinese font. As in Word, choosing one changes the
/// font of both Chinese and Latin text; choosing any other font changes only
/// Latin text.
pub fn is_chinese_family(family: &str) -> bool {
    CHINESE_NAMES
        .iter()
        .any(|(name, chinese)| name.eq_ignore_ascii_case(family) || *chinese == family)
        || family.contains("CJK")
        || family.starts_with("AR PL ")
        || family.starts_with("Source Han ")
        || family.starts_with("Noto Sans SC")
        || family.starts_with("Noto Serif SC")
        || family.chars().any(crate::breaking::is_east_asian)
}

/// The installed font families and the choices made from them.
#[derive(Clone, Debug)]
pub struct FontBook {
    /// Installed family names by their lower-case form.
    installed: HashMap<String, SharedString>,
    latin_default: SharedString,
    east_asian_default: SharedString,
    /// Known sources of extra glyphs, shared across runs. These supplement
    /// the primary family even when that family itself is installed.
    pub(crate) fallbacks: Option<FontFallbacks>,
}

impl FontBook {
    /// Builds the book from the names the text system reports.
    pub fn new(installed_names: impl IntoIterator<Item = String>) -> Self {
        let installed: HashMap<String, SharedString> = installed_names
            .into_iter()
            .filter(|name| !name.trim().is_empty() && !name.starts_with('@'))
            .map(|name| (family_name(&name).to_lowercase(), SharedString::from(name)))
            .collect();
        let lookup = |name: &str| {
            installed
                .get(&name.to_lowercase())
                .or_else(|| alias(name).and_then(|other| installed.get(&other.to_lowercase())))
                .cloned()
        };
        let pick = |candidates: &[&str]| {
            candidates
                .iter()
                .find_map(|name| lookup(name))
                .unwrap_or_else(|| SharedString::from(candidates[0]))
        };
        let latin_default = pick(LATIN_DEFAULTS);
        let east_asian_default = pick(EAST_ASIAN_DEFAULTS);
        let glyphs = [
            "SimSun-ExtB",
            "SimSun-ExtG",
            "MingLiU-ExtB",
            "Microsoft YaHei",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "SimSun",
            "Segoe UI Symbol",
            "Noto Sans Symbols 2",
            "Cambria Math",
            "STIX Two Math",
            "Segoe UI Emoji",
            "Apple Color Emoji",
            "Noto Color Emoji",
        ]
        .into_iter()
        .filter_map(lookup)
        .map(|name| name.to_string())
        .collect::<Vec<_>>();
        let fallbacks = (!glyphs.is_empty()).then(|| FontFallbacks::from_fonts(glyphs));
        FontBook {
            installed,
            latin_default,
            east_asian_default,
            fallbacks,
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

    /// The installed families a person can choose, Chinese fonts first,
    /// each group in order of the name shown.
    pub fn families(&self) -> Vec<SharedString> {
        let mut families: Vec<SharedString> = self
            .installed
            .values()
            // Windows lists each Chinese font a second time as `@Name`, the
            // face for vertical text.
            .filter(|name| !name.starts_with('@') && !name.starts_with('.'))
            .cloned()
            .collect();
        families.sort_by_cached_key(|name| {
            (
                rank(name),
                display_name(name).to_lowercase(),
                name.to_string(),
            )
        });
        families.dedup_by(|a, b| display_name(a) == display_name(b));
        families
    }

    /// Family shown in the ribbon and font dialog. Keep a missing font's
    /// name visible, even when its glyphs have to come from another face.
    pub fn document_family(&self, requested: Option<&str>, east: bool) -> SharedString {
        match requested.map(family_name).filter(|s| !s.is_empty()) {
            Some(name) => self
                .exact(name)
                .unwrap_or_else(|| SharedString::from(name.to_owned())),
            None if east => self.east_asian_default.clone(),
            None => self.latin_default.clone(),
        }
    }

    pub fn substitute(&self, name: &str, east: bool) -> Option<SharedString> {
        if self.exact(family_name(name)).is_some() {
            return None;
        }
        let drawn = if east {
            self.east_asian(Some(name))
        } else {
            self.latin(Some(name))
        };
        (drawn.as_ref() != name).then_some(drawn)
    }

    /// The installed family that stands for `requested`, as [`Self::latin`]
    /// and [`Self::east_asian`] find it, or `None` where they would fall
    /// back to the default.
    pub fn installed(&self, requested: &str) -> Option<SharedString> {
        self.find(requested)
    }

    fn exact(&self, name: &str) -> Option<SharedString> {
        self.installed
            .get(&name.to_lowercase())
            .or_else(|| alias(name).and_then(|s| self.installed.get(&s.to_lowercase())))
            .cloned()
    }

    fn find(&self, requested: &str) -> Option<SharedString> {
        let requested = family_name(requested);
        if let Some(name) = self.exact(requested) {
            return Some(name);
        }
        let other = alias(requested);
        let matches = |name: &str| {
            name.eq_ignore_ascii_case(requested)
                || other.is_some_and(|s| name.eq_ignore_ascii_case(s))
        };
        // A family may also occur as a fallback for a different family.
        // Prefer its own list, e.g. Arial → Liberation Sans, before Calibri.
        let first = EQUIVALENTS.iter().filter(|g| matches(g[0]));
        let others = EQUIVALENTS
            .iter()
            .filter(|g| !matches(g[0]) && g.iter().any(|n| matches(n)));
        first
            .chain(others)
            .flat_map(|g| g.iter())
            .find_map(|name| self.exact(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(names: &[&str]) -> FontBook {
        FontBook::new(names.iter().map(|name| name.to_string()))
    }

    #[test]
    fn glyph_fallbacks_use_only_installed_faces_in_preference_order() {
        let fonts = book(&["Cambria Math", "宋体", "SimSun-ExtB", "Arial"]);
        assert_eq!(
            fonts.fallbacks.as_ref().unwrap().fallback_list(),
            ["SimSun-ExtB", "宋体", "Cambria Math"]
        );
        assert_eq!(fonts.latin(Some("Arial")).as_ref(), "Arial");
        assert!(book(&["Arial"]).fallbacks.is_none());
    }

    #[test]
    fn office_names_fallback_without_changing_the_font_shown() {
        let fonts = book(&[
            "宋体",
            "楷体",
            "Calibri",
            "Liberation Sans",
            "DengXian",
            "等线",
        ]);
        let name = fonts.document_family(Some(" @KaiTi-GB2312 "), true);
        assert_eq!(display_name(&name), "楷体_GB2312");
        assert_eq!(fonts.substitute(&name, true).as_deref(), Some("楷体"));
        assert_eq!(fonts.substitute("SimSun", true), None);
        assert_eq!(fonts.latin(Some("Arial")).as_ref(), "Liberation Sans");
        assert_eq!(fonts.latin(Some("Aptos")).as_ref(), "Calibri");
        assert_eq!(
            fonts
                .families()
                .iter()
                .filter(|f| display_name(f) == "等线")
                .count(),
            1
        );
        assert!(is_chinese_family("AR PL UKai CN"));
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
    fn chinese_fonts_show_their_chinese_names_and_come_first() {
        let fonts = book(&["Arial", "SimSun", "@SimSun", "Microsoft YaHei", "Calibri"]);
        let families = fonts.families();
        let shown: Vec<&str> = families.iter().map(|family| display_name(family)).collect();
        // The vertical @SimSun face is left out.
        assert_eq!(shown, ["宋体", "微软雅黑", "Arial", "Calibri"]);
        assert!(is_chinese_family("SimSun") && is_chinese_family("宋体"));
        assert!(is_chinese_family("Noto Sans CJK SC"));
        assert!(!is_chinese_family("Times New Roman"));
    }

    #[test]
    fn fonts_reported_by_their_chinese_names_are_found_by_either_name() {
        // Chinese Windows may report families by their Chinese names.
        let fonts = book(&["等线", "宋体", "Arial", "仿宋"]);
        assert_eq!(fonts.east_asian(Some("DengXian")).as_ref(), "等线");
        // The Windows default, DengXian, is found by its Chinese name too.
        if cfg!(target_os = "windows") {
            assert_eq!(fonts.east_asian(None).as_ref(), "等线");
        }
        assert_eq!(fonts.east_asian(Some("SimSun")).as_ref(), "宋体");
        assert_eq!(fonts.latin(Some("DengXian")).as_ref(), "等线");
        assert_eq!(fonts.families(), ["宋体", "仿宋", "等线", "Arial"]);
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
