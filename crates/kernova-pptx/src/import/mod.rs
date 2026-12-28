//! Reading a PPTX package into a presentation.

pub(crate) mod backgrounds;
pub(crate) mod images;
pub(crate) mod looks;
pub(crate) mod master;
pub(crate) mod shapes;
pub(crate) mod styles;
pub(crate) mod text;
pub(crate) mod theme;

use crate::package::{Package, Parts, Relationships, rel_type};
use crate::transition;
use crate::vocab::REL_SUFFIX_COMMENTS;
use crate::xml::{self, Element};
use crate::{OpcError, PptxError};
use images::Images;
use kernova_slides::{
    FileOrigin, ImageId, Metadata, OtherEffect, Presentation, Slide, SlideId, SlideSize, SourceFile,
};
use master::{LayoutInfo, Masters};
use shapes::{ShapeReader, ShapeSource};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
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

/// A kind of content that Kernova shows otherwise than PowerPoint does. Each
/// is reported once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    Groups,
    CustomGeometry,
    Adjustments,
    Fills,
    Effects,
    Backgrounds,
    VerticalText,
    Autofit,
    Columns,
    Highlight,
    TableBorders,
    BrokenTables,
    TooManyPictures,
    TooManyShapes,
    TooManyCells,
    TooManySlides,
    UnreadableSlides,
    UnreadableProperties,
}

impl Warning {
    fn message(self) -> &'static str {
        match self {
            Warning::Groups => "组合里的形状在这里各是各的，存回去还是组合。",
            Warning::CustomGeometry => "自定义形状（如任意多边形）先显示成矩形。",
            Warning::Adjustments => "有的形状的调整控点（如圆角的大小）按默认值显示。",
            Warning::Fills => "有的渐变、图案和图片填充只显示成相近的样子。",
            Warning::Effects => "三维效果和少见的特效先不显示。",
            Warning::Backgrounds => "有的背景只显示成相近的样子（如调整过颜色的图片）。",
            Warning::VerticalText => "竖排文字先显示成横排。",
            Warning::Autofit => "自动缩小的文字按原来的字号显示，可能超出文本框。",
            Warning::Columns => "文本框的分栏先不显示。",
            Warning::Highlight => "文字的突出显示颜色先不显示。",
            Warning::TableBorders => "表格单元格各自的边框先显示成表格样式的边框。",
            Warning::BrokenTables => "有的表格格式有误，缺少的单元格显示成空的。",
            Warning::TooManyPictures => "图片总共超过 512 MB，其余的图片先不显示。",
            Warning::TooManyShapes => "有的幻灯片上形状太多，只显示前 10000 个。",
            Warning::TooManySlides => "幻灯片太多，只显示前 10000 张。",
            Warning::TooManyCells => "表格太大，超出的行先不显示。",
            Warning::UnreadableSlides => "有的幻灯片无法读取，先不显示。",
            Warning::UnreadableProperties => "无法读取演示文稿的属性（标题、作者等）。",
        }
    }
}

/// What a file holds that Kernova does not show, in the order it is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kept {
    Charts,
    SmartArt,
    Objects,
    Formulas,
    Media,
    Ink,
    Pictures,
    Animations,
    Transitions,
    Comments,
    MasterArt,
    Links,
    Hidden,
    Sections,
    Shows,
    Macros,
}

impl Kept {
    fn describe(self, count: usize) -> String {
        let (name, unit) = match self {
            Kept::Charts => ("图表", "个"),
            Kept::SmartArt => ("SmartArt 图形", "个"),
            Kept::Objects => ("嵌入的对象", "个"),
            Kept::Formulas => ("公式", "个"),
            Kept::Media => ("音频和视频", "个"),
            Kept::Ink => ("墨迹", "处"),
            Kept::Pictures => ("无法显示的图片（如 EMF、WMF）", "张"),
            Kept::Animations => return format!("动画（{count} 张幻灯片）"),
            Kept::Transitions => return format!("切换效果（{count} 张幻灯片）"),
            Kept::Comments => ("批注", "条"),
            Kept::MasterArt => return "母版和版式上的图形（如徽标）".to_owned(),
            Kept::Links => ("跳到其他幻灯片的链接和动作", "个"),
            Kept::Hidden => ("隐藏的形状", "个"),
            Kept::Sections => ("节", "个"),
            Kept::Shows => ("自定义放映", "个"),
            Kept::Macros => return "宏（不会运行）".to_owned(),
        };
        format!("{name} {count} {unit}")
    }
}

/// What there is to tell of a file, in the order it first came up.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    seen: Vec<Warning>,
    kept: std::collections::BTreeMap<Kept, usize>,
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
    package: &mut dyn Parts,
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
        // One being changed keeps them elsewhere until it is written.
        Ok(None) => {}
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
    package: &mut dyn Parts,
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

/// What reading a part takes beside the part itself.
pub(crate) struct Tools<'r> {
    pub parts: &'r mut dyn Parts,
    pub images: &'r mut Images,
    pub budget: &'r mut Budget,
    pub warnings: &'r mut Warnings,
}

/// A presentation as it was read, and where its slides and shapes are.
pub(crate) struct Read {
    pub presentation: Presentation,
    /// The presentation part.
    pub main: String,
    /// The slides, in order: their numbers from 1 are their origins' ids.
    pub slides: Vec<SlideSource>,
    /// The parts of the pictures that are not cards.
    pub image_parts: HashMap<ImageId, String>,
    pub warnings: Vec<String>,
    pub kept: Vec<String>,
}

/// Where a slide was read from.
#[derive(Clone, Debug)]
pub(crate) struct SlideSource {
    pub part: String,
    pub shapes: Vec<ShapeSource>,
    /// The effect of its transition that Kernova does not know.
    pub transition: Option<OtherEffect>,
}

/// A slide read from its part.
pub(crate) struct SlideRead {
    pub slide: Slide,
    pub sources: Vec<ShapeSource>,
    pub layout: Rc<LayoutInfo>,
}

/// Reads the slides of a presentation.
pub(crate) struct Reader {
    pub masters: Masters,
    pub images: Images,
    pub budget: Budget,
    pub warnings: Warnings,
    pub size: SlideSize,
}

impl Reader {
    /// A reader for the presentation part `main`, whose root is `root`.
    pub fn new(parts: &mut dyn Parts, main: &str, root: &Element) -> Reader {
        let mut budget = Budget {
            left: MAX_XML_BYTES,
            cells: MAX_CELLS,
        };
        let (mut images, mut warnings) = (Images::default(), Warnings::default());
        let rels = parts.relationships(main).unwrap_or_default();
        let first = root
            .child("p:sldMasterIdLst")
            .and_then(|list| list.child("p:sldMasterId"))
            .and_then(|entry| entry.attr("r:id"))
            .and_then(|id| rels.by_id(id))
            .filter(|rel| !rel.external)
            .map(|rel| rel.target.clone())
            .or_else(|| rels.part_of_type(rel_type::SLIDE_MASTER).map(str::to_owned));
        let size = slide_size(root);
        let masters = Masters::new(
            size,
            first.as_deref(),
            root.child("p:defaultTextStyle").cloned(),
            &mut Tools {
                parts,
                images: &mut images,
                budget: &mut budget,
                warnings: &mut warnings,
            },
        );
        Reader {
            masters,
            images,
            budget,
            warnings,
            size,
        }
    }

    /// Lets it read as much again as it was allowed to at first.
    pub fn refill(&mut self) {
        self.budget.left = MAX_XML_BYTES;
        self.budget.cells = MAX_CELLS;
    }

    /// Reads one slide, or `None` if its part is missing or broken.
    pub fn slide(&mut self, parts: &mut dyn Parts, part: &str) -> Option<SlideRead> {
        let root = read_xml(parts, part, &mut self.budget).ok()??;
        self.slide_from(parts, part, &root)
    }

    /// Reads the slide `part`, whose root is `root`.
    pub fn slide_from(
        &mut self,
        parts: &mut dyn Parts,
        part: &str,
        root: &Element,
    ) -> Option<SlideRead> {
        if !root.is("p:sld") {
            return None;
        }
        let Reader {
            masters,
            images,
            budget,
            warnings,
            ..
        } = self;
        let tools = &mut Tools {
            parts,
            images,
            budget,
            warnings,
        };
        let rels = relationships(tools.parts, part, tools.budget);
        let layout_part = rels.part_of_type(rel_type::SLIDE_LAYOUT).map(str::to_owned);
        let layout = masters.layout(layout_part.as_deref(), master::color_override(root), tools);

        let mut slide = Slide::new(SlideId(0), layout.layout);
        slide.hidden = root
            .attr("show")
            .is_some_and(|show| matches!(show.trim(), "0" | "false" | "off"));
        let colors = layout.colors();
        slide.background = backgrounds::own(root, &colors, &rels, tools).or_else(|| {
            let shown = layout.background();
            let usual = masters.theme().slide_background();
            (!backgrounds::looks_alike(&shown, &usual)).then_some(shown)
        });
        crate::builds::read(root, &mut slide);
        let shown = transition::read(root);
        (slide.transition, slide.advance) = (shown.transition, shown.advance);
        if shown.has_more {
            tools.warnings.keep(Kept::Transitions, 1);
        }
        note_slide(root, &rels, tools);

        let mut sources = Vec::new();
        if let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
            let mut reader = ShapeReader::new(&rels, &layout, tools);
            reader.read_tree(tree);
            slide.shapes = reader.shapes;
            sources = reader.sources;
        }
        // Text keeps the look its layout and master give it.
        let ours = masters.ours(slide.layout);
        for (shape, source) in slide.shapes.iter_mut().zip(&sources) {
            styles::bake(shape, |placeholder, level| {
                styles::inherited(placeholder, source.levels.as_deref(), level, &layout, &ours)
            });
        }

        if let Some(notes_part) = rels.part_of_type(rel_type::NOTES_SLIDE).map(str::to_owned)
            && let Ok(Some(notes)) = read_xml(tools.parts, &notes_part, tools.budget)
        {
            let notes_rels = relationships(tools.parts, &notes_part, tools.budget);
            let context = TextContext {
                colors,
                theme: &layout.master.theme,
                rels: &notes_rels,
            };
            slide.notes = notes_text(&notes, &context);
        }
        Some(SlideRead {
            slide,
            sources,
            layout,
        })
    }
}

/// Counts what a slide has that Kernova does not show.
fn note_slide(root: &Element, rels: &Relationships, tools: &mut Tools<'_>) {
    let alternatives = root
        .children_named("mc:AlternateContent")
        .flat_map(|alt| alt.elements())
        .flat_map(|choice| choice.elements());
    let timed: Vec<&Element> = root.elements().chain(alternatives).collect();
    if timed.iter().any(|e| e.is("p:timing") && has_effects(e)) {
        tools.warnings.keep(Kept::Animations, 1);
    }
    for rel in &rels.list {
        if !rel.external
            && (rel.kind.ends_with(REL_SUFFIX_COMMENTS)
                || rel.kind.ends_with("/2018/10/relationships/comments"))
            && let Ok(Some(comments)) = read_xml(tools.parts, &rel.target, tools.budget)
        {
            let count = comments
                .elements()
                .filter(|e| e.name == "p:cm" || e.name.ends_with("}cm"))
                .count();
            tools.warnings.keep(Kept::Comments, count);
        }
    }
}

/// Whether anything on the timeline is an effect somebody chose, rather
/// than what plays a video when it is clicked.
fn has_effects(element: &Element) -> bool {
    element.elements().any(|e| {
        (e.is("p:cTn")
            && e.attr("presetClass")
                .is_some_and(|class| class != "mediacall"))
            || has_effects(e)
    })
}

/// The presentation part of a package, and its root.
pub(crate) fn main_part(package: &mut dyn Parts) -> Result<(String, Element), PptxError> {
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
    Ok((main, root))
}

pub(crate) fn import(source: &SourceFile) -> Result<Read, PptxError> {
    let bytes = source.bytes();
    if kernova_ooxml::is_legacy_office(bytes) {
        return Err(PptxError::Invalid(
            "这是 PowerPoint 97-2003 格式（.ppt）或设置了打开密码的文件，Kernova 无法打开。\
             请先在 PowerPoint 或 WPS 中去掉密码，或另存为 .pptx 格式。"
                .into(),
        ));
    }
    let mut package = Package::open(bytes)?;
    let (main, root) = main_part(&mut package)?;
    let rels = package.relationships(&main).unwrap_or_default();
    let mut reader = Reader::new(&mut package, &main, &root);

    let mut builder = Presentation::builder();
    builder.slide_size = reader.size;
    builder.theme = reader.masters.theme();
    let package_rels = package.relationships("").unwrap_or_default();
    let core = package_rels
        .part_of_type(rel_type::CORE_PROPERTIES)
        .unwrap_or("docProps/core.xml")
        .to_owned();
    builder.meta = match package.read_xml(&core) {
        Ok(Some(root)) => metadata(&root),
        Ok(None) => Metadata::default(),
        Err(_) => {
            reader.warnings.add(Warning::UnreadableProperties);
            Metadata::default()
        }
    };
    note_presentation(&root, &rels, &mut reader.warnings);

    // The slides, in the order the presentation lists them.
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    if let Some(list) = root.child("p:sldIdLst") {
        for entry in list.children_named("p:sldId") {
            let Some(rel) = entry.attr("r:id").and_then(|id| rels.by_id(id)) else {
                reader.warnings.add(Warning::UnreadableSlides);
                continue;
            };
            if rel.external || !rel.kind.ends_with(rel_type::SLIDE) {
                reader.warnings.add(Warning::UnreadableSlides);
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
        reader.warnings.add(Warning::TooManySlides);
    }

    let mut slides = Vec::new();
    let mut shapes = 0;
    for part in parts {
        let Some(read) = reader.slide(&mut package, &part) else {
            reader.warnings.add(Warning::UnreadableSlides);
            continue;
        };
        let mut slide = read.slide;
        slides.push(SlideSource {
            part,
            shapes: read.sources,
            transition: slide.transition.and_then(|it| it.other),
        });
        slide.origin = FileOrigin::new(source.clone(), slides.len() as u64);
        for shape in &mut slide.shapes {
            shapes += 1;
            shape.origin = FileOrigin::new(source.clone(), shapes);
        }
        builder.slides.push(slide);
    }
    let image_parts = reader.images.parts().clone();
    builder.images = reader.images.data;
    builder.source = Some(source.clone());

    Ok(Read {
        presentation: builder.build(),
        main,
        slides,
        image_parts,
        warnings: reader.warnings.messages(),
        kept: reader.warnings.kept(),
    })
}

/// Counts what the presentation part has that Kernova does not show.
fn note_presentation(root: &Element, rels: &Relationships, warnings: &mut Warnings) {
    let shows = root.child("p:custShowLst");
    warnings.keep(
        Kept::Shows,
        shows.map_or(0, |list| list.children_named("p:custShow").count()),
    );
    let extensions = root.child("p:extLst");
    let sections = extensions
        .into_iter()
        .flat_map(|list| list.children_named("p:ext"))
        .filter_map(|ext| ext.child("p14:sectionLst"))
        .map(|list| list.children_named("p14:section").count())
        .sum();
    warnings.keep(Kept::Sections, sections);
    if rels.list.iter().any(|rel| is_macro(&rel.kind)) {
        warnings.keep(Kept::Macros, 1);
    }
}

/// Whether a relationship of this type leads to macros.
pub(crate) fn is_macro(kind: &str) -> bool {
    kind.ends_with("/vbaProject")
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
