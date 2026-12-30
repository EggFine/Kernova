//! Keep middle dots out of Kernova's own labels and messages. Document text
//! and typography must never be sanitised to enforce a UI convention.
use std::{fs, path::Path};

fn check_sources(dir: &Path, issues: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            check_sources(&path, issues);
            continue;
        }
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        for (i, line) in fs::read_to_string(&path).unwrap().lines().enumerate() {
            let line = line.trim();
            if line.starts_with("//") || !line.contains('\u{b7}') {
                continue;
            }
            // Punctuation rules, an imported Symbol bullet, the Word
            // whitespace mark and LaTeX multiplication are document content.
            if line == "| '·'"
                || (path.ends_with("shape_draw.rs") && line.contains("symbol_bullet(\"·\""))
                || (path.ends_with("element.rs") && line.starts_with("' ' => paint(\"·\","))
                || (path.ends_with("markdown/visual.rs") && line == r#"(r"\cdot", "·"),"#)
            {
                continue;
            }
            issues.push(format!("{}:{}  {line}", path.display(), i + 1));
        }
    }
}

#[test]
fn ui_copy_omits_middle_dots() {
    let mut issues = Vec::new();
    check_sources(Path::new("src"), &mut issues);
    for entry in fs::read_dir("crates").unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            check_sources(&src, &mut issues);
        }
    }
    assert!(
        issues.is_empty(),
        "请移除界面文案中的间隔号\n{}",
        issues.join("\n")
    );
}
