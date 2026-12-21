//! Reading a DOCX package into a document.

mod body;
mod header_footer;
mod numbering;
mod pictures;
mod props;
mod styles;
mod theme;

use crate::DocxError;
use crate::package::{Package, rel_type};
use crate::units::parse_length;
use crate::xml::Element;
use body::BodyReader;
use kernova_document::{Document, Imported, Metadata, PageSetup};
use numbering::Numbering;
use pictures::Pictures;
use styles::StyleSheet;
use theme::ThemeFonts;

const NO_MAIN_PART: &str = "文件中找不到 Word 文档的正文，它可能不是 .docx 文件，或者已经损坏。";

/// A kind of content that was dropped or approximated. Each is reported
/// once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    MergedCells,
    NestedTables,
    Images,
    FloatingImages,
    Objects,
    Sections,
    HeadersFooters,
    TrackedChanges,
    Notes,
    Comments,
    Equations,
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
            Warning::MergedCells => "有的合并单元格互相重叠，已拆开。",
            Warning::NestedTables => "表格里的表格已改为它所在格子里的段落。",
            Warning::Images => "形状、图表、文本框和无法识别格式的图片没有导入。",
            Warning::FloatingImages => "浮动的图片已改为随文字排列。",
            Warning::Objects => "嵌入的对象（如 MathType 公式、嵌入的文档）没有导入。",
            Warning::Sections => "文档分成了多个节，现在全文都使用最后一节的页面设置和页眉页脚。",
            Warning::HeadersFooters => {
                "页眉和页脚只导入了一行文字和页码；其中的图片、表格，首页和偶数页单独的页眉页脚没有导入。"
            }
            Warning::TrackedChanges => "修订已全部接受。",
            Warning::Notes => "脚注和尾注没有导入。",
            Warning::Comments => "批注没有导入。",
            Warning::Equations => "公式已转换为普通文字。",
            Warning::HiddenText => "隐藏文字已作为普通文字导入。",
            Warning::UnreadableStyles => "无法读取样式定义，已改用默认样式。",
            Warning::UnreadableNumbering => "无法读取列表定义，列表格式已去掉。",
            Warning::UnreadableProperties => "无法读取文档属性（标题、作者等）。",
            Warning::PictureLimit => "图片太多太大，超过 512 MB 之后的图片没有导入。",
            Warning::LargeTables => "超过 1000 行或 1000 列的表格只导入了前 1000 行和前 1000 列。",
            Warning::CroppedPictures => "裁剪过的图片已显示为完整的原图。",
        }
    }
}

/// Warnings in the order they first came up.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    seen: Vec<Warning>,
}

impl Warnings {
    pub fn add(&mut self, warning: Warning) {
        if !self.seen.contains(&warning) {
            self.seen.push(warning);
        }
    }

    fn into_messages(self) -> Vec<String> {
        self.seen
            .into_iter()
            .map(|warning| warning.message().to_owned())
            .collect()
    }
}

/// Line height assumed for spacing given in lines when the document has no
/// grid: Chinese Word's default grid of 15.6 points.
const DEFAULT_LINE_PITCH: f32 = 15.6;

pub(crate) fn import(bytes: &[u8]) -> Result<Imported, DocxError> {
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
    let root = package
        .read_xml(&main)?
        .ok_or_else(|| DocxError::Invalid(NO_MAIN_PART.into()))?;
    if !root.is("w:document") {
        return Err(DocxError::Invalid(
            "这个文件的正文部分不是 Word 文档，它可能是别的程序生成的文件。".into(),
        ));
    }
    let body = root
        .child("w:body")
        .ok_or_else(|| DocxError::Invalid("Word 文档缺少正文，文件可能已经损坏。".into()))?;
    let rels = package.relationships(&main).unwrap_or_default();

    let final_section = body.elements().filter(|e| e.is("w:sectPr")).last();
    let line_pitch = final_section
        .and_then(|section| section.child("w:docGrid"))
        .and_then(|grid| grid.attr("w:linePitch"))
        .and_then(|pitch| parse_length(pitch, 20.0))
        .filter(|pitch| *pitch > 0.0)
        .unwrap_or(DEFAULT_LINE_PITCH);

    // An unreadable theme only loses the fonts it names; the typefaces
    // written beside them stand in.
    let theme = rels
        .part_of_type(rel_type::THEME)
        .and_then(|part| package.read_xml(part).ok().flatten())
        .map(|root| ThemeFonts::parse(&root))
        .unwrap_or_default();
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
    builder.page = final_section.map(page_setup).unwrap_or_default();
    BodyReader::new(
        &mut builder,
        &styles,
        numbering.as_ref(),
        &rels,
        Pictures::new(&mut package, &rels),
        &mut warnings,
        line_pitch,
    )
    .read(body, final_section);
    let mut sections = Vec::new();
    section_properties(body, &mut sections);
    builder.header_footer =
        header_footer::read(&mut package, &rels, &sections, &styles, &mut warnings);
    builder.styles = styles.styles;

    Ok(Imported {
        document: builder.build(),
        warnings: warnings.into_messages(),
    })
}

/// The `w:sectPr`s of the body in order: those that end a section in a
/// paragraph's properties, then the body's own, for the last section.
fn section_properties<'e>(parent: &'e Element, sections: &mut Vec<&'e Element>) {
    for child in parent.elements() {
        match child.name.as_str() {
            "w:p" => {
                if let Some(section) = child.child("w:pPr").and_then(|ppr| ppr.child("w:sectPr")) {
                    sections.push(section);
                }
            }
            "w:sectPr" => sections.push(child),
            // Sections end only in paragraphs of the body, not of tables.
            "w:tbl" => {}
            _ => section_properties(child, sections),
        }
    }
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

/// Page size and margins from a `w:sectPr`; what it leaves out stays as in
/// the default A4 page.
fn page_setup(section: &Element) -> PageSetup {
    let mut page = PageSetup::default();
    let length = |element: &Element, name: &str| {
        element
            .attr(name)
            .and_then(|value| parse_length(value, 20.0))
    };
    if let Some(size) = section.child("w:pgSz") {
        if let Some(width) = length(size, "w:w").filter(|w| *w > 0.0) {
            page.width = width;
        }
        if let Some(height) = length(size, "w:h").filter(|h| *h > 0.0) {
            page.height = height;
        }
    }
    if let Some(margins) = section.child("w:pgMar") {
        let m = &mut page.margins;
        // Negative top and bottom margins only say that text may not move
        // the margin; their size is what counts.
        for (name, field) in [
            ("w:top", &mut m.top),
            ("w:right", &mut m.right),
            ("w:bottom", &mut m.bottom),
            ("w:left", &mut m.left),
            ("w:header", &mut m.header),
            ("w:footer", &mut m.footer),
        ] {
            if let Some(value) = length(margins, name) {
                *field = value.abs();
            }
        }
        if let Some(gutter) = length(margins, "w:gutter").filter(|g| *g > 0.0) {
            m.left += gutter;
        }
    }
    page
}
