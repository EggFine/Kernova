//! Declarative per-directory settings. Only relative, local, non-sensitive
//! schema files in this directory tree may be read. No executable hooks.
use crate::{Language, notes::resolve, sensitive};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};
#[derive(Default, Deserialize)]
#[serde(default)]
struct Config {
    languages: BTreeMap<String, String>,
    schemas: BTreeMap<String, String>,
}
#[derive(Default)]
pub struct Preferences {
    pub language: Option<Language>,
    pub schema: Option<serde_json::Value>,
}
fn options(path: &Path) -> Option<Preferences> {
    let root = path.parent()?;
    let config = root.join(".kernova-text.json");
    if config == path
        || config.is_symlink()
        || config.metadata().ok()?.len() > 64 * 1024
        || sensitive(path)
    {
        return None;
    }
    let config: Config = serde_json::from_slice(&fs::read(config).ok()?).ok()?;
    let name = path.file_name()?.to_str()?;
    let wildcard = format!(
        "*.{}",
        path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
    );
    let language = config
        .languages
        .get(name)
        .or_else(|| config.languages.get(&wildcard))
        .and_then(|name| {
            Language::ALL.iter().copied().find(|l| {
                l.extension().eq_ignore_ascii_case(name) || l.label().eq_ignore_ascii_case(name)
            })
        });
    let schema = config
        .schemas
        .get(name)
        .or_else(|| config.schemas.get(&wildcard))
        .and_then(|p| {
            let file = resolve(root, root, p)?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || meta.len() > 1024 * 1024 {
                return None;
            }
            serde_json::from_slice(&fs::read(file).ok()?).ok()
        });
    Some(Preferences { language, schema })
}
pub fn preferences(path: &Path) -> Preferences {
    options(path).unwrap_or_default()
}
