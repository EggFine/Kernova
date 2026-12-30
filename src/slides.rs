//! A presentation's window, as PowerPoint's normal view lays one out: the
//! title bar with save, undo and redo, the slide pane of thumbnails at the
//! left, the slide shown in the middle, fitted to the window until zoomed,
//! and a status bar with the slide's number and the zoom. Presentations
//! open from the command line, from a document or workbook window's 文件 →
//! 打开, or Ctrl+O here, each in its own window, and are saved in the
//! format they came in, or as `.knp` or `.pptx`.

mod advanced;
mod assistant;
mod autosave;
mod backstage;
mod design;
mod find;
mod format_pane;
mod insert;
mod notes;
mod objects;
mod operations;
mod picture_format;
mod presenter;
mod print;
mod ribbon;
mod shape_format;
mod show;
#[cfg(test)]
mod tests;
mod text_edit;
mod text_ops;
mod themes;
mod transitions;
mod view;

use crate::assistant::Sidebar;
use crate::file_window::undo_tooltip;
use crate::workspace;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::fonts::FontBook;
use kernova_editor::layout::PX_PER_PT;
use kernova_editor::slide_view::{
    SlideOptions, SlidePictures, paint_slide, paint_slide_with, slide_points,
};
use kernova_format::presentation::blank;
use kernova_format::{FileKind, FileStamp, PresentationFormat};
use kernova_slides::{EditError, History, Origin, Presentation, Revision, SlideId, Tx};
use neo_ui::chrome::Titlebar;
use neo_ui::{Button, ThumbnailDelegate, ThumbnailEvent, ThumbnailList, Toast, ZoomControl};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

actions!(
    kernova_presentation,
    [
        NewPresentation,
        OpenFile,
        SavePresentation,
        SavePresentationAs,
        ClosePresentation,
        UndoEdit,
        RedoEdit,
        ToggleRibbon,
        NextSlide,
        PreviousSlide,
        FirstSlide,
        LastSlide,
        NewSlide,
        DuplicateSlides,
        CutSlides,
        CopySlides,
        PasteSlides
    ]
);

const CONTEXT: &str = "Presentation";
/// The slide shown, when it has the focus.
const SLIDE_CONTEXT: &str = "SlideView";

/// The zoom the slide is drawn at, from 10% to 400%, as in PowerPoint.
const LEAST_ZOOM: f32 = 10.;
const MOST_ZOOM: f32 = 400.;
/// The space around the slide when it is fitted to the window.
const FIT_MARGIN: f32 = 24.;
/// How wide the slide pane is.
const PANE_WIDTH: f32 = 196.;

pub fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    crate::shortcuts::register(cx, |cx| {
        cx.bind_keys([
            crate::shortcuts::binding(0, NewPresentation, CONTEXT, cx),
            crate::shortcuts::binding(1, SavePresentation, CONTEXT, cx),
            crate::shortcuts::binding(2, SavePresentationAs, CONTEXT, cx),
        ]);
    });
    cx.bind_keys([
        // Ctrl+N makes another blank presentation, as in PowerPoint.
        KeyBinding::new(key("cmd-o", "ctrl-o"), OpenFile, Some(CONTEXT)),
        KeyBinding::new(
            key("cmd-shift-o", "ctrl-f12"),
            backstage::BrowsePresentation,
            Some(CONTEXT),
        ),
        // PowerPoint's, as Word's: F12 saves as, Shift+F12 saves.
        KeyBinding::new(key("cmd-s", "shift-f12"), SavePresentation, Some(CONTEXT)),
        KeyBinding::new(key("cmd-w", "ctrl-w"), ClosePresentation, Some(CONTEXT)),
        KeyBinding::new("ctrl-f1", ToggleRibbon, Some(CONTEXT)),
        KeyBinding::new("ctrl-f4", ClosePresentation, Some(CONTEXT)),
        KeyBinding::new(key("cmd-z", "ctrl-z"), UndoEdit, Some(CONTEXT)),
        KeyBinding::new(key("cmd-shift-z", "ctrl-y"), RedoEdit, Some(CONTEXT)),
        KeyBinding::new(key("cmd-y", "ctrl-shift-z"), RedoEdit, Some(CONTEXT)),
        // On the slide shown, these page through the slides, as in
        // PowerPoint's normal view with nothing selected.
        KeyBinding::new("pagedown", NextSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("down", NextSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("right", NextSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("pageup", PreviousSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("up", PreviousSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("left", PreviousSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("home", FirstSlide, Some(SLIDE_CONTEXT)),
        KeyBinding::new("end", LastSlide, Some(SLIDE_CONTEXT)),
        // PowerPoint's: Ctrl+M a new slide after the current one, Ctrl+D a
        // copy of the chosen ones, and the clipboard's three.
        KeyBinding::new(key("cmd-m", "ctrl-m"), NewSlide, Some(CONTEXT)),
        KeyBinding::new(key("cmd-d", "ctrl-d"), DuplicateSlides, Some(CONTEXT)),
        KeyBinding::new(key("cmd-x", "ctrl-x"), CutSlides, Some(CONTEXT)),
        KeyBinding::new(key("cmd-c", "ctrl-c"), CopySlides, Some(CONTEXT)),
        KeyBinding::new(key("cmd-v", "ctrl-v"), PasteSlides, Some(CONTEXT)),
    ]);
    objects::bind_keys(cx, key);
    text_edit::bind_keys(cx, key);
    insert::bind_keys(cx, key);
    show::bind_keys(cx);
    print::bind_keys(cx, key);
    view::bind_keys(cx);
    find::bind_keys(cx);
    crate::assistant::bind_keys(CONTEXT, cx);
}

/// 演示文稿's choices Kernova keeps from one run to the next.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SlidePrefs {
    /// The size of 演示者视图's notes, in points, last set with 放大文字
    /// and 缩小文字.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presenter_notes: Option<f32>,
}

/// Whether a file holds a presentation: by its extension, or by its
/// content when the extension is not one Kernova knows.
pub fn is_presentation(path: &Path) -> bool {
    let kind = FileKind::from_path(path).or_else(|| {
        if kernova_text::raw_candidate(path) {
            return None;
        }
        std::fs::read(path)
            .ok()
            .and_then(|bytes| FileKind::detect(path, &bytes))
    });
    kind == Some(FileKind::Presentation)
}

/// Opens a workbook or a presentation in a window of its kind, and says
/// whether it did; anything else is for a document window.
pub fn open_in_own_window(path: &Path, cx: &mut App) -> bool {
    if crate::workbook::is_workbook(path) {
        crate::workbook::open_workbook(path.to_owned(), cx);
        true
    } else if is_presentation(path) {
        open_presentation(path.to_owned(), cx);
        true
    } else {
        false
    }
}

/// Opens a presentation from a file in a window of its own.
pub fn open_presentation(path: PathBuf, cx: &mut App) {
    let opening = open_window(cx);
    cx.spawn(async move |cx| {
        let (window, shown) = opening.await?;
        window.update(cx, |_, window, cx| {
            shown.update(cx, |shown, cx| shown.load(path, window, cx));
        })?;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

/// Opens a window with a blank presentation: one title slide, as
/// PowerPoint's blank presentation has.
pub fn open_window(
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<PresentationWindow>)>> {
    let options = WindowOptions {
        window_bounds: Some(crate::state::centered(size(px(1100.), px(760.)), cx)),
        titlebar: Some(workspace::titlebar_options()),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(480.), px(320.))),
        app_id: Some("kernova".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| PresentationWindow::new(window, cx))
    })
}

/// The file a presentation came from or was saved to.
#[derive(Clone, Debug)]
struct SlidesFile {
    path: PathBuf,
    format: PresentationFormat,
    /// What could not be imported, which saving over the file would lose;
    /// empty once the user agreed to that or saved elsewhere. Only copies
    /// that an older Kernova kept after a crash have any: a presentation
    /// takes what it does not show along.
    dropped: Vec<String>,
    /// The file as it was when it was opened or saved here.
    stamp: Option<FileStamp>,
}

/// What the slide pane asks about the slides.
struct SlideThumbs {
    presentation: Rc<Presentation>,
    fonts: Rc<FontBook>,
    pictures: Rc<SlidePictures>,
}

impl ThumbnailDelegate for SlideThumbs {
    fn count(&self, _: &App) -> usize {
        self.presentation.slides().len()
    }

    fn key(&self, ix: usize, _: &App) -> u64 {
        self.presentation.slides()[ix].id.0
    }

    fn aspect_ratio(&self, _: &App) -> f32 {
        let (width, height) = slide_points(&self.presentation);
        width / height
    }

    fn render(&self, ix: usize, _: Size<Pixels>, _: &mut Window, _: &mut App) -> AnyElement {
        let (presentation, fonts, pictures) = (
            self.presentation.clone(),
            self.fonts.clone(),
            self.pictures.clone(),
        );
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                paint_slide(&presentation, ix, bounds, &fonts, &pictures, window, cx)
            },
        )
        .size_full()
        .into_any_element()
    }

    fn label(&self, ix: usize, _: &App) -> SharedString {
        slide_label(&self.presentation, ix).into()
    }

    fn dimmed(&self, ix: usize, _: &App) -> bool {
        self.presentation.slides()[ix].hidden
    }
}

/// What a screen reader calls a slide: "幻灯片 3：结果", as PowerPoint's
/// slide pane says it.
fn slide_label(presentation: &Presentation, ix: usize) -> String {
    let number = ix + 1;
    match presentation.slides()[ix]
        .title()
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
    {
        Some(title) => format!("幻灯片 {number}：{title}"),
        None => format!("幻灯片 {number}"),
    }
}

/// What the last edit was: typing in a slide's notes merges into the edit
/// before, so that a burst of it is undone in one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Other,
    Notes(SlideId),
    /// Typing in a shape's text.
    Text(kernova_slides::ShapeId),
    /// Typing in a table cell's text.
    Cell(kernova_slides::ShapeId, usize, usize),
    /// Moving one of 设置形状格式's sliders, for the shapes selected
    /// (named by the first) or the slides' backgrounds.
    Setting(crate::looks::Setting, Option<kernova_slides::ShapeId>),
}

pub struct PresentationWindow {
    presentation: Rc<Presentation>,
    history: History,
    /// The state of the presentation last saved, as the history names it;
    /// `None` when none of its states was, as for a recovered copy.
    saved_revision: Option<Revision>,
    last_edit: Option<EditKind>,
    /// What the next edit `try_edit` makes is, when it is not
    /// [`EditKind::Other`]: set just before it by a slider.
    edit_kind: Option<EditKind>,
    file: Option<SlidesFile>,
    busy: bool,
    /// Set once the user agreed to close, so the next close goes through.
    closing: bool,
    /// The slide shown, by its place.
    current: usize,
    thumbnails: Entity<ThumbnailList<SlideThumbs>>,
    fonts: Rc<FontBook>,
    pictures: Rc<SlidePictures>,
    /// The zoom in percent, and whether it follows the window's size, as
    /// PowerPoint's 适应窗口大小 does until the zoom is changed.
    zoom: f32,
    fit: bool,
    /// Where the slide area was last drawn.
    area: Rc<Cell<Bounds<Pixels>>>,
    /// How far the wheel has turned towards the next slide, in lines.
    wheel: Rc<Cell<f32>>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The right-click menu, while it is open.
    context_menu: Option<neo_ui::PointMenu>,
    notes: notes::NotesPane,
    ribbon_collapsed: crate::state::RibbonVisibility,
    /// 使用演示者视图: with two screens, the show goes on the other one and
    /// 演示者视图 on this one.
    use_presenter_view: bool,
    /// 文件's page while its backstage is open, and the files it lists.
    backstage: Option<backstage::BackstagePage>,
    backstage_focus: FocusHandle,
    recent: Vec<crate::start::RecentShown>,
    /// What 打印 and 导出 take, and the page the preview shows.
    print: print::PrintState,
    /// 视图's view and what it shows.
    view: view::ViewState,
    /// 查找 and 替换's bar.
    find: find::FindBar,
    /// 字体's lists and its colour button.
    home: ribbon::TextTools,
    /// The shapes selected on the slide shown, and a drag on it.
    objects: objects::Objects,
    /// The shape whose text is being edited, and where in it.
    text: Option<text_edit::TextEdit>,
    /// What a press on the slide draws, once 文本框 or a shape is chosen,
    /// and the box being drawn, from the press to the pointer.
    placing: Option<insert::Placing>,
    drawing: Option<(crate::frame_edit::Pt, crate::frame_edit::Pt)>,
    /// The AI assistant beside the slides.
    sidebar: Sidebar,
    desk: Entity<crate::desk::Desk>,
    /// A file the user agreed to save without macros.
    macros_agreed: Option<PathBuf>,
    /// The copy kept for after a crash.
    autosave: Option<crate::recovery::Autosave<Revision>>,
    _subscriptions: Vec<Subscription>,
}

impl PresentationWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let presentation = Rc::new(blank());
        let fonts = Rc::new(FontBook::new(window.text_system().all_font_names()));
        let pictures = Rc::new(SlidePictures::new(presentation.images()));
        let thumbs = SlideThumbs {
            presentation: presentation.clone(),
            fonts: fonts.clone(),
            pictures: pictures.clone(),
        };
        let thumbnails =
            cx.new(|cx| ThumbnailList::new(thumbs, window, cx).accessibility_label("幻灯片"));
        let picked = cx.subscribe_in(&thumbnails, window, Self::thumbnail_event);
        // The look follows the system from light to dark and back, unless
        // light or dark was picked in 设置.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            crate::settings::system_appearance_changed(window, cx)
        });
        let shown = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            shown
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        #[cfg(test)]
        tests::OPENED.with(|opened| opened.borrow_mut().push(cx.entity().downgrade()));
        let notes = notes::NotesPane::new(window, cx);
        let typed = cx.subscribe_in(&notes.input, window, Self::notes_event);
        let home = ribbon::TextTools::new(&fonts);
        let history = History::new(100);
        let saved_revision = Some(history.revision());
        let mut this = PresentationWindow {
            presentation,
            history,
            saved_revision,
            last_edit: None,
            edit_kind: None,
            file: None,
            busy: false,
            closing: false,
            current: 0,
            thumbnails,
            fonts,
            pictures,
            zoom: 100.,
            fit: true,
            area: Rc::default(),
            wheel: Rc::default(),
            focus,
            scroll: ScrollHandle::new(),
            context_menu: None,
            notes,
            ribbon_collapsed: Default::default(),
            use_presenter_view: true,
            backstage: None,
            backstage_focus: cx.focus_handle(),
            recent: Vec::new(),
            print: print::PrintState::new(window, cx),
            view: view::ViewState::new(cx),
            find: find::FindBar::new(window, cx),
            home,
            objects: objects::Objects::default(),
            text: None,
            placing: None,
            drawing: None,
            sidebar: Sidebar::new(cx),
            desk: crate::desk::Desk::register(
                window,
                cx,
                |this, cx, q| {
                    if this.private_file() {
                        return Vec::new();
                    }
                    let _ = cx;
                    this.presentation
                        .slides()
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            Some((
                                crate::desk::Location::Slide(i),
                                format!(
                                    "第 {} 张　{}",
                                    i + 1,
                                    crate::desk::excerpt(&s.plain_text(), q)?
                                ),
                            ))
                        })
                        .take(20)
                        .collect()
                },
                |this, loc, w, cx| {
                    if let crate::desk::Location::Slide(i) = loc {
                        this.backstage = None;
                        this.show_slide(i, cx);
                        w.focus(&this.focus, cx);
                    }
                },
            ),
            macros_agreed: None,
            autosave: None,
            _subscriptions: vec![picked, appearance, typed],
        };
        let watched = this.watch_find(window, cx);
        this._subscriptions.extend(watched);
        this.show_slide(0, cx);
        this.update_title(window, cx);
        this.start_autosave(window, cx);
        crate::agents::join(window, cx);
        this
    }

    fn private_file(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| kernova_text::sensitive(&f.path))
    }
    fn is_modified(&self) -> bool {
        Some(self.history.revision()) != self.saved_revision
    }

    pub(crate) fn display_name(&self) -> String {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名演示文稿".to_owned())
    }

    fn update_title(&self, window: &mut Window, cx: &mut App) {
        let modified = if self.is_modified() { "*" } else { "" };
        crate::desk::Desk::label(
            &self.desk,
            format!("{}{}", self.display_name(), modified),
            cx,
        );
        window.set_window_title(&format!("{}{} - Kernova", self.display_name(), modified));
    }

    fn notify(&self, toast: Toast, window: &mut Window, cx: &mut App) {
        window.push_notification(toast, cx);
    }

    pub(crate) fn apply_template(
        &mut self,
        deck: Presentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(deck, cx);
        self.saved_revision = None;
        self.update_title(window, cx);
        cx.notify();
    }
    /// Shows the first slide, with a fresh history.
    fn replace(&mut self, presentation: Presentation, cx: &mut Context<Self>) {
        self.presentation = Rc::new(presentation);
        self.objects.tables_unfitted = true;
        self.history.clear();
        self.saved_revision = Some(self.history.revision());
        self.last_edit = None;
        self.refresh_slides(cx);
        self.current = usize::MAX;
        self.show_slide(0, cx);
        crate::agents::file_replaced(cx);
        self.sidebar.file_replaced(cx);
    }

    /// Makes an edit, recorded for undo. `kind` says what it is: one in a
    /// slide's notes right after another there merges into it.
    fn edit<T>(
        &mut self,
        kind: EditKind,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let presentation = Rc::make_mut(&mut self.presentation);
        let (value, transaction) = presentation.edit(Origin::User, f)?;
        if transaction.is_empty() {
            return Ok(value);
        }
        let merged = kind != EditKind::Other && self.last_edit == Some(kind);
        if merged {
            self.history.record_merged(transaction);
        } else {
            self.history.record(transaction);
        }
        self.last_edit = Some(kind);
        self.refresh_slides(cx);
        self.update_title(window, cx);
        cx.notify();
        Ok(value)
    }

    /// Marks the next edit as made by the menus' or the pane's control
    /// `setting`, if any, so that a slider dragged along is one step to
    /// undo for the shapes selected, or for the slides' backgrounds.
    fn mark_setting(&mut self, setting: Option<crate::looks::Setting>) {
        if let Some(setting) = setting {
            let first = self.selected_shapes().first().copied();
            self.edit_kind = Some(EditKind::Setting(setting, first));
        }
    }

    /// Makes an edit, telling the user if it cannot be made.
    fn try_edit<T>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Option<T> {
        let kind = self.edit_kind.take().unwrap_or(EditKind::Other);
        match self.edit(kind, window, cx, f) {
            Ok(value) => Some(value),
            Err(error) => {
                self.notify(Toast::error(error.to_string()), window, cx);
                None
            }
        }
    }

    /// Hands the presentation as it is now to the slide pane.
    fn refresh_slides(&mut self, cx: &mut Context<Self>) {
        let mut pictures = (*self.pictures).clone();
        pictures.update(self.presentation.images());
        self.pictures = Rc::new(pictures);
        let (presentation, pictures) = (self.presentation.clone(), self.pictures.clone());
        self.thumbnails.update(cx, |list, cx| {
            let thumbs = list.delegate_mut();
            thumbs.presentation = presentation;
            thumbs.pictures = pictures;
            list.refresh(cx);
        });
    }

    // ----- Slides ------------------------------------------------------------

    pub(crate) fn slide_count(&self) -> usize {
        self.presentation.slides().len()
    }

    /// Shows the slide at `index`, kept within the slides, and chooses it
    /// in the slide pane.
    fn show_slide(&mut self, index: usize, cx: &mut Context<Self>) {
        let count = self.slide_count();
        let index = index.min(count.saturating_sub(1));
        let changed = index != self.current;
        self.current = index;
        let key = self
            .presentation
            .slides()
            .get(index)
            .map(|slide| slide.id.0);
        self.thumbnails.update(cx, |list, cx| {
            let (chosen, active) = list.selection();
            if active != key || chosen.len() != usize::from(key.is_some()) {
                list.set_selection(key, key, cx);
            }
        });
        if changed {
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.sync_notes(cx);
        cx.notify();
    }

    fn thumbnail_event(
        &mut self,
        list: &Entity<ThumbnailList<SlideThumbs>>,
        event: &ThumbnailEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ThumbnailEvent::SelectionChanged => {
                let active = list.read(cx).selection().1;
                if let Some(index) = active.and_then(|key| self.index_of(key)) {
                    self.current = index;
                    self.sync_notes(cx);
                    cx.notify();
                }
            }
            ThumbnailEvent::Activated(key) => {
                if let Some(index) = self.index_of(*key) {
                    self.show_slide(index, cx);
                    window.focus(&self.focus, cx);
                }
            }
            ThumbnailEvent::Reorder { keys, before } => {
                let (keys, before) = (keys.clone(), *before);
                self.move_slides(&keys, before, window, cx);
            }
            ThumbnailEvent::Delete(keys) => {
                let keys = keys.clone();
                self.delete_slides(&keys, window, cx);
            }
            ThumbnailEvent::Insert { after } => {
                let after = after.and_then(|key| self.index_of(key));
                self.new_slide_after(after, None, window, cx);
            }
            ThumbnailEvent::ContextMenu { keys, position } => {
                let (keys, position) = (keys.clone(), *position);
                cx.defer_in(window, move |this, window, cx| {
                    this.open_slide_menu(keys, position, window, cx)
                });
            }
        }
    }

    fn index_of(&self, key: u64) -> Option<usize> {
        self.presentation
            .slides()
            .iter()
            .position(|slide| slide.id.0 == key)
    }

    fn next_slide(&mut self, _: &NextSlide, _: &mut Window, cx: &mut Context<Self>) {
        if self.current + 1 < self.slide_count() {
            self.show_slide(self.current + 1, cx);
        }
    }

    fn previous_slide(&mut self, _: &PreviousSlide, _: &mut Window, cx: &mut Context<Self>) {
        if self.current > 0 {
            self.show_slide(self.current - 1, cx);
        }
    }

    fn first_slide(&mut self, _: &FirstSlide, _: &mut Window, cx: &mut Context<Self>) {
        self.show_slide(0, cx);
    }

    fn last_slide(&mut self, _: &LastSlide, _: &mut Window, cx: &mut Context<Self>) {
        self.show_slide(self.slide_count().saturating_sub(1), cx);
    }

    // ----- Zoom --------------------------------------------------------------

    /// The zoom that fits the slide in the slide area, with room around it.
    fn fitted_zoom(&self) -> f32 {
        let area = self.area.get().size;
        let (width, height) = slide_points(&self.presentation);
        let (room_x, room_y) = (
            f32::from(area.width) - 2. * FIT_MARGIN,
            f32::from(area.height) - 2. * FIT_MARGIN,
        );
        if room_x <= 0. || room_y <= 0. || width <= 0. || height <= 0. {
            return 100.;
        }
        let fitted = (room_x / (width * PX_PER_PT)).min(room_y / (height * PX_PER_PT)) * 100.;
        fitted.clamp(LEAST_ZOOM, MOST_ZOOM)
    }

    /// The zoom the slide is drawn at now.
    fn shown_zoom(&self) -> f32 {
        if self.fit {
            self.fitted_zoom()
        } else {
            self.zoom
        }
    }

    fn set_zoom(&mut self, percent: f32, cx: &mut Context<Self>) {
        self.zoom = percent.clamp(LEAST_ZOOM, MOST_ZOOM).round();
        self.fit = false;
        cx.notify();
    }

    /// PowerPoint's 适应窗口大小: the slide follows the window's size again.
    fn fit_to_window(&mut self, cx: &mut Context<Self>) {
        self.fit = true;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// The wheel over the slide: with Ctrl it zooms, by 10% a notch; with
    /// the slide fitted it pages through the slides, a slide a notch, as
    /// PowerPoint does.
    /// The wheel over 备注页 while it fits: a slide a notch.
    fn wheel_pages(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let lines = match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 40.,
            ScrollDelta::Pages(pages) => pages.y * 3.,
        };
        let turned = self.wheel.get() - lines;
        if turned >= 1. {
            self.wheel.set(0.);
            if self.current + 1 < self.slide_count() {
                self.show_slide(self.current + 1, cx);
            }
        } else if turned <= -1. {
            self.wheel.set(0.);
            if self.current > 0 {
                self.show_slide(self.current - 1, cx);
            }
        } else {
            self.wheel.set(turned);
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let lines = match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 40.,
            ScrollDelta::Pages(pages) => pages.y * 3.,
        };
        if event.modifiers.secondary(cx) {
            let percent = ((self.shown_zoom() + lines * 10.) / 5.).round() * 5.;
            self.set_zoom(percent, cx);
            return true;
        }
        if !self.fit {
            return false;
        }
        self.wheel_pages(event, cx);
        true
    }

    // ----- Editing -----------------------------------------------------------

    fn undo(&mut self, _: &UndoEdit, window: &mut Window, cx: &mut Context<Self>) {
        let presentation = Rc::make_mut(&mut self.presentation);
        if let Ok(Some(transaction)) = self.history.undo(presentation) {
            self.after_history(&transaction, window, cx);
        }
    }

    fn redo(&mut self, _: &RedoEdit, window: &mut Window, cx: &mut Context<Self>) {
        let presentation = Rc::make_mut(&mut self.presentation);
        if let Ok(Some(transaction)) = self.history.redo(presentation) {
            self.after_history(&transaction, window, cx);
        }
    }

    /// After an undo or a redo, the slide it changed is shown, as
    /// PowerPoint does.
    fn after_history(
        &mut self,
        transaction: &kernova_slides::Transaction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_edit = None;
        self.refresh_slides(cx);
        let changed = transaction
            .written_slides()
            .into_iter()
            .find_map(|slide| self.presentation.slide_index(slide));
        let shown = changed.unwrap_or(self.current);
        self.current = usize::MAX;
        self.show_slide(shown, cx);
        self.update_title(window, cx);
    }

    // ----- Opening -----------------------------------------------------------

    fn new_presentation(&mut self, _: &NewPresentation, _: &mut Window, cx: &mut Context<Self>) {
        open_window(cx).detach_and_log_err(cx);
    }

    /// Reads a presentation into this window.
    pub(crate) fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = path.clone();
            async move { kernova_format::presentation::open_for_editing(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok((format, imported, stamp)) => {
                        crate::state::update(cx, |state| state.recent.add(&path));
                        this.file = Some(SlidesFile {
                            path,
                            format,
                            dropped: Vec::new(),
                            stamp: Some(stamp),
                        });
                        this.replace(imported.presentation, cx);
                        this.fit_to_window(cx);
                        this.update_title(window, cx);
                        window.focus(&this.focus, cx);
                        let told = workspace::told_on_opening(&imported.kept, &imported.warnings);
                        if this.private_file() {
                            this.notify(crate::state::private_notice(), window, cx);
                        }
                        if let Some(told) = told {
                            this.notify(told, window, cx);
                        }
                    }
                    Err(error) => this.notify(
                        Toast::error(error.to_string()).title("无法打开文件"),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- Saving ------------------------------------------------------------

    fn save_presentation(
        &mut self,
        _: &SavePresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save(false, window, cx);
    }

    fn save_presentation_as(
        &mut self,
        _: &SavePresentationAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_save_path(false, window, cx);
    }

    /// Saves to the presentation's file, or asks for one; `then_close`
    /// closes the window once it is saved.
    fn save(&mut self, then_close: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.file.clone().filter(|file| file.stamp.is_some()) {
            Some(file) => self.write(file, then_close, window, cx),
            None => self.choose_save_path(then_close, window, cx),
        }
    }

    fn choose_save_path(&mut self, then_close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let name = match &self.file {
            Some(file) if file.stamp.is_none() => crate::output::recovered_name(&file.path),
            Some(_) => self.display_name(),
            None => "未命名演示文稿.knp".to_owned(),
        };
        self.choose_save_path_as(&name, then_close, window, cx);
    }

    /// Asks where to save, with a name to start from.
    fn choose_save_path_as(
        &mut self,
        name: &str,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent().map(Path::to_path_buf))
            .unwrap_or_else(workspace::default_directory);
        let path = cx.prompt_for_new_path(&directory, Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let detected = PresentationFormat::from_path(&path);
            let format = detected.unwrap_or(PresentationFormat::Native);
            let suffix = detected.is_none().then(|| format.extension());
            let _ = this.update_in(cx, |this, window, cx| {
                crate::output::destination(
                    this,
                    path,
                    suffix,
                    window,
                    cx,
                    move |this, path, window, cx| {
                        let file = SlidesFile {
                            path,
                            format,
                            dropped: Vec::new(),
                            stamp: None,
                        };
                        this.write(file, then_close, window, cx)
                    },
                )
            });
        })
        .detach();
    }

    /// Saves to `file`, first asking whether to where saving loses
    /// something: what could not be imported from the file it came from, or
    /// macros that a file of this kind cannot hold.
    fn write(
        &mut self,
        file: SlidesFile,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(current) = self
            .file
            .as_ref()
            .filter(|old| !old.dropped.is_empty() && workspace::same_file(&old.path, &file.path))
        {
            let question = crate::output::import_warning(&file.path, &current.dropped);
            crate::output::ask_replace(question, window, cx, move |this, replace, w, cx| {
                if replace {
                    this.write_after_import_check(file.clone(), then_close, w, cx)
                } else {
                    this.choose_save_path(then_close, w, cx)
                }
            });
        } else {
            self.write_after_import_check(file, then_close, window, cx);
        }
    }

    fn write_after_import_check(
        &mut self,
        file: SlidesFile,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let macros_go = self.macros_agreed.as_ref() != Some(&file.path)
            && kernova_format::presentation::loses_macros(
                &file.path,
                file.format,
                &self.presentation,
            );
        if macros_go {
            let shown = cx.entity().downgrade();
            neo_ui::Question::new(format!("“{name}”里不能有宏"))
                .detail(
                    "这个演示文稿带着宏。Kernova 不运行宏，只替你留着；这种格式的文件放不下它们。",
                )
                .detail("要留着宏，请存成 .pptm。")
                .primary("存成 .pptm…")
                .danger("去掉宏再保存")
                .answer("取消")
                .escape(2)
                .w(px(440.))
                .ask(window, cx, move |answer, window, cx| {
                    let _ = shown.update(cx, |this, cx| match answer {
                        0 => {
                            let name = file.path.with_extension("pptm");
                            let name = name.file_name().unwrap_or_default().to_string_lossy();
                            this.choose_save_path_as(&name, then_close, window, cx)
                        }
                        1 => {
                            this.macros_agreed = Some(file.path.clone());
                            this.write_after_import_check(file.clone(), then_close, window, cx)
                        }
                        _ => {}
                    });
                });
            return;
        }
        // The stamp of the file as this window last knew it.
        let known = self
            .file
            .as_ref()
            .filter(|current| workspace::same_file(&current.path, &file.path))
            .and_then(|current| current.stamp.clone());
        // A recovered draft knows where it came from, but not which version.
        if known.is_none()
            && self
                .file
                .as_ref()
                .is_some_and(|old| crate::workspace::same_file(&old.path, &file.path))
        {
            self.ask_about_other_changes(file, then_close, window, cx);
            return;
        }
        self.write_now(file, known, then_close, window, cx);
    }

    /// Another program changed the file since: saving would undo that.
    fn ask_about_other_changes(
        &mut self,
        file: SlidesFile,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let recovered = self.file.as_ref().is_some_and(|f| f.stamp.is_none());
        let question = crate::output::conflict(&file.path, recovered);
        crate::output::ask_replace(question, window, cx, move |this, replace, w, cx| {
            if replace {
                this.write_now(file.clone(), None, then_close, w, cx)
            } else {
                this.choose_save_path(then_close, w, cx)
            }
        });
    }

    /// Saves without asking, unless the file is not what `known` says any
    /// more.
    fn write_now(
        &mut self,
        mut file: SlidesFile,
        known: Option<FileStamp>,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        file.dropped.clear();
        let presentation = (*self.presentation).clone();
        let revision = self.history.revision();
        // What is typed after the save is an edit of its own.
        self.last_edit = None;
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = file.path.clone();
            async move {
                crate::versions::save(&path, known.as_ref(), || {
                    kernova_format::presentation::save_checked(
                        &path,
                        file.format,
                        &presentation,
                        known.as_ref(),
                    )
                })
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(None) => this.ask_about_other_changes(file, then_close, window, cx),
                    Ok(Some(crate::versions::Written { value: saved, stamp, warning })) => {
                        if let Some(message) = warning {
                            this.notify(Toast::warning(message), window, cx);
                        }
                        crate::state::update(cx, |state| state.recent.add(&file.path));
                        file.stamp = stamp;
                        this.file = Some(file);
                        this.saved_revision = Some(revision);
                        this.update_title(window, cx);
                        if saved.signature_removed {
                            this.notify(
                                Toast::info(
                                    "这个文件有过数字签名。签名是给改动以前的内容签的，改了就不再有效，已经去掉。",
                                ),
                                window,
                                cx,
                            );
                        }
                        if then_close && this.is_modified() {
                            // Changed meanwhile, as by the assistant.
                            let file = this.file.clone().expect("just saved");
                            let known = file.stamp.clone();
                            return this.write_now(file, known, true, window, cx);
                        }
                        // The window stays open for them to decide.
                        if let Some(message) = saved.look_message("knp") {
                            this.notify(Toast::warning(message), window, cx);
                        } else if then_close {
                            this.closing = true;
                            window.remove_window();
                        }
                    }
                    Err(error) => {
                        this.notify(
                            Toast::error(error.to_string()).title("保存失败"),
                            window,
                            cx,
                        );
                        // What could not be saved is not to wait for a copy.
                        this.autosave(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- Closing -----------------------------------------------------------

    fn close_presentation(
        &mut self,
        _: &ClosePresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing || !self.is_modified() {
            return true;
        }
        let shown = cx.entity().downgrade();
        neo_ui::Question::new(format!("是否保存对“{}”的更改？", self.display_name()))
            .detail("如果不保存，所做的更改将会丢失。")
            .primary("保存")
            .answer("不保存")
            .answer("取消")
            .escape(2)
            .w(px(440.))
            .ask(window, cx, move |answer, window, cx| {
                let _ = shown.update(cx, |this, cx| match answer {
                    0 => this.save(true, window, cx),
                    1 => {
                        this.closing = true;
                        window.remove_window();
                    }
                    _ => {}
                });
            });
        false
    }
}

impl PresentationWindow {
    fn title_bar(&self, cx: &mut Context<Self>) -> Titlebar {
        let theme = cx.theme();
        let (foreground, muted) = (theme.foreground, theme.muted_foreground);
        let (modified, can_undo, can_redo) = (
            self.is_modified(),
            self.history.can_undo(),
            self.history.can_redo(),
        );
        let name = div()
            .id("presentation-title")
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .min_w_0()
            .gap_1()
            .text_sm()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(foreground)
                    .child(self.display_name()),
            )
            .when(modified, |row| {
                row.child(div().flex_shrink_0().text_color(muted).child("已修改"))
            });
        let mark = crate::assets::app_icon().size_5();
        let save = Button::new("quick-save")
            .ghost()
            .icon(IconName::Save)
            .accessibility_label("保存")
            .tooltip(crate::shortcuts::tip(1, "保存", cx))
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, window, cx| {
                this.save_presentation(&SavePresentation, window, cx)
            }));
        let undo = Button::new("undo")
            .ghost()
            .icon(IconName::Undo2)
            .accessibility_label("撤销")
            .tooltip(undo_tooltip(self.history.undo_origin()))
            .disabled(!can_undo)
            .on_click(cx.listener(|this, _, window, cx| this.undo(&UndoEdit, window, cx)));
        let redo = Button::new("redo")
            .ghost()
            .icon(IconName::Redo2)
            .accessibility_label("重做")
            .tooltip("重做 (Ctrl+Y)")
            .disabled(!can_redo)
            .on_click(cx.listener(|this, _, window, cx| this.redo(&RedoEdit, window, cx)));
        let titlebar =
            Titlebar::new("Kernova", mark)
                .navigation(false)
                .mode_toggle(false)
                .push_left(save)
                .push_left(undo)
                .push_left(redo)
                .center(name)
                .push_right(self.sidebar.button(cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.assistant_button(&crate::assistant::ToggleAssistant, window, cx);
                    },
                )));
        if !cfg!(target_os = "linux") {
            return titlebar;
        }
        let shown = cx.entity().downgrade();
        titlebar
            .on_minimize(|window, _| window.minimize_window())
            .on_maximize(|window, _| window.zoom_window())
            .on_close(move |window, cx| {
                let close = shown
                    .update(cx, |this, cx| this.should_close(window, cx))
                    .unwrap_or(true);
                if close {
                    window.remove_window();
                }
            })
    }

    /// The slide pane: the slides' thumbnails, down the left.
    fn slide_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("slide-pane")
            .flex_shrink_0()
            .w(px(PANE_WIDTH))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(self.thumbnails.clone())
            .test_support()
            .into_any_element()
    }

    /// The slide shown, on the grey of PowerPoint's work area: centred while
    /// it fits, scrolled once it is larger than the window.
    fn slide_area(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (work, border, muted) = (theme.muted, theme.border, theme.muted_foreground);
        let zoom = self.shown_zoom();
        let (width, height) = slide_points(&self.presentation);
        let scale = zoom / 100. * PX_PER_PT;
        let slide_size = size(px(width * scale), px(height * scale));
        let shown_area = self.area.get().size;
        let room = size(
            shown_area.width.max(slide_size.width + px(2. * FIT_MARGIN)),
            shown_area
                .height
                .max(slide_size.height + px(2. * FIT_MARGIN)),
        );
        let current = self.current;
        let slide = (current < self.slide_count()).then(|| {
            let (presentation, fonts, pictures) = (
                self.presentation.clone(),
                self.fonts.clone(),
                self.pictures.clone(),
            );
            let moved = self.moved_frames();
            let editing = self.editing_shape();
            let drawn = self.objects.bounds.clone();
            let marks = self.view_marks(cx);
            div()
                .id("slide")
                .relative()
                .flex_shrink_0()
                .w(slide_size.width)
                .h(slide_size.height)
                .border_1()
                .border_color(border)
                .shadow_md()
                .child(
                    canvas(
                        move |bounds, _, _| drawn.set(bounds),
                        move |bounds, _, window, cx| {
                            paint_slide_with(
                                &presentation,
                                current,
                                bounds,
                                &fonts,
                                &pictures,
                                SlideOptions {
                                    moved: moved.as_ref(),
                                    step: None,
                                    prompts: true,
                                    editing,
                                },
                                window,
                                cx,
                            )
                        },
                    )
                    .size_full(),
                )
                .children(marks)
                .test_support()
        });
        let shown = cx.entity().downgrade();
        let area = self.area.clone();
        let overlay = self.objects_overlay(self.text_marks(window));
        // Typing goes into the text edited, or into a selected table.
        let typing = (self.is_editing() || self.typing_table().is_some())
            .then(|| (self.focus.clone(), cx.entity()));
        let placing = self.placing().is_some();
        let context = if placing {
            "SlideView Placing"
        } else if self.is_editing() {
            "SlideView Objects Text"
        } else if self.any_selected() {
            "SlideView Objects"
        } else {
            SLIDE_CONTEXT
        };
        div()
            .id("slide-area-frame")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id("slide-area")
                    .key_context(context)
                    .track_focus(&self.focus)
                    .size_full()
                    .bg(work)
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .when(placing, |area| area.cursor_crosshair())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.object_down(event, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.object_menu(event, window, cx)
                        }),
                    )
                    .child(
                        // As large as the area, or as the slide with room
                        // around it once it is larger: centred while it
                        // fits, scrolled from its corner once it does not.
                        div()
                            .w(room.width)
                            .h(room.height)
                            .flex()
                            .items_center()
                            .justify_center()
                            .p(px(FIT_MARGIN))
                            .map(|centre| match slide {
                                Some(slide) => centre.child(slide),
                                None => centre.child(
                                    div()
                                        .text_sm()
                                        .text_color(muted)
                                        .child("演示文稿中没有幻灯片"),
                                ),
                            }),
                    )
                    .test_support(),
            )
            .child(
                // Where the area is, for fitting the slide to it, and the
                // wheel over it, taken before the area scrolls with it.
                canvas(
                    move |bounds, window, _| {
                        (bounds, window.insert_hitbox(bounds, HitboxBehavior::Normal))
                    },
                    move |bounds, (measured, hitbox), window, _| {
                        if area.get() != measured {
                            area.set(measured);
                            // A refresh asked for while the window is
                            // drawn is lost: the slide is fitted again on
                            // the next frame, as when 设置形状格式 opens.
                            window.request_animation_frame();
                        }
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            // Not under a menu or a gallery open over the
                            // area, which scrolls itself.
                            if phase != DispatchPhase::Capture
                                || !bounds.contains(&event.position)
                                || !hitbox.is_hovered(window)
                            {
                                return;
                            }
                            let taken = shown
                                .update(cx, |this, cx| this.wheel(event, cx))
                                .unwrap_or(false);
                            if taken {
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child({
                // The selected shapes' frames and handles over the slide,
                // inside the area, and the drag that follows the pointer
                // wherever it goes.
                let shown = cx.entity().downgrade();
                let overlay = Rc::new(overlay);
                let laid = overlay.clone();
                canvas(
                    move |_, window, _| laid.prepaint(window),
                    move |bounds, hitboxes: Vec<(Hitbox, CursorStyle)>, window, cx| {
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            overlay.paint(&hitboxes, window)
                        });
                        if let Some((focus, shown)) = typing.clone() {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, shown),
                                cx,
                            );
                        }
                        if !overlay.dragging && !overlay.selecting {
                            return;
                        }
                        let moving = shown.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let _ = moving
                                    .update(cx, |this, cx| this.object_move(event, window, cx));
                            }
                        });
                        let letting_go = shown.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                let _ = letting_go.update(cx, |this, cx| {
                                    this.object_up(event.position, &event.modifiers, window, cx)
                                });
                            }
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            })
            .into_any_element()
    }

    /// Where the slide shown is, as PowerPoint's status bar says it.
    fn place_text(&self) -> SharedString {
        let count = self.slide_count();
        if count == 0 {
            "没有幻灯片".into()
        } else {
            format!("幻灯片 第 {} 张，共 {} 张", self.current + 1, count).into()
        }
    }

    /// PowerPoint's status bar: the slide's number at the left, the zoom at
    /// the right.
    fn status_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let place = self.place_text();
        let mode = self.view.mode;
        let roomy = window.viewport_size().width >= window.rem_size() * 40.;
        h_flex()
            .id("status-bar")
            .flex_shrink_0()
            .min_w_0()
            .overflow_hidden()
            .px_3()
            .py_0p5()
            .gap_3()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .id("status-place")
                    .flex_shrink_0()
                    .child(place)
                    .test_support(),
            )
            .child(div().flex_1())
            .when(self.busy, |row| {
                row.child(div().flex_shrink_0().child("正在处理…"))
            })
            .children(self.view_switches(cx))
            .child(
                Button::new("toggle-notes")
                    .ghost()
                    .small()
                    .icon(IconName::StickyNote)
                    .label("备注")
                    .tooltip("显示或隐藏备注窗格")
                    .selected(self.notes.shown)
                    .disabled(mode != view::ViewMode::Normal)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_notes(window, cx))),
            )
            .child(
                Button::new("start-show")
                    .ghost()
                    .small()
                    .icon(IconName::MonitorPlay)
                    .accessibility_label("幻灯片放映")
                    .tooltip("幻灯片放映：从当前幻灯片开始 (Shift+F5)")
                    .disabled(self.slide_count() == 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_from_current(&show::StartFromCurrent, window, cx)
                    })),
            )
            .when(mode == view::ViewMode::Normal, |row| {
                row.child(
                    ZoomControl::new("zoom", self.shown_zoom().round())
                        .range(LEAST_ZOOM, MOST_ZOOM)
                        .centred_on(100.)
                        .slider_shown(roomy)
                        .on_change(cx.listener(|this, asked: &f32, window, cx| {
                            let by_key = window.last_input_was_keyboard();
                            this.set_zoom(*asked, cx);
                            if !by_key {
                                window.focus(&this.focus, cx);
                            }
                        })),
                )
            })
            .when(mode == view::ViewMode::Sorter, |row| {
                row.child(
                    ZoomControl::new("zoom", self.view.sorter_zoom.round())
                        .range(view::SORTER_LEAST, view::SORTER_MOST)
                        .centred_on(100.)
                        .slider_shown(roomy)
                        .on_change(cx.listener(|this, asked: &f32, window, cx| {
                            let by_key = window.last_input_was_keyboard();
                            this.set_sorter_zoom(*asked, cx);
                            if !by_key {
                                window.focus(&this.view.sorter_focus, cx);
                            }
                        })),
                )
            })
            .when(mode == view::ViewMode::NotesPage, |row| {
                row.child(
                    ZoomControl::new("zoom", self.notes_zoom_shown().round())
                        .range(view::NOTES_LEAST, view::NOTES_MOST)
                        .centred_on(100.)
                        .slider_shown(roomy)
                        .on_change(cx.listener(|this, asked: &f32, window, cx| {
                            let by_key = window.last_input_was_keyboard();
                            this.set_notes_zoom(Some(*asked), cx);
                            if !by_key {
                                window.focus(&this.focus, cx);
                            }
                        })),
                )
                .child(
                    Button::new("fit-notes-page")
                        .ghost()
                        .small()
                        .icon(IconName::Maximize)
                        .accessibility_label("适应窗口大小")
                        .tooltip("使备注页适应当前窗口")
                        .selected(self.view.notes_zoom.is_none())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_notes_zoom(None, cx);
                            window.focus(&this.focus, cx);
                        })),
                )
            })
            .when(mode == view::ViewMode::Normal, |row| {
                row.child(
                    Button::new("fit-slide")
                        .ghost()
                        .small()
                        .icon(IconName::Maximize)
                        .accessibility_label("适应窗口大小")
                        .tooltip("使幻灯片适应当前窗口")
                        .selected(self.fit)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.fit_to_window(cx);
                            window.focus(&this.focus, cx);
                        })),
                )
            })
            .into_any_element()
    }
}

impl Render for PresentationWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_pending_notes(window, cx);
        self.fit_tables(window);
        let title_bar = self.title_bar(cx);
        let backstage = self
            .backstage
            .map(|page| self.backstage_view(page, window, cx));
        let ribbon = self.ribbon(window, cx);
        let mode = self.view.mode;
        // Where the window is too narrow for 设置形状格式 and the assistant
        // both, the one brought up later covers the other.
        let (format_shown, sidebar_shown) = self.panes_shown(window, cx);
        let work = match mode {
            view::ViewMode::Normal => {
                let pane = self.slide_pane(cx);
                let area = self.slide_area(window, cx);
                let notes = self.notes_pane(cx);
                // 设置形状格式, between the slides and the assistant.
                let format = format_shown.then(|| self.format_pane_view(cx)).flatten();
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(pane)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(area)
                            .children(notes),
                    )
                    .children(format)
                    .into_any_element()
            }
            view::ViewMode::Sorter => h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .child(self.sorter(cx))
                .into_any_element(),
            view::ViewMode::NotesPage => {
                let page = self.notes_page(cx);
                let area = self.area.clone();
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(page)
                    .child(
                        // Where the page has room, for fitting it.
                        canvas(
                            move |bounds, _, _| bounds,
                            move |bounds, _, window, _| {
                                if area.get() != bounds {
                                    area.set(bounds);
                                    window.request_animation_frame();
                                }
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .into_any_element()
            }
        };
        let find_bar = self.find_bar(cx);
        let status = self.status_bar(window, cx);
        v_flex()
            .key_context(CONTEXT)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::new_presentation))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::browse_presentation))
            .on_action(cx.listener(Self::save_presentation))
            .on_action(cx.listener(Self::save_presentation_as))
            .on_action(cx.listener(Self::close_presentation))
            .on_action(cx.listener(Self::print_presentation))
            .map(|root| Self::view_actions(root, cx))
            .map(|root| Self::find_actions(root, cx))
            .on_action(cx.listener(Self::assistant_button))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &ToggleRibbon, w, cx| {
                this.ribbon_collapsed.toggle(w);
                cx.notify();
            }))
            .on_action(cx.listener(Self::start_from_beginning))
            .on_action(cx.listener(Self::start_from_current))
            .on_action(cx.listener(Self::start_presenter_view))
            .on_action(cx.listener(Self::next_slide))
            .on_action(cx.listener(Self::previous_slide))
            .on_action(cx.listener(Self::first_slide))
            .on_action(cx.listener(Self::last_slide))
            .on_action(cx.listener(Self::new_slide))
            .on_action(cx.listener(Self::duplicate_slides))
            .on_action(cx.listener(Self::cut_slides))
            .on_action(cx.listener(Self::copy_slides))
            .on_action(cx.listener(Self::paste_slides))
            .on_action(cx.listener(Self::select_all_objects))
            .on_action(cx.listener(Self::clear_objects))
            .on_action(cx.listener(Self::next_object))
            .on_action(cx.listener(Self::previous_object))
            .on_action(cx.listener(Self::delete_objects))
            .on_action(cx.listener(Self::cut_objects))
            .on_action(cx.listener(Self::copy_objects))
            .on_action(cx.listener(Self::paste_objects))
            .on_action(cx.listener(Self::duplicate_objects))
            .on_action(cx.listener(Self::bring_to_front))
            .on_action(cx.listener(Self::send_to_back))
            .on_action(cx.listener(Self::bring_forward))
            .on_action(cx.listener(Self::send_backward))
            .on_action(cx.listener(Self::nudge_left))
            .on_action(cx.listener(Self::nudge_right))
            .on_action(cx.listener(Self::nudge_up))
            .on_action(cx.listener(Self::nudge_down))
            .on_action(cx.listener(Self::nudge_left_little))
            .on_action(cx.listener(Self::nudge_right_little))
            .on_action(cx.listener(Self::nudge_up_little))
            .on_action(cx.listener(Self::nudge_down_little))
            .on_action(cx.listener(Self::edit_text))
            .on_action(cx.listener(Self::insert_text_box))
            .on_action(cx.listener(Self::insert_picture))
            .on_action(cx.listener(Self::insert_table_dialog))
            .on_action(cx.listener(Self::insert_link))
            .on_action(cx.listener(Self::header_footer))
            .on_action(cx.listener(Self::stop_placing))
            .on_action(cx.listener(Self::stop_editing_text))
            .on_action(cx.listener(Self::text_backspace))
            .on_action(cx.listener(Self::text_delete))
            .on_action(cx.listener(Self::text_new_paragraph))
            .on_action(cx.listener(Self::text_line_break))
            .on_action(cx.listener(Self::text_left))
            .on_action(cx.listener(Self::text_right))
            .on_action(cx.listener(Self::text_up))
            .on_action(cx.listener(Self::text_down))
            .on_action(cx.listener(Self::text_home))
            .on_action(cx.listener(Self::text_end))
            .on_action(cx.listener(Self::text_start))
            .on_action(cx.listener(Self::text_finish))
            .on_action(cx.listener(Self::text_select_left))
            .on_action(cx.listener(Self::text_select_right))
            .on_action(cx.listener(Self::text_select_up))
            .on_action(cx.listener(Self::text_select_down))
            .on_action(cx.listener(Self::text_select_home))
            .on_action(cx.listener(Self::text_select_end))
            .on_action(cx.listener(Self::text_select_all))
            .on_action(cx.listener(Self::text_copy))
            .on_action(cx.listener(Self::text_cut))
            .on_action(cx.listener(Self::text_paste))
            .on_action(cx.listener(Self::text_indent))
            .on_action(cx.listener(Self::text_outdent))
            .on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(Self::toggle_italic))
            .on_action(cx.listener(Self::toggle_underline))
            .on_action(cx.listener(Self::toggle_strike))
            .on_action(cx.listener(Self::grow_font))
            .on_action(cx.listener(Self::shrink_font))
            .on_action(cx.listener(Self::align_left))
            .on_action(cx.listener(Self::align_centre))
            .on_action(cx.listener(Self::align_right))
            .on_action(cx.listener(Self::justify))
            .on_action(cx.listener(Self::clear_formatting))
            .on_key_down(crate::desk::Desk::cycle)
            .child(title_bar)
            .children(crate::desk::Desk::bar(&self.desk, cx))
            .map(|root| match backstage {
                // 文件's backstage covers the ribbon, the slides and the
                // status bar, as in PowerPoint.
                Some(backstage) => root.child(div().flex_1().min_h_0().child(backstage)),
                None => root
                    .child(ribbon)
                    .child(div().flex_1().min_h_0().child({
                        let file = v_flex()
                            .size_full()
                            .min_w_0()
                            .children(find_bar)
                            .child(work)
                            .into_any_element();
                        let main = if sidebar_shown {
                            self.sidebar.beside(file)
                        } else {
                            file
                        };
                        self.desk.read(cx).beside(main, window, cx)
                    }))
                    .child(status),
            })
            .children(self.context_menu.as_ref().map(neo_ui::PointMenu::render))
    }
}
