//! The ribbon, as Word's: 文件, 开始, 插入, 布局, 审阅 and 视图, 页眉和页脚
//! while a header is edited, and 表布局 while the cursor is in a table, each tab's commands in Word's groups. Ctrl+F1
//! or a double-click on a tab folds it to the tabs alone. The tabs' names
//! and groups are the ones the local Chinese Word shows.

mod figures;
mod home;
mod insert;
mod layout;
mod page_text;
mod pictures;
mod review;
mod revisions;
mod table;
mod view;

#[cfg(test)]
pub(super) mod tests;

pub(crate) use home::font_options;
pub(super) use home::{FormatControls, size_choice, size_label, size_options, size_points};

use super::Workspace;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_editor::Editor;
use neo_ui::Button;
use neo_ui::ribbon::{Ribbon, RibbonButton, RibbonGroup, RibbonTab};
use page_text::PageTextPosition;

actions!(kernova, [ToggleRibbon]);

/// The ribbon's tabs, in Word's order. 文件 is not one: it opens a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RibbonTabId {
    Home,
    Insert,
    Layout,
    Review,
    View,
    /// Word's 页眉和页脚, shown while a header or footer is edited.
    PageText,
    /// Word's 表布局, shown while the cursor is in a table.
    TableLayout,
    PictureFormat,
}

impl RibbonTabId {
    const ALL: [RibbonTabId; 8] = [
        RibbonTabId::Home,
        RibbonTabId::Insert,
        RibbonTabId::Layout,
        RibbonTabId::Review,
        RibbonTabId::View,
        RibbonTabId::PageText,
        RibbonTabId::TableLayout,
        RibbonTabId::PictureFormat,
    ];

    fn id(self) -> &'static str {
        match self {
            RibbonTabId::Home => "home",
            RibbonTabId::Insert => "insert",
            RibbonTabId::Layout => "layout",
            RibbonTabId::Review => "review",
            RibbonTabId::View => "view",
            RibbonTabId::PageText => "page-text",
            RibbonTabId::TableLayout => "table-layout",
            RibbonTabId::PictureFormat => "picture-format",
        }
    }

    fn label(self) -> &'static str {
        match self {
            RibbonTabId::Home => "开始",
            RibbonTabId::Insert => "插入",
            RibbonTabId::Layout => "布局",
            RibbonTabId::Review => "审阅",
            RibbonTabId::View => "视图",
            RibbonTabId::PageText => "页眉和页脚",
            RibbonTabId::TableLayout => "表布局",
            RibbonTabId::PictureFormat => "图片格式",
        }
    }

    /// Whether it shows only while there is something for it to work on.
    fn is_contextual(self) -> bool {
        matches!(
            self,
            RibbonTabId::PageText | RibbonTabId::TableLayout | RibbonTabId::PictureFormat
        )
    }

    fn from_id(id: &str) -> Option<RibbonTabId> {
        RibbonTabId::ALL.into_iter().find(|tab| tab.id() == id)
    }
}

/// Which tab shows, and whether the ribbon is folded to its tabs.
pub(super) struct RibbonState {
    pub(super) tab: RibbonTabId,
    pub(super) collapsed: crate::state::RibbonVisibility,
    /// The tab that showed before a header was gone into.
    pub(super) before_page_text: Option<RibbonTabId>,
    /// 位置 on 页眉和页脚.
    position: PageTextPosition,
    picture: pictures::PictureControls,
    before_picture: Option<RibbonTabId>,
}

impl RibbonState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        RibbonState {
            tab: RibbonTabId::Home,
            collapsed: Default::default(),
            before_page_text: None,
            position: PageTextPosition::new(window, cx),
            picture: pictures::PictureControls::new(window, cx),
            before_picture: None,
        }
    }
}

impl Workspace {
    /// Keeps the tab in step with the cursor: leaving a table while its tab
    /// shows goes back to 开始, as in Word.
    pub(super) fn sync_ribbon(&mut self, cx: &App) {
        let editor = self.editor.read(cx);
        let selected = editor.selected_picture().is_some();
        if !selected
            && let Some(before) = self.ribbon.before_picture.take()
            && self.ribbon.tab == RibbonTabId::PictureFormat
        {
            self.ribbon.tab = before;
        }
        self.sync_page_text_tab(editor.is_editing_page_text());
        let in_table = editor.formatting().table.is_some();
        if !in_table && self.ribbon.tab == RibbonTabId::TableLayout {
            self.ribbon.tab = RibbonTabId::Home;
        }
        if selected && self.ribbon.before_picture.is_none() {
            self.ribbon.before_picture = Some(self.ribbon.tab);
            self.ribbon.tab = RibbonTabId::PictureFormat;
        }
    }

    pub(super) fn toggle_ribbon(
        &mut self,
        _: &ToggleRibbon,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ribbon.collapsed.toggle(window);
        cx.notify();
    }

    pub(super) fn ribbon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let formatting = self.editor.read(cx).formatting();
        let in_table = formatting.table.is_some();
        let in_page_text = self.editor.read(cx).is_editing_page_text();
        let groups = match self.ribbon.tab {
            RibbonTabId::Home => self.home_groups(&formatting, window, cx),
            RibbonTabId::Insert => self.insert_groups(&formatting, cx),
            RibbonTabId::Layout => self.layout_groups(cx),
            RibbonTabId::Review => self.review_groups(cx),
            RibbonTabId::View => self.view_groups(cx),
            RibbonTabId::PageText => self.page_text_groups(window, cx),
            RibbonTabId::TableLayout => self.table_groups(&formatting, cx),
            RibbonTabId::PictureFormat => self.picture_groups(window, cx),
        };
        let workspace = cx.entity().downgrade();
        Ribbon::new("ribbon")
            .tab(RibbonTab::app("file", "文件"))
            .tabs(
                RibbonTabId::ALL
                    .into_iter()
                    .filter(|tab| !tab.is_contextual())
                    .map(|tab| RibbonTab::new(tab.id(), tab.label())),
            )
            .tabs(
                [
                    (RibbonTabId::PageText, in_page_text),
                    (RibbonTabId::TableLayout, in_table),
                    (
                        RibbonTabId::PictureFormat,
                        self.editor.read(cx).selected_picture().is_some(),
                    ),
                ]
                .map(|(tab, shown)| {
                    let tab = RibbonTab::new(tab.id(), tab.label());
                    tab.contextual().hidden(!shown)
                }),
            )
            .selected(self.ribbon.tab.id())
            .collapsed(self.ribbon.collapsed.folded(window))
            .collapse_shortcut("Ctrl+F1")
            // 文件 opens the backstage, at 打开.
            .on_app(move |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_backstage(super::backstage::BackstagePage::Open, window, cx)
                });
            })
            // Folded, a tab shows its panel for the moment and keeps the
            // focus; the panel closes once the document has it back.
            .content_focus(&self.editor.focus_handle(cx))
            .on_select(cx.listener(|this, id: &SharedString, window, cx| {
                if let Some(tab) = RibbonTabId::from_id(id) {
                    this.ribbon.tab = tab;
                }
                if !this.ribbon.collapsed.folded(window) {
                    this.focus_editor(window, cx);
                }
                cx.notify();
            }))
            .on_collapse(cx.listener(|this, collapsed: &bool, window, cx| {
                this.ribbon.collapsed.set(*collapsed, window);
                this.focus_editor(window, cx);
                cx.notify();
            }))
            .groups(groups)
    }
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
