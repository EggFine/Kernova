//! SpreadsheetML's fixed vocabulary: built-in number formats, the indexed
//! colour palette, border styles and namespaces.

use kernova_sheet::{BorderKind, Color};

pub const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
pub const REL_TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Built-in number formats, by id. Ids 14, 22 and 27–36, 50–58 depend on
/// the reader's language; Kernova reads them as Chinese Excel shows them.
pub const BUILTIN_FORMATS: &[(u32, &str)] = &[
    (0, "General"),
    (1, "0"),
    (2, "0.00"),
    (3, "#,##0"),
    (4, "#,##0.00"),
    (5, "\"¥\"#,##0;\"¥\"\\-#,##0"),
    (6, "\"¥\"#,##0;[Red]\"¥\"\\-#,##0"),
    (7, "\"¥\"#,##0.00;\"¥\"\\-#,##0.00"),
    (8, "\"¥\"#,##0.00;[Red]\"¥\"\\-#,##0.00"),
    (9, "0%"),
    (10, "0.00%"),
    (11, "0.00E+00"),
    (12, "# ?/?"),
    (13, "# ??/??"),
    (14, "yyyy/m/d"),
    (15, "d-mmm-yy"),
    (16, "d-mmm"),
    (17, "mmm-yy"),
    (18, "h:mm AM/PM"),
    (19, "h:mm:ss AM/PM"),
    (20, "h:mm"),
    (21, "h:mm:ss"),
    (22, "yyyy/m/d h:mm"),
    (27, "yyyy\"年\"m\"月\""),
    (28, "m\"月\"d\"日\""),
    (29, "m\"月\"d\"日\""),
    (30, "m-d-yy"),
    (31, "yyyy\"年\"m\"月\"d\"日\""),
    (32, "h\"时\"mm\"分\""),
    (33, "h\"时\"mm\"分\"ss\"秒\""),
    (34, "上午/下午h\"时\"mm\"分\""),
    (35, "上午/下午h\"时\"mm\"分\"ss\"秒\""),
    (36, "yyyy\"年\"m\"月\""),
    (37, "#,##0 ;(#,##0)"),
    (38, "#,##0 ;[Red](#,##0)"),
    (39, "#,##0.00;(#,##0.00)"),
    (40, "#,##0.00;[Red](#,##0.00)"),
    (45, "mm:ss"),
    (46, "[h]:mm:ss"),
    (47, "mmss.0"),
    (48, "##0.0E+0"),
    (49, "@"),
    (50, "yyyy\"年\"m\"月\""),
    (51, "m\"月\"d\"日\""),
    (52, "yyyy\"年\"m\"月\""),
    (53, "m\"月\"d\"日\""),
    (54, "m\"月\"d\"日\""),
    (55, "上午/下午h\"时\"mm\"分\""),
    (56, "上午/下午h\"时\"mm\"分\"ss\"秒\""),
    (57, "yyyy\"年\"m\"月\""),
    (58, "m\"月\"d\"日\""),
];

/// Built-in ids that mean the same in every language, which export may
/// use for a format instead of writing it out.
pub const PORTABLE_FORMATS: &[u32] = &[
    1, 2, 3, 4, 9, 10, 11, 12, 13, 18, 19, 20, 21, 37, 38, 39, 40, 45, 46, 47, 48, 49,
];

pub fn builtin_format(id: u32) -> Option<&'static str> {
    BUILTIN_FORMATS
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, code)| *code)
}

/// The legacy palette that `indexed` colours name.
const PALETTE: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000,
    0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC,
    0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF,
    0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
    0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];

/// An indexed colour; 64 is the system foreground (black) and 65 the
/// system background (white).
pub fn indexed_color(index: u32) -> Option<Color> {
    let rgb = match index {
        0..=63 => PALETTE[index as usize],
        64 => 0x000000,
        65 => 0xFFFFFF,
        _ => return None,
    };
    Some(Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}

/// The default Office theme's colours, in SpreadsheetML's theme order:
/// lt1, dk1, lt2, dk2, accent1–6, hlink, folHlink.
pub const DEFAULT_THEME: [Color; 12] = [
    Color::rgb(0xFF, 0xFF, 0xFF),
    Color::rgb(0x00, 0x00, 0x00),
    Color::rgb(0xE7, 0xE6, 0xE6),
    Color::rgb(0x44, 0x54, 0x6A),
    Color::rgb(0x44, 0x72, 0xC4),
    Color::rgb(0xED, 0x7D, 0x31),
    Color::rgb(0xA5, 0xA5, 0xA5),
    Color::rgb(0xFF, 0xC0, 0x00),
    Color::rgb(0x5B, 0x9B, 0xD5),
    Color::rgb(0x70, 0xAD, 0x47),
    Color::rgb(0x05, 0x63, 0xC1),
    Color::rgb(0x95, 0x4F, 0x72),
];

pub fn border_kind(style: &str) -> Option<BorderKind> {
    Some(match style {
        "thin" | "hair" => BorderKind::Thin,
        "medium" => BorderKind::Medium,
        "thick" => BorderKind::Thick,
        "dashed" | "mediumDashed" | "dashDot" | "mediumDashDot" | "dashDotDot"
        | "mediumDashDotDot" | "slantDashDot" => BorderKind::Dashed,
        "dotted" => BorderKind::Dotted,
        "double" => BorderKind::Double,
        _ => return None,
    })
}

pub fn border_style_name(kind: BorderKind) -> &'static str {
    match kind {
        BorderKind::Thin => "thin",
        BorderKind::Medium => "medium",
        BorderKind::Thick => "thick",
        BorderKind::Dashed => "dashed",
        BorderKind::Dotted => "dotted",
        BorderKind::Double => "double",
    }
}
