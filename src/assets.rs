//! The window's assets: GPUI Kit's default icons, plus the Lucide icons the
//! ribbon, the find bar, the title bar and the status bar use.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    EditingIcons,
    [
        Bold,
        ArrowDown,
        ArrowDownLeft,
        ArrowDownRight,
        ArrowRight,
        ArrowUp,
        ArrowUpLeft,
        ArrowUpRight,
        // Markdown writing tools and view switcher.
        Heading,
        FileCode,
        Columns2,
        Quote,
        Code,
        CodeXml,
        // 图表.
        ChartGantt,
        ChartCandlestick,
        ChartColumn,
        ChartColumnBig,
        ChartColumnIncreasing,
        ChartLine,
        ChartNoAxesCombined,
        ChartPie,
        ChartScatter,
        LayoutDashboard,
        Ellipsis,
        LineStyle,
        // 切换's effects and 计时.
        Ban,
        Blend,
        ArrowRightToLine,
        SquareSplitHorizontal,
        PanelRightOpen,
        PanelLeftClose,
        Zap,
        Timer,
        CopyCheck,
        SlidersHorizontal,
        MoveRight,
        PenLine,
        Italic,
        Underline,
        Strikethrough,
        Baseline,
        Highlighter,
        List,
        ListOrdered,
        TextAlignStart,
        TextAlignCenter,
        TextAlignEnd,
        TextAlignJustify,
        Undo2,
        Redo2,
        CaseSensitive,
        WholeWord,
        Replace,
        ReplaceAll,
        ChevronUp,
        ChevronDown,
        ImagePlus,
        Crop,
        Table,
        TableProperties,
        Printer,
        ListIndentIncrease,
        ListIndentDecrease,
        ListChevronsUpDown,
        Link,
        // neo-ui's settings pages: 纯黑 on 外观, 去反馈 and the others on 关于.
        MoonStar,
        MessageSquareText,
        // 审阅's comments.
        MessageSquarePlus,
        MessageSquareX,
        MessageSquare,
        Check,
        // And its tracked changes.
        FilePenLine,
        FileCheck,
        FileX,
        ListChecks,
        X,
        FileArchive,
        FileUp,
        Globe,
        RotateCcw,
        // The AI assistant, its keys, and showing one as it is typed.
        Sparkles,
        SquarePen,
        Pencil,
        KeyRound,
        Plug,
        // The card that asks before a tool from outside is used.
        ShieldAlert,
        Eye,
        EyeOff,
        // 幻灯片放映's 从头开始 and 从当前幻灯片开始.
        Play,
        MonitorPlay,
        // The title bar's quick commands.
        Save,
        // The ribbon: its tabs' commands, the icons its groups fold into,
        // and its own fold, pin, launcher and arrows.
        Clipboard,
        ClipboardPaste,
        Scissors,
        Type,
        Pilcrow,
        Palette,
        Search,
        SquareDashedMousePointer,
        ChevronDown,
        ChevronUp,
        Pin,
        PinOff,
        SquareArrowOutDownRight,
        LayoutGrid,
        FilePlus,
        SeparatorHorizontal,
        Image,
        PanelTop,
        PanelBottom,
        Hash,
        Proportions,
        RectangleVertical,
        File,
        FileText,
        ZoomIn,
        Ratio,
        MoveHorizontal,
        Rows3,
        Grid2x2X,
        BetweenHorizontalStart,
        BetweenHorizontalEnd,
        BetweenVerticalStart,
        BetweenVerticalEnd,
        TableCellsMerge,
        TableCellsSplit,
        Grid3x3,
        // 开始's own: the format painter, font size, case, clearing,
        // superscript and subscript.
        Paintbrush,
        AArrowUp,
        AArrowDown,
        RemoveFormatting,
        Subscript,
        Superscript,
        // The status bar's zoom.
        Minus,
        Plus,
        // neo-ui's title bar: close, and restore from maximized.
        X,
        Copy,
        // 文件's backstage: back, and its commands.
        ArrowLeft,
        FolderOpen,
        SaveAll,
        FileOutput,
        FileX,
        // The workbook window's mark and 新建's blank workbook.
        FileSpreadsheet,
        Presentation,
        Maximize,
        SquarePlus,
        LayoutTemplate,
        RotateCcw,
        CopyPlus,
        Trash,
        EyeOff,
        StickyNote,
        // The workbook's 开始: alignment, wrapping, fill, borders, number
        // formats and clearing.
        AlignVerticalJustifyStart,
        AlignVerticalJustifyCenter,
        AlignVerticalJustifyEnd,
        TextWrap,
        PaintBucket,
        Grid2x2,
        Coins,
        Percent,
        DecimalsArrowLeft,
        DecimalsArrowRight,
        Eraser,
        // 填充.
        ArrowDownToLine,
        // 页面布局's 纸张方向.
        RectangleVertical,
        // 视图's 冻结窗格 and 缩放到选定区域.
        Snowflake,
        Maximize2,
        // 数据's 排序和筛选.
        ArrowDownAZ,
        ArrowDownZA,
        ArrowUpDown,
        Funnel,
        FunnelX,
        ListFilter,
        // 公式's 插入函数, 自动求和 and 显示公式.
        SquareFunction,
        Sigma,
        Eye,
        // 公式's 计算.
        Calculator,
        Sheet,
        // 公式's 定义的名称.
        Tag,
        BookOpen,
        // The presentation's 排列: order, alignment and turning.
        Layers,
        BringToFront,
        SendToBack,
        AlignStartVertical,
        AlignCenterVertical,
        AlignEndVertical,
        AlignStartHorizontal,
        AlignCenterHorizontal,
        AlignEndHorizontal,
        AlignHorizontalDistributeCenter,
        AlignVerticalDistributeCenter,
        RotateCw,
        FlipVertical2,
        FlipHorizontal2,
        // The presentation's 插入.
        Shapes,
        SquareDashedText,
        Calendar,
        // The presentation's 视图.
        LayoutPanelLeft,
        NotebookText,
        // 页眉和页脚's 总页数, 本节页数 and 链接到前一节.
        Files,
        FileStack,
        Link2,
    ]
);

const APP_ICON: &str = "icons/kernova.svg";

/// Use a full-colour image so the title bar keeps the gradients of the app icon.
pub fn app_icon() -> gpui_kit::Img {
    gpui_kit::img(APP_ICON)
}

/// Kernova's own icons, for what Lucide has no icon for.
const OWN_ICONS: [(&str, &[u8]); 2] = [
    (APP_ICON, include_bytes!("../assets/kernova.svg")),
    (
        LINE_WEIGHT,
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round"><path d="M4 4.5h16" stroke-width="1"/><path d="M4 10.5h16" stroke-width="2.5"/><path d="M4 18h16" stroke-width="4.5"/></svg>"#,
    ),
];

/// 粗细: three lines, thin to thick.
pub const LINE_WEIGHT: &str = "icons/kernova/line-weight.svg";

/// The assets Kernova registers with the application.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = OWN_ICONS.iter().find(|(own, _)| *own == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        match EditingIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(EditingIcons.list(path)?);
        paths.extend(
            OWN_ICONS
                .iter()
                .map(|(own, _)| *own)
                .filter(|own| own.starts_with(path))
                .map(SharedString::from),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    /// Puts together the icons that the sources in a folder name.
    fn named(folder: &Path, found: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                named(&path, found);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                found.extend(source.split("IconName::").skip(1).filter_map(|rest| {
                    let name = rest.split(|c: char| !c.is_ascii_alphanumeric()).next()?;
                    name.starts_with(|c: char| c.is_ascii_uppercase())
                        .then(|| name.to_owned())
                }));
            }
        }
    }

    /// One that is left out of the list above shows as nothing at all.
    #[test]
    fn every_icon_named_is_there() {
        let mut wanted = BTreeSet::new();
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        named(&sources, &mut wanted);
        assert!(wanted.len() > 50, "{wanted:?}");
        // icons/grid-2x2.svg is Grid2x2.
        let there: BTreeSet<String> = Assets
            .list("")
            .unwrap()
            .iter()
            .filter_map(|path| path.strip_suffix(".svg")?.rsplit('/').next())
            .map(|name| {
                let words = name.split('-');
                let word = |word: &str| {
                    let (first, rest) = word.split_at(word.len().min(1));
                    first.to_uppercase() + rest
                };
                words.map(word).collect()
            })
            .collect();
        let missing: Vec<&String> = wanted.difference(&there).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
