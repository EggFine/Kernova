//! A template opens as a modified, untitled file. No temporary source
//! path can accidentally become the target of Save.
use crate::{slides, workbook, workspace};
use gpui_kit::{App, TaskExt as _};
use kernova_format::{Format, import};
use kernova_sheet::{
    CellRef, EditError, SheetId, Tx,
    analysis::{Comparison, Highlight},
};
use kernova_slides::{Effect, Entrance, Layout, Presentation, Transition};

#[derive(Clone, Debug)]
pub enum Template {
    Document(String),
    Budget,
    Weekly,
}
const MINUTES: &str = "# 会议纪要\n\n**会议日期**　{{date}}　　 **记录人**　\n\n## 议题与结论\n\n1. 讨论事项\n2. 会议结论\n\n## 后续安排\n\n| 任务 | 负责人 | 截止日期 | 状态 |\n| --- | --- | --- | --- |\n| 确认方案 | | | 待办 |\n| 进度回访 | | | 待办 |\n";
const LAB: &str = "# 实验报告\n\n**姓名**　　　　**学号**　　　　**日期**　{{date}}\n\n## 一、实验目的\n\n写出要验证的问题和预期结果。\n\n## 二、实验步骤\n\n1. 准备仪器与材料\n2. 记录条件，完成测量\n\n## 三、数据记录\n\n| 次数 | 理论值 | 实测值 | 相对误差 |\n| --- | --- | --- | --- |\n| 1 | | | |\n| 2 | | | |\n\n## 四、分析与结论\n\n比较各次测量，讨论误差来源。";

pub fn list(cx: &App) -> Vec<(String, Template)> {
    let mut entries = vec![
        ("会议纪要".to_owned(), Template::Document(MINUTES.into())),
        ("实验报告".to_owned(), Template::Document(LAB.into())),
        ("月度预算 · 工作簿".to_owned(), Template::Budget),
        ("项目周报 · 演示文稿".to_owned(), Template::Weekly),
    ];
    for extension in &crate::state::current(cx).extensions {
        for (name, content) in &extension.templates {
            entries.push((
                format!("{} · {name}", extension.name),
                Template::Document(content.clone()),
            ));
        }
    }
    entries
}

pub fn budget(tx: &mut Tx<'_>) -> Result<Option<SheetId>, EditError> {
    let id = tx.workbook().active();
    tx.rename_sheet(id, "月度预算")?;
    for (row, items) in [
        ["项目", "预算", "已用", "剩余", "使用率"],
        ["设备", "2500", "2300", "=B2-C2", "=IFERROR(C2/B2,0)"],
        ["材料", "600", "720", "=B3-C3", "=IFERROR(C3/B3,0)"],
        ["差旅", "1500", "860", "=B4-C4", "=IFERROR(C4/B4,0)"],
        ["其他", "500", "120", "=B5-C5", "=IFERROR(C5/B5,0)"],
        [
            "合计",
            "=SUM(B2:B5)",
            "=SUM(C2:C5)",
            "=B6-C6",
            "=IFERROR(C6/B6,0)",
        ],
    ]
    .iter()
    .enumerate()
    {
        for (col, input) in items.iter().enumerate() {
            tx.set_input(id, CellRef::new(row as u32, col as u32), input)?;
        }
    }
    let range = "D2:D6".parse().expect("static range");
    tx.highlights(
        id,
        vec![
            Highlight {
                range,
                comparison: Comparison::Less,
                threshold: 0.,
                rgb: 0xffd9d4,
            },
            Highlight {
                range,
                comparison: Comparison::AtLeast,
                threshold: 0.,
                rgb: 0xcaf2dc,
            },
        ],
    )?;
    Ok(Some(id))
}

fn weekly() -> Result<Presentation, kernova_slides::EditError> {
    let mut deck = Presentation::new();
    deck.edit(kernova_slides::Origin::System, |tx| {
        for (n, (title, body, notes)) in [
            (
                "项目周报",
                "团队名称　·　本周进度",
                "介绍本周目标和需要讨论的事项。",
            ),
            (
                "本周进展",
                "关键成果\n完成比例与上周对比\n待验证的假设",
                "用一个具体例子解释进度的变化。",
            ),
            (
                "风险与对策",
                "当前阻碍\n解决方案\n需要协助的事项",
                "说明风险的影响范围和应对人。",
            ),
            (
                "下周计划",
                "里程碑与预计交付日期\n负责人及协作分工\n下一次检查时间",
                "确认负责人和截止日期。",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let id = tx.add_slide(
                n,
                if n == 0 {
                    Layout::Title
                } else {
                    Layout::TitleAndContent
                },
            )?;
            let shapes = &tx.presentation().slide(id).unwrap().shapes;
            let (heading, text) = (shapes[0].id, shapes[1].id);
            tx.set_text(heading, title)?;
            tx.set_text(text, body)?;
            tx.set_notes(id, notes)?;
            if n == 1 {
                tx.layout_master(id, true, false)?;
            }
            if n > 0 {
                tx.set_transition(
                    id,
                    Some(Transition::new(Effect::Fade {
                        through_black: false,
                    })),
                )?;
                tx.set_entrance(id, Some(Entrance::Fade))?;
            }
        }
        Ok(())
    })?;
    Ok(deck)
}

impl Template {
    pub fn open(&self, cx: &mut App) {
        match self {
            Template::Document(content) => {
                let markdown = content.replace(
                    "{{date}}",
                    &jiff::ZonedDateTime::now().strftime("%Y-%m-%d").to_string(),
                );
                let opening = workspace::open_window(cx);
                cx.spawn(async move |cx| {
                    let doc = import(Format::Markdown, markdown.as_bytes())?.document;
                    let (handle, host) = opening.await?;
                    handle.update(cx, |_, window, cx| {
                        host.update(cx, |host, cx| host.apply_template(doc, window, cx))
                    })?;
                    anyhow::Ok(())
                })
                .detach_and_log_err(cx);
            }
            Template::Budget => {
                let opening = workbook::open_window(cx);
                cx.spawn(async move |cx| {
                    let (handle, host) = opening.await?;
                    handle.update(cx, |_, window, cx| {
                        host.update(cx, |host, cx| host.apply_template(window, cx))
                    })?;
                    anyhow::Ok(())
                })
                .detach_and_log_err(cx);
            }
            Template::Weekly => {
                let opening = slides::open_window(cx);
                cx.spawn(async move |cx| {
                    let deck = weekly()?;
                    let (handle, host) = opening.await?;
                    handle.update(cx, |_, window, cx| {
                        host.update(cx, |host, cx| host.apply_template(deck, window, cx))
                    })?;
                    anyhow::Ok(())
                })
                .detach_and_log_err(cx);
            }
        }
    }
}
#[test]
fn templates_open_with_live_content() {
    for text in [LAB, MINUTES] {
        let doc = import(Format::Markdown, text.as_bytes()).unwrap().document;
        assert!(doc.paragraphs().count() > 8);
    }
    let mut book = kernova_sheet::Workbook::new();
    book.edit(kernova_sheet::Origin::User, budget).unwrap();
    assert_eq!(
        book.value(book.active(), CellRef::new(5, 3)),
        kernova_sheet::Value::Number(1100.)
    );
    let deck = weekly().unwrap();
    assert_eq!(deck.slides().len(), 4);
    assert_eq!(deck.slides()[1].steps(), 1);
    assert!(deck.slides()[1].layout_master);
}
