//! A workbook's window, as Excel lays one out: the title bar with save,
//! undo and redo, the formula bar with the name box, the grid of the sheet
//! shown, the sheet tabs, and a status bar with the selection's average,
//! count and sum, and the zoom. Workbooks open from the command line, from
//! a document window's 文件 → 打开, or Ctrl+O here, each in its own window,
//! and are saved in the format they came in, or as `.kns`, `.xlsx` or
//! `.csv`.

mod arguments;
mod arrays;
mod assistant;
mod autosave;
mod calculation;
mod charts;
mod find;
mod formulas;
mod functions;
mod grid;
mod keys;
mod letters;
mod lines;
mod marks;
mod names;
mod objects;
mod paste;
mod print;
mod ribbon;
mod sheets;
mod sort;
#[cfg(test)]
mod tests;
mod typing;
mod unsaved;
mod view;

use crate::assistant::{Sidebar, SidebarHost as _};
use crate::file_window::undo_tooltip;
use crate::workspace;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use grid::SheetGrid;
use kernova_format::{FileKind, FileStamp, WorkbookFormat};
#[cfg(test)]
use kernova_sheet::{CellRange, CellRef};
use kernova_sheet::{CellStyle, Revision, SheetId, Workbook};
use neo_ui::chrome::Titlebar;
use neo_ui::grid::{DataGrid, EditMode, FormulaBar, GridEvent, GridSelection, GridViewState};
use neo_ui::{Button, SheetTab, SheetTabs, Toast, ZoomControl};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
pub use typing::TypingPrefs;

actions!(
    kernova_workbook,
    [
        NewWorkbook,
        OpenFile,
        SaveWorkbook,
        SaveWorkbookAs,
        CloseWorkbook,
        UndoEdit,
        RedoEdit
    ]
);

const CONTEXT: &str = "Workbook";

/// The zoom the grid draws at, from 10% to 400%, as in Excel.
const LEAST_ZOOM: f32 = 10.;
const MOST_ZOOM: f32 = 400.;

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
            crate::shortcuts::binding(0, NewWorkbook, CONTEXT, cx),
            crate::shortcuts::binding(1, SaveWorkbook, CONTEXT, cx),
            crate::shortcuts::binding(2, SaveWorkbookAs, CONTEXT, cx),
        ]);
    });
    cx.bind_keys([
        // Ctrl+N makes another blank workbook, as in Excel.
        KeyBinding::new(key("cmd-o", "ctrl-f12"), OpenFile, Some(CONTEXT)),
        // Excel's, as Word's: F12 saves as, Shift+F12 saves.
        KeyBinding::new(key("cmd-s", "shift-f12"), SaveWorkbook, Some(CONTEXT)),
        KeyBinding::new(key("cmd-w", "ctrl-w"), CloseWorkbook, Some(CONTEXT)),
        KeyBinding::new("ctrl-f4", CloseWorkbook, Some(CONTEXT)),
        KeyBinding::new(key("cmd-z", "ctrl-z"), UndoEdit, Some(CONTEXT)),
        KeyBinding::new(key("cmd-shift-z", "ctrl-y"), RedoEdit, Some(CONTEXT)),
        KeyBinding::new(key("cmd-y", "ctrl-shift-z"), RedoEdit, Some(CONTEXT)),
    ]);
    ribbon::bind_keys(cx);
    lines::bind_keys(cx);
    paste::bind_keys(cx);
    find::bind_keys(cx);
    print::bind_keys(cx);
    sort::bind_keys(cx);
    arrays::bind_keys(cx);
    calculation::bind_keys(cx);
    formulas::bind_keys(cx);
    names::bind_keys(cx);
    keys::bind_keys(cx);
    objects::bind_keys(cx);
    charts::bind_keys(cx);
    crate::assistant::bind_keys(CONTEXT, cx);
}

/// Whether a file holds a workbook: by its extension, or by its content
/// when the extension is not one Kernova knows.
pub fn is_workbook(path: &Path) -> bool {
    let kind = FileKind::from_path(path).or_else(|| {
        if kernova_text::raw_candidate(path) {
            return None;
        }
        std::fs::read(path)
            .ok()
            .and_then(|bytes| FileKind::detect(path, &bytes))
    });
    kind == Some(FileKind::Workbook)
}

/// Opens a file in a window of its kind: a workbook in a workbook window,
/// a presentation in a presentation window, anything else in a document
/// window.
pub fn open_file(path: PathBuf, cx: &mut App) {
    if crate::slides::open_in_own_window(&path, cx) {
        return;
    }
    let opening = workspace::open_window(cx);
    cx.spawn(async move |cx| {
        let (window, workspace) = opening.await?;
        window.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.open_path(path, window, cx));
        })?;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

/// Opens a workbook from a file in a window of its own.
pub fn open_workbook(path: PathBuf, cx: &mut App) {
    let opening = open_window(cx);
    cx.spawn(async move |cx| {
        let (window, book) = opening.await?;
        window.update(cx, |_, window, cx| {
            book.update(cx, |book, cx| book.load(path, window, cx));
        })?;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

/// Opens a window with a blank workbook.
pub fn open_window(
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<WorkbookWindow>)>> {
    let options = WindowOptions {
        window_bounds: Some(crate::state::centered(size(px(1100.), px(760.)), cx)),
        titlebar: Some(workspace::titlebar_options()),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(480.), px(320.))),
        app_id: Some("kernova".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| WorkbookWindow::new(window, cx))
    })
}

/// The file a workbook came from or was saved to.
#[derive(Clone, Debug)]
struct SheetFile {
    path: PathBuf,
    format: WorkbookFormat,
    /// What could not be imported, which saving over the file would lose;
    /// empty once the user agreed to that or saved elsewhere. Only copies
    /// that an older Kernova kept after a crash have any: a workbook takes
    /// what it does not show along.
    dropped: Vec<String>,
    /// The file as it was when it was opened or saved here.
    stamp: Option<FileStamp>,
}

pub struct WorkbookWindow {
    grid: Entity<DataGrid<SheetGrid>>,
    file: Option<SheetFile>,
    busy: bool,
    /// Set once the user agreed to close, so the next close goes through.
    closing: bool,
    /// Each sheet's selection and scroll, to come back to, as Excel keeps
    /// them.
    views: HashMap<SheetId, GridViewState>,
    /// The tab being renamed.
    renaming: Option<u64>,
    bar_expanded: bool,
    /// The formula found going round in a circle, to say so once.
    circle: Option<(SheetId, kernova_sheet::CellRef)>,
    /// A CSV file the user agreed to keep only one sheet's values in.
    csv_agreed: Option<(PathBuf, crate::preflight::Report)>,
    /// A file the user agreed to save without macros.
    macros_agreed: Option<PathBuf>,
    /// The ribbon's 开始 tab: its lists, colours and format painter.
    home: ribbon::HomeTab,
    /// The right-click menu, while it is open.
    context_menu: Option<neo_ui::PointMenu>,
    find: find::FindBar,
    repeating: keys::Repeating,
    /// 函数参数, while a function's are filled in.
    arguments: Option<arguments::Arguments>,
    /// The charts, shapes and pictures over the sheet shown.
    objects: objects::Objects,
    /// The galleries of 插入 → 图表.
    chart_menus: crate::charts::ChartMenus,
    print: print::PrintState,
    /// 视图 → 编辑栏.
    formula_bar_shown: bool,
    /// Where the sheet was last drawn, for 缩放到选定区域.
    sheet_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// The AI assistant beside the sheet.
    sidebar: Sidebar,
    desk: Entity<crate::desk::Desk>,
    print_preview: Entity<crate::preview::Preview>,
    /// The copy kept for after a crash.
    autosave: Option<crate::recovery::Autosave<Revision>>,
    _subscriptions: Vec<Subscription>,
}

impl WorkbookWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let letters = Rc::new(letters::Letters::of(window));
        let grid = cx.new(|cx| {
            let usual = letters.usual();
            let book = SheetGrid::new(Workbook::new()).with_letters(letters);
            let mut grid = DataGrid::new(book, window, cx);
            let size = letters::text_size(&CellStyle::default());
            grid.set_default_font(usual, px(size), cx);
            SheetGrid::push_shape(&mut grid, cx);
            grid
        });
        let heard = cx.subscribe_in(&grid, window, Self::grid_event);
        let changed = cx.observe_in(&grid, window, |this, grid, window, cx| {
            if grid.read(cx).delegate().changed {
                grid.update(cx, |grid, cx| {
                    grid.delegate_mut().changed = false;
                    SheetGrid::push_shape(grid, cx);
                    grid.refresh(cx);
                });
                if this.find.is_open() {
                    this.refresh_found(cx);
                }
            }
            let (pasted, problem, objects) = grid.update(cx, |grid, _| {
                let book = grid.delegate_mut();
                let objects = std::mem::take(&mut book.objects_pasted);
                (book.pasted.take(), book.problem.take(), objects)
            });
            if objects {
                this.paste_objects(&objects::PasteObjects, window, cx);
            }
            if let Some(range) = pasted {
                this.select_pasted(range, cx);
            }
            if let Some(problem) = problem {
                this.notify(Toast::error(problem), window, cx);
            }
            this.warn_of_circles(window, cx);
            this.update_title(window, cx);
            cx.notify();
        });
        let edit = grid.read(cx).edit();
        let typed = cx.observe(&edit, |this, edit, cx| {
            // Typing into a cell leaves the pane for it.
            if edit.read(cx).is_editing() && this.arguments.take().is_some() {
                this.show_in_bar(None, cx);
            }
            cx.notify();
        });
        // The look follows the system from light to dark and back, unless
        // light or dark was picked in 设置.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            crate::settings::system_appearance_changed(window, cx)
        });
        let book = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            book.update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        window.focus(&grid.focus_handle(cx), cx);
        #[cfg(test)]
        tests::OPENED.with(|opened| opened.borrow_mut().push(cx.entity().downgrade()));
        let mut this = WorkbookWindow {
            grid,
            file: None,
            busy: false,
            closing: false,
            views: HashMap::new(),
            renaming: None,
            bar_expanded: false,
            circle: None,
            csv_agreed: None,
            macros_agreed: None,
            home: ribbon::HomeTab::new(window),
            context_menu: None,
            find: find::FindBar::new(window, cx),
            repeating: Default::default(),
            arguments: None,
            objects: objects::Objects::new(window, cx),
            chart_menus: Default::default(),
            print: print::PrintState::new(cx),
            formula_bar_shown: true,
            sheet_bounds: Rc::default(),
            sidebar: Sidebar::new(cx),
            desk: crate::desk::Desk::register(
                window,
                cx,
                |this, cx, q| {
                    if this.private_file() {
                        return Vec::new();
                    }
                    let book = &this.grid.read(cx).delegate().workbook;
                    book.sheets()
                        .iter()
                        .flat_map(|s| {
                            book.filled(s.id()).filter_map(move |(at, v)| {
                                Some((
                                    crate::desk::Location::Sheet(s.id(), at),
                                    format!(
                                        "{}!{at}　{}",
                                        s.name(),
                                        crate::desk::excerpt(&v.display(), q)?
                                    ),
                                ))
                            })
                        })
                        .take(20)
                        .collect()
                },
                |this, loc, w, cx| {
                    if let crate::desk::Location::Sheet(sheet, at) = loc
                        && this.select_sheet(sheet, w, cx)
                    {
                        this.close_backstage(w, cx);
                        this.grid.update(cx, |grid, cx| {
                            grid.set_selection(GridSelection::cell(grid::to_cell(at)), cx)
                        });
                        this.focus_grid(w, cx);
                        cx.notify();
                    }
                },
            ),
            print_preview: cx.new(|_| crate::preview::Preview::default()),
            autosave: None,
            _subscriptions: vec![heard, changed, typed, appearance],
        };
        this.update_title(window, cx);
        this.start_autosave(window, cx);
        crate::agents::join(window, cx);
        this
    }

    fn sheet_grid<'a>(&self, cx: &'a App) -> &'a SheetGrid {
        self.grid.read(cx).delegate()
    }

    fn private_file(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| kernova_text::sensitive(&f.path))
    }
    fn is_modified(&self, cx: &App) -> bool {
        self.sheet_grid(cx).is_modified()
    }

    pub(crate) fn display_name(&self) -> String {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名工作簿".to_owned())
    }

    fn update_title(&self, window: &mut Window, cx: &mut App) {
        let modified = if self.is_modified(cx) { "*" } else { "" };
        crate::desk::Desk::label(
            &self.desk,
            format!("{}{}", self.display_name(), modified),
            cx,
        );
        window.set_window_title(&format!("{}{} - Kernova", self.display_name(), modified));
    }

    /// Gives the keys back to the sheet: to the objects selected over it,
    /// or to its cells.
    fn focus_grid(&self, window: &mut Window, cx: &mut App) {
        self.focus_sheet(window, cx);
    }

    fn notify(&self, toast: Toast, window: &mut Window, cx: &mut App) {
        window.push_notification(toast, cx);
    }

    /// Asks a question in the window and calls `answered` with the index of
    /// the answer.
    fn ask(
        &self,
        question: Asked,
        window: &mut Window,
        cx: &mut Context<Self>,
        answered: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Asked {
            title,
            detail,
            answers,
            escape,
        } = question;
        let book = cx.entity().downgrade();
        let asked = detail
            .into_iter()
            .fold(neo_ui::Question::new(title), |asked, line| {
                asked.detail(line)
            });
        let asked = answers
            .iter()
            .fold(asked, |asked, (label, answer)| match answer {
                Answer::Primary => asked.primary(*label),
                Answer::Danger => asked.danger(*label),
                Answer::Normal => asked.answer(*label),
            });
        asked
            .escape(escape)
            .w(px(440.))
            .ask(window, cx, move |index, window, cx| {
                let _ = book.update(cx, |this, cx| answered(this, index, window, cx));
            });
    }

    // ----- Editing ---------------------------------------------------------

    fn undo(&mut self, _: &UndoEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            grid.cancel_edit(window, cx);
            if grid.delegate_mut().undo() {
                cx.notify();
            }
        });
        self.after_history(window, cx);
    }

    /// Ctrl+Y: with nothing to redo, it repeats, as in Excel.
    fn redo(&mut self, _: &RedoEdit, window: &mut Window, cx: &mut Context<Self>) {
        let redone = self.grid.update(cx, |grid, cx| {
            grid.cancel_edit(window, cx);
            let redone = grid.delegate_mut().redo();
            if redone {
                cx.notify();
            }
            redone
        });
        if !redone && self.repeat(window, cx) {
            return;
        }
        self.after_history(window, cx);
    }

    /// After an undo or a redo the sheet shown may be another, as when a
    /// sheet's adding is undone.
    fn after_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_grid(window, cx);
        cx.notify();
    }

    fn grid_event(
        &mut self,
        grid: &Entity<DataGrid<SheetGrid>>,
        event: &GridEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GridEvent::ColumnsResized { cols, size } => {
                let width = grid::column_chars(f32::from(*size));
                let cols = cols.clone();
                grid.update(cx, |grid, cx| {
                    let book = grid.delegate_mut();
                    let sheet = book.sheet;
                    let _ = book.edit(|tx| {
                        for col in cols {
                            tx.set_column_width(sheet, col, Some(width))?;
                        }
                        Ok(())
                    });
                    cx.notify();
                });
            }
            GridEvent::RowsResized { rows, size } => {
                let height = grid::row_points(f32::from(*size));
                let rows = rows.clone();
                grid.update(cx, |grid, cx| {
                    let book = grid.delegate_mut();
                    let sheet = book.sheet;
                    let _ = book.edit(|tx| {
                        for row in rows {
                            tx.set_row_height(sheet, row, Some(height))?;
                        }
                        Ok(())
                    });
                    cx.notify();
                });
            }
            GridEvent::ContextMenu { hit, position } => {
                let (hit, position) = (*hit, *position);
                cx.defer_in(window, move |this, window, cx| {
                    this.open_context_menu(hit, position, window, cx)
                });
            }
            GridEvent::FillRequested { from, to } => {
                let (from, to) = (*from, *to);
                cx.defer_in(window, move |this, window, cx| {
                    this.fill_by_handle(from, to, window, cx)
                });
            }
            GridEvent::ZoomBy(notches) => {
                let now = grid.read(cx).zoom() * 100.;
                // Excel's Ctrl+wheel moves by 15% a notch.
                let percent = ((now + notches * 15.) / 5.).round() * 5.;
                self.set_zoom(percent, cx);
            }
            GridEvent::SelectionChanged => {
                cx.defer_in(window, |this, window, cx| this.cells_picked(window, cx));
                cx.notify();
            }
            _ => cx.notify(),
        }
    }

    fn set_zoom(&mut self, percent: f32, cx: &mut Context<Self>) {
        let percent = percent.clamp(LEAST_ZOOM, MOST_ZOOM).round();
        self.grid.update(cx, |grid, cx| {
            grid.delegate_mut().set_zoom(percent as u16);
            grid.set_zoom(percent / 100., cx);
        });
        cx.notify();
    }

    // ----- Sheets ----------------------------------------------------------

    /// Shows another sheet, with the selection and the scroll it had, and
    /// goes to it. What was being typed is kept; a formula that is not
    /// finished keeps its own sheet shown. Whether `sheet` is shown now.
    fn select_sheet(
        &mut self,
        sheet: SheetId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.commit_typing(window, cx);
        if self.grid.read(cx).edit().read(cx).is_editing() {
            return self.sheet_grid(cx).sheet == sheet;
        }
        if self.show_sheet(sheet, window, cx) {
            self.focus_grid(window, cx);
        }
        self.sheet_grid(cx).sheet == sheet
    }

    /// Shows another sheet; whether it was another.
    fn show_sheet(&mut self, sheet: SheetId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (now, state) = {
            let grid = self.grid.read(cx);
            (grid.delegate().sheet, grid.view_state())
        };
        if now == sheet || self.sheet_grid(cx).workbook.sheet(sheet).is_none() {
            return false;
        }
        self.views.insert(now, state);
        self.objects.leave();
        let restored = self.views.get(&sheet).cloned();
        self.grid.update(cx, |grid, cx| {
            grid.cancel_edit(window, cx);
            grid.delegate_mut().sheet = sheet;
            SheetGrid::push_shape(grid, cx);
            match restored {
                Some(state) => grid.restore(state, cx),
                None => grid.set_selection(GridSelection::cell(Default::default()), cx),
            }
            grid.refresh(cx);
        });
        cx.notify();
        true
    }

    fn add_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_sheet_at(None, window, cx);
    }

    /// Adds a sheet before the one at `index`, or after them all.
    fn add_sheet_at(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let added = self.grid.update(cx, |grid, _| {
            grid.delegate_mut().edit(|tx| tx.add_sheet(None, index))
        });
        match added {
            Ok(sheet) => {
                self.select_sheet(sheet, window, cx);
            }
            Err(error) => self.notify(Toast::error(error.to_string()), window, cx),
        }
    }

    fn rename_sheet(
        &mut self,
        sheet: SheetId,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let name = name.trim().to_owned();
        let renamed = self.grid.update(cx, |grid, cx| {
            let renamed = grid.delegate_mut().edit(|tx| tx.rename_sheet(sheet, &name));
            cx.notify();
            renamed
        });
        renamed.map_err(|error| error.to_string().into())
    }

    fn move_sheet(&mut self, sheet: SheetId, before: Option<SheetId>, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheets = book.workbook.sheets();
            let Some(from) = sheets.iter().position(|kept| kept.id() == sheet) else {
                return;
            };
            let before = before
                .and_then(|before| sheets.iter().position(|kept| kept.id() == before))
                .unwrap_or(sheets.len());
            let to = if before > from { before - 1 } else { before };
            let _ = book.edit(|tx| tx.move_sheet(sheet, to));
            cx.notify();
        });
    }

    /// The name box: a cell (`B3`) or a range (`B3:D7`) to select.
    #[cfg(test)]
    fn go_to(&mut self, name: &str, cx: &mut Context<Self>) -> Result<(), SharedString> {
        let name = name.trim();
        let range = name
            .parse::<CellRange>()
            .ok()
            .or_else(|| name.parse::<CellRef>().ok().map(CellRange::cell))
            .ok_or_else(|| SharedString::from(format!("“{name}”不是有效的单元格引用。")))?;
        let start = grid::to_cell(range.start);
        let end = grid::to_cell(range.end);
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(GridSelection::range(start, end), cx)
        });
        cx.notify();
        Ok(())
    }

    // ----- Opening ---------------------------------------------------------

    fn new_workbook(&mut self, _: &NewWorkbook, _: &mut Window, cx: &mut Context<Self>) {
        open_window(cx).detach_and_log_err(cx);
    }

    /// Ctrl+O: a file from a folder, opened in a window of its kind.
    fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("打开".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = cx.update(|_, cx| open_file(path, cx));
            }
        })
        .detach();
    }

    pub(crate) fn apply_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_sheets("无法创建预算表", window, cx, crate::templates::budget);
        self.update_title(window, cx);
    }
    /// Reads a workbook into this window.
    pub(crate) fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = path.clone();
            async move { kernova_format::workbook::open_for_editing(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok((format, imported, stamp)) => {
                        crate::state::update(cx, |state| state.recent.add(&path));
                        this.file = Some(SheetFile {
                            path,
                            format,
                            dropped: Vec::new(),
                            stamp: Some(stamp),
                        });
                        let told = workspace::told_on_opening(&imported.kept, &imported.warnings);
                        this.csv_agreed = None;
                        this.views.clear();
                        this.objects.reset();
                        this.grid.update(cx, |grid, cx| {
                            let letters = grid.delegate().letters.clone();
                            let book = SheetGrid::new(imported.workbook);
                            *grid.delegate_mut() = book.with_letters(letters);
                            SheetGrid::push_shape(grid, cx);
                            grid.set_selection(GridSelection::cell(Default::default()), cx);
                            grid.refresh(cx);
                        });
                        crate::agents::file_replaced(cx);
                        this.sidebar.file_replaced(cx);
                        this.update_title(window, cx);
                        this.focus_grid(window, cx);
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

    // ----- Saving ----------------------------------------------------------

    fn save_workbook(&mut self, _: &SaveWorkbook, window: &mut Window, cx: &mut Context<Self>) {
        self.save(false, window, cx);
    }

    fn save_workbook_as(
        &mut self,
        _: &SaveWorkbookAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        self.choose_save_path(false, window, cx);
    }

    /// Keeps what is being typed into a cell before saving, as Excel does.
    fn commit_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            if grid.edit().read(cx).is_editing() {
                let _ = grid.commit_edit(neo_ui::grid::CommitMove::Stay, window, cx);
            }
        });
    }

    /// Before a dialog opens: what is being typed is kept, and the grid has
    /// the focus, which comes back to it when the dialog closes. A menu
    /// that the dialog was asked from is gone by then.
    fn before_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        self.focus_grid(window, cx);
    }

    /// Saves to the workbook's file, or asks for one; `then_close` closes
    /// the window once it is saved.
    fn save(&mut self, then_close: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        match self.file.clone().filter(|file| file.stamp.is_some()) {
            Some(file) => self.write(file, then_close, window, cx),
            None => self.choose_save_path(then_close, window, cx),
        }
    }

    fn choose_save_path(&mut self, then_close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let name = match &self.file {
            Some(file) if file.stamp.is_none() => crate::output::recovered_name(&file.path),
            Some(_) => self.display_name(),
            None => "未命名工作簿.kns".to_owned(),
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
            let detected = WorkbookFormat::from_path(&path);
            let format = detected.unwrap_or(WorkbookFormat::Native);
            let suffix = detected.is_none().then(|| format.extension());
            let _ = this.update_in(cx, |this, window, cx| {
                crate::output::destination(
                    this,
                    path,
                    suffix,
                    window,
                    cx,
                    move |this, path, window, cx| {
                        let file = SheetFile {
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
    /// something: what could not be imported from the file it came from,
    /// or, in a CSV file, every sheet but the one shown, its formulas and
    /// its formatting.
    fn write(
        &mut self,
        file: SheetFile,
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
        file: SheetFile,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if file.format == WorkbookFormat::Csv {
            let report = crate::preflight::sheet(&self.sheet_grid(cx).workbook, true);
            let summary = report.summary();
            if !summary.is_empty()
                && !self
                    .csv_agreed
                    .as_ref()
                    .is_some_and(|(path, losses)| *path == file.path && *losses == report)
            {
                let sheet = self.sheet_grid(cx).current_sheet().name().to_owned();
                let mut detail = vec![format!("CSV 只保存当前工作表“{sheet}”中显示的值。")];
                detail.extend(summary);
                detail.push(
                    "要保留全部内容，请另存为 Kernova 表格（.kns）或 Excel 工作簿（.xlsx）。"
                        .into(),
                );
                self.ask(
                    Asked {
                        title: format!("“{name}”是 CSV 文件，保存后会丢失部分内容"),
                        detail,
                        answers: &[
                            ("另存为…", Answer::Primary),
                            ("仍然保存为 CSV", Answer::Danger),
                            ("取消", Answer::Normal),
                        ],
                        escape: 2,
                    },
                    window,
                    cx,
                    move |this, answer, window, cx| match answer {
                        0 => this.choose_save_path(then_close, window, cx),
                        1 => {
                            this.csv_agreed = Some((file.path.clone(), report.clone()));
                            this.write_after_import_check(file.clone(), then_close, window, cx)
                        }
                        _ => {}
                    },
                );
                return;
            }
        }
        let macros_go = self.macros_agreed.as_ref() != Some(&file.path)
            && kernova_format::workbook::loses_macros(
                &file.path,
                file.format,
                &self.sheet_grid(cx).workbook,
            );
        if macros_go {
            self.ask(
                Asked {
                    title: format!("“{name}”里不能有宏"),
                    detail: vec![
                        "这个工作簿带着宏。Kernova 不运行宏，只替你留着；.xlsx 格式的文件放不下它们。"
                            .into(),
                        "要留着宏，请存成 .xlsm。".into(),
                    ],
                    answers: &[
                        ("存成 .xlsm…", Answer::Primary),
                        ("去掉宏再保存", Answer::Danger),
                        ("取消", Answer::Normal),
                    ],
                    escape: 2,
                },
                window,
                cx,
                move |this, answer, window, cx| match answer {
                    0 => {
                        let name = file.path.with_extension("xlsm");
                        let name = name.file_name().unwrap_or_default().to_string_lossy();
                        this.choose_save_path_as(&name, then_close, window, cx)
                    }
                    1 => {
                        this.macros_agreed = Some(file.path.clone());
                        this.write_after_import_check(file.clone(), then_close, window, cx)
                    }
                    _ => {}
                },
            );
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
        file: SheetFile,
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
        mut file: SheetFile,
        known: Option<FileStamp>,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        file.dropped.clear();
        self.calculate_before_saving(cx);
        let book = self.sheet_grid(cx);
        // What is changed after the save is not in it.
        let (workbook, revision) = (book.workbook_to_save(), book.revision());
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn({
            let path = file.path.clone();
            async move {
                crate::versions::save(&path, known.as_ref(), || {
                    kernova_format::workbook::save_checked(
                        &path,
                        file.format,
                        &workbook,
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
                        this.grid
                            .update(cx, |grid, _| grid.delegate_mut().mark_saved(revision));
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
                        if then_close && this.is_modified(cx) {
                            // Changed meanwhile, as by the assistant.
                            let file = this.file.clone().expect("just saved");
                            let known = file.stamp.clone();
                            return this.write_now(file, known, true, window, cx);
                        }
                        if then_close {
                            this.closing = true;
                            window.remove_window();
                        }
                    }
                    Err(error) => this.could_not_save(error, &file, then_close, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- Closing ---------------------------------------------------------

    fn close_workbook(&mut self, _: &CloseWorkbook, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing || !self.is_modified(cx) {
            return true;
        }
        self.ask(
            Asked {
                title: format!("是否保存对“{}”的更改？", self.display_name()),
                detail: vec!["如果不保存，所做的更改将会丢失。".into()],
                answers: &[
                    ("保存", Answer::Primary),
                    ("不保存", Answer::Normal),
                    ("取消", Answer::Normal),
                ],
                escape: 2,
            },
            window,
            cx,
            |this, answer, window, cx| match answer {
                0 => this.save(true, window, cx),
                1 => {
                    this.closing = true;
                    window.remove_window();
                }
                _ => {}
            },
        );
        false
    }
}

/// A question for the user: what each answer does is the caller's.
struct Asked {
    title: String,
    /// Lines below the title: what the answer decides.
    detail: Vec<String>,
    answers: &'static [(&'static str, Answer)],
    /// The answer Escape gives.
    escape: usize,
}

/// How a question's answer looks.
#[derive(Clone, Copy)]
enum Answer {
    Primary,
    Danger,
    Normal,
}

/// A number as Excel's status bar shows it.
fn status_number(n: f64) -> String {
    kernova_sheet::format::general(n)
}

impl WorkbookWindow {
    fn title_bar(&self, cx: &mut Context<Self>) -> Titlebar {
        let theme = cx.theme();
        let (foreground, muted) = (theme.foreground, theme.muted_foreground);
        let book = self.sheet_grid(cx);
        let (modified, can_undo, can_redo) = (book.is_modified(), book.can_undo(), book.can_redo());
        let undo_tooltip = undo_tooltip(book.undo_origin());
        let name = div()
            .id("workbook-title")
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
            .on_click(
                cx.listener(|this, _, window, cx| this.save_workbook(&SaveWorkbook, window, cx)),
            );
        let undo = Button::new("undo")
            .ghost()
            .icon(IconName::Undo2)
            .accessibility_label("撤销")
            .tooltip(undo_tooltip)
            .disabled(!can_undo)
            .on_click(cx.listener(|this, _, window, cx| this.undo(&UndoEdit, window, cx)));
        let redo = Button::new("redo")
            .ghost()
            .icon(IconName::Redo2)
            .accessibility_label("重做")
            .tooltip("重做 (Ctrl+Y)")
            .disabled(!can_redo)
            .on_click(cx.listener(|this, _, window, cx| this.redo(&RedoEdit, window, cx)));
        let titlebar = Titlebar::new("Kernova", mark)
            .navigation(false)
            .mode_toggle(false)
            .push_left(save)
            .push_left(undo)
            .push_left(redo)
            .center(name)
            .push_right(self.sidebar.button(cx));
        let titlebar = if let Some(f) = &self.file
            && f.format == WorkbookFormat::Csv
        {
            let path = f.path.clone();
            titlebar.push_left(
                Button::new("open-csv-source")
                    .compact()
                    .ghost()
                    .label("原文")
                    .tooltip("在文本窗口打开磁盘上的 CSV")
                    .on_click(move |_, _, cx| crate::workspace::text::open_raw(path.clone(), cx)),
            )
        } else {
            titlebar
        };
        if !cfg!(target_os = "linux") {
            return titlebar;
        }
        let book = cx.entity().downgrade();
        titlebar
            .on_minimize(|window, _| window.minimize_window())
            .on_maximize(|window, _| window.zoom_window())
            .on_close(move |window, cx| {
                let close = book
                    .update(cx, |this, cx| this.should_close(window, cx))
                    .unwrap_or(true);
                if close {
                    window.remove_window();
                }
            })
    }

    fn formula_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let edit = self.grid.read(cx).edit();
        let names: Rc<[SharedString]> = self
            .sheet_grid(cx)
            .workbook
            .names()
            .map(|defined| SharedString::from(defined.name.clone()))
            .collect();
        let (go_to, insert, expand) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        div()
            .id("formula-bar")
            .flex_shrink_0()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                FormulaBar::new("formula", &edit)
                    .names(names)
                    .on_go_to(move |name, window, cx| {
                        go_to
                            .update(cx, |this, cx| this.name_box_go_to(name, window, cx))
                            .unwrap_or(Ok(()))
                    })
                    .on_insert_function(move |window, cx| {
                        let _ =
                            insert.update(cx, |this, cx| this.function_or_arguments(window, cx));
                    })
                    .expanded(self.bar_expanded)
                    .on_expand_change(move |expanded, _, cx| {
                        let _ = expand.update(cx, |this, cx| {
                            this.bar_expanded = expanded;
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    fn sheet_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let book = self.sheet_grid(cx);
        let tabs: Vec<SheetTab> = book
            .workbook
            .sheets()
            .iter()
            .filter(|sheet| !sheet.hidden())
            .map(|sheet| {
                SheetTab::new(sheet.id().0, sheet.name().to_owned()).colour(
                    sheet.props().tab_color.map(|color| {
                        Hsla::from(Rgba {
                            r: f32::from(color.r) / 255.,
                            g: f32::from(color.g) / 255.,
                            b: f32::from(color.b) / 255.,
                            a: 1.,
                        })
                    }),
                )
            })
            .collect();
        let active = book.sheet.0;
        let view = cx.entity().downgrade();
        let (select, renaming, rename, reorder, add) = (
            view.clone(),
            view.clone(),
            view.clone(),
            view.clone(),
            view.clone(),
        );
        let (delete, menu) = (view.clone(), view);
        div()
            .id("sheet-tab-row")
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                SheetTabs::new("sheet-tabs")
                    .tabs(tabs)
                    .active(active)
                    .renaming(self.renaming)
                    .on_select(move |key, window, cx| {
                        let _ = select
                            .update(cx, |this, cx| this.select_sheet(SheetId(key), window, cx));
                    })
                    .on_renaming_change(move |key, _, cx| {
                        let _ = renaming.update(cx, |this, cx| {
                            this.renaming = key;
                            cx.notify();
                        });
                    })
                    .on_rename(move |key, name, _, cx| {
                        rename
                            .update(cx, |this, cx| this.rename_sheet(SheetId(key), name, cx))
                            .unwrap_or(Ok(()))
                    })
                    .on_reorder(move |key, before, _, cx| {
                        let _ = reorder.update(cx, |this, cx| {
                            this.move_sheet(SheetId(key), before.map(SheetId), cx)
                        });
                    })
                    .on_add(move |window, cx| {
                        let _ = add.update(cx, |this, cx| this.add_sheet(window, cx));
                    })
                    .on_delete(move |key, window, cx| {
                        let _ = delete
                            .update(cx, |this, cx| this.delete_sheet(SheetId(key), window, cx));
                    })
                    .context_menu(move |key, tab, _, cx| {
                        WorkbookWindow::sheet_menu(&menu, SheetId(key), tab, cx)
                    }),
            )
            .into_any_element()
    }

    /// Excel's status bar: the mode at the left; the average, count and sum
    /// of what is selected, and the zoom, at the right.
    fn status_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let grid = self.grid.read(cx);
        let selection = grid.selection().clone();
        let mode = grid.edit().read(cx).mode();
        let percent = grid.zoom() * 100.;
        let book = grid.delegate();
        let several = !selection.bounds().is_cell() || selection.ranges().len() > 1;
        let summary = several.then(|| book.summary(&selection));
        let filtered = self.filter_status(cx);
        let mode: SharedString = match mode {
            None => filtered.map_or("就绪".into(), SharedString::from),
            Some(EditMode::Enter) => "输入".into(),
            Some(EditMode::Edit) => "编辑".into(),
            Some(EditMode::Point) => "点".into(),
        };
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
                    .id("status-mode")
                    .flex_shrink_0()
                    .child(mode)
                    .test_support(),
            )
            .children(self.calculation_status(cx))
            .child(div().flex_1())
            .when(self.busy, |row| {
                row.child(div().flex_shrink_0().child("正在处理…"))
            })
            .when_some(
                summary.filter(|summary| summary.count > 0),
                |row, summary| {
                    let average = (summary.numbers > 0)
                        .then(|| status_number(summary.sum / summary.numbers as f64));
                    row.when_some(average, |row, average| {
                        row.child(div().flex_shrink_0().child(format!("平均值：{average}")))
                    })
                    .child(
                        div()
                            .id("status-count")
                            .flex_shrink_0()
                            .child(format!("计数：{}", summary.count))
                            .test_support(),
                    )
                    .when(summary.numbers > 0, |row| {
                        row.child(
                            div()
                                .id("status-sum")
                                .flex_shrink_0()
                                .child(format!("求和：{}", status_number(summary.sum)))
                                .test_support(),
                        )
                    })
                },
            )
            .children(crate::agents::status(cx))
            .child(
                ZoomControl::new("zoom", percent)
                    .range(LEAST_ZOOM, MOST_ZOOM)
                    .centred_on(100.)
                    .slider_shown(roomy)
                    .on_change(cx.listener(|this, asked: &f32, window, cx| {
                        let by_key = window.last_input_was_keyboard();
                        this.set_zoom(*asked, cx);
                        if !by_key {
                            this.focus_grid(window, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    /// The cell the name box and the tests read: the active one.
    #[cfg(test)]
    fn active_cell(&self, cx: &App) -> String {
        neo_ui::grid::a1_cell(self.grid.read(cx).selection().active()).to_string()
    }
}

impl Render for WorkbookWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.outline_spill(cx);
        let title_bar = self.title_bar(cx);
        let ribbon = self.ribbon(window, cx);
        let formula_bar = self.formula_bar(cx);
        let tabs = self.sheet_tabs(cx);
        let status = self.status_bar(window, cx);
        let find_bar = self.find_bar(cx);
        let sheet = self.sheet_area(cx);
        let backstage = self
            .print
            .backstage
            .map(|page| self.backstage_view(page, window, cx));
        let root = Self::name_actions(
            Self::formula_actions(
                Self::sort_actions(
                    Self::print_actions(
                        Self::find_actions(
                            Self::paste_actions(
                                Self::chart_actions(
                                    Self::line_actions(Self::format_actions(v_flex(), cx), cx),
                                    cx,
                                ),
                                cx,
                            ),
                            cx,
                        ),
                        cx,
                    ),
                    cx,
                ),
                cx,
            ),
            cx,
        );
        let root = Self::calculation_actions(root, cx);
        let root = Self::key_actions(root, cx);
        root.key_context(CONTEXT)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::enter_array))
            .on_action(cx.listener(Self::new_workbook))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::save_workbook))
            .on_action(cx.listener(Self::save_workbook_as))
            .on_action(cx.listener(Self::close_workbook))
            .on_action(cx.listener(Self::toggle_assistant))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            // Escape puts the format painter down, as in Excel.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.home.painter.is_some() {
                    this.home.painter = None;
                    cx.notify();
                }
            }))
            .on_key_down(crate::desk::Desk::cycle)
            .child(title_bar)
            .children(crate::desk::Desk::bar(&self.desk, cx))
            .map(|root| match backstage {
                // 文件's backstage covers the ribbon, the sheet and the
                // status bar, as Excel's does.
                Some(backstage) => root.child(div().flex_1().min_h_0().child(backstage)),
                None => root
                    .child(ribbon)
                    .child(div().flex_1().min_h_0().child({
                        let main = self
                            .sidebar
                            .beside(
                                v_flex()
                                    .size_full()
                                    .min_w_0()
                                    .when(self.formula_bar_shown, |sheet| sheet.child(formula_bar))
                                    .children(find_bar)
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_h_0()
                                            .items_stretch()
                                            .child(sheet)
                                            .children(self.arguments_pane(window, cx)),
                                    )
                                    .child(tabs)
                                    .into_any_element(),
                            )
                            .into_any_element();
                        self.desk.read(cx).beside(main, window, cx)
                    }))
                    .child(status),
            })
            .children(self.context_menu.as_ref().map(neo_ui::PointMenu::render))
            .children(self.function_hint(window, cx))
    }
}

impl WorkbookWindow {
    /// The grid, where the format painter takes its formats once the mouse
    /// is let go.
    fn sheet_area(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("sheet-area")
            .flex_1()
            .min_w_0()
            .h_full()
            // With the format painter on, the selection made with
            // the mouse takes the formats once the button is let
            // go.
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, window, cx| {
                if this.arguments.is_some() {
                    let at = event.position;
                    cx.defer_in(window, move |this, window, cx| {
                        this.picking_ended(at, window, cx)
                    });
                }
                if this.home.painter.is_some() {
                    cx.defer_in(window, |this, window, cx| this.paint_formats(window, cx));
                }
            }))
            .child(self.grid.clone())
            .child(SheetGrid::data_bars(self.grid.clone()))
            .child(self.object_layer(cx))
            .child({
                let bounds = self.sheet_bounds.clone();
                canvas(move |at, _, _| bounds.set(at), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
            })
            .children(self.digits_button(cx))
            .test_support()
            .into_any_element()
    }
}
