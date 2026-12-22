//! The parts every exported presentation shares: Kernova's theme, its slide
//! master with one layout for each [`Layout`], the notes master, and the
//! small property parts.

use crate::vocab::{NS_A, NS_P, NS_R, placeholder_type};
use crate::xml::Writer;
use kernova_slides::{
    DEFAULT_TABLE_STYLE, Frame, Layout, PlaceholderKind, PlaceholderTemplate, SlideSize,
    Theme,
};

/// The id of the slide master in `p:sldMasterIdLst`; layouts follow it.
/// Both must be at least 2^31.
pub(crate) const MASTER_ID: u64 = 2_147_483_648;

/// The roots of PresentationML parts declare these namespaces.
pub(crate) fn root_namespaces() -> [(&'static str, &'static str); 3] {
    [("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P)]
}

/// Writes an `a:xfrm` (or, for graphic frames, `p:xfrm`) for a frame.
pub(crate) fn xfrm(w: &mut Writer, name: &str, frame: &Frame) {
    let rotation = (frame.rotation * 60_000.0).round() as i64 % 21_600_000;
    let rotation = rotation.to_string();
    let mut attrs = Vec::new();
    if rotation != "0" {
        attrs.push(("rot", rotation.as_str()));
    }
    if frame.flip_h {
        attrs.push(("flipH", "1"));
    }
    if frame.flip_v {
        attrs.push(("flipV", "1"));
    }
    w.open(name, &attrs);
    let (x, y) = (frame.x.to_string(), frame.y.to_string());
    let (cx, cy) = (frame.width.to_string(), frame.height.to_string());
    w.empty("a:off", &[("x", &x), ("y", &y)]);
    w.empty("a:ext", &[("cx", &cx), ("cy", &cy)]);
    w.close(name);
}

/// The empty group properties every shape tree starts with.
pub(crate) fn tree_start(w: &mut Writer) {
    w.open("p:spTree", &[]);
    w.open("p:nvGrpSpPr", &[]);
    w.empty("p:cNvPr", &[("id", "1"), ("name", "")]);
    w.empty("p:cNvGrpSpPr", &[]);
    w.empty("p:nvPr", &[]);
    w.close("p:nvGrpSpPr");
    w.open("p:grpSpPr", &[]);
    w.open("a:xfrm", &[]);
    w.empty("a:off", &[("x", "0"), ("y", "0")]);
    w.empty("a:ext", &[("cx", "0"), ("cy", "0")]);
    w.empty("a:chOff", &[("x", "0"), ("y", "0")]);
    w.empty("a:chExt", &[("cx", "0"), ("cy", "0")]);
    w.close("a:xfrm");
    w.close("p:grpSpPr");
}

/// Writes `p:ph` for a placeholder.
pub(crate) fn placeholder(w: &mut Writer, kind: PlaceholderKind, index: u32, size: Option<&str>) {
    let index = index.to_string();
    let mut attrs = Vec::new();
    if let Some(kind) = placeholder_type(kind) {
        attrs.push(("type", kind));
    }
    if let Some(size) = size {
        attrs.push(("sz", size));
    }
    if index != "0" {
        attrs.push(("idx", index.as_str()));
    }
    w.empty("p:ph", &attrs);
}

/// A placeholder on a master or layout: its frame, how its text sits, the
/// prompt it shows and the text style its level 1 overrides.
struct Prompt<'a> {
    kind: PlaceholderKind,
    index: u32,
    name: &'a str,
    frame: Frame,
    anchor: Option<&'a str>,
    prompt: &'a [&'a str],
    /// `lvl1pPr` overrides: alignment, size in 1/100 pt, no bullet.
    level1: Option<(Option<&'a str>, Option<u32>, bool)>,
}

fn prompt_shape(w: &mut Writer, id: usize, p: &Prompt<'_>) {
    let id = id.to_string();
    w.open("p:sp", &[]);
    w.open("p:nvSpPr", &[]);
    w.empty("p:cNvPr", &[("id", &id), ("name", p.name)]);
    w.open("p:cNvSpPr", &[]);
    w.empty("a:spLocks", &[("noGrp", "1")]);
    w.close("p:cNvSpPr");
    w.open("p:nvPr", &[]);
    let size = match p.kind {
        PlaceholderKind::Date => Some("half"),
        PlaceholderKind::Footer | PlaceholderKind::SlideNumber => Some("quarter"),
        _ => None,
    };
    placeholder(w, p.kind, p.index, size);
    w.close("p:nvPr");
    w.close("p:nvSpPr");
    w.open("p:spPr", &[]);
    xfrm(w, "a:xfrm", &p.frame);
    w.open("a:prstGeom", &[("prst", "rect")]);
    w.empty("a:avLst", &[]);
    w.close("a:prstGeom");
    w.close("p:spPr");
    w.open("p:txBody", &[]);
    let mut body = vec![("vert", "horz"), ("wrap", "square"), ("rtlCol", "0")];
    if let Some(anchor) = p.anchor {
        body.push(("anchor", anchor));
    }
    w.open("a:bodyPr", &body);
    w.empty("a:normAutofit", &[]);
    w.close("a:bodyPr");
    match p.level1 {
        Some((algn, size, no_bullet)) => {
            w.open("a:lstStyle", &[]);
            let mut attrs = Vec::new();
            if no_bullet {
                attrs.push(("marL", "0"));
                attrs.push(("indent", "0"));
            }
            if let Some(algn) = algn {
                attrs.push(("algn", algn));
            }
            w.open("a:lvl1pPr", &attrs);
            if no_bullet {
                w.empty("a:buNone", &[]);
            }
            let size = size.map(|s| s.to_string());
            match &size {
                Some(size) => w.empty("a:defRPr", &[("sz", size)]),
                None => w.empty("a:defRPr", &[]),
            }
            w.close("a:lvl1pPr");
            w.close("a:lstStyle");
        }
        None => w.empty("a:lstStyle", &[]),
    }
    for (level, text) in p.prompt.iter().enumerate() {
        w.open("a:p", &[]);
        if level > 0 {
            let level = level.to_string();
            w.empty("a:pPr", &[("lvl", &level)]);
        }
        if p.kind == PlaceholderKind::SlideNumber {
            w.open(
                "a:fld",
                &[
                    ("id", "{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}"),
                    ("type", "slidenum"),
                ],
            );
            w.empty("a:rPr", &[("lang", "zh-CN"), ("altLang", "en-US")]);
            w.text_element("a:t", &[], text);
            w.close("a:fld");
        } else if !text.is_empty() {
            w.open("a:r", &[]);
            w.empty("a:rPr", &[("lang", "zh-CN"), ("altLang", "en-US")]);
            w.text_element("a:t", &[], text);
            w.close("a:r");
        }
        w.empty("a:endParaRPr", &[("lang", "zh-CN"), ("altLang", "en-US")]);
        w.close("a:p");
    }
    w.close("p:txBody");
    w.close("p:sp");
}

const TITLE_PROMPT: &[&str] = &["单击此处编辑母版标题样式"];
const BODY_PROMPT: &[&str] = &["编辑母版文本样式", "第二级", "第三级", "第四级", "第五级"];
const SUBTITLE_PROMPT: &[&str] = &["单击此处编辑母版副标题样式"];

/// The master's placeholders, at PowerPoint's places scaled to the slide.
fn master_prompts(size: SlideSize) -> Vec<Prompt<'static>> {
    use PlaceholderKind::*;
    let frame = |rect| size.scale_from_default(rect);
    vec![
        Prompt {
            kind: Title,
            index: 0,
            name: "Title Placeholder 1",
            frame: frame((838_200, 365_125, 10_515_600, 1_325_563)),
            anchor: Some("ctr"),
            prompt: TITLE_PROMPT,
            level1: None,
        },
        Prompt {
            kind: Body,
            index: 1,
            name: "Text Placeholder 2",
            frame: frame((838_200, 1_825_625, 10_515_600, 4_351_338)),
            anchor: None,
            prompt: BODY_PROMPT,
            level1: None,
        },
        Prompt {
            kind: Date,
            index: 2,
            name: "Date Placeholder 3",
            frame: frame((838_200, 6_356_350, 2_743_200, 365_125)),
            anchor: Some("ctr"),
            prompt: &[""],
            level1: Some((Some("l"), Some(1200), false)),
        },
        Prompt {
            kind: Footer,
            index: 3,
            name: "Footer Placeholder 4",
            frame: frame((4_038_600, 6_356_350, 4_114_800, 365_125)),
            anchor: Some("ctr"),
            prompt: &[""],
            level1: Some((Some("ctr"), Some(1200), false)),
        },
        Prompt {
            kind: SlideNumber,
            index: 4,
            name: "Slide Number Placeholder 5",
            frame: frame((8_610_600, 6_356_350, 2_743_200, 365_125)),
            anchor: Some("ctr"),
            prompt: &["‹#›"],
            level1: Some((Some("r"), Some(1200), false)),
        },
    ]
}

/// A layout's placeholders: those [`Layout::placeholders`] gives new
/// slides, with the prompts and text styles PowerPoint's layouts have.
fn layout_prompts(layout: Layout, size: SlideSize) -> Vec<Prompt<'static>> {
    use PlaceholderKind::*;
    layout
        .placeholders(size)
        .into_iter()
        .map(
            |PlaceholderTemplate {
                 placeholder, frame, ..
             }| {
                let (name, anchor, prompt, level1): (_, _, &[&str], _) =
                    match (layout, placeholder.kind) {
                        (Layout::Title, CenterTitle) => (
                            "Title 1",
                            Some("b"),
                            TITLE_PROMPT,
                            Some((Some("ctr"), Some(6000), false)),
                        ),
                        (Layout::Title, _) => (
                            "Subtitle 2",
                            None,
                            SUBTITLE_PROMPT,
                            Some((Some("ctr"), Some(2400), true)),
                        ),
                        (Layout::SectionHeader, Title) => (
                            "Title 1",
                            Some("b"),
                            TITLE_PROMPT,
                            Some((None, Some(6000), false)),
                        ),
                        (Layout::SectionHeader, _) => (
                            "Text Placeholder 2",
                            None,
                            &BODY_PROMPT[..1],
                            Some((None, Some(2400), true)),
                        ),
                        (_, Title) => ("Title 1", None, TITLE_PROMPT, None),
                        (Layout::TwoContent, _) => (
                            if placeholder.index == 1 {
                                "Content Placeholder 2"
                            } else {
                                "Content Placeholder 3"
                            },
                            None,
                            BODY_PROMPT,
                            None,
                        ),
                        _ => ("Content Placeholder 2", None, BODY_PROMPT, None),
                    };
                Prompt {
                    kind: placeholder.kind,
                    index: placeholder.index,
                    name,
                    frame,
                    anchor,
                    prompt,
                    level1,
                }
            },
        )
        .collect()
}

/// `p:sldLayout`'s `type` for each layout.
pub(crate) fn layout_type(layout: Layout) -> &'static str {
    match layout {
        Layout::Title => "title",
        Layout::TitleAndContent => "obj",
        Layout::SectionHeader => "secHead",
        Layout::TwoContent => "twoObj",
        Layout::TitleOnly => "titleOnly",
        Layout::Blank => "blank",
    }
}

/// The part name of a layout, from `ppt/`.
pub(crate) fn layout_part(layout: Layout) -> String {
    let n = Layout::ALL.iter().position(|l| *l == layout).unwrap_or(0) + 1;
    format!("slideLayouts/slideLayout{n}.xml")
}

pub(crate) fn slide_layout(layout: Layout, size: SlideSize) -> String {
    let mut w = Writer::new();
    let mut attrs = root_namespaces().to_vec();
    attrs.push(("type", layout_type(layout)));
    attrs.push(("preserve", "1"));
    w.open("p:sldLayout", &attrs);
    w.open("p:cSld", &[("name", layout.name())]);
    tree_start(&mut w);
    for (n, prompt) in layout_prompts(layout, size).iter().enumerate() {
        prompt_shape(&mut w, n + 2, prompt);
    }
    w.close("p:spTree");
    w.close("p:cSld");
    w.open("p:clrMapOvr", &[]);
    w.empty("a:masterClrMapping", &[]);
    w.close("p:clrMapOvr");
    w.close("p:sldLayout");
    w.finish()
}

/// The colour map Office masters use, and the one that dark themes do.
fn color_map(w: &mut Writer, name: &str, dark: bool) {
    let [bg1, tx1, bg2, tx2] = if dark {
        ["dk1", "lt1", "dk2", "lt2"]
    } else {
        ["lt1", "dk1", "lt2", "dk2"]
    };
    w.empty(
        name,
        &[
            ("bg1", bg1),
            ("tx1", tx1),
            ("bg2", bg2),
            ("tx2", tx2),
            ("accent1", "accent1"),
            ("accent2", "accent2"),
            ("accent3", "accent3"),
            ("accent4", "accent4"),
            ("accent5", "accent5"),
            ("accent6", "accent6"),
            ("hlink", "hlink"),
            ("folHlink", "folHlink"),
        ],
    );
}

/// Character defaults: a size in 1/100 pt, the text colour and the theme
/// fonts, major or minor.
fn default_run(w: &mut Writer, size: u32, major: bool) {
    let size = size.to_string();
    w.open("a:defRPr", &[("sz", &size), ("kern", "1200")]);
    w.open("a:solidFill", &[]);
    w.empty("a:schemeClr", &[("val", "tx1")]);
    w.close("a:solidFill");
    let (latin, ea, cs) = if major {
        ("+mj-lt", "+mj-ea", "+mj-cs")
    } else {
        ("+mn-lt", "+mn-ea", "+mn-cs")
    };
    w.empty("a:latin", &[("typeface", latin)]);
    w.empty("a:ea", &[("typeface", ea)]);
    w.empty("a:cs", &[("typeface", cs)]);
    w.close("a:defRPr");
}

/// Paragraph and character defaults for one level of a text style.
struct Level<'a> {
    /// From 0.
    level: usize,
    /// `marL` and `indent`, in EMU.
    margin: i64,
    indent: i64,
    bullet: Option<&'a str>,
    /// In 1/100 pt.
    size: u32,
    /// The theme's major fonts, as titles use, rather than its minor ones.
    major: bool,
    /// The spacing of body text.
    spacing: bool,
}

fn level_props(w: &mut Writer, l: Level<'_>) {
    let name = format!("a:lvl{}pPr", l.level + 1);
    let (margin, indent) = (l.margin.to_string(), l.indent.to_string());
    w.open(
        &name,
        &[
            ("marL", &margin),
            ("indent", &indent),
            ("algn", "l"),
            ("defTabSz", "914400"),
            ("rtl", "0"),
            ("eaLnBrk", "1"),
            ("latinLnBrk", "0"),
            ("hangingPunct", "1"),
        ],
    );
    if l.spacing {
        w.open("a:lnSpc", &[]);
        w.empty("a:spcPct", &[("val", "90000")]);
        w.close("a:lnSpc");
        w.open("a:spcBef", &[]);
        let before = if l.level == 0 { "1000" } else { "500" };
        w.empty("a:spcPts", &[("val", before)]);
        w.close("a:spcBef");
    }
    match l.bullet {
        Some(char) => {
            w.empty(
                "a:buFont",
                &[
                    ("typeface", "Arial"),
                    ("panose", "020B0604020202020204"),
                    ("pitchFamily", "34"),
                    ("charset", "0"),
                ],
            );
            w.empty("a:buChar", &[("char", char)]);
        }
        None => w.empty("a:buNone", &[]),
    }
    default_run(w, l.size, l.major);
    w.close(&name);
}

/// A level of plain text, without bullets: the levels outside
/// placeholders and of notes.
fn plain_level(level: usize, size: u32) -> Level<'static> {
    Level {
        level,
        margin: level as i64 * 457_200,
        indent: 0,
        bullet: None,
        size,
        major: false,
        spacing: false,
    }
}

/// The text styles of the nine levels outside placeholders, used by the
/// master's other text and the presentation's defaults.
fn other_levels(w: &mut Writer) {
    w.open("a:defPPr", &[]);
    w.empty("a:defRPr", &[("lang", "zh-CN")]);
    w.close("a:defPPr");
    for level in 0..9 {
        level_props(w, plain_level(level, 1800));
    }
}

/// The slide master. `background` is the theme's, as `p:bg`, where it has
/// one.
pub(crate) fn slide_master(size: SlideSize, theme: &Theme, background: Option<Writer>) -> String {
    let mut w = Writer::new();
    w.open("p:sldMaster", &root_namespaces());
    w.open("p:cSld", &[]);
    match background {
        Some(background) => w.raw(background),
        None => plain_background(&mut w),
    }
    tree_start(&mut w);
    for (n, prompt) in master_prompts(size).iter().enumerate() {
        prompt_shape(&mut w, n + 2, prompt);
    }
    w.close("p:spTree");
    w.close("p:cSld");
    color_map(&mut w, "p:clrMap", theme.dark);
    w.open("p:sldLayoutIdLst", &[]);
    for n in 1..=Layout::ALL.len() {
        let id = (MASTER_ID + n as u64).to_string();
        let rid = format!("rId{n}");
        w.empty("p:sldLayoutId", &[("id", &id), ("r:id", &rid)]);
    }
    w.close("p:sldLayoutIdLst");
    w.open("p:txStyles", &[]);
    w.open("p:titleStyle", &[]);
    w.open(
        "a:lvl1pPr",
        &[
            ("algn", "l"),
            ("defTabSz", "914400"),
            ("rtl", "0"),
            ("eaLnBrk", "1"),
            ("latinLnBrk", "0"),
            ("hangingPunct", "1"),
        ],
    );
    w.open("a:lnSpc", &[]);
    w.empty("a:spcPct", &[("val", "90000")]);
    w.close("a:lnSpc");
    w.open("a:spcBef", &[]);
    w.empty("a:spcPct", &[("val", "0")]);
    w.close("a:spcBef");
    w.empty("a:buNone", &[]);
    default_run(&mut w, 4400, true);
    w.close("a:lvl1pPr");
    w.close("p:titleStyle");
    w.open("p:bodyStyle", &[]);
    let sizes = [2800, 2400, 2000, 1800, 1800, 1800, 1800, 1800, 1800];
    for (level, size) in sizes.into_iter().enumerate() {
        level_props(
            &mut w,
            Level {
                level,
                margin: 228_600 + level as i64 * 457_200,
                indent: -228_600,
                bullet: Some("•"),
                size,
                major: false,
                spacing: true,
            },
        );
    }
    w.close("p:bodyStyle");
    w.open("p:otherStyle", &[]);
    other_levels(&mut w);
    w.close("p:otherStyle");
    w.close("p:txStyles");
    w.close("p:sldMaster");
    w.finish()
}

/// The presentation's default text style, for `p:defaultTextStyle`.
pub(crate) fn default_text_style(w: &mut Writer) {
    w.open("p:defaultTextStyle", &[]);
    other_levels(w);
    w.close("p:defaultTextStyle");
}

/// The background in the theme's own colour.
fn plain_background(w: &mut Writer) {
    w.open("p:bg", &[]);
    w.open("p:bgRef", &[("idx", "1001")]);
    w.empty("a:schemeClr", &[("val", "bg1")]);
    w.close("p:bgRef");
    w.close("p:bg");
}

/// The same as a part of its own, for reading.
pub(crate) fn default_text_part() -> String {
    let mut w = Writer::new();
    w.open("p:defaultTextStyle", &root_namespaces());
    other_levels(&mut w);
    w.close("p:defaultTextStyle");
    w.finish()
}

pub(crate) fn notes_master() -> String {
    let mut w = Writer::new();
    w.open("p:notesMaster", &root_namespaces());
    w.open("p:cSld", &[]);
    plain_background(&mut w);
    tree_start(&mut w);
    notes_placeholders(&mut w, true, None);
    w.close("p:spTree");
    w.close("p:cSld");
    color_map(&mut w, "p:clrMap", false);
    w.open("p:notesStyle", &[]);
    for level in 0..9 {
        level_props(&mut w, plain_level(level, 1200));
    }
    w.close("p:notesStyle");
    w.close("p:notesMaster");
    w.finish()
}

/// The slide image and the notes body of a notes page. The master gives
/// them frames; a notes slide gives the body its text.
pub(crate) fn notes_placeholders(w: &mut Writer, master: bool, notes: Option<&str>) {
    // The notes page is 7.5 by 10 inches.
    let image = Frame::new(685_800, 1_143_000, 5_486_400, 3_086_100);
    let body = Frame::new(685_800, 4_400_550, 5_486_400, 3_600_450);
    w.open("p:sp", &[]);
    w.open("p:nvSpPr", &[]);
    w.empty(
        "p:cNvPr",
        &[("id", "2"), ("name", "Slide Image Placeholder 1")],
    );
    w.open("p:cNvSpPr", &[]);
    w.empty(
        "a:spLocks",
        &[("noGrp", "1"), ("noRot", "1"), ("noChangeAspect", "1")],
    );
    w.close("p:cNvSpPr");
    w.open("p:nvPr", &[]);
    placeholder(
        w,
        PlaceholderKind::SlideImage,
        if master { 2 } else { 0 },
        None,
    );
    w.close("p:nvPr");
    w.close("p:nvSpPr");
    if master {
        w.open("p:spPr", &[]);
        xfrm(w, "a:xfrm", &image);
        w.open("a:prstGeom", &[("prst", "rect")]);
        w.empty("a:avLst", &[]);
        w.close("a:prstGeom");
        w.empty("a:noFill", &[]);
        w.close("p:spPr");
    } else {
        w.empty("p:spPr", &[]);
    }
    w.close("p:sp");

    w.open("p:sp", &[]);
    w.open("p:nvSpPr", &[]);
    w.empty("p:cNvPr", &[("id", "3"), ("name", "Notes Placeholder 2")]);
    w.open("p:cNvSpPr", &[]);
    w.empty("a:spLocks", &[("noGrp", "1")]);
    w.close("p:cNvSpPr");
    w.open("p:nvPr", &[]);
    placeholder(
        w,
        PlaceholderKind::Body,
        if master { 3 } else { 1 },
        master.then_some("quarter"),
    );
    w.close("p:nvPr");
    w.close("p:nvSpPr");
    if master {
        w.open("p:spPr", &[]);
        xfrm(w, "a:xfrm", &body);
        w.open("a:prstGeom", &[("prst", "rect")]);
        w.empty("a:avLst", &[]);
        w.close("a:prstGeom");
        w.close("p:spPr");
    } else {
        w.empty("p:spPr", &[]);
    }
    w.open("p:txBody", &[]);
    w.empty("a:bodyPr", &[]);
    w.empty("a:lstStyle", &[]);
    let text = notes.unwrap_or("单击此处编辑母版文本样式");
    for line in text.split('\n') {
        w.open("a:p", &[]);
        if !line.is_empty() {
            w.open("a:r", &[]);
            w.empty("a:rPr", &[("lang", "zh-CN"), ("altLang", "en-US")]);
            w.text_element("a:t", &[], line);
            w.close("a:r");
        }
        w.close("a:p");
    }
    w.close("p:txBody");
    w.close("p:sp");
}

/// A theme part: the theme's colours and fonts, and the three entries each
/// style list must have.
pub(crate) fn theme(theme: &Theme, name: &str) -> String {
    let mut w = Writer::new();
    w.open("a:theme", &[("xmlns:a", NS_A), ("name", name)]);
    w.open("a:themeElements", &[]);
    w.open("a:clrScheme", &[("name", name)]);
    for (slot, color) in theme.colors.slots() {
        let element = format!("a:{slot}");
        w.open(&element, &[]);
        // Black and white are the system's, as in Office's own themes.
        match (slot, color.to_hex().as_str()) {
            ("dk1", "000000") => {
                w.empty("a:sysClr", &[("val", "windowText"), ("lastClr", "000000")]);
            }
            ("lt1", "FFFFFF") => {
                w.empty("a:sysClr", &[("val", "window"), ("lastClr", "FFFFFF")]);
            }
            (_, hex) => w.empty("a:srgbClr", &[("val", hex)]),
        }
        w.close(&element);
    }
    w.close("a:clrScheme");
    w.open("a:fontScheme", &[("name", name)]);
    for (element, fonts) in [
        ("a:majorFont", &theme.fonts.heading),
        ("a:minorFont", &theme.fonts.body),
    ] {
        w.open(element, &[]);
        w.empty("a:latin", &[("typeface", &fonts.latin)]);
        w.empty("a:ea", &[("typeface", &fonts.east_asian)]);
        w.empty("a:cs", &[("typeface", "")]);
        if !fonts.east_asian.is_empty() {
            w.empty(
                "a:font",
                &[("script", "Hans"), ("typeface", &fonts.east_asian)],
            );
        }
        w.close(element);
    }
    w.close("a:fontScheme");
    w.open("a:fmtScheme", &[("name", "Office")]);
    let solid = |w: &mut Writer| {
        w.open("a:solidFill", &[]);
        w.empty("a:schemeClr", &[("val", "phClr")]);
        w.close("a:solidFill");
    };
    w.open("a:fillStyleLst", &[]);
    for _ in 0..3 {
        solid(&mut w);
    }
    w.close("a:fillStyleLst");
    w.open("a:lnStyleLst", &[]);
    for width in ["6350", "12700", "19050"] {
        w.open(
            "a:ln",
            &[
                ("w", width),
                ("cap", "flat"),
                ("cmpd", "sng"),
                ("algn", "ctr"),
            ],
        );
        solid(&mut w);
        w.empty("a:prstDash", &[("val", "solid")]);
        w.empty("a:miter", &[("lim", "800000")]);
        w.close("a:ln");
    }
    w.close("a:lnStyleLst");
    w.open("a:effectStyleLst", &[]);
    for _ in 0..3 {
        w.open("a:effectStyle", &[]);
        w.empty("a:effectLst", &[]);
        w.close("a:effectStyle");
    }
    w.close("a:effectStyleLst");
    w.open("a:bgFillStyleLst", &[]);
    for _ in 0..3 {
        solid(&mut w);
    }
    w.close("a:bgFillStyleLst");
    w.close("a:fmtScheme");
    w.close("a:themeElements");
    w.empty("a:objectDefaults", &[]);
    w.empty("a:extraClrSchemeLst", &[]);
    w.close("a:theme");
    w.finish()
}

pub(crate) fn presentation_props() -> String {
    let mut w = Writer::new();
    w.empty("p:presentationPr", &root_namespaces());
    w.finish()
}

pub(crate) fn view_props() -> String {
    let mut w = Writer::new();
    w.open("p:viewPr", &root_namespaces());
    w.open("p:normalViewPr", &[]);
    w.empty("p:restoredLeft", &[("sz", "15620")]);
    w.empty("p:restoredTop", &[("sz", "94660")]);
    w.close("p:normalViewPr");
    w.empty("p:gridSpacing", &[("cx", "72008"), ("cy", "72008")]);
    w.close("p:viewPr");
    w.finish()
}

pub(crate) fn table_styles() -> String {
    let mut w = Writer::new();
    w.empty(
        "a:tblStyleLst",
        &[("xmlns:a", NS_A), ("def", DEFAULT_TABLE_STYLE)],
    );
    w.finish()
}
