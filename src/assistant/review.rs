//! Local, deliberately bounded previews. They are never sent to a model.
//! A proposal is computed on a clone by the same scoped tool as the commit.
use kernova_document::{Document, Revision};
use kernova_sheet::Workbook;
use kernova_slides::Presentation;
use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Proposal {
    pub revision: Revision,
    pub body: String,
}
fn short(text: &str, n: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars
        .by_ref()
        .take(n)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
pub(crate) trait Difference {
    fn difference(&self, after: &Self) -> Vec<String>;
}
impl Proposal {
    pub fn new<F: Difference>(
        revision: Revision,
        summary: &str,
        args: &Value,
        before: &F,
        after: &F,
    ) -> Self {
        let mut items = before.difference(after);
        if items.is_empty() || items.iter().any(|s| s.contains("格式")) {
            items.push(format!("参数  {}", short(&args.to_string(), 480)));
        }
        if items.len() > 6 {
            items.truncate(6);
            items.push("另有变更，以上为部分预览。".into());
        }
        Self {
            revision,
            body: format!("{}\n\n{}", short(summary, 180), items.join("\n")),
        }
    }
}
fn change(place: &str, old: &str, new: &str) -> String {
    let a = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .count()
        .saturating_sub(20);
    let around = |s: &str| {
        let text = s.chars().skip(a).take(97).collect::<String>();
        if text.is_empty() {
            "（空）".into()
        } else {
            short(&text, 96)
        }
    };
    format!("{place}   {}  →  {}", around(old), around(new))
}
impl Difference for Document {
    fn difference(&self, after: &Self) -> Vec<String> {
        let mut rows = vec![];
        for (i, (id, p)) in self.all_paragraphs().enumerate() {
            let now = after.paragraph(id);
            if now != Some(p) {
                let name = format!("段落 {}", i + 1);
                let (old, new) = (p.text(), now.map(|p| p.text()).unwrap_or_default());
                rows.push(if old == new {
                    format!("{name}  格式调整")
                } else {
                    change(&name, &old, &new)
                });
                if rows.len() > 6 {
                    return rows;
                }
            }
        }
        for (i, (id, p)) in after.all_paragraphs().enumerate() {
            if self.paragraph(id).is_none() {
                rows.push(change(&format!("新增段落 {}", i + 1), "", &p.text()));
            }
            if rows.len() > 6 {
                break;
            }
        }
        rows
    }
}
impl Difference for Workbook {
    fn difference(&self, after: &Self) -> Vec<String> {
        let mut rows = vec![];
        for sheet in self.sheets() {
            let id = sheet.id();
            let Some(now) = after.sheet(id) else {
                rows.push(format!("删除工作表 {}", sheet.name()));
                continue;
            };
            let addresses = sheet.cells().map(|(a, _)| a).chain(
                now.cells()
                    .filter(|(a, _)| sheet.cell(*a).is_none())
                    .map(|(a, _)| a),
            );
            for at in addresses {
                let (a, b) = (sheet.cell(at), now.cell(at));
                if a == b {
                    continue;
                }
                let old = a
                    .and_then(|c| c.formula_text())
                    .map(|f| format!("={f}"))
                    .unwrap_or_else(|| self.display(id, at));
                let new = b
                    .and_then(|c| c.formula_text())
                    .map(|f| format!("={f}"))
                    .unwrap_or_else(|| after.display(id, at));
                let name = format!("{}!{at}", sheet.name());
                rows.push(if old == new {
                    format!("{name}  格式调整")
                } else {
                    change(&name, &old, &new)
                });
                if rows.len() > 6 {
                    return rows;
                }
            }
            if now.objects().len() != sheet.objects().len() {
                rows.push(format!(
                    "{} 对象数  {} → {}",
                    sheet.name(),
                    sheet.objects().len(),
                    now.objects().len()
                ));
            }
        }
        for sheet in after.sheets() {
            if self.sheet(sheet.id()).is_none() {
                rows.push(format!("新增工作表 {}", sheet.name()));
            }
        }
        rows
    }
}
impl Difference for Presentation {
    fn difference(&self, after: &Self) -> Vec<String> {
        let mut rows = vec![];
        for (i, page) in self.slides().iter().enumerate() {
            let new = after.slide(page.id);
            if new == Some(page) {
                continue;
            }
            let name = format!("第 {} 张", i + 1);
            let text = page.plain_text();
            let next = new.map(|s| s.plain_text()).unwrap_or_default();
            rows.push(if text == next {
                format!("{name}  布局、备注或格式调整")
            } else {
                change(&name, &text, &next)
            });
            if rows.len() > 6 {
                return rows;
            }
        }
        for (i, page) in after.slides().iter().enumerate() {
            if self.slide(page.id).is_none() {
                rows.push(change(
                    &format!("新增第 {} 张", i + 1),
                    "",
                    &page.plain_text(),
                ));
            }
            if rows.len() > 6 {
                break;
            }
        }
        rows
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewer_sees_changed_cells_with_formula_and_location() {
        let before = Workbook::new();
        let id = before.active();
        let mut after = before.clone();
        after
            .edit(kernova_sheet::Origin::User, |tx| {
                tx.set_input(id, "B12".parse().unwrap(), "=1+2")
            })
            .unwrap();
        let diff = before.difference(&after);
        assert_eq!(diff.len(), 1);
        assert!(diff[0].contains("B12") && diff[0].contains("=1+2"));
        assert!(before.difference(&before).is_empty());
    }
}
