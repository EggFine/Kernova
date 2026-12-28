//! Reading a DOCX package into a document.

mod body;
mod comments;
mod fields;
mod numbering;
mod pictures;
mod props;
mod sections;
pub(crate) mod styles;
pub(crate) mod trace;
mod tracked;

use crate::DocxError;
use crate::package::{Package, rel_type};
use crate::theme::Themed;
use crate::units::parse_length;
use crate::xml::Element;
use body::{BodyReader, Found};
use kernova_document::{Document, ImageId, Metadata, MoveId, Settings, StyleId};
use numbering::Numbering;
use pictures::Pictures;
use std::collections::{BTreeMap, HashMap, HashSet};
use styles::StyleSheet;
use trace::Trace;

/// How the type of the relationship to a document's macros ends.
const REL_SUFFIX_MACROS: &str = "/vbaProject";

/// Whether a relationship of the main part is to macros.
pub(crate) fn is_macro(kind: &str) -> bool {
    kind.ends_with(REL_SUFFIX_MACROS)
}

const NO_MAIN_PART: &str = "文件中找不到 Word 文档的正文，它可能不是 .docx 文件，或者已经损坏。";

/// A kind of content that Kernova shows otherwise than Word does. Each is
/// reported once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    MergedCells,
    NestedTables,
    FloatingImages,
    PageLayout,
    UnreadablePageTexts,
    UnreadableComments,
    HiddenText,
    UnreadableStyles,
    UnreadableNumbering,
    UnreadableProperties,
    PictureLimit,
    LargeTables,
    CroppedPictures,
}

impl Warning {
    fn message(self) -> &'static str {
        match self {
            Warning::MergedCells => "有的合并单元格互相重叠，显示成拆开的。",
            Warning::NestedTables => "表格里的表格先显示成它所在格子里的段落。",
            Warning::FloatingImages => "部分图片使用了特殊定位，已按嵌入型近似显示。",
            Warning::PageLayout => {
                "不等宽分栏、分隔线、复杂页面边框、行号或整节竖排可能会简化显示。"
            }
            Warning::UnreadablePageTexts => "有的页眉或页脚无法读取，先不显示。",
            Warning::UnreadableComments => "无法读取批注，先不显示。",
            Warning::HiddenText => "隐藏文字在这里看得见。",
            Warning::UnreadableStyles => "无法读取样式定义，先按默认样式显示。",
            Warning::UnreadableNumbering => "无法读取列表定义，先不显示列表的编号。",
            Warning::UnreadableProperties => "无法读取文档属性（标题、作者等）。",
            Warning::PictureLimit => "图片总共超过 512 MB，其余的图片先不显示。",
            Warning::LargeTables => "超过 1000 行或 1000 列的表格只显示前 1000 行和前 1000 列。",
            Warning::CroppedPictures => "裁剪过的图片先显示成完整的原图。",
        }
    }
}

/// What a file holds that Kernova does not show, in the order it is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kept {
    Revisions,
    Footnotes,
    Endnotes,
    Charts,
    SmartArt,
    TextBoxes,
    Shapes,
    Objects,
    Formulas,
    Ink,
    Pictures,
    Files,
    Macros,
}

impl Kept {
    fn describe(self, count: usize) -> String {
        let (name, unit) = match self {
            Kept::Revisions => ("表格结构、节设置等处的修订", "处"),
            Kept::Footnotes => ("脚注", "条"),
            Kept::Endnotes => ("尾注", "条"),
            Kept::Charts => ("图表", "个"),
            Kept::SmartArt => ("SmartArt 图形", "个"),
            Kept::TextBoxes => ("文本框", "个"),
            Kept::Shapes => ("形状", "个"),
            Kept::Objects => ("嵌入的对象", "个"),
            Kept::Formulas => ("公式", "个"),
            Kept::Ink => ("墨迹", "处"),
            Kept::Pictures => ("无法显示的图片（如 EMF、WMF）", "张"),
            Kept::Files => ("插入的其他文件", "个"),
            Kept::Macros => return "宏（不会运行）".to_owned(),
        };
        format!("{name} {count} {unit}")
    }
}

/// What there is to tell of a file, in the order it first came up.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    seen: Vec<Warning>,
    kept: BTreeMap<Kept, usize>,
}

impl Warnings {
    pub fn add(&mut self, warning: Warning) {
        if !self.seen.contains(&warning) {
            self.seen.push(warning);
        }
    }

    pub fn keep(&mut self, kept: Kept, count: usize) {
        if count > 0 {
            *self.kept.entry(kept).or_default() += count;
        }
    }

    fn messages(&self) -> Vec<String> {
        let messages = self.seen.iter().map(|warning| warning.message());
        messages.map(str::to_owned).collect()
    }

    fn kept(&self) -> Vec<String> {
        let kept = self.kept.iter();
        kept.map(|(kept, count)| kept.describe(*count)).collect()
    }
}

/// Line height assumed for spacing given in lines when the document has no
/// grid: Chinese Word's default grid of 15.6 points.
const DEFAULT_LINE_PITCH: f32 = 15.6;

/// A document as it was read.
pub(crate) struct Read {
    pub document: Document,
    pub warnings: Vec<String>,
    pub kept: Vec<String>,
    /// How many tracked changes are among that.
    pub kept_changes: usize,
    /// The part of the body.
    pub main: String,
    /// The file's styles by their ids in the document.
    pub styles: HashMap<StyleId, String>,
    /// Whether it has a theme that can be read.
    pub has_theme: bool,
    /// The paragraph styles that put a paragraph in a list.
    pub numbered: HashSet<StyleId>,
    /// The parts of the pictures.
    pub pictures: HashMap<ImageId, String>,
    /// The names that moves of text have in the file.
    pub moves: HashMap<MoveId, String>,
    /// Where it all stands, if that was asked for.
    pub trace: Trace,
    /// For the body and each story, which of the paragraphs that were read
    /// each block is; `None` for one that the file lacks.
    pub places: Vec<Vec<Option<usize>>>,
}

impl Read {
    /// Takes out who changed something or commented on it, as is done with a
    /// document that is to hold no personal information.
    pub fn unname(&mut self) {
        self.document = self.document.for_file().into_owned();
        let texts = self.trace.texts.iter_mut();
        let paragraphs = texts.flat_map(|text| &mut text.paragraphs);
        for piece in paragraphs.flat_map(|paragraph| &mut paragraph.pieces) {
            piece.props.unname();
        }
    }
}

/// Reads a document from a file, and where everything stands in the file if
/// it is `traced`.
pub(crate) fn read(bytes: &[u8], traced: bool) -> Result<Read, DocxError> {
    if kernova_ooxml::is_legacy_office(bytes) {
        return Err(DocxError::Invalid(
            "这是 Word 97-2003 格式（.doc）或设置了打开密码的文件，Kernova 无法打开。\
             请先在 Word 或 WPS 中去掉密码，或另存为 .docx 格式。"
                .into(),
        ));
    }
    let mut package = Package::open(bytes)?;
    let mut warnings = Warnings::default();

    let package_rels = package.relationships("").unwrap_or_default();
    let main = match package_rels.part_of_type(rel_type::OFFICE_DOCUMENT) {
        Some(part) if package.has_part(part) => part.to_owned(),
        // Files from careless generators may lack `_rels/.rels`.
        _ if package.has_part("word/document.xml") => "word/document.xml".to_owned(),
        _ => {
            return Err(DocxError::Invalid(NO_MAIN_PART.into()));
        }
    };
    let mut trace = traced.then(Trace::default);
    let bytes = crate::groups::expand(package.read(&main)?.unwrap_or_default());
    let root = if traced {
        body::parse(&main, &bytes, &mut trace)
    } else {
        Some(crate::xml::parse(&bytes).map_err(|message| DocxError::Xml {
            part: main.clone(),
            message,
        })?)
    };
    drop(bytes);
    let root = root.ok_or_else(|| DocxError::Invalid(NO_MAIN_PART.into()))?;
    if !root.is("w:document") {
        return Err(DocxError::Invalid(
            "这个文件的正文部分不是 Word 文档，它可能是别的程序生成的文件。".into(),
        ));
    }
    let body = root
        .child("w:body")
        .ok_or_else(|| DocxError::Invalid("Word 文档缺少正文，文件可能已经损坏。".into()))?;
    let rels = package.relationships(&main).unwrap_or_default();
    if rels.part_of_type(REL_SUFFIX_MACROS).is_some() {
        warnings.keep(Kept::Macros, 1);
    }

    let final_section = body.elements().filter(|e| e.is("w:sectPr")).last();
    let line_pitch = final_section
        .and_then(|section| section.child("w:docGrid"))
        .and_then(|grid| grid.attr("w:linePitch"))
        .and_then(|pitch| parse_length(pitch, 20.0))
        .filter(|pitch| *pitch > 0.0)
        .unwrap_or(DEFAULT_LINE_PITCH);

    // An unreadable theme only loses that the text follows it: how it looks
    // is written beside.
    let mut beside = |kind| {
        let part = rels.part_of_type(kind)?;
        package.read_xml(part).ok().flatten()
    };
    let (theme, settings) = (beside(rel_type::THEME), beside(rel_type::SETTINGS));
    let theme = Themed::new(theme.as_ref(), settings.as_ref());
    let own_theme = theme.file.clone();
    let styles = match rels.part_of_type(rel_type::STYLES) {
        Some(part) => match package.read_xml(part) {
            Ok(Some(root)) => StyleSheet::parse(&root, line_pitch, theme),
            Ok(None) => StyleSheet::fallback(theme),
            Err(_) => {
                warnings.add(Warning::UnreadableStyles);
                StyleSheet::fallback(theme)
            }
        },
        None => StyleSheet::fallback(theme),
    };
    let numbering = match rels.part_of_type(rel_type::NUMBERING) {
        Some(part) => match package.read_xml(part) {
            Ok(root) => root.map(|root| Numbering::parse(&root)),
            Err(_) => {
                warnings.add(Warning::UnreadableNumbering);
                None
            }
        },
        None => None,
    };

    let core_part = package_rels
        .part_of_type(rel_type::CORE_PROPERTIES)
        .unwrap_or("docProps/core.xml")
        .to_owned();
    let meta = match package.read_xml(&core_part) {
        Ok(Some(root)) => metadata(&root),
        Ok(None) => Metadata::default(),
        Err(_) => {
            warnings.add(Warning::UnreadableProperties);
            Metadata::default()
        }
    };

    let mut builder = Document::builder();
    builder.meta = meta;
    let has_theme = own_theme.is_some();
    if let Some(own) = own_theme {
        builder.theme = own.theme;
    }
    let is_on = |name: &str| {
        let setting = settings.as_ref().and_then(|settings| settings.child(name));
        setting.and_then(props::on_off).unwrap_or(false)
    };
    let hex = |e: &crate::xml::Element| {
        e.attr("w:color")
            .and_then(|v| u32::from_str_radix(v, 16).ok())
            .filter(|v| *v <= 0xffffff)
    };
    let border = body
        .child("w:sectPr")
        .and_then(|e| e.child("w:pgBorders"))
        .and_then(sections::uniform_border);
    builder.settings = Settings {
        paper: kernova_document::PaperDesign {
            background: root.child("w:background").and_then(hex),
            border,
            watermark: None,
        },
        different_even_pages: is_on("w:evenAndOddHeaders"),
        track_changes: is_on("w:trackRevisions"),
        remove_personal_information: is_on("w:removePersonalInformation"),
    };
    let mut reader = BodyReader::new(
        &mut builder,
        &styles,
        numbering.as_ref(),
        rels,
        Pictures::new(&mut package),
        &mut warnings,
        line_pitch,
    );
    reader.trace = trace;
    let Found {
        trace,
        pictures,
        moves,
    } = reader.read(body, final_section);
    let ids = styles.file_ids();
    let numbered = (styles.styles.iter())
        .filter(|style| {
            let number = styles.numbering(&style.id).and_then(|number| number.num_id);
            let list = (numbering.as_ref())
                .zip(number)
                .and_then(|(all, id)| all.list(id));
            list.is_some()
        })
        .map(|style| style.id.clone())
        .collect();
    builder.styles = styles.styles;
    let (document, places) = builder.build_placed();
    Ok(Read {
        document,
        warnings: warnings.messages(),
        kept: warnings.kept(),
        kept_changes: warnings.kept.get(&Kept::Revisions).copied().unwrap_or(0),
        moves,
        main,
        styles: ids,
        has_theme,
        numbered,
        pictures,
        trace: trace.unwrap_or_default(),
        places,
    })
}

fn metadata(root: &Element) -> Metadata {
    let mut meta = Metadata::default();
    for child in root.elements() {
        let field = match child.name.as_str() {
            "dc:title" => &mut meta.title,
            "dc:creator" => &mut meta.author,
            "dc:subject" => &mut meta.subject,
            "cp:keywords" => &mut meta.keywords,
            "dc:description" => &mut meta.description,
            _ => continue,
        };
        let text = child.text();
        if !text.trim().is_empty() {
            *field = Some(text);
        }
    }
    meta
}
