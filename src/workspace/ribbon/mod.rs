//! The ribbon, as Word's: 文件, 开始, 插入, 布局 and 视图, and 表布局 while
//! the cursor is in a table, each tab's commands in Word's groups. Ctrl+F1
//! or a double-click on a tab folds it to the tabs alone. The tabs' names
//! and groups are the ones the local Chinese Word shows.

mod home;
mod insert;
mod layout;
mod table;
mod view;

#[cfg(test)]
mod tests;

pub(super) use home::{
    FontChoice, FormatControls, SizeChoice, TEXT_COLORS, font_choices, size_choices, size_label,
};

use super::{NewDocument, OpenDocument, SaveDocument, SaveDocumentAs, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use kernova_editor::Editor;
use neo_ui::Button;
use neo_ui::ribbon::{Ribbon, RibbonButton, RibbonGroup, RibbonTab};

actions!(kernova, [ToggleRibbon]);

/// The ribbon's tabs, in Word's order. 文件 is not one: it opens a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RibbonTabId {
    Home,
    Insert,
    Layout,
    View,
    /// Word's 表布局, shown while the cursor is in a table.
    TableLayout,
}

impl RibbonTabId {
    const ALL: [RibbonTabId; 5] = [
        RibbonTabId::Home,
        RibbonTabId::Insert,
        RibbonTabId::Layout,
        RibbonTabId::View,
        RibbonTabId::TableLayout,
    ];

    fn id(self) -> &'static str {
        match self {
            RibbonTabId::Home => "home",
            RibbonTabId::Insert => "insert",
            RibbonTabId::Layout => "layout",
            RibbonTabId::View => "view",
            RibbonTabId::TableLayout => "table-layout",
        }
    }

    fn label(self) -> &'static str {
        match self {
            RibbonTabId::Home => "开始",
            RibbonTabId::Insert => "插入",
            RibbonTabId::Layout => "布局",
            RibbonTabId::View => "视图",
            RibbonTabId::TableLayout => "表布局",
        }
    }

    fn from_id(id: &str) -> Option<RibbonTabId> {
        RibbonTabId::ALL.into_iter().find(|tab| tab.id() == id)
    }
}

/// Which tab shows, and whether the ribbon is folded to its tabs.
pub(super) struct RibbonState {
    pub(super) tab: RibbonTabId,
    pub(super) collapsed: bool,
}

impl RibbonState {
    pub(super) fn new() -> Self {
        RibbonState {
            tab: RibbonTabId::Home,
            collapsed: false,
        }
    }
}

impl Workspace {
    /// Keeps the tab in step with the cursor: leaving a table while its tab
    /// shows goes back to 开始, as in Word.
    pub(super) fn sync_ribbon(&mut self, cx: &App) {
        let in_table = self.editor.read(cx).formatting().table.is_some();
        if !in_table && self.ribbon.tab == RibbonTabId::TableLayout {
            self.ribbon.tab = RibbonTabId::Home;
        }
    }

    pub(super) fn toggle_ribbon(
        &mut self,
        _: &ToggleRibbon,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ribbon.collapsed = !self.ribbon.collapsed;
        cx.notify();
    }

    pub(super) fn ribbon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let formatting = self.editor.read(cx).formatting();
        let in_table = formatting.table.is_some();
        let groups = match self.ribbon.tab {
            RibbonTabId::Home => self.home_groups(&formatting, window, cx),
            RibbonTabId::Insert => self.insert_groups(&formatting, cx),
            RibbonTabId::Layout => self.layout_groups(cx),
            RibbonTabId::View => self.view_groups(cx),
            RibbonTabId::TableLayout => self.table_groups(&formatting, cx),
        };
        let workspace = cx.entity().downgrade();
        let busy = self.busy;
        Ribbon::new("ribbon")
            .tab(RibbonTab::app("file", "文件"))
            .tabs(
                RibbonTabId::ALL
                    .into_iter()
                    .filter(|tab| *tab != RibbonTabId::TableLayout)
                    .map(|tab| RibbonTab::new(tab.id(), tab.label())),
            )
            .tab(
                RibbonTab::new(
                    RibbonTabId::TableLayout.id(),
                    RibbonTabId::TableLayout.label(),
                )
                .contextual()
                .hidden(!in_table),
            )
            .selected(self.ribbon.tab.id())
            .collapsed(self.ribbon.collapsed)
            .collapse_shortcut("Ctrl+F1")
            .app_menu(move |menu, _, _| file_menu(menu, workspace.clone(), busy))
            // Folded, a tab shows its panel for the moment and keeps the
            // focus; the panel closes once the document has it back.
            .content_focus(&self.editor.focus_handle(cx))
            .on_select(cx.listener(|this, id: &SharedString, window, cx| {
                if let Some(tab) = RibbonTabId::from_id(id) {
                    this.ribbon.tab = tab;
                }
                if !this.ribbon.collapsed {
                    this.focus_editor(window, cx);
                }
                cx.notify();
            }))
            .on_collapse(cx.listener(|this, collapsed: &bool, window, cx| {
                this.ribbon.collapsed = *collapsed;
                this.focus_editor(window, cx);
                cx.notify();
            }))
            .groups(groups)
    }
}

/// The 文件 menu: new, open, save and save as, then print and export as PDF.
/// M5 turns it into Word's backstage view.
fn file_menu(menu: PopupMenu, workspace: WeakEntity<Workspace>, busy: bool) -> PopupMenu {
    let item = |label: &'static str,
                command: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
        let workspace = workspace.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let _ = workspace.update(cx, |this, cx| command(this, window, cx));
        })
    };
    menu.item(item("新建 (Ctrl+N)", |this, window, cx| {
        this.new_document(&NewDocument, window, cx)
    }))
    .item(item("打开… (Ctrl+O)", |this, window, cx| {
        this.open_document(&OpenDocument, window, cx)
    }))
    .item(
        item("保存 (Ctrl+S)", |this, window, cx| {
            this.save_document(&SaveDocument, window, cx)
        })
        .disabled(busy),
    )
    .item(
        item("另存为… (Ctrl+Shift+S)", |this, window, cx| {
            this.save_document_as(&SaveDocumentAs, window, cx)
        })
        .disabled(busy),
    )
    .separator()
    .item(item("打印… (Ctrl+P)", |this, window, cx| {
        this.print(&super::Print, window, cx)
    }))
    .item(item("导出为 PDF…", |this, window, cx| {
        this.export_pdf(&super::ExportPdf, window, cx)
    }))
}

/// What a ribbon command does to the editor.
type EditorCommand = fn(&mut Editor, &mut Window, &mut Context<Editor>);

/// A small icon button for an editor command, as the rows of a group hold
/// them. `label` names it; the tooltip adds its shortcut.
pub(super) struct Small {
    pub(super) id: &'static str,
    pub(super) icon: IconName,
    pub(super) label: &'static str,
    pub(super) tooltip: &'static str,
}

impl Workspace {
    /// A small button that runs `command` on the editor and goes back to it.
    fn small_button(
        &self,
        small: Small,
        selected: bool,
        command: EditorCommand,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(small.id)
            .ghost()
            .compact()
            .icon(small.icon)
            .accessibility_label(small.label)
            .tooltip(small.tooltip)
            .selected(selected)
            .on_click(self.editor_listener(command, cx))
    }

    /// A small button with its label beside its icon, for an editor command.
    fn labelled_editor_button(
        &self,
        small: Small,
        command: EditorCommand,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(small.id)
            .ghost()
            .compact()
            .icon(small.icon)
            .label(small.label)
            .tooltip(small.tooltip)
            .on_click(self.editor_listener(command, cx))
    }

    /// A large button that runs `command` on the editor and goes back to it.
    fn large_button(
        &self,
        small: Small,
        command: EditorCommand,
        cx: &mut Context<Self>,
    ) -> RibbonButton {
        RibbonButton::new(small.id, small.icon, small.label)
            .tooltip(small.tooltip)
            .on_click(self.editor_listener(command, cx))
    }

    /// A small button with its label beside its icon.
    fn labelled_button(
        &self,
        small: Small,
        cx: &mut Context<Self>,
        command: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
    ) -> Button {
        Button::new(small.id)
            .ghost()
            .compact()
            .icon(small.icon)
            .label(small.label)
            .tooltip(small.tooltip)
            .on_click(cx.listener(move |this, _, window, cx| command(this, window, cx)))
    }

    fn editor_listener(
        &self,
        command: EditorCommand,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            this.editor
                .update(cx, |editor, cx| command(editor, window, cx));
            this.focus_editor(window, cx);
        })
    }
}

/// A group of a tab, with the icon its folded button shows.
fn group(id: &'static str, label: &'static str, icon: IconName) -> RibbonGroup {
    RibbonGroup::new(id, label).icon(icon)
}
