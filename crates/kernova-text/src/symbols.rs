use crate::{Entry, Index, Kind, Language, pointer};
use std::collections::HashMap;

pub fn index(lang: Language, s: &str) -> Index {
    use Language::*;
    let mut idx = Index::default();
    if lang == Toml
        && let Err(e) = s.parse::<toml_edit::DocumentMut>()
    {
        idx.issue(e.span().map_or(0, |r| r.start), e.message(), true)
    }
    if matches!(lang, Xml | Svg) {
        use quick_xml::{Reader, events::Event};
        let mut reader = Reader::from_str(s);
        let mut stack = Vec::new();
        let mut root = false;
        loop {
            let at = reader.buffer_position() as usize;
            match reader.read_event() {
                Ok(Event::Eof) => {
                    if let Some(start) = stack.pop() {
                        idx.issue(start, "元素缺少结束标签", true);
                    } else if !root {
                        idx.issue(at, "缺少根元素", true);
                    }
                    break;
                }
                Ok(event @ (Event::Start(_) | Event::Empty(_))) => {
                    if stack.is_empty() && root {
                        idx.issue(at, "XML 只能有一个根元素", true);
                        break;
                    }
                    root = true;
                    if matches!(event, Event::Start(_)) {
                        stack.push(at);
                    }
                }
                Ok(Event::End(_)) => {
                    stack.pop();
                }
                Ok(Event::Text(text)) if stack.is_empty() && !text.as_ref().trim().is_empty() => {
                    idx.issue(at, "根元素之外不能包含正文", true);
                    break;
                }
                Ok(Event::CData(_) | Event::GeneralRef(_)) if stack.is_empty() => {
                    idx.issue(at, "根元素之外不能包含正文", true);
                    break;
                }
                Ok(Event::DocType(_)) => {
                    idx.issue(
                        reader.buffer_position() as usize,
                        "不解析 DTD 与外部实体",
                        false,
                    );
                }
                Err(e) => {
                    idx.issue(reader.error_position() as usize, e.to_string(), true);
                    break;
                }
                _ => {}
            }
        }
        idx.blocked |= idx.issues.iter().any(|i| i.error);
    }
    let pattern = match lang {
        Rust => {
            r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|mod|enum|impl|trait|const|type)\s+(\w+)"
        }
        Python => r"^\s*(?:async\s+)?(?:class|def)\s+(\w+)",
        Js | Ts => {
            r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(?:class|function|const|let|interface|type|enum)\s+([\w$]+)"
        }
        Shell => r"^\s*(?:function\s+)?([\w-]+)\s*\(\s*\)",
        Powershell => r"(?i)^\s*(?:function|class|filter|enum)\s+([\w-]+)",
        Sql => {
            r"(?i)^\s*(?:create\s+(?:or\s+replace\s+)?(?:table|view|function|index)|from|update|insert\s+into|alter\s+table)\s+([\w.]+)"
        }
        Html | Svg | Xml => r"<([a-zA-Z_:][\w.:-]*)",
        Css => r"^\s*([^{}]+)\s*\{",
        Markdown => r"^#{1,6}\s+(.+)",
        Toml | Ini | Env | Properties => r"^\s*(?:export\s+)?([^=:#;]+?)\s*[=:]",
        _ => return idx,
    };
    let re = regex::Regex::new(pattern).unwrap();
    let mut section = String::new();
    let mut seen = HashMap::new();
    let mut path_budget = 16 * 1024 * 1024;
    let mut offset = 0;
    for (line, row) in s.split_inclusive('\n').enumerate() {
        if idx.entries.len() > 30000 {
            idx.issue(offset, "符号过多，仅显示前 30000 项", false);
            break;
        }
        let text = row.trim();
        let config = matches!(lang, Ini | Env | Properties | Toml);
        if config && text.len() > 4096 {
            idx.issue(offset, "配置行过长，已暂停符号分析", false);
            break;
        }
        let heading = config && text.starts_with('[') && text.contains(']');
        if heading {
            section = format!(
                "/{}",
                pointer(text.split(']').next().unwrap().trim_start_matches('['))
            )
        }
        let word = if heading {
            Some(text)
        } else if config && text.starts_with([';', '#', '!']) {
            None
        } else {
            re.captures(row).and_then(|m| m.get(1)).map(|m| m.as_str())
        };
        if let Some(name) = word {
            let path = if heading {
                section.clone()
            } else {
                format!("{section}/{}", pointer(name))
            };
            if path.len() > path_budget {
                idx.issue(offset, "路径过多，已暂停符号分析", false);
                break;
            }
            path_budget -= path.len();
            if matches!(lang, Ini | Env | Properties)
                && let Some(prev) = seen.insert(path.clone(), line + 1)
            {
                idx.issue(
                    offset,
                    format!("重复项 {name}，上次出现于第 {prev} 行"),
                    true,
                )
            }
            let pos = offset + row.find(name).unwrap_or_default();
            idx.entries.push(Entry {
                key: name.into(),
                path,
                span: offset..offset + row.len(),
                value: pos..pos + name.len(),
                line: line + 1,
                parent: None,
                kind: Kind::Symbol,
                target: None,
                protected: true,
                inline: false,
            })
        }
        offset += row.len()
    }
    idx
}
