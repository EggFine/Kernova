//! Generate a small public typesetting specimen for manual comparisons.
//! cargo run -p kernova-docx --example lab -- sample.docx
use kernova_document::{
    Color, Document, LineSpacing, Paragraph, Run, RunProps, StyleId, VerticalAlign,
    scholar::{Content, Equation, NoteSpan},
};
use std::io::Write;

fn item(content: Content) -> Run {
    let text = content.label(1);
    let mut props = RunProps::default();
    if matches!(content, Content::Note { .. }) {
        props.vertical_align = Some(VerticalAlign::Superscript);
    }
    props.typography_mut().content = Some(content);
    Run::styled(text, props)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::args_os()
        .nth(1)
        .ok_or("Supply a new .docx path")?;
    let mut b = Document::builder();
    b.meta.title = Some("小车的平均速度".into());
    b.settings.paper.border = Some(0x23848a);
    let lines = &mut b.paragraphs;
    let heading =
        |title: &str, level| Paragraph::with_text(title).with_style(StyleId::heading(level));
    lines.push(Paragraph::new().with_run(Run::styled(
        "KERNOVA    /    物理实验笔记     01",
        RunProps {
            bold: Some(true),
            color: Some(Color::rgb(0x00, 0x72, 0x7b)),
            ..Default::default()
        },
    )));
    lines.push(heading("小车的平均速度", 1));
    let mut reading = RunProps::default();
    reading.typography_mut().ruby = Some("jù lí".into());
    lines.push(
        Paragraph::with_text("小车通过两道光电门，门间")
            .with_run(Run::styled("距离", reading))
            .with_run(Run::new("为 1.20 m。如何根据三次计时求平均速度？")),
    );
    lines.push(heading("一、测量记录", 2));
    lines.push(
        Paragraph::with_text("三次计时分别为 2.38 s、2.40 s 和 2.42 s")
            .with_run(item(Content::Note {
                end: false,
                spans: NoteSpan::parse(
                    "**计时条件**　每次从同一位置静止释放小车，保持斜面角度不变。",
                ),
            }))
            .with_run(Run::new("。本例使用模拟数据，便于核对计算过程。")),
    );
    lines.push(heading("二、计算", 2));
    lines.push(Paragraph::with_text(
        "三次用时的平均值为 2.40 s。总路程除以总时间，得到",
    ));
    let mut eq = Paragraph::with_text("v  =  ")
        .with_run(item(Content::Fraction {
            top: "1.20 m".into(),
            bottom: "2.40 s".into(),
        }))
        .with_run(Run::new("  =  0.50 m/s"));
    eq.props.line_spacing = Some(LineSpacing::Exact(42.));
    eq.props.indent_left = Some(24.);
    lines.push(eq);
    lines.push(heading("三、进一步思考", 2));
    lines.push(
        Paragraph::with_text("各次用时的偏差平方可以写成 ")
            .with_run(item(Content::Power {
                base: "(t − 2.40)".into(),
                exponent: "2".into(),
            }))
            .with_run(Run::new("。取偏差平方的平均值 M，再求 "))
            .with_run(item(Content::Radical("M".into())))
            .with_run(Run::new("，结果的单位仍然是秒。")),
    );
    lines.push(
        Paragraph::with_text("时间列向量  ")
            .with_run(item(
                Equation::parse(r"\begin{bmatrix}t_1\\t_2\\t_3\end{bmatrix}")?.content(),
            ))
            .with_run(Run::new("　总体标准差  "))
            .with_run(item(
                Equation::parse(r"\sqrt{\frac{\sum_{i=1}^{3}{(t_i−2.40)^2}}{3}}")?.content(),
            ))
            .with_run(Run::new("　位移  "))
            .with_run(item(Equation::parse(r"\int_{0}^{T}{v(t) dt}")?.content())),
    );
    lines.push(
        Paragraph::with_text("数据来源见本组记录")
            .with_run(item(Content::Reference {
                author: "实验小组".into(),
                title: "小车计时记录（示例）".into(),
                year: "2026".into(),
            }))
            .with_run(Run::new("。")),
    );
    lines.push(heading("参考文献", 2));
    lines.push(Paragraph::with_text(
        "[1] 实验小组. 小车计时记录（示例）. 2026.",
    ));
    for p in lines {
        p.props.space_after = Some(7.);
        if p.runs
            .iter()
            .any(|r| matches!(r.props.content(), Some(Content::Equation(_))))
        {
            p.props.line_spacing = Some(LineSpacing::Exact(90.));
        } else if p.props.line_spacing.is_none() {
            p.props.line_spacing = Some(LineSpacing::Exact(24.));
        }
    }
    let bytes = kernova_docx::export(&b.build())?;
    let read = kernova_docx::import(&bytes)?.document;
    assert_eq!(
        read.paragraphs()
            .flat_map(|(_, p)| p.runs.iter())
            .filter_map(|r| r.props.content())
            .count(),
        8
    );
    std::fs::File::create_new(file)?.write_all(&bytes)?;
    Ok(())
}
