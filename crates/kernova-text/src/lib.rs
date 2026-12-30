//! Lossless file and source operations shared by the editors. All offsets
//! exposed to the UI are UTF-8 bytes in the LF-normalised buffer.
mod file;
pub use file::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

macro_rules! languages {
    ($($name:ident: $id:literal, $label:literal, $($ext:literal)|+;)*) => {
        #[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
        pub enum Language {$($name),*}
        impl Language {
            pub const ALL:&[Self]=&[$(Self::$name),*];
            pub fn label(self)->&'static str {match self {$(Self::$name=>$label),*}}
            pub fn grammar(self)->&'static str {match self {$(Self::$name=>$id),*}}
            pub fn extension(self)->&'static str {match self {$(Self::$name=>[$($ext),+][0]),*}}
            pub fn detect(path:&Path)->Self{
                let name=path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
                if name.starts_with(".env."){return Self::Env}
                match name.rsplit('.').next().unwrap_or("") {$($($ext)|+ =>Self::$name,)* _=>Self::Text}
            }
        }
    };
}
languages! {
    Text:"plain","纯文本","txt"|"text";
    Json:"json","JSON","json";
    Yaml:"yaml","YAML","yaml"|"yml";
    Jsonc:"json","JSONC","jsonc";
    Jsonl:"json","JSON Lines","jsonl"|"ndjson";
    Log:"plain","日志","log"|"out";
    Toml:"toml","TOML","toml";
    Ini:"plain","INI","ini"|"cfg"|"conf"|"editorconfig";
    Env:"bash",".env","env";
    Properties:"plain","Properties","properties";
    Xml:"html","XML","xml"|"xsd";
    Svg:"html","SVG","svg";
    Html:"html","HTML","html"|"htm";
    Css:"css","CSS","css";
    Sql:"sql","SQL","sql";
    Shell:"bash","Shell","sh"|"bash"|"zsh";
    Powershell:"plain","PowerShell","ps1"|"psm1";
    Rust:"rust","Rust","rs";
    Python:"python","Python","py"|"pyw";
    Js:"javascript","JavaScript","js"|"mjs"|"cjs"|"jsx";
    Ts:"typescript","TypeScript","ts"|"tsx";
    Csv:"plain","CSV","csv";
    Tsv:"plain","TSV","tsv";
    Markdown:"markdown","Markdown","md"|"markdown";
}
impl Language {
    pub fn structured(self) -> bool {
        matches!(self, Self::Json | Self::Jsonc | Self::Jsonl | Self::Yaml)
    }
    pub fn data(self) -> bool {
        matches!(self, Self::Csv | Self::Tsv | Self::Jsonl | Self::Json)
    }
}
pub fn sensitive(path: &Path) -> bool {
    path.components().any(|p| {
        let s = p.as_os_str().to_string_lossy().to_ascii_lowercase();
        s == ".ssh"
            || s == ".aws"
            || s.starts_with(".env")
            || s.contains("secret")
            || s.contains("credential")
            || s.starts_with("id_rsa")
            || s.starts_with("id_ed25519")
            || matches!(
                s.rsplit('.').next(),
                Some("env" | "key" | "pem" | "pfx" | "p12" | "kdbx" | "netrc" | "npmrc")
            )
    })
}

/// Office owns its extensions and package signatures. The caller can still
/// explicitly request a raw view (CSV in particular).
pub fn raw_candidate(path: &Path) -> bool {
    use std::io::Read;
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if matches!(
        &*ext,
        "doc"
            | "docx"
            | "docm"
            | "dotx"
            | "dotm"
            | "knd"
            | "kns"
            | "knp"
            | "xls"
            | "xlsx"
            | "xlsm"
            | "xltx"
            | "xltm"
            | "csv"
            | "ppt"
            | "pptx"
            | "pptm"
            | "ppsx"
            | "ppsm"
            | "potx"
            | "potm"
            | "pdf"
    ) {
        return false;
    }
    let mut magic = [0; 8];
    if let Ok(mut f) = std::fs::File::open(path)
        && f.read_exact(&mut magic).is_ok()
    {
        // Never make a synchronous Office probe read an unbounded unknown
        // package just because a log or a binary happened to start like one.
        return f.metadata().is_ok_and(|m| m.len() > MAX_EDIT)
            || (!magic.starts_with(b"PK\x03\x04")
                && magic != *b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    }
    true
}

mod structure;
#[cfg(test)]
mod tests;
pub use structure::*;
mod json;
mod symbols;
pub use json::*;
mod edit;
pub use edit::*;
pub mod grid;
pub mod notes;
mod preferences;
pub mod search;
pub use preferences::*;
