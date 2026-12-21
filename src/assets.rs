//! The window's assets: GPUI Kit's default icons, plus the Lucide icons the
//! toolbar, the find bar and the title bar use.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    EditingIcons,
    [
        Bold,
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
        Table,
        TableProperties,
        Printer,
        ListIndentIncrease,
        ListIndentDecrease,
        ListChevronsUpDown,
        Link,
        // neo-ui's title bar: close, and restore from maximized.
        X,
        Copy,
    ]
);

/// The assets Kernova registers with the application.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match EditingIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(EditingIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
