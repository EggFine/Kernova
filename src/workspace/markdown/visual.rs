//! Passive Markdown blocks. Unsupported notation stays in its original
//! code block, and editing always uses the complete source.
use super::*;
use gpui_kit::component::{
    h_flex,
    text::{MarkdownExtensions, MarkdownNode},
    v_flex,
};
#[derive(Clone, Debug, PartialEq)]
enum Block {
    Math(String),
    Flow(Vec<Vec<String>>),
}
fn block(raw: &str) -> Option<Block> {
    let s = raw.trim();
    if s.len() > 8192 {
        return None;
    }
    let math = s
        .strip_prefix("$$")
        .and_then(|v| v.strip_suffix("$$"))
        .or_else(|| s.strip_prefix("```math\n")?.strip_suffix("```"));
    if let Some(tex) = math {
        let mut out = tex.trim().to_string();
        for (from, to) in [
            (r"\times", "×"),
            (r"\cdot", "·"),
            (r"\div", "÷"),
            (r"\pm", "±"),
            (r"\pi", "π"),
            (r"\alpha", "α"),
            (r"\beta", "β"),
            (r"\gamma", "γ"),
            (r"\sum", "∑"),
            (r"\int", "∫"),
            (r"\infty", "∞"),
            (r"\leq", "≤"),
            (r"\geq", "≥"),
            (r"\neq", "≠"),
            (r"\to", "→"),
        ] {
            out = out.replace(from, to)
        }
        for (d, sup, sub) in [
            ("0", "⁰", "₀"),
            ("1", "¹", "₁"),
            ("2", "²", "₂"),
            ("3", "³", "₃"),
            ("4", "⁴", "₄"),
            ("5", "⁵", "₅"),
            ("6", "⁶", "₆"),
            ("7", "⁷", "₇"),
            ("8", "⁸", "₈"),
            ("9", "⁹", "₉"),
        ] {
            out = out
                .replace(&format!("^{{{d}}}"), sup)
                .replace(&format!("_{{{d}}}"), sub)
                .replace(&format!("^{d}"), sup)
                .replace(&format!("_{d}"), sub)
        }
        if out.contains(['\\', '{', '}', '^', '_']) || out.is_empty() {
            return None;
        }
        return Some(Block::Math(out));
    }
    let mut lines = s
        .strip_prefix("```mermaid\n")?
        .strip_suffix("```")?
        .trim()
        .lines();
    if !matches!(lines.next()?.trim(), "flowchart LR" | "graph LR") {
        return None;
    }
    let mut paths = vec![];
    for line in lines.take(33) {
        let steps = line
            .trim()
            .trim_end_matches(';')
            .split("-->")
            .map(|item| {
                let item = item.trim();
                if let Some((_, label)) = item.split_once('[') {
                    label.strip_suffix(']').unwrap_or(item).to_string()
                } else {
                    item.into()
                }
            })
            .collect::<Vec<_>>();
        if steps.len() < 2
            || steps.len() > 12
            || steps
                .iter()
                .any(|s| s.contains(['<', '>', '|', '(', ')', '{', '}']))
        {
            return None;
        }
        paths.push(steps)
    }
    (!paths.is_empty() && paths.len() <= 32).then_some(Block::Flow(paths))
}
pub(super) fn extensions() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .raw_html(false)
        .block_parser(|node, context| {
            let src = context.node_source(node)?;
            Some(
                MarkdownNode::new("kernova-visual", block(src)?)
                    .text(src.to_owned())
                    .markdown(src.to_owned()),
            )
        })
        .block_renderer("kernova-visual", |node, _, cx| {
            let mut view = v_flex()
                .gap_2()
                .items_center()
                .p_3()
                .rounded_md()
                .bg(cx.theme().muted);
            match node.data::<Block>() {
                Some(Block::Math(text)) => view = view.child(div().text_xl().child(text.clone())),
                Some(Block::Flow(rows)) => {
                    for steps in rows {
                        let mut row = h_flex().gap_2().flex_wrap();
                        for (i, name) in steps.iter().enumerate() {
                            if i > 0 {
                                row = row.child("→")
                            }
                            row = row.child(
                                div()
                                    .rounded_md()
                                    .bg(cx.theme().background)
                                    .border_1()
                                    .border_color(cx.theme().primary)
                                    .px_3()
                                    .py_2()
                                    .child(name.clone()),
                            )
                        }
                        view = view.child(row)
                    }
                }
                None => {}
            }
            view
        })
}
#[cfg(test)]
mod tests {
    #[test]
    fn passive_blocks() {
        use super::{Block, block};
        assert_eq!(block("$$x^2 + y_1$$"), Some(Block::Math("x² + y₁".into())));
        assert!(block("```mermaid\nflowchart LR\nA[输入] --> B[保存]\n```").is_some());
        assert!(block("```mermaid\nflowchart LR\nclick A script()\n```").is_none());
        assert!(block(r"$$\unknown{x}$$").is_none());
    }
}
