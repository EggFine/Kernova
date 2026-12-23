//! Editor actions and their default key bindings, following Word where it
//! has one.

use gpui_kit::{App, KeyBinding, actions};

actions!(
    kernova_editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        MoveWordLeft,
        MoveWordRight,
        MoveLineStart,
        MoveLineEnd,
        MoveDocumentStart,
        MoveDocumentEnd,
        PageUp,
        PageDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectLineStart,
        SelectLineEnd,
        SelectDocumentStart,
        SelectDocumentEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        Newline,
        LineBreak,
        InsertPageBreak,
        Tab,
        Outdent,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        ToggleBold,
        ToggleItalic,
        ToggleUnderline,
        ToggleStrikethrough,
        StyleNormal,
        StyleHeading1,
        StyleHeading2,
        StyleHeading3,
        ToggleBulletList,
        ToggleNumberedList,
        AlignLeft,
        AlignCenter,
        AlignRight,
        AlignJustify,
        IncreaseIndent,
        DecreaseIndent,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        EndPageTextEdit,
        ToggleSuperscript,
        ToggleSubscript,
        ResetCharacterFormatting,
        ResetParagraphFormatting,
        GrowFont,
        ShrinkFont,
        GrowFontOnePoint,
        ShrinkFontOnePoint,
        ChangeCase,
        CopyFormat,
        PasteFormat,
        CancelFormatPainter,
        PasteTextOnly,
        ToggleFormattingMarks,
        SpaceSingle,
        SpaceDouble,
        SpaceOneAndHalf,
        HangingIndent,
        UnhangIndent,
        MoveParagraphsUp,
        MoveParagraphsDown,
    ]
);

/// The key context the editor's bindings apply in.
pub const CONTEXT: &str = "KernovaEditor";

/// The key context the editor has besides while a header or footer is being
/// edited on the page.
pub const PAGE_TEXT_CONTEXT: &str = "KernovaPageText";

/// Registers the editor's key bindings.
pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    let mac = cfg!(target_os = "macos");
    // Key names differ by platform; pick the macOS or the Windows/Linux one.
    let key = |mac_key: &'static str, other: &'static str| if mac { mac_key } else { other };

    let bindings = vec![
        KeyBinding::new("left", MoveLeft, context),
        KeyBinding::new("right", MoveRight, context),
        KeyBinding::new("up", MoveUp, context),
        KeyBinding::new("down", MoveDown, context),
        KeyBinding::new(key("alt-left", "ctrl-left"), MoveWordLeft, context),
        KeyBinding::new(key("alt-right", "ctrl-right"), MoveWordRight, context),
        KeyBinding::new(key("cmd-left", "home"), MoveLineStart, context),
        KeyBinding::new(key("cmd-right", "end"), MoveLineEnd, context),
        KeyBinding::new(key("cmd-up", "ctrl-home"), MoveDocumentStart, context),
        KeyBinding::new(key("cmd-down", "ctrl-end"), MoveDocumentEnd, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new(
            key("alt-shift-left", "ctrl-shift-left"),
            SelectWordLeft,
            context,
        ),
        KeyBinding::new(
            key("alt-shift-right", "ctrl-shift-right"),
            SelectWordRight,
            context,
        ),
        KeyBinding::new(
            key("cmd-shift-left", "shift-home"),
            SelectLineStart,
            context,
        ),
        KeyBinding::new(key("cmd-shift-right", "shift-end"), SelectLineEnd, context),
        KeyBinding::new(
            key("cmd-shift-up", "ctrl-shift-home"),
            SelectDocumentStart,
            context,
        ),
        KeyBinding::new(
            key("cmd-shift-down", "ctrl-shift-end"),
            SelectDocumentEnd,
            context,
        ),
        KeyBinding::new("shift-pageup", SelectPageUp, context),
        KeyBinding::new("shift-pagedown", SelectPageDown, context),
        KeyBinding::new(key("cmd-a", "ctrl-a"), SelectAll, context),
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("shift-backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new(
            key("alt-backspace", "ctrl-backspace"),
            DeleteWordLeft,
            context,
        ),
        KeyBinding::new(key("alt-delete", "ctrl-delete"), DeleteWordRight, context),
        KeyBinding::new(
            key("ctrl-shift-up", "alt-shift-up"),
            MoveParagraphsUp,
            context,
        ),
        KeyBinding::new(
            key("ctrl-shift-down", "alt-shift-down"),
            MoveParagraphsDown,
            context,
        ),
        KeyBinding::new("enter", Newline, context),
        KeyBinding::new("shift-enter", LineBreak, context),
        KeyBinding::new(key("cmd-enter", "ctrl-enter"), InsertPageBreak, context),
        KeyBinding::new("tab", Tab, context),
        KeyBinding::new("shift-tab", Outdent, context),
        KeyBinding::new(key("cmd-c", "ctrl-c"), Copy, context),
        KeyBinding::new(key("cmd-x", "ctrl-x"), Cut, context),
        KeyBinding::new(key("cmd-v", "ctrl-v"), Paste, context),
        KeyBinding::new(key("cmd-z", "ctrl-z"), Undo, context),
        KeyBinding::new(key("cmd-y", "ctrl-y"), Redo, context),
        KeyBinding::new(key("cmd-b", "ctrl-b"), ToggleBold, context),
        KeyBinding::new(key("cmd-i", "ctrl-i"), ToggleItalic, context),
        KeyBinding::new(key("cmd-u", "ctrl-u"), ToggleUnderline, context),
        KeyBinding::new(
            key("cmd-shift-x", "ctrl-shift-x"),
            ToggleStrikethrough,
            context,
        ),
        KeyBinding::new(key("cmd-shift-n", "ctrl-shift-n"), StyleNormal, context),
        KeyBinding::new(key("cmd-alt-1", "ctrl-alt-1"), StyleHeading1, context),
        KeyBinding::new(key("cmd-alt-2", "ctrl-alt-2"), StyleHeading2, context),
        KeyBinding::new(key("cmd-alt-3", "ctrl-alt-3"), StyleHeading3, context),
        KeyBinding::new(
            key("cmd-shift-l", "ctrl-shift-l"),
            ToggleBulletList,
            context,
        ),
        KeyBinding::new(key("cmd-l", "ctrl-l"), AlignLeft, context),
        KeyBinding::new(key("cmd-e", "ctrl-e"), AlignCenter, context),
        KeyBinding::new(key("cmd-r", "ctrl-r"), AlignRight, context),
        KeyBinding::new(key("cmd-j", "ctrl-j"), AlignJustify, context),
        KeyBinding::new(key("cmd-m", "ctrl-m"), IncreaseIndent, context),
        KeyBinding::new(key("cmd-shift-m", "ctrl-shift-m"), DecreaseIndent, context),
        // As the local Word has them: Ctrl+=, Ctrl+- and Ctrl+0 zoom.
        KeyBinding::new(key("cmd-=", "ctrl-="), ZoomIn, context),
        KeyBinding::new(key("cmd--", "ctrl--"), ZoomOut, context),
        KeyBinding::new(key("cmd-0", "ctrl-0"), ZoomReset, context),
        // Windows reports Shift with = as +, with - as _, with . and , as
        // > and <, and with 8 as *.
        KeyBinding::new(key("cmd-shift-=", "ctrl-+"), ToggleSuperscript, context),
        KeyBinding::new(key("cmd-shift--", "ctrl-_"), ToggleSubscript, context),
        KeyBinding::new(key("cmd-shift-.", "ctrl->"), GrowFont, context),
        KeyBinding::new(key("cmd-shift-,", "ctrl-<"), ShrinkFont, context),
        KeyBinding::new(key("cmd-]", "ctrl-]"), GrowFontOnePoint, context),
        KeyBinding::new(key("cmd-[", "ctrl-["), ShrinkFontOnePoint, context),
        KeyBinding::new(
            key("ctrl-space", "ctrl-space"),
            ResetCharacterFormatting,
            context,
        ),
        KeyBinding::new(
            key("cmd-alt-q", "ctrl-q"),
            ResetParagraphFormatting,
            context,
        ),
        KeyBinding::new("shift-f3", ChangeCase, context),
        KeyBinding::new(key("cmd-alt-c", "ctrl-alt-c"), CopyFormat, context),
        KeyBinding::new(key("cmd-alt-v", "ctrl-alt-v"), PasteFormat, context),
        // The format painter is put down first, then a header left.
        KeyBinding::new("escape", EndPageTextEdit, Some(PAGE_TEXT_CONTEXT)),
        KeyBinding::new("escape", CancelFormatPainter, context),
        KeyBinding::new(
            key("cmd-alt-shift-v", "ctrl-shift-v"),
            PasteTextOnly,
            context,
        ),
        KeyBinding::new(key("cmd-shift-8", "ctrl-*"), ToggleFormattingMarks, context),
        KeyBinding::new(key("cmd-1", "ctrl-1"), SpaceSingle, context),
        KeyBinding::new(key("cmd-2", "ctrl-2"), SpaceDouble, context),
        KeyBinding::new(key("cmd-5", "ctrl-5"), SpaceOneAndHalf, context),
        KeyBinding::new(key("cmd-t", "ctrl-t"), HangingIndent, context),
        KeyBinding::new(key("cmd-shift-t", "ctrl-shift-t"), UnhangIndent, context),
    ];
    let mut bindings = bindings;
    if mac {
        // Redo is Cmd+Shift+Z on macOS; on Windows Word has Ctrl+Shift+Z
        // clear the character formatting, as Ctrl+Space does.
        bindings.push(KeyBinding::new("cmd-shift-z", Redo, context));
    } else {
        bindings.push(KeyBinding::new(
            "ctrl-shift-z",
            ResetCharacterFormatting,
            context,
        ));
    }
    cx.bind_keys(bindings);
}
