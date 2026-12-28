//! The workbook window's side of the assistant.

use super::side::{Done, Side, Talk, most};
use super::surface::{
    Bring, Brought, Choice, Mode, Ran, Starter, Surface, found_said, quoted, replaced_said, specs,
    written,
};
use crate::workbook::WorkbookWindow;
use gpui_kit::assets::IconName;
use gpui_kit::{App, WeakEntity, Window};
use kernova_ai::{ToolCall, ToolSpec};
use kernova_document::{RequestId, RequestState};
use kernova_mcp::tools::{WorkbookPart, WorkbookSelection};
use kernova_sheet::{CellRange, SheetId, Workbook};
use serde_json::{Map, Value, json};

const TALK: Talk<Workbook> = Talk {
    not_brought: "The user did not bring the workbook along to this message, so it cannot be read or changed. If you need it, ask them to choose 这张工作表 or 整个工作簿 below the message box.",
    answer_only: "The user wants an answer only this time, so the workbook stays as it is. Give the formula or the text in your answer, and tell them they can switch on 可以改工作簿 below the message box.",
    read: read_said,
    edit: edit_said,
    mend: |_, _| {},
};

const PROMPT: &str = "\
The open file is a workbook of one or more sheets. Cells go by their addresses, such as B2, \
C2:C10 or '销售 1'!B2.

Before each message you get JSON about the workbook. `brought` says what the user brought along: \
\"cells\" (some cells of a sheet), \"sheet\" (the sheet they are looking at), \"workbook\" (all of \
it) or \"nothing\". The tools reach what was brought along and nothing else; with \"cells\" you may \
also write into empty cells of that sheet, which is filled as far as `sheet_uses`; the cells not \
brought read as empty, though they may not be. `cells` is what \
`read_cells` answers for the sheet they are looking at, so do not read it again; with \
`cells_truncated` there is more of it. `selected` is what they have selected there, which is what \
\"this\", \"here\" and \"this column\" mean. `same_as_before` means nothing has changed since you \
were last shown it. With `answer_only` the user wants an answer and no changes.

When the user asks for a change, make it with the tools instead of writing it in your answer. \
Change only what they asked for. Where a number follows from other cells, write a formula and not \
the number, so that it stays right; fill a whole column in one call. Give new cells the formats of \
the ones beside them. Do not write over cells that hold something unless the user asked for that: \
use empty ones. Do not add up more than a few numbers by yourself: let a formula do it, or say \
that you did not work it out exactly. When they ask a question, or for ideas, answer without \
changing anything.";

pub(crate) struct WorkbookSurface(Side<WorkbookWindow, WorkbookPart>);

/// What the user looks at.
struct Looking {
    sheet: SheetId,
    name: String,
    selection: WorkbookSelection,
    /// More than one cell is selected.
    several: bool,
    empty: bool,
    sheets: usize,
}

impl WorkbookSurface {
    pub fn new(window: WeakEntity<WorkbookWindow>) -> Self {
        WorkbookSurface(Side::new(window))
    }

    fn looking(&self, cx: &App) -> Option<Looking> {
        self.0.with_file(cx, |open| {
            let (workbook, selection) = (open.content(), open.selection());
            let sheet = workbook.sheet(selection.sheet)?;
            let one = CellRange::cell(selection.active);
            let one = sheet.merge_at(selection.active).unwrap_or(one);
            Some(Looking {
                sheet: sheet.id(),
                name: sheet.name().to_owned(),
                selection: selection.clone(),
                several: match selection.ranges[..] {
                    [] => false,
                    [range] => range != one && range.len() > 1,
                    _ => true,
                },
                empty: workbook
                    .sheets()
                    .iter()
                    .all(|sheet| sheet.used_range().is_none()),
                sheets: workbook.sheets().len(),
            })
        })?
    }

    /// What a sheet's cells hold, as `read_cells` gives it, up to `most`
    /// characters, and whether that is all.
    fn cells(&self, sheet: SheetId, most: usize, cx: &App) -> (Vec<Value>, bool) {
        let mut pages: Vec<Value> = Vec::new();
        let mut room = most;
        let mut next = None;
        loop {
            let mut args = json!({ "sheet": sheet.to_string() });
            if let Some(next) = next {
                args["range"] = next;
            }
            let Some(mut page) = self.0.read("read_cells", args, cx) else {
                return (pages, true);
            };
            let whole = cut_rows(&mut page, room);
            room = room.saturating_sub(page.to_string().chars().count());
            next = Some(page["next"].clone()).filter(|next| !next.is_null());
            let last = next.is_none() && page["more_columns"].is_null();
            pages.push(page);
            if !whole || last || room == 0 {
                return (pages, whole && last);
            }
            if next.is_none() {
                return (pages, false);
            }
        }
    }
}

/// Leaves out the rows of an answer of `read_cells` that do not fit in
/// `room` characters, and says where to read on. Whether all of them do.
fn cut_rows(page: &mut Value, room: usize) -> bool {
    let end = page["range"]
        .as_str()
        .and_then(|range| range.parse::<CellRange>().ok());
    let (Some(range), Some(rows)) = (end, page["rows"].as_array_mut()) else {
        return true;
    };
    let mut left = room;
    let fit = rows
        .iter()
        .take_while(|row| {
            let size = row.to_string().chars().count();
            let fits = size <= left;
            left = left.saturating_sub(size);
            fits
        })
        .count()
        .max(1);
    if fit >= rows.len() {
        return true;
    }
    let from = rows[fit]["row"].as_u64().unwrap_or(1) as u32 - 1;
    rows.truncate(fit);
    let rest = CellRange {
        start: kernova_sheet::CellRef::new(from, range.start.col),
        end: range.end,
    };
    page["next"] = json!(rest.to_string());
    // Of the rows left out, too.
    if let Some(page) = page.as_object_mut() {
        page.remove("formulas");
        page.insert(
            "formulas_note".into(),
            json!("Read the range to see its formulas."),
        );
    }
    false
}

/// D2:D20, or D2:D20 等 3 处.
fn ranges_said(ranges: &[CellRange]) -> String {
    match ranges {
        [] => String::new(),
        [range] => range.to_string(),
        [first, ..] => format!("{first} 等 {} 处", ranges.len()),
    }
}

impl Surface for WorkbookSurface {
    fn noun(&self) -> &'static str {
        "工作簿"
    }

    fn starters(&self, cx: &App) -> &'static [Starter] {
        const SELECTED: &[Starter] = &[
            Starter {
                icon: IconName::List,
                label: "分析并制图",
                prompt: "统计选区各列的数值、空白和错误，说明趋势，选择合适的可编辑图表放在数据右侧空白区。若选区权限不足，请提示我。",
            },
            Starter {
                icon: IconName::Sigma,
                label: "算出合计",
                prompt: "给选中的单元格算合计，用公式写在下面的空格里。",
            },
            Starter {
                icon: IconName::SquareFunction,
                label: "填公式",
                prompt: "在选中的单元格里填公式，算的是：",
            },
            Starter {
                icon: IconName::Search,
                label: "找不对劲的数",
                prompt: "看看选中的数据里有没有不对劲的，告诉我在哪一格、为什么。",
            },
        ];
        const FILLED: &[Starter] = &[
            Starter {
                icon: IconName::BookOpen,
                label: "说说这张表",
                prompt: "用几句话说说这张表讲了什么，有哪些值得注意的数。",
            },
            Starter {
                icon: IconName::Sigma,
                label: "加一行合计",
                prompt: "给这张表加一行合计，用公式，格式和上面的一样。",
            },
            Starter {
                icon: IconName::Search,
                label: "检查错误",
                prompt: "检查这张表：公式有没有错、数字格式对不对、有没有重复的行，告诉我在哪。",
            },
        ];
        const EMPTY: &[Starter] = &[
            Starter {
                icon: IconName::Table,
                label: "做一张预算表",
                prompt: "帮我做一张每月预算表，收入和支出分开，用公式算出结余。",
            },
            Starter {
                icon: IconName::ListOrdered,
                label: "做一张计划表",
                prompt: "帮我做一张计划表，有任务、负责人、开始、结束和状态，主题是：",
            },
        ];
        match self.looking(cx) {
            Some(looking) if looking.empty => EMPTY,
            Some(looking) if looking.several => SELECTED,
            _ => FILLED,
        }
    }

    fn prompt(&self) -> &'static str {
        PROMPT
    }

    fn tools(&self) -> Vec<ToolSpec> {
        specs::<Workbook>()
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let looking = self.looking(cx);
        let selected = looking
            .as_ref()
            .filter(|looking| looking.several)
            .map(|looking| ranges_said(&looking.selection.ranges));
        let mut sheet = Choice::new(Bring::Shown, IconName::Table, "这张工作表");
        if let Some(looking) = &looking {
            sheet.note = Some(format!("现在是{}", quoted(&looking.name)).into());
        }
        vec![
            Choice::selected(
                "选中的单元格",
                selected.as_deref(),
                "先在表格里选中几个单元格",
            ),
            sheet,
            Choice::new(Bring::Everything, IconName::FileSpreadsheet, "整个工作簿"),
            Choice::nothing("工作簿"),
        ]
    }

    /// Everything, with cells selected too: they are often where an answer
    /// goes, and what it is worked out from is elsewhere.
    fn usual(&self, _: &App) -> Bring {
        Bring::Everything
    }

    fn bring(&mut self, bring: Bring, mode: Mode, cx: &App) -> Brought {
        let looking = self.looking(cx).filter(|_| bring != Bring::Nothing);
        let Some(looking) = looking else {
            self.0.hold(None, cx);
            return Brought {
                context: Some(written("workbook", json!({ "brought": "nothing" }), mode)),
                said: "没带工作簿".into(),
            };
        };
        let ranges = &looking.selection.ranges;
        let (part, brought) = match bring {
            Bring::Selected => (WorkbookPart::cells(looking.sheet, ranges.clone()), "cells"),
            Bring::Shown => (WorkbookPart::Sheet(looking.sheet), "sheet"),
            _ => (WorkbookPart::Whole, "workbook"),
        };
        self.0.hold(Some(part), cx);
        let mut content = Map::new();
        if bring == Bring::Everything
            && let Some(Value::Object(overview)) = self.0.read("get_workbook", json!({}), cx)
        {
            content = overview;
            // Of the window, not of the workbook, and they would differ from
            // question to question.
            for key in ["mode", "modified", "shown_sheet"] {
                content.remove(key);
            }
        }
        let most = most(mode.tools);
        let (mut cells, mut all) = self.cells(looking.sheet, most, cx);
        let others = self.0.with_file(cx, |open| {
            let sheets = open.content().sheets().iter().map(|sheet| sheet.id());
            sheets.filter(|id| *id != looking.sheet).collect::<Vec<_>>()
        });
        // A model that cannot read on gets the other sheets too.
        if bring == Bring::Everything && !mode.tools {
            for sheet in others.into_iter().flatten() {
                let used: usize = cells.iter().map(|page| page.to_string().len()).sum();
                if !all || used >= most {
                    all = false;
                    break;
                }
                let (more, whole) = self.cells(sheet, most - used, cx);
                cells.extend(more);
                all &= whole;
            }
        }
        content.insert("cells".into(), Value::Array(cells));
        if !all {
            content.insert("cells_truncated".into(), json!(true));
        }
        let mut context = self.0.show(Value::Object(content));
        context["brought"] = json!(brought);
        context["selected"] = json!({
            "sheet": looking.name,
            "ranges": ranges.iter().map(CellRange::to_string).collect::<Vec<_>>(),
            "active": looking.selection.active.to_string(),
        });
        if bring == Bring::Selected {
            let used = self.0.with_file(cx, |open| {
                let sheet = open.content().sheet(looking.sheet)?;
                Some(sheet.used_range()?.to_string())
            });
            context["sheet_uses"] = json!(used.flatten());
        }
        let name = quoted(&looking.name);
        let mut said = match bring {
            Bring::Selected => format!("选中的 {}", ranges_said(ranges)),
            Bring::Shown => format!("{name}这张工作表"),
            _ if looking.sheets == 1 || !mode.tools => "整个工作簿".into(),
            _ => format!("整个工作簿，先发{name}，别的表用到再读"),
        };
        if !all {
            said.push_str(match mode.tools {
                true => "，太长，先发开头",
                false => "，太长，只带了开头的一部分",
            });
        } else if bring != Bring::Selected && looking.several {
            said.push_str(&format!("，选中了 {}", ranges_said(ranges)));
        }
        Brought {
            context: Some(written("workbook", context, mode)),
            said: said.into(),
        }
    }

    fn forget(&mut self) {
        self.0.forget();
    }

    fn proposal(&self, call: &ToolCall, cx: &App) -> Option<super::review::Proposal> {
        self.0.proposal(call, &TALK, cx)
    }
    fn run(
        &mut self,
        call: &ToolCall,
        may_edit: bool,
        request: RequestId,
        window: &mut Window,
        cx: &mut App,
    ) -> Ran {
        self.0.run(call, may_edit, request, &TALK, window, cx)
    }

    fn settle(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.0.settle(window, cx)
    }

    fn request_state(&self, request: RequestId, cx: &App) -> RequestState {
        self.0.request_state(request, cx)
    }

    fn take_back(&mut self, request: RequestId, window: &mut Window, cx: &mut App) -> bool {
        self.0.take_back(request, window, cx)
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.focus(window, cx);
    }
}

// ----- What the conversation says a call did -------------------------------

/// 销售 的 A1:D20, or A1:D20 in a workbook of one sheet.
fn place(sheet: &Value, cells: &str, workbook: &Workbook) -> String {
    match sheet.as_str().filter(|_| workbook.sheets().len() > 1) {
        Some(sheet) => format!("{}的 {cells}", quoted(sheet)),
        None => format!(" {cells}"),
    }
}

/// 的格式 after cells: with a space after their Latin letters, and none after
/// 等 3 处.
fn of(place: String, what: &str) -> String {
    let space = if place.ends_with(|end: char| end.is_ascii()) {
        " "
    } else {
        ""
    };
    format!("{place}{space}{what}")
}

/// A list of ranges as one: A1:A5, C2 等 3 处.
fn listed(list: &Value) -> String {
    let ranges: Vec<&str> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    match ranges[..] {
        [] => String::new(),
        [one] => one.into(),
        [first, ..] => format!("{first} 等 {} 处", ranges.len()),
    }
}

/// '销售 1'!B2:C4 as 销售 1 and B2:C4.
fn split(address: &Value) -> (Value, &str) {
    match address.as_str().unwrap_or_default().rsplit_once('!') {
        Some((sheet, cells)) => (json!(sheet.trim_matches('\'').replace("''", "'")), cells),
        None => (Value::Null, address.as_str().unwrap_or_default()),
    }
}

fn read_said(tool: &str, args: &Value, answer: &Value, workbook: &Workbook) -> String {
    match tool {
        "get_workbook" => "看了有哪些工作表".into(),
        "analyze_range" => format!(
            "分析了 {} 的数值、空白与错误",
            answer["range"].as_str().unwrap_or_default()
        ),
        "read_cells" => match answer["range"].as_str() {
            Some(range) => format!("读了{}", place(&answer["sheet"], range, workbook)),
            None => "读了一张空表".into(),
        },
        "find_cells" => found_said(args, answer),
        _ => "读了工作簿".into(),
    }
}

fn edit_said(done: &Done<'_, Workbook>) -> String {
    let Done {
        tool, args, answer, ..
    } = *done;
    let at = |cells: &str| place(&answer["sheet"], cells, done.after);
    let named = |key: &str| quoted(answer[key].as_str().unwrap_or_default());
    match tool {
        "set_cells" => format!("填了{}", at(answer["range"].as_str().unwrap_or_default())),
        "replace_in_cells" => replaced_said(args),
        "clear_cells" => format!("清空了{}", at(&listed(&answer["cleared"]))),
        "format_cells" => {
            let cells = at(&listed(&answer["formatted"]));
            format!("调整了{}", of(cells, "的格式"))
        }
        "merge_cells" => match answer["merged"].is_array() {
            true => format!("合并了{}", at(&listed(&answer["merged"]))),
            false => format!("取消合并了{}", at(&listed(&answer["unmerged"]))),
        },
        "fill_cells" => format!(
            "往下填到了{}",
            at(answer["filled"].as_str().unwrap_or_default())
        ),
        "copy_cells" | "move_cells" => {
            let (sheet, cells) = split(&answer["to"]);
            let verb = if tool == "copy_cells" {
                "复制到了"
            } else {
                "移到了"
            };
            format!("{verb}{}", place(&sheet, cells, done.after))
        }
        "edit_rows_columns" => {
            let (what, lines) = match args["rows"].as_str() {
                Some(rows) => ("行", rows),
                None => ("列", args["columns"].as_str().unwrap_or_default()),
            };
            let lines = lines.replace(':', "–");
            match args["action"].as_str() {
                Some("insert") => format!("插入了第 {lines} {what}"),
                Some("delete") => format!("删了第 {lines} {what}"),
                Some("hide") => format!("隐藏了第 {lines} {what}"),
                Some("show") => format!("显示了第 {lines} {what}"),
                _ if what == "行" => format!("调整了第 {lines} 行的行高"),
                _ => format!("调整了第 {lines} 列的列宽"),
            }
        }
        "edit_sheets" => sheets_said(done),
        "set_sheet_view" => format!("调整了{}的显示", named("sheet")),
        "set_sheet_page_setup" => format!("改了{}的页面设置", named("sheet")),
        "create_chart" => format!(
            "在 {} 插入了关联源数据的图表",
            answer["anchor"].as_str().unwrap_or_default()
        ),
        "sort_cells" => format!(
            "给{} 排了序",
            at(answer["sorted"].as_str().unwrap_or_default())
        ),
        "set_filter" => match answer["filter"].as_str() {
            Some(range) => format!("筛选了{}", at(range)),
            None => "取消了筛选".into(),
        },
        "define_name" => match answer["name"].as_str() {
            Some(name) => format!("定义了名称{}", quoted(name)),
            None => format!("删了名称{}", named("deleted")),
        },
        _ => "改了工作簿".into(),
    }
}

fn sheets_said(done: &Done<'_, Workbook>) -> String {
    let new = done
        .after
        .sheets()
        .iter()
        .find(|sheet| done.before.sheet(sheet.id()).is_none());
    let gone = done
        .before
        .sheets()
        .iter()
        .find(|sheet| done.after.sheet(sheet.id()).is_none());
    // A sheet that has another name now.
    let renamed = done.after.sheets().iter().find(|sheet| {
        done.before
            .sheet(sheet.id())
            .is_some_and(|was| was.name() != sheet.name())
    });
    let given = done.args["sheet"].as_str();
    let sheet = given.map_or("工作表".to_owned(), quoted);
    match done.args["action"].as_str() {
        _ if let Some(new) = new => format!("新加了工作表{}", quoted(new.name())),
        _ if let Some(gone) = gone => format!("删了工作表{}", quoted(gone.name())),
        _ if let Some(renamed) = renamed => {
            format!("把工作表改名为{}", quoted(renamed.name()))
        }
        Some("move") => format!("移动了{sheet}"),
        Some("hide") => format!("隐藏了{sheet}"),
        Some("show") => format!("显示了{sheet}"),
        Some("activate") => format!("转到了{sheet}"),
        _ => format!("改了{sheet}"),
    }
}
