//! Reading a PPTX package into a presentation.

mod images;
mod master;
mod shapes;
mod styles;
mod text;
mod theme;

use crate::package::{Package, Relationships, rel_type};
use crate::vocab::REL_SUFFIX_COMMENTS;
use crate::xml::{self, Element};
use crate::{ImportedPresentation, OpcError, PptxError};
use images::Images;
use kernova_slides::{Metadata, Presentation, Slide, SlideId, SlideSize};
use master::Masters;
use shapes::ShapeReader;
use std::collections::HashSet;
use text::TextContext;

const NO_MAIN_PART: &str =
    "文件中找不到 PowerPoint 演示文稿的内容，它可能不是 .pptx 文件，或者已经损坏。";

/// The most slides read from one file.
const MAX_SLIDES: usize = 10_000;
/// The most XML read from one file, unpacked, apart from the main part: a
/// file of a few kilobytes can otherwise make the reader unpack the same
/// huge part again and again.
const MAX_XML_BYTES: u64 = 256 * 1024 * 1024;
/// The most table cells read from one file.
const MAX_CELLS: usize = 1_000_000;

/// A kind of content that was dropped or approximated. Each is reported
/// once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    Charts,
    SmartArt,
    Objects,
    Media,
    Ink,
    Animations,
    Groups,
    CustomGeometry,
    Adjustments,
    Fills,
    Effects,
    Backgrounds,
    MasterArt,
    VerticalText,
    Autofit,
    Columns,
    Highlight,
    InternalLinks,
    TableBorders,
    BrokenTables,
    UnknownPictures,
    MissingPictures,
    TooManyPictures,
    TooManyShapes,
    TooManyCells,
    TooManySlides,
    UnreadableSlides,
    Comments,
    UnreadableProperties,
}

impl Warning {
    fn message(self) -> &'static str {
        match self {
            Warning::Charts => "图表没有导入。",
            Warning::SmartArt => "SmartArt 图形没有导入。",
            Warning::Objects => "嵌入的对象（如 Excel 表格、公式）没有导入。",
            Warning::Media => "音频和视频没有导入，只保留了它们的封面图片。",
            Warning::Ink => "墨迹没有导入。",
            Warning::Animations => "动画和幻灯片切换效果没有导入。",
            Warning::Groups => "组合已拆开为单独的形状，位置不变。",
            Warning::CustomGeometry => "自定义形状（如任意多边形）已改为矩形。",
            Warning::Adjustments => "形状的调整控点（如圆角的大小）已恢复为默认值。",
            Warning::Fills => "渐变、图案和图片填充已改为纯色或去掉。",
            Warning::Effects => "阴影、发光、映像和三维效果没有导入。",
            Warning::Backgrounds => "背景图片、渐变和图案背景已改为纯色或去掉。",
            Warning::MasterArt => {
                "母版和版式上的图形（如徽标、装饰图案）没有导入，幻灯片改用 Kernova 的默认母版。"
            }
            Warning::VerticalText => "竖排文字已改为横排。",
            Warning::Autofit => "自动缩小的文字已恢复原来的字号，可能超出文本框。",
            Warning::Columns => "文本框的分栏已去掉。",
            Warning::Highlight => "文字的突出显示颜色已去掉。",
            Warning::InternalLinks => "跳转到其他幻灯片的链接和动作按钮的动作已去掉。",
            Warning::TableBorders => "表格单元格各自的边框已改为表格样式的边框。",
            Warning::BrokenTables => "有的表格格式有误，已补齐缺少的单元格。",
            Warning::UnknownPictures => "有的图片格式（如 EMF、WMF）无法识别，没有导入。",
            Warning::MissingPictures => "有的图片在文件中找不到，没有导入。",
            Warning::TooManyPictures => "图片总共超过 512 MB，其余的图片没有导入。",
            Warning::TooManyShapes => "有的幻灯片上形状太多，只导入了前 10000 个。",
            Warning::TooManySlides => "幻灯片太多，只导入了前 10000 张。",
            Warning::TooManyCells => "表格太大，超出的行没有导入。",
            Warning::UnreadableSlides => "有的幻灯片无法读取，已跳过。",
            Warning::Comments => "批注没有导入。",
            Warning::UnreadableProperties => "无法读取演示文稿的属性（标题、作者等）。",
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

/// How much more the reader may unpack and build.
pub(crate) struct Budget {
    /// Bytes of XML.
    left: u64,
    /// Table cells.
    pub cells: usize,
}

/// The relationships of a part, with the bytes of their part counted
/// against the budget; none once it is spent.
pub(crate) fn relationships(
    package: &mut Package<'_>,
    part: &str,
    budget: &mut Budget,
) -> Relationships {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let rels_part = if dir.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{dir}/_rels/{file}.rels")
    };
    match package.read(&rels_part) {
        Ok(Some(bytes)) => budget.left = budget.left.saturating_sub(bytes.len() as u64),
        Ok(None) => return Relationships::default(),
        Err(_) => budget.left = 0,
    }
    if budget.left == 0 {
        return Relationships::default();
    }
    package.relationships(part).unwrap_or_default()
}

/// Reads and parses a part, counting it against the budget. A part beyond
/// the budget reads as too large.
pub(crate) fn read_xml(
    package: &mut Package<'_>,
    part: &str,
    budget: &mut Budget,
) -> Result<Option<Element>, OpcError> {
    if budget.left == 0 {
        return Err(OpcError::TooLarge(part.to_owned()));
    }
    let Some(bytes) = package.read(part)? else {
        return Ok(None);
    };
    budget.left = budget.left.saturating_sub(bytes.len() as u64);
    xml::parse(&bytes)
        .map(Some)
        .map_err(|message| OpcError::Xml {
            part: part.trim_start_matches('/').to_owned(),
            message,
        })
}

pub(crate) fn import(bytes: &[u8]) -> Result<ImportedPresentation, PptxError> {
    if kernova_ooxml::is_legacy_office(bytes) {
        return Err(PptxError::Invalid(
            "这是 PowerPoint 97-2003 格式（.ppt）或设置了打开密码的文件，Kernova 无法打开。\
             请先在 PowerPoint 或 WPS 中去掉密码，或另存为 .pptx 格式。"
                .into(),
        ));
    }
    let mut package = Package::open(bytes)?;
    let mut warnings = Warnings::default();
    let mut budget = Budget {
        left: MAX_XML_BYTES,
        cells: MAX_CELLS,
    };

    let package_rels = package.relationships("").unwrap_or_default();
    let main = match package_rels.part_of_type(rel_type::OFFICE_DOCUMENT) {
        Some(part) if package.has_part(part) => part.to_owned(),
        // Files from careless generators may lack `_rels/.rels`.
        _ if package.has_part("ppt/presentation.xml") => "ppt/presentation.xml".to_owned(),
        _ => return Err(PptxError::Invalid(NO_MAIN_PART.into())),
    };
    let root = package
        .read_xml(&main)?
        .ok_or_else(|| PptxError::Invalid(NO_MAIN_PART.into()))?;
    if !root.is("p:presentation") {
        return Err(PptxError::Invalid(
            "这个文件的主要部分不是 PowerPoint 演示文稿，它可能是 Word 文档、Excel 工作簿或别的程序生成的文件。"
                .into(),
        ));
    }
    let rels = package.relationships(&main).unwrap_or_default();

    let mut builder = Presentation::builder();
    builder.slide_size = slide_size(&root);
    let core_part = package_rels
        .part_of_type(rel_type::CORE_PROPERTIES)
        .unwrap_or("docProps/core.xml")
        .to_owned();
    builder.meta = match package.read_xml(&core_part) {
        Ok(Some(root)) => metadata(&root),
        Ok(None) => Metadata::default(),
        Err(_) => {
            warnings.add(Warning::UnreadableProperties);
            Metadata::default()
        }
    };

    // The slides, in the order the presentation lists them.
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    if let Some(list) = root.child("p:sldIdLst") {
        for entry in list.children_named("p:sldId") {
            let Some(rel) = entry.attr("r:id").and_then(|id| rels.by_id(id)) else {
                warnings.add(Warning::UnreadableSlides);
                continue;
            };
            if rel.external || !rel.kind.ends_with(rel_type::SLIDE) {
                warnings.add(Warning::UnreadableSlides);
                continue;
            }
            // A part listed twice is a broken or hostile file.
            if seen.insert(rel.target.to_ascii_lowercase()) {
                parts.push(rel.target.clone());
            }
        }
    }
    if parts.len() > MAX_SLIDES {
        parts.truncate(MAX_SLIDES);
        warnings.add(Warning::TooManySlides);
    }

    let mut masters = Masters::new(builder.slide_size);
    let mut images = Images::default();
    for part in &parts {
        match read_slide(
            &mut package,
            part,
            &mut masters,
            &mut images,
            &mut budget,
            &mut warnings,
        ) {
            Some(slide) => {
                builder.slides.push(slide);
            }
            None => warnings.add(Warning::UnreadableSlides),
        }
    }
    builder.images = images.data;

    Ok(ImportedPresentation {
        presentation: builder.build(),
        warnings: warnings.into_messages(),
    })
}

/// Reads one slide, or `None` if its part is missing or broken.
fn read_slide(
    package: &mut Package<'_>,
    part: &str,
    masters: &mut Masters,
    images: &mut Images,
    budget: &mut Budget,
    warnings: &mut Warnings,
) -> Option<Slide> {
    let root = read_xml(package, part, budget).ok()??;
    if !root.is("p:sld") {
        return None;
    }
    let rels = relationships(package, part, budget);
    let layout_part = rels.part_of_type(rel_type::SLIDE_LAYOUT).map(str::to_owned);
    let layout = masters.layout(package, layout_part.as_deref(), budget, warnings);

    let mut slide = Slide::new(SlideId(0), layout.layout);
    slide.hidden = root
        .attr("show")
        .is_some_and(|show| matches!(show.trim(), "0" | "false" | "off"));
    let colors = layout.colors();
    slide.background = master::background(&root, &colors, warnings)
        .or_else(|| background_reference(&root, &colors))
        .or_else(|| layout.background())
        .map(kernova_slides::Background::Solid);

    // A transition without an effect, as LibreOffice writes for every
    // slide, changes nothing.
    let alternatives = root
        .children_named("mc:AlternateContent")
        .flat_map(|alt| alt.elements())
        .flat_map(|choice| choice.elements());
    let animated = root.elements().chain(alternatives).any(|e| {
        (e.is("p:transition") && e.elements().any(|effect| !effect.is("p:extLst")))
            || (e.is("p:timing") && e.child("p:tnLst").is_some())
    });
    if animated {
        warnings.add(Warning::Animations);
    }
    if rels
        .list
        .iter()
        .any(|rel| rel.kind.ends_with(REL_SUFFIX_COMMENTS) || rel.kind.ends_with("/comments2018"))
    {
        warnings.add(Warning::Comments);
    }

    if let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
        let mut reader = ShapeReader::new(package, &rels, &layout, images, budget, warnings);
        reader.read_tree(tree);
        slide.shapes = reader.shapes;
    }
    // Placeholders keep the look their layout and master gave them.
    let ours = masters.ours(slide.layout);
    for shape in &mut slide.shapes {
        if let Some(placeholder) = shape.placeholder {
            let (kind, index) = (placeholder.kind, placeholder.index);
            styles::bake(
                shape,
                |level| layout.text_style(kind, index, level),
                |level| ours.text_style(kind, index, level),
            );
        }
    }

    if let Some(notes_part) = rels.part_of_type(rel_type::NOTES_SLIDE).map(str::to_owned)
        && let Ok(Some(notes)) = read_xml(package, &notes_part, budget)
    {
        let notes_rels = relationships(package, &notes_part, budget);
        let context = TextContext {
            colors,
            theme: &layout.master.theme,
            rels: &notes_rels,
        };
        slide.notes = notes_text(&notes, &context);
    }
    Some(slide)
}

/// A slide's background given as a reference to the theme's background
/// styles with a colour (`p:bg/p:bgRef`), taken as that colour.
fn background_reference(
    root: &Element,
    colors: &theme::ColorContext<'_>,
) -> Option<kernova_slides::Color> {
    let reference = root.child("p:cSld")?.child("p:bg")?.child("p:bgRef")?;
    colors.resolve_in(reference)
}

/// The text of a notes slide's body placeholder.
fn notes_text(root: &Element, context: &TextContext<'_>) -> String {
    let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) else {
        return String::new();
    };
    let body = tree.children_named("p:sp").find(|sp| {
        sp.child("p:nvSpPr")
            .and_then(|nv| nv.child("p:nvPr"))
            .and_then(|nv| nv.child("p:ph"))
            .is_some_and(|ph| ph.attr("type") == Some("body"))
    });
    body.and_then(|sp| sp.child("p:txBody"))
        .map(|body| context.plain(body))
        .unwrap_or_default()
}

/// The slide size from `p:sldSz`; without one, PowerPoint's 4:3 size.
fn slide_size(root: &Element) -> SlideSize {
    let Some(size) = root.child("p:sldSz") else {
        return SlideSize::STANDARD;
    };
    let side = |name: &str, default: i64| {
        size.attr(name)
            .and_then(crate::units::parse_number)
            .map_or(default, |v| {
                v.clamp(
                    kernova_slides::MIN_SLIDE_SIDE as f64,
                    kernova_slides::MAX_SLIDE_SIDE as f64,
                ) as i64
            })
    };
    SlideSize {
        width: side("cx", SlideSize::STANDARD.width),
        height: side("cy", SlideSize::STANDARD.height),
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
