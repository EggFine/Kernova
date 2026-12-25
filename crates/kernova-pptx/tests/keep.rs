//! Saving into the file a presentation came from: what Kernova does not
//! show stays, follows the slides and shapes it is about, and goes when
//! they go.
//!
//! `fixtures/rich.txt` is a deck written by hand that has a bit of
//! everything. Each test changes it in one way and looks at the parts.

use kernova_ooxml::xml::{Element, parse};
use kernova_pptx::{Exported, FileKind, export, export_as, export_source, has_macros, import};
use kernova_slides::{
    Advance, Cap, Color, Compound, Dash, Effect, Effects, Fill, Frame, Geometry, Gradient,
    GradientShape, History, Insets, Layout, LineEndKind, Origin, Pattern, PatternFill, PictureFill,
    PictureId, PictureMode, Presentation, Shape, ShapeId, ShapeKind, Share, Side, Slide, SlideId,
    SlideSize, Table, TableCell, TextBody, TextParagraph, TextRun, ThemeColor, ThemeFonts,
    ThemeSlot, Transition, Tx, ZOrder,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

type Parts = BTreeMap<String, Vec<u8>>;

const SLIDE_1: &str = "ppt/slides/slide1.xml";
const SLIDE_2: &str = "ppt/slides/slide2.xml";
const SLIDE_3: &str = "ppt/slides/slide3.xml";
const SLIDE_4: &str = "ppt/slides/slide4.xml";
const SLIDE_5: &str = "ppt/slides/slide5.xml";
const DECK: &str = "ppt/presentation.xml";

/// The parts of the fixture, in its order.
fn sections() -> Vec<(String, Vec<u8>)> {
    let text = include_str!("fixtures/rich.txt").replace("\r\n", "\n");
    let is_hex = |name: &str| {
        [".png", ".xlsx", ".mp4", ".m4a"]
            .iter()
            .any(|end| name.ends_with(end))
    };
    format!("\n{text}")
        .split("\n### ")
        .skip(1)
        .map(|section| {
            let (name, body) = section.split_once('\n').unwrap();
            let body = body.trim_end_matches('\n');
            let bytes = if is_hex(name) {
                (0..body.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&body[i..i + 2], 16).unwrap())
                    .collect()
            } else {
                body.as_bytes().to_vec()
            };
            (name.to_owned(), bytes)
        })
        .collect()
}

fn pack(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn rich() -> Vec<u8> {
    pack(&sections())
}

/// The fixture with some text of a part replaced, or with more parts.
fn rich_with(changes: &[(&str, &str, &str)], more: &[(&str, &str)]) -> Vec<u8> {
    let mut parts = sections();
    for (part, from, to) in changes {
        let (_, bytes) = parts.iter_mut().find(|(name, _)| name == part).unwrap();
        let text = String::from_utf8(std::mem::take(bytes)).unwrap();
        assert!(text.contains(from), "{part} has no {from}");
        *bytes = text.replace(from, to).into_bytes();
    }
    let more = more.iter();
    parts.extend(more.map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec())));
    pack(&parts)
}

fn unpack(bytes: &[u8]) -> Parts {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|index| {
            let mut file = zip.by_index(index).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            (file.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn text(parts: &Parts, part: &str) -> String {
    let bytes = parts.get(part).unwrap_or_else(|| panic!("no {part}"));
    String::from_utf8(bytes.clone()).unwrap()
}

fn xml(parts: &Parts, part: &str) -> Element {
    let bytes = parts.get(part).unwrap_or_else(|| panic!("no {part}"));
    parse(bytes).unwrap()
}

/// Every element named `name`, at any depth.
fn all<'a>(root: &'a Element, name: &str) -> Vec<&'a Element> {
    let mut found = Vec::new();
    if root.is(name) {
        found.push(root);
    }
    for child in root.elements() {
        found.extend(all(child, name));
    }
    found
}

fn attrs(root: &Element, name: &str, attribute: &str) -> Vec<String> {
    all(root, name)
        .into_iter()
        .filter_map(|elem| elem.attr(attribute).map(str::to_owned))
        .collect()
}

/// Id, type and target of a part's relationships, the type without its
/// path.
fn rels(parts: &Parts, part: &str) -> Vec<(String, String, String)> {
    let (dir, file) = part.rsplit_once('/').unwrap();
    let name = format!("{dir}/_rels/{file}.rels");
    if !parts.contains_key(&name) {
        return Vec::new();
    }
    let get = |rel: &Element, name: &str| rel.attr(name).unwrap().to_owned();
    xml(parts, &name)
        .elements()
        .map(|rel| {
            let kind = get(rel, "Type").rsplit('/').next().unwrap().to_owned();
            (get(rel, "Id"), kind, get(rel, "Target"))
        })
        .collect()
}

fn target(parts: &Parts, part: &str, kind: &str) -> Option<String> {
    let found = rels(parts, part).into_iter().find(|(_, k, _)| k == kind)?.2;
    let dir = part.rsplit_once('/').unwrap().0;
    Some(match found.strip_prefix("../") {
        Some(rest) => format!("{}/{rest}", dir.rsplit_once('/').unwrap().0),
        None => format!("{dir}/{found}"),
    })
}

/// The slides in their order, by part.
fn slides(parts: &Parts) -> Vec<String> {
    let known = rels(parts, DECK);
    attrs(&xml(parts, DECK), "p:sldId", "r:id")
        .iter()
        .map(|id| format!("ppt/{}", known.iter().find(|rel| rel.0 == *id).unwrap().2))
        .collect()
}

struct Deck {
    source: Vec<u8>,
    pres: Presentation,
    history: History,
}

impl Deck {
    fn open(source: Vec<u8>) -> Self {
        let pres = import(&source).unwrap().presentation;
        Deck {
            source,
            pres,
            history: History::default(),
        }
    }

    fn rich() -> Self {
        Deck::open(rich())
    }

    fn edit(&mut self, f: impl FnOnce(&mut Tx<'_>)) {
        let edit = self.pres.edit(Origin::User, |tx| {
            f(tx);
            Ok(())
        });
        self.history.record(edit.unwrap().1);
    }

    fn slide(&self, index: usize) -> &Slide {
        &self.pres.slides()[index]
    }

    fn id(&self, index: usize) -> SlideId {
        self.slide(index).id
    }

    /// The shape with a name on a slide.
    fn shape(&self, slide: usize, name: &str) -> &Shape {
        let shapes = &self.slide(slide).shapes;
        shapes
            .iter()
            .find(|shape| shape.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
    }

    fn save(&self) -> Parts {
        unpack(&self.bytes())
    }

    fn bytes(&self) -> Vec<u8> {
        let file = export_as(&self.pres, FileKind::Presentation).unwrap();
        assert_eq!(file.look_lost, None);
        file.bytes
    }

    /// The names of the parts that are not what they were.
    fn changed(&self) -> BTreeSet<String> {
        let (before, after) = (unpack(&self.source), self.save());
        before
            .keys()
            .chain(after.keys())
            .filter(|name| before.get(*name) != after.get(*name))
            .cloned()
            .collect()
    }

    fn undo_all(&mut self) {
        while self.history.undo(&mut self.pres).unwrap().is_some() {}
    }
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn plain(text: &str) -> TextParagraph {
    TextParagraph::plain(text)
}

fn table(shape: &Shape) -> Table {
    match &shape.kind {
        ShapeKind::Table(table) => table.clone(),
        _ => panic!("no table"),
    }
}

/// A line that says what each animation is for: the shape, and the
/// paragraph if it is for one, with a bar between clicks.
fn animated(slide: &Element) -> String {
    let main = all(slide, "p:cTn")
        .into_iter()
        .find(|node| node.attr("nodeType") == Some("mainSeq"));
    let Some(clicks) = main.and_then(|main| main.child("p:childTnLst")) else {
        return String::new();
    };
    let clicks: Vec<String> = clicks
        .elements()
        .map(|click| {
            let targets: Vec<String> = all(click, "p:spTgt")
                .into_iter()
                .map(|target| {
                    let shape = target.attr("spid").unwrap();
                    match all(target, "p:pRg").first() {
                        Some(range) => {
                            assert_eq!(range.attr("st"), range.attr("end"));
                            format!("{shape}:{}", range.attr("st").unwrap())
                        }
                        None => shape.to_owned(),
                    }
                })
                .collect();
            targets.join(" ")
        })
        .collect();
    // Every node has a number of its own.
    let ids = attrs(slide, "p:cTn", "id");
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
    clicks.join(" | ")
}

// ----- Nothing, and little ---------------------------------------------------

#[test]
fn an_untouched_file_is_the_same_file() {
    let mut deck = Deck::rich();
    assert_eq!(deck.bytes(), deck.source);
    let source = export_source(&deck.pres).unwrap().unwrap();
    assert_eq!(source.bytes, deck.source);
    assert!(!source.signature_removed);

    let title = deck.shape(1, "标题 1").id;
    let first = deck.id(0);
    deck.edit(|tx| tx.set_text(title, "别的").unwrap());
    deck.edit(|tx| tx.delete_slide(first).unwrap());
    assert_ne!(deck.bytes(), deck.source);
    deck.undo_all();
    assert_eq!(deck.bytes(), deck.source);
}

#[test]
fn what_the_file_holds_is_told() {
    let kept = import(&rich()).unwrap().kept.join("，");
    for what in [
        "图表 1 个",
        "SmartArt 图形 1 个",
        "嵌入的对象 1 个",
        "公式 1 个",
        "音频和视频 2 个",
        "动画（2 张幻灯片）",
        "切换效果（1 张幻灯片）",
        "批注 2 条",
        "节 2 个",
        "自定义放映 2 个",
    ] {
        assert!(kept.contains(what), "{what}: {kept}");
    }
}

#[test]
fn an_edit_changes_what_it_is_about() {
    let mut deck = Deck::rich();
    let shape = deck.shape(3, "山 17").id;
    deck.edit(|tx| {
        tx.set_frame(
            shape,
            Frame::new(6_600_000, 1_600_000, 2_500_000, 2_000_000),
        )
        .unwrap()
    });
    assert_eq!(deck.changed(), set(&[SLIDE_4]));
    let (before, after) = (unpack(&deck.source), deck.save());
    assert_eq!(
        text(&after, SLIDE_4),
        text(&before, SLIDE_4).replace(
            "<a:off x=\"6500000\" y=\"1500000\"/><a:ext cx=\"2500000\"",
            "<a:off x=\"6600000\" y=\"1600000\"/><a:ext cx=\"2500000\"",
        )
    );

    // Its own geometry, its pattern and its shadow stay when its text and
    // its line change.
    deck.edit(|tx| {
        tx.set_text(shape, "山").unwrap();
        tx.update_shape(shape, |shape| {
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                geometry.outline.as_mut().unwrap().width = 50_000;
            }
        })
        .unwrap();
    });
    let slide = text(&deck.save(), SLIDE_4);
    for kept in [
        "<a:custGeom>",
        "<a:pattFill prst=\"wave\">",
        "<a:ln w=\"50000\" cap=\"rnd\"><a:solidFill><a:schemeClr val=\"accent1\"/>",
        "<a:outerShdw blurRad=\"50800\"",
        "a16:creationId",
    ] {
        assert!(slide.contains(kept), "{kept}");
    }
}

#[test]
fn letters_keep_the_run_they_are_in() {
    let mut deck = Deck::rich();
    let body = deck.shape(1, "内容 2").clone();
    let mut paragraphs = body.text().unwrap().paragraphs.clone();
    assert_eq!(paragraphs[2].text(), "第二条发光的字");
    // `发光` becomes `发出光`, as it looks.
    paragraphs[2].runs[1].text = "发出光".into();
    deck.edit(|tx| tx.set_paragraphs(body.id, paragraphs).unwrap());
    assert_eq!(deck.changed(), set(&[SLIDE_2]));
    let slide = text(&deck.save(), SLIDE_2);
    assert!(slide.contains(
        "<a:schemeClr val=\"accent3\"/></a:solidFill><a:effectLst><a:glow rad=\"63500\"><a:srgbClr val=\"FFFF00\"/></a:glow></a:effectLst></a:rPr><a:t>发出光</a:t>"
    ));
    assert!(slide.contains("<a:rPr lang=\"zh-CN\" b=\"1\"/><a:t>第二条</a:t>"));

    // A link to another slide goes with its letters, and does not grow.
    let links = deck.shape(3, "链接 18").clone();
    let mut paragraphs = links.text().unwrap().paragraphs.clone();
    let old = paragraphs[0].text();
    assert_eq!(old, "回到封面，或者看网页");
    let runs = &mut paragraphs[0].runs;
    let at = runs
        .iter()
        .position(|run| run.text.contains("封面"))
        .unwrap();
    runs[at].text = runs[at].text.replace("封面", "封面页");
    deck.edit(|tx| tx.set_paragraphs(links.id, paragraphs).unwrap());
    let slide = xml(&deck.save(), SLIDE_4);
    let linked: Vec<String> = all(&slide, "a:r")
        .into_iter()
        .filter(|run| !all(run, "a:hlinkClick").is_empty())
        .map(|run| run.child("a:t").unwrap().text())
        .collect();
    assert_eq!(linked, ["封面", "网页"]);
}

#[test]
fn new_shapes_go_in_front() {
    let mut deck = Deck::rich();
    let slide = deck.id(3);
    deck.edit(|tx| {
        let frame = Frame::new(0, 0, 900_000, 900_000);
        tx.add_geometry(slide, "ellipse", frame).unwrap();
        tx.add_text_box(slide, frame, "新的").unwrap();
    });
    assert_eq!(deck.changed(), set(&[SLIDE_4]));
    let bytes = deck.bytes();
    let whole = "[方块 方块 [小块 小块] 藏起来的] 连接线 山 链接 下一张 Shape TextBox";
    assert_eq!(names(tree(&xml(&unpack(&bytes), SLIDE_4))), whole);
    let read = Deck::open(bytes);
    let color = |deck: &Deck| match &deck.slide(3).shapes.iter().nth_back(1).unwrap().kind {
        ShapeKind::Geometry(ellipse) => ellipse.fill.color().unwrap().to_hex(),
        _ => panic!("no ellipse"),
    };
    assert_eq!(color(&read), color(&deck));
}

// ----- Animations and transitions ---------------------------------------------

#[test]
fn animations_follow_paragraphs() {
    let mut deck = Deck::rich();
    let body = deck.shape(1, "内容 2").clone();
    let paragraphs = body.text().unwrap().paragraphs.clone();
    assert_eq!(
        animated(&xml(&unpack(&deck.source), SLIDE_2)),
        "3:0 3:1 | 3:2 | 3:3"
    );
    let mut animated_with = |change: &dyn Fn(&mut Vec<TextParagraph>)| {
        let mut paragraphs = paragraphs.clone();
        change(&mut paragraphs);
        deck.edit(|tx| tx.set_paragraphs(body.id, paragraphs).unwrap());
        let slide = xml(&deck.save(), SLIDE_2);
        deck.undo_all();
        animated(&slide)
    };
    // The second one goes: the others move up.
    assert_eq!(animated_with(&|p| drop(p.remove(2))), "3:0 3:1 | 3:2");
    assert_eq!(animated_with(&|p| drop(p.remove(0))), "3:0 | 3:1 | 3:2");
    assert_eq!(animated_with(&|p| p.truncate(1)), "3:0");
    assert_eq!(animated_with(&|p| p.swap(2, 3)), "3:0 3:1 | 3:2 | 3:3");
    // New ones come in as the one before them does.
    assert_eq!(
        animated_with(&|p| p.push(TextParagraph {
            runs: vec![TextRun::new("第四条")],
            ..p[3].clone()
        })),
        "3:0 3:1 | 3:2 | 3:3 | 3:4"
    );
    assert_eq!(
        animated_with(&|p| p.insert(
            2,
            TextParagraph {
                runs: vec![TextRun::new("还在第一条下面")],
                ..p[1].clone()
            }
        )),
        "3:0 3:1 3:2 | 3:3 | 3:4"
    );
}

#[test]
fn animations_go_with_their_shapes() {
    let mut deck = Deck::rich();
    let chart = deck.shape(2, "图表 3").id;
    deck.edit(|tx| tx.remove_shape(chart).unwrap());
    let slide = xml(&deck.save(), SLIDE_3);
    assert_eq!(animated(&slide), "5");
    assert!(all(&slide, "p:bldGraphic").is_empty());
    assert_eq!(all(&slide, "p:bldDgm").len(), 1);
    // The transition for newer programs, and the one for older ones.
    assert_eq!(all(&slide, "p14:prism").len(), 1);
    assert_eq!(all(&slide, "p:fade").len(), 1);

    // Nothing starts without the button.
    let button = deck.shape(2, "按钮 6").id;
    deck.edit(|tx| tx.remove_shape(button).unwrap());
    let slide = xml(&deck.save(), SLIDE_3);
    assert!(!attrs(&slide, "p:cTn", "nodeType").contains(&"interactiveSeq".to_owned()));

    // And without anything to animate there is no timeline.
    let diagram = deck.shape(2, "图示 4").id;
    deck.edit(|tx| tx.remove_shape(diagram).unwrap());
    let slide = xml(&deck.save(), SLIDE_3);
    assert!(all(&slide, "p:timing").is_empty());
    assert_eq!(all(&slide, "p14:prism").len(), 1);
}

// ----- What is not a shape of Kernova's -----------------------------------------

#[test]
fn charts_can_be_moved_and_go_with_what_is_theirs() {
    let mut deck = Deck::rich();
    let chart = deck.shape(2, "图表 3").clone();
    let frame = Frame::new(100_000, 1_600_000, 4_000_000, 4_000_000);
    deck.edit(|tx| tx.set_frame(chart.id, frame).unwrap());
    assert_eq!(deck.changed(), set(&[SLIDE_3]));
    let slide = xml(&deck.save(), SLIDE_3);
    let charts = all(&slide, "c:chart");
    assert_eq!(charts.len(), 1);
    assert!(text(&deck.save(), SLIDE_3).contains(
        "<p:xfrm><a:off x=\"100000\" y=\"1600000\"/><a:ext cx=\"4000000\" cy=\"4000000\"/></p:xfrm>"
    ));

    deck.edit(|tx| tx.remove_shape(chart.id).unwrap());
    let parts = deck.save();
    assert!(!parts.contains_key("ppt/charts/chart1.xml"));
    assert!(!parts.contains_key("ppt/charts/_rels/chart1.xml.rels"));
    assert!(!parts.contains_key("ppt/embeddings/sheet2.xlsx"));
    assert!(parts.contains_key("ppt/embeddings/sheet1.xlsx"));
    assert!(!text(&parts, "[Content_Types].xml").contains("chart1.xml"));
}

#[test]
fn copies_have_their_own_chart_diagram_and_object() {
    let mut deck = Deck::rich();
    let slide = deck.id(2);
    for name in ["图表 3", "图示 4", "对象 5"] {
        let mut copy = deck.shape(2, name).clone();
        copy.name.push_str("的副本");
        copy.frame.x += 300_000;
        deck.edit(|tx| {
            tx.add_shape(slide, copy).unwrap();
        });
    }
    let parts = deck.save();
    let root = xml(&parts, SLIDE_3);
    let known = rels(&parts, SLIDE_3);
    let of = |id: &str| &known.iter().find(|rel| rel.0 == id).unwrap().2;
    let ids = attrs(&root, "p:cNvPr", "id");
    // An object's picture has none of its own.
    let own: Vec<&String> = ids.iter().filter(|id| *id != "0").collect();
    assert_eq!(own.iter().collect::<BTreeSet<_>>().len(), own.len());

    let charts = attrs(&root, "c:chart", "r:id");
    assert_eq!(charts.len(), 2);
    assert_eq!(of(&charts[0]), "../charts/chart1.xml");
    assert_eq!(of(&charts[1]), "../charts/chart2.xml");
    let book = |chart: &str| target(&parts, chart, "package").unwrap();
    let (first, second) = (book("ppt/charts/chart1.xml"), book("ppt/charts/chart2.xml"));
    assert_ne!(first, second);
    assert_eq!(parts[&first], parts[&second]);

    let data = attrs(&root, "dgm:relIds", "r:dm");
    let copy = of(&data[1]).replace("..", "ppt");
    assert_ne!(of(&data[0]), of(&data[1]));
    let drawing = attrs(&xml(&parts, &copy), "dsp:dataModelExt", "relId");
    let drawing = of(&drawing[0]);
    assert_ne!(drawing, "../diagrams/drawing1.xml");
    assert!(parts.contains_key(&drawing.replace("..", "ppt")));

    let objects = attrs(&root, "p:oleObj", "r:id");
    assert_eq!(objects.len(), 3);
    assert_ne!(of(&objects[0]), of(&objects[2]));
    // The picture is the same, and there once.
    let pictures = parts
        .keys()
        .filter(|name| name.starts_with("ppt/media/image"));
    assert_eq!(pictures.count(), 2);
}

#[test]
fn old_drawings_of_objects_are_copied_with_them() {
    // As PowerPoint 2007 wrote it: no picture but in the old drawing.
    let source = sections();
    let slide = source.iter().find(|(name, _)| name == SLIDE_3).unwrap();
    let markup = String::from_utf8(slide.1.clone()).unwrap();
    let start = markup.find("<mc:AlternateContent").unwrap();
    let end = start + markup[start..].find("</mc:AlternateContent>").unwrap() + 23 - 1;
    let object = "<p:oleObj spid=\"_x0000_s1026\" name=\"工作表\" r:id=\"rId8\" imgW=\"3000000\" imgH=\"1500000\" progId=\"Excel.Sheet.12\"><p:embed/></p:oleObj>";
    let mut deck = Deck::open(rich_with(&[(SLIDE_3, &markup[start..end], object)], &[]));
    let copy = deck.shape(2, "对象 5").clone();
    let (here, there) = (deck.id(2), deck.id(4));
    deck.edit(|tx| {
        tx.add_shape(here, copy.clone()).unwrap();
        tx.add_shape(there, copy).unwrap();
    });
    let parts = deck.save();
    let old = |part: &str| attrs(&xml(&parts, part), "p:oleObj", "spid");
    assert_eq!(old(SLIDE_3), ["_x0000_s1026", "_x0000_s1028"]);
    assert_eq!(old(SLIDE_5), ["_x0000_s2049"]);
    let drawing = xml(&parts, "ppt/drawings/vmlDrawing1.vml");
    assert_eq!(attrs(&drawing, "v:shape", "id").len(), 3);
    let new = target(&parts, SLIDE_5, "vmlDrawing").unwrap();
    let drawing = xml(&parts, &new);
    assert_eq!(attrs(&drawing, "o:idmap", "data"), ["2"]);
    assert_eq!(attrs(&drawing, "v:shape", "id"), ["_x0000_s2049"]);
    assert_eq!(attrs(&drawing, "v:shapetype", "id"), ["_x0000_t75"]);
    assert_eq!(
        target(&parts, &new, "image").unwrap(),
        "ppt/media/image2.png"
    );
}

#[test]
fn a_formula_moves_for_new_and_old_programs() {
    let mut deck = Deck::rich();
    let formula = deck.shape(3, "公式 20").clone();
    let mut frame = formula.frame;
    frame.x += 1_000_000;
    deck.edit(|tx| tx.set_frame(formula.id, frame).unwrap());
    let slide = xml(&deck.save(), SLIDE_4);
    let alternatives = all(&slide, "mc:AlternateContent");
    let places = attrs(alternatives[0], "a:off", "x");
    assert_eq!(places, ["7500000", "7500000"]);
    assert_eq!(all(&slide, "a14:m").len(), 1);

    let hidden: Vec<String> = attrs(&slide, "p:cNvPr", "hidden");
    assert_eq!(hidden, ["1"]);
}

// ----- Groups -------------------------------------------------------------------

/// The names in a shape tree, groups in brackets.
fn names(elem: &Element) -> String {
    let mut names = Vec::new();
    for child in elem.elements() {
        let nv = child.elements().next();
        let name = nv
            .and_then(|nv| nv.child("p:cNvPr"))
            .and_then(|props| props.attr("name"));
        if child.is("p:grpSp") {
            names.push(format!("[{}]", self::names(child)));
        } else if let Some(name) = name {
            names.push(name.split(' ').next().unwrap().to_owned());
        }
    }
    names.join(" ")
}

fn tree(slide: &Element) -> &Element {
    slide.child("p:cSld").unwrap().child("p:spTree").unwrap()
}

#[test]
fn groups_hold_together() {
    let mut deck = Deck::rich();
    let whole = "[方块 方块 [小块 小块] 藏起来的] 连接线 山 链接 下一张";
    assert_eq!(names(tree(&xml(&unpack(&deck.source), SLIDE_4))), whole);
    let small = deck.shape(3, "小块 13").clone();
    let mut frame = small.frame;
    (frame.x, frame.y) = (frame.x - 2_000_000, frame.y + 3_000_000);
    deck.edit(|tx| tx.set_frame(small.id, frame).unwrap());
    let bytes = deck.bytes();
    let slide = xml(&unpack(&bytes), SLIDE_4);
    assert_eq!(names(tree(&slide)), whole);
    // It is where it was put, and the others are where they were.
    let read = Deck::open(bytes);
    let near = |a: Frame, b: Frame| {
        assert!(
            (a.x - b.x).abs() < 9 && (a.y - b.y).abs() < 9,
            "{a:?} {b:?}"
        );
        assert!(
            (a.width - b.width).abs() < 9 && a.rotation == b.rotation,
            "{a:?} {b:?}"
        );
    };
    for shape in &deck.slide(3).shapes {
        near(shape.frame, read.shape(3, &shape.name).frame);
    }
    // The group is as large as what is in it again.
    let group = all(&slide, "p:grpSpPr")[1].child("a:xfrm").unwrap();
    let height: i64 = group
        .child("a:ext")
        .unwrap()
        .attr("cy")
        .unwrap()
        .parse()
        .unwrap();
    assert!(height > 2_000_000);

    // In front of everything it is not in its group any more, and the group
    // of one that is left stays one.
    deck.edit(|tx| tx.reorder_shape(small.id, ZOrder::Front).unwrap());
    let slide = xml(&deck.save(), SLIDE_4);
    assert_eq!(
        names(tree(&slide)),
        "[方块 方块 [小块] 藏起来的] 连接线 山 链接 下一张 小块"
    );

    // One that was filled as its group is keeps the fill.
    deck.undo_all();
    let first = deck.shape(3, "方块 10").clone();
    deck.edit(|tx| tx.reorder_shape(first.id, ZOrder::Front).unwrap());
    let slide = xml(&deck.save(), SLIDE_4);
    let last = tree(&slide).elements().last().unwrap();
    assert_eq!(attrs(last, "p:cNvPr", "name"), ["方块 10"]);
    assert_eq!(all(last, "a:gradFill").len(), 1);
    assert!(all(last, "a:grpFill").is_empty());
    // The line between the two still holds on to both.
    assert_eq!(attrs(&slide, "a:stCxn", "id"), ["11"]);
    deck.edit(|tx| tx.remove_shape(first.id).unwrap());
    let slide = xml(&deck.save(), SLIDE_4);
    assert!(all(&slide, "a:stCxn").is_empty());
    assert_eq!(attrs(&slide, "a:endCxn", "id"), ["12"]);
}

// ----- Slides -------------------------------------------------------------------

fn sections_of(parts: &Parts) -> Vec<Vec<String>> {
    all(&xml(parts, DECK), "p14:section")
        .into_iter()
        .map(|section| attrs(section, "p14:sldId", "id"))
        .collect()
}

#[test]
fn a_deleted_slide_is_gone_everywhere() {
    let mut deck = Deck::rich();
    let (second, fourth) = (deck.id(1), deck.id(3));
    deck.edit(|tx| {
        tx.delete_slide(second).unwrap();
        tx.delete_slide(fourth).unwrap();
    });
    let parts = deck.save();
    assert_eq!(
        slides(&parts),
        [SLIDE_1, SLIDE_3, SLIDE_5, "ppt/slides/slide6.xml"]
    );
    for gone in [
        SLIDE_2,
        SLIDE_4,
        "ppt/comments/comment1.xml",
        "ppt/tags/tag2.xml",
    ] {
        assert!(!parts.contains_key(gone), "{gone}");
        assert!(!text(&parts, "[Content_Types].xml").contains(gone));
    }
    assert_eq!(
        sections_of(&parts),
        [vec!["256", "260"], vec!["261", "262"]]
    );
    // A show without slides is none, and the deck does not start with it.
    let root = xml(&parts, DECK);
    assert_eq!(attrs(&root, "p:custShow", "name"), ["简短版"]);
    let props = xml(&parts, "ppt/presProps.xml");
    assert!(all(&props, "p:custShow").is_empty());
    assert_eq!(all(&props, "p:sldAll").len(), 1);
    assert_eq!(all(&props, "p:penClr").len(), 1);
    // The outline does not name them, nor does a diagram that led to one.
    assert!(rels(&parts, "ppt/viewProps.xml").is_empty());
    assert!(all(&xml(&parts, "ppt/viewProps.xml"), "p:sld").is_empty());
    assert!(!text(&parts, "ppt/diagrams/data1.xml").contains("hlinkClick"));
    // What showed it small shows a picture.
    let last = xml(&parts, "ppt/slides/slide6.xml");
    assert!(all(&last, "pslz:sldZm").is_empty());
    assert!(all(&last, "mc:AlternateContent").is_empty());
    assert_eq!(names(tree(&last)), "标题 幻灯片缩放");
    let app = xml(&parts, "docProps/app.xml");
    let titles: Vec<String> = all(&app, "vt:lpstr")
        .into_iter()
        .map(Element::text)
        .collect();
    assert_eq!(
        titles[3..],
        [
            "青山",
            "落日",
            "山里的春天",
            "图表和图示",
            "表格和影片",
            "先不放",
            "简短版"
        ]
    );
    assert!(text(&parts, "docProps/app.xml").contains("<Slides>4</Slides>"));
}

#[test]
fn links_to_a_deleted_slide_go() {
    let mut deck = Deck::rich();
    let first = deck.id(0);
    deck.edit(|tx| tx.delete_slide(first).unwrap());
    let parts = deck.save();
    let slide = xml(&parts, SLIDE_4);
    // The one to the web and the one to the next slide stay.
    assert_eq!(attrs(&slide, "a:hlinkClick", "r:id"), ["rId3", ""]);
    assert!(!rels(&parts, SLIDE_4).iter().any(|rel| rel.1 == "slide"));
    assert!(!parts.contains_key("ppt/notesSlides/notesSlide1.xml"));
    assert!(!parts.contains_key("docProps/thumbnail.png"));
}

#[test]
fn moved_slides_are_in_the_section_they_are_moved_to() {
    let mut deck = Deck::rich();
    let last = deck.id(5);
    deck.edit(|tx| tx.move_slide(last, 1).unwrap());
    let parts = deck.save();
    assert_eq!(slides(&parts)[1], "ppt/slides/slide6.xml");
    assert_eq!(
        sections_of(&parts),
        [vec!["256", "262", "257", "260"], vec!["258", "261"]]
    );
    assert_eq!(deck.changed(), set(&[DECK, "docProps/app.xml"]));
}

#[test]
fn a_copy_of_a_slide_has_everything_but_comments() {
    let mut deck = Deck::rich();
    let (first, second, third) = (deck.id(0), deck.id(1), deck.id(2));
    deck.edit(|tx| {
        tx.duplicate_slide(first).unwrap();
        tx.duplicate_slide(second).unwrap();
        tx.duplicate_slide(third).unwrap();
    });
    let parts = deck.save();
    let order = slides(&parts);
    assert_eq!(order.len(), 9);
    assert_eq!(
        (order[0].as_str(), order[2].as_str(), order[4].as_str()),
        (SLIDE_1, SLIDE_2, SLIDE_3)
    );
    // Notes of its own, about it.
    let notes = target(&parts, &order[1], "notesSlide").unwrap();
    assert_ne!(notes, "ppt/notesSlides/notesSlide1.xml");
    assert_eq!(target(&parts, &notes, "slide").unwrap(), order[1]);
    assert_eq!(
        target(&parts, &order[1], "slideLayout").unwrap(),
        "ppt/slideLayouts/slideLayout1.xml"
    );
    assert!(target(&parts, &order[3], "comments").is_none());
    assert_eq!(animated(&xml(&parts, &order[3])), "3:0 3:1 | 3:2 | 3:3");
    assert_ne!(
        target(&parts, &order[5], "chart"),
        target(&parts, SLIDE_3, "chart")
    );
    assert!(text(&parts, &order[5]).contains("p14:prism"));
    // It is another slide, so it has no mark of when this one was made.
    assert!(text(&parts, SLIDE_3).contains("p14:creationId"));
    assert!(!text(&parts, &order[5]).contains("p14:creationId"));
    let ids = &sections_of(&parts)[0];
    assert_eq!(ids.len(), 6);
    let ids: Vec<u32> = ids.iter().map(|id| id.parse().unwrap()).collect();
    assert!(ids[1] > 262 && ids[0] == 256);
    // The other slides stay as they were.
    assert_eq!(parts[SLIDE_3], unpack(&deck.source)[SLIDE_3]);
}

#[test]
fn new_slides_look_like_the_deck() {
    let mut deck = Deck::rich();
    deck.edit(|tx| {
        tx.add_slide(2, Layout::TitleAndContent).unwrap();
        tx.add_slide(3, Layout::SectionHeader).unwrap();
        // After one of the other master.
        tx.add_slide(6, Layout::TitleOnly).unwrap();
        tx.add_slide(7, Layout::Blank).unwrap();
    });
    let parts = deck.save();
    let order = slides(&parts);
    let layout = |slide: usize| target(&parts, &order[slide], "slideLayout").unwrap();
    assert_eq!(layout(2), "ppt/slideLayouts/slideLayout2.xml");
    // The layout calls the content 13.
    let slide = xml(&parts, &order[2]);
    assert_eq!(attrs(&slide, "p:ph", "idx"), ["13"]);
    // The file has no layout for the start of a section: it gets one.
    let new = layout(3);
    assert_eq!(xml(&parts, &new).attr("type"), Some("secHead"));
    assert_eq!(
        target(&parts, &new, "slideMaster").unwrap(),
        "ppt/slideMasters/slideMaster1.xml"
    );
    let master = xml(&parts, "ppt/slideMasters/slideMaster1.xml");
    let ids = attrs(&master, "p:sldLayoutId", "id");
    assert_eq!(
        ids,
        ["2147483649", "2147483650", "2147483651", "2147483662"]
    );
    assert_eq!(layout(6), "ppt/slideLayouts/slideLayout4.xml");
    assert_eq!(
        target(&parts, &layout(7), "slideMaster").unwrap(),
        "ppt/slideMasters/slideMaster2.xml"
    );
    assert_eq!(
        sections_of(&parts),
        [
            vec!["256", "257", "263", "264", "260"],
            vec!["258", "265", "266", "261", "262"]
        ]
    );
}

#[test]
fn another_layout_is_the_file_s_own() {
    let mut deck = Deck::rich();
    let third = deck.id(4);
    deck.edit(|tx| tx.apply_layout(third, Layout::TitleOnly).unwrap());
    let parts = deck.save();
    // Its master has none of the kind, and does not take another one's.
    let layout = target(&parts, SLIDE_5, "slideLayout").unwrap();
    assert_eq!(xml(&parts, &layout).attr("type"), Some("titleOnly"));
    assert_eq!(
        target(&parts, &layout, "slideMaster").unwrap(),
        "ppt/slideMasters/slideMaster1.xml"
    );
    assert_eq!(
        rels(&parts, SLIDE_5)
            .iter()
            .filter(|rel| rel.1 == "slideLayout")
            .count(),
        1
    );
}

#[test]
fn hidden_slides_notes_and_backgrounds() {
    let mut deck = Deck::rich();
    let ids: Vec<SlideId> = deck.pres.slides().iter().map(|slide| slide.id).collect();
    assert_eq!(deck.slide(0).notes, "先问好，再介绍。\n讲三分钟。");
    deck.edit(|tx| {
        tx.set_hidden(ids[1], true).unwrap();
        tx.set_hidden(ids[5], false).unwrap();
        tx.set_notes(ids[0], "先问好，再慢慢介绍。\n讲三分钟。\n谢谢。")
            .unwrap();
        tx.set_notes(ids[2], "看图").unwrap();
        tx.set_background(ids[5], None).unwrap();
        tx.set_background(ids[4], Some(Fill::Solid(Color::rgb(1, 2, 3))))
            .unwrap();
    });
    let parts = deck.save();
    assert_eq!(xml(&parts, SLIDE_2).attr("show"), Some("0"));
    assert_eq!(xml(&parts, "ppt/slides/slide6.xml").attr("show"), None);
    let notes = text(&parts, "ppt/notesSlides/notesSlide1.xml");
    assert!(notes.contains("<a:rPr lang=\"zh-CN\" b=\"1\"/><a:t>先问好</a:t>"));
    assert!(notes.contains("<a:t>，再慢慢介绍。</a:t>"));
    assert!(notes.contains("<a:t>谢谢。</a:t>"));
    let new = target(&parts, SLIDE_3, "notesSlide").unwrap();
    assert_eq!(
        target(&parts, &new, "notesMaster").unwrap(),
        "ppt/notesMasters/notesMaster1.xml"
    );
    // The picture that was behind it is still the logo.
    assert!(
        !rels(&parts, "ppt/slides/slide6.xml")
            .iter()
            .any(|rel| rel.2.ends_with("image1.png"))
    );
    assert!(parts.contains_key("ppt/media/image1.png"));
    assert!(
        text(&parts, SLIDE_5).contains("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"010203\"/>")
    );
    let read = import(&deck.bytes()).unwrap().presentation;
    assert_eq!(read.slides()[0].notes, deck.slide(0).notes);
    assert_eq!(read.slides()[2].notes, "看图");
}

/// The transition of a slide as it is written, from its `p:clrMapOvr` to
/// what follows.
fn transition_of(parts: &Parts, part: &str) -> String {
    let slide = text(parts, part);
    let from = slide.find("</p:clrMapOvr>").unwrap() + "</p:clrMapOvr>".len();
    let rest = &slide[from..];
    let to = rest.find("<p:timing").or(rest.find("</p:sld>")).unwrap();
    rest[..to].to_owned()
}

#[test]
fn transitions_change_only_where_they_were_changed() {
    let mut deck = Deck::rich();
    let ids: Vec<SlideId> = deck.pres.slides().iter().map(|slide| slide.id).collect();
    let push = deck.slide(0).transition.unwrap();
    assert_eq!(push.effect, Effect::Push { from: Side::Bottom });
    assert_eq!(push.seconds, 0.75);
    let after_five = Advance {
        on_click: false,
        after: Some(5.0),
    };
    assert_eq!(deck.slide(0).advance, after_five);
    let prism = deck.slide(2).transition.unwrap();
    assert_eq!(prism.seconds, 2.0);
    assert!(prism.other.is_some());
    assert_eq!(deck.slide(1).transition, None);

    let source = unpack(&deck.source);
    let old_prism = transition_of(&source, SLIDE_3);
    let mut written = |slide: usize, transition: Option<Transition>, advance: Advance| {
        deck.edit(|tx| {
            tx.set_transition(ids[slide], transition).unwrap();
            tx.set_advance(ids[slide], advance).unwrap();
        });
        let part = format!("ppt/slides/slide{}.xml", slide + 1);
        assert_eq!(deck.changed(), set(&[&part]));
        let read = import(&deck.bytes()).unwrap().presentation;
        assert_eq!(read.slides()[slide].transition, transition);
        assert_eq!(read.slides()[slide].advance, advance);
        let written = transition_of(&deck.save(), &part);
        deck.undo_all();
        assert_eq!(deck.bytes(), deck.source);
        written
    };
    let alternatives = |new: &str, old: &str| {
        format!(
            "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" Requires=\"p14\"><p:transition {new}</p:transition></mc:Choice><mc:Fallback><p:transition {old}</p:transition></mc:Fallback></mc:AlternateContent>"
        )
    };

    // Another time, which takes alternatives, or another way to go on.
    let slower = Transition {
        seconds: 2.0,
        ..push
    };
    assert_eq!(
        written(0, Some(slower), after_five),
        alternatives(
            "spd=\"slow\" advClick=\"0\" advTm=\"5000\" p14:dur=\"2000\"><p:push dir=\"u\"/>",
            "spd=\"slow\" advClick=\"0\" advTm=\"5000\"><p:push dir=\"u\"/>"
        )
    );
    assert_eq!(
        written(0, Some(push), Advance::default()),
        "<p:transition spd=\"med\"><p:push dir=\"u\"/></p:transition>"
    );
    assert_eq!(
        written(0, None, after_five),
        "<p:transition advClick=\"0\" advTm=\"5000\"></p:transition>"
    );
    assert_eq!(written(0, None, Advance::default()), "");

    // What Kernova does not know stays when only its time changes.
    let quicker = Transition {
        seconds: 0.5,
        ..prism
    };
    let new_prism = written(2, Some(quicker), after_five);
    assert_eq!(
        new_prism
            .replace(" advClick=\"0\" advTm=\"5000\"", "")
            .replace("p14:dur=\"500\"", "p14:dur=\"2000\""),
        old_prism
            .replace("spd=\"slow\" ", "")
            .replace(" spd=\"slow\"", "")
    );
    let wipe = Transition::new(Effect::Wipe { from: Side::Left });
    assert_eq!(
        written(2, Some(wipe), Advance::default()),
        "<p:transition spd=\"slow\"><p:wipe dir=\"r\"/></p:transition>"
    );
    let flash = Transition::new(Effect::Flash);
    assert_eq!(
        written(1, Some(flash), Advance::default()),
        alternatives(
            "spd=\"med\" p14:dur=\"750\"><p14:flash/>",
            "spd=\"med\"><p:fade/>"
        )
    );
    let mut timeless = Deck::open(rich_with(&[(SLIDE_3, " p14:dur=\"2000\"", "")], &[]));
    assert_eq!(timeless.slide(2).transition.unwrap().seconds, 1.0);
    timeless.edit(|tx| tx.set_transition(ids[2], Some(quicker)).unwrap());
    let read = import(&timeless.bytes()).unwrap().presentation;
    assert_eq!(read.slides()[2].transition.unwrap().seconds, 0.5);
    let slower = Transition {
        seconds: 3.0,
        ..quicker
    };
    timeless.edit(|tx| tx.set_transition(ids[2], Some(slower)).unwrap());
    let read = import(&timeless.bytes()).unwrap().presentation;
    assert_eq!(read.slides()[2].transition, Some(slower));
    // It goes along to other slides, as 应用到全部 does.
    let copied = written(1, Some(prism), Advance::default());
    assert_eq!(copied, old_prism);
    let copied = written(0, Some(quicker), after_five);
    assert_eq!(copied, new_prism);
}

#[test]
fn the_sound_of_a_transition_stays_with_it() {
    let sound =
        "<p:sndAc><p:stSnd><p:snd r:embed=\"rId7\" name=\"chime.wav\"/></p:stSnd></p:sndAc>";
    let rel = "<Relationship Id=\"rId7\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/audio\" Target=\"../media/audio1.wav\"/></Relationships>";
    let mut deck = Deck::open(rich_with(
        &[
            (
                SLIDE_1,
                "<p:push dir=\"u\"/>",
                &format!("<p:push dir=\"u\"/>{sound}"),
            ),
            ("ppt/slides/_rels/slide1.xml.rels", "</Relationships>", rel),
            (
                "[Content_Types].xml",
                "<Default Extension=\"m4a\"",
                "<Default Extension=\"wav\" ContentType=\"audio/x-wav\"/><Default Extension=\"m4a\"",
            ),
        ],
        &[("ppt/media/audio1.wav", "RIFF")],
    ));
    let kept = import(&deck.source).unwrap().kept.join("，");
    assert!(kept.contains("切换效果（2 张幻灯片）"), "{kept}");
    let first = deck.id(0);
    let prism = deck.slide(2).transition;
    for transition in [Some(Transition::new(Effect::Flash)), prism] {
        deck.edit(|tx| tx.set_transition(first, transition).unwrap());
        assert_eq!(deck.changed(), set(&[SLIDE_1]));
        let written = transition_of(&deck.save(), SLIDE_1);
        assert_eq!(written.matches(sound).count(), 2, "{written}");
    }
    deck.edit(|tx| tx.set_transition(first, None).unwrap());
    let parts = deck.save();
    assert!(transition_of(&parts, SLIDE_1).contains(sound));
}

#[test]
fn a_file_without_notes_gets_a_notes_master() {
    let blank = export(&{
        let mut pres = Presentation::new();
        pres.edit(Origin::User, |tx| tx.add_slide(0, Layout::Title))
            .unwrap();
        pres
    })
    .unwrap();
    let mut deck = Deck::open(blank);
    assert!(
        !deck
            .save()
            .contains_key("ppt/notesMasters/notesMaster1.xml")
    );
    let slide = deck.id(0);
    deck.edit(|tx| tx.set_notes(slide, "说这个").unwrap());
    let parts = deck.save();
    assert!(parts.contains_key("ppt/notesMasters/notesMaster1.xml"));
    assert_eq!(all(&xml(&parts, DECK), "p:notesMasterId").len(), 1);
    assert_eq!(
        import(&deck.bytes()).unwrap().presentation.slides()[0].notes,
        "说这个"
    );
}

// ----- Theme and size --------------------------------------------------------------

#[test]
fn what_the_theme_colours_follows_another_theme() {
    let mut deck = Deck::rich();
    let mut theme = deck.pres.theme().clone();
    theme.name = "夜里".into();
    theme.colors.accents[2] = Color::rgb(9, 99, 199);
    theme.colors.accents[1] = Color::rgb(200, 30, 90);
    theme.dark = true;
    theme.fonts.body.latin = "Verdana".into();
    deck.edit(|tx| tx.apply_theme(theme).unwrap());
    let parts = deck.save();
    let theme = text(&parts, "ppt/theme/theme1.xml");
    assert!(theme.contains("name=\"夜里\""));
    assert!(theme.contains("<a:accent3><a:srgbClr val=\"0963C7\"/></a:accent3>"));
    assert!(theme.contains("<a:latin typeface=\"Verdana\"/>"));
    assert!(theme.contains("<a:fmtScheme"));
    let master = text(&parts, "ppt/slideMasters/slideMaster1.xml");
    assert!(master.contains("bg1=\"dk1\" tx1=\"lt1\" bg2=\"dk2\" tx2=\"lt2\""));
    // The words that glow are still coloured by the theme.
    let before = unpack(&deck.source);
    assert_eq!(parts[SLIDE_2], before[SLIDE_2]);
    assert_eq!(
        parts["ppt/theme/theme2.xml"],
        before["ppt/theme/theme2.xml"]
    );
}

fn geometry(shape: &Shape) -> &Geometry {
    match &shape.kind {
        ShapeKind::Geometry(geometry) => geometry,
        _ => panic!("no geometry"),
    }
}

/// The markup of a shape's `p:spPr`, without its frame.
fn look_of(parts: &Parts, part: &str, shape: &str) -> String {
    let slide = text(parts, part);
    let from = slide.find(&format!("name=\"{shape}\"")).unwrap();
    let props = &slide[from..][slide[from..].find("<p:spPr").unwrap()..];
    let props = &props[..props.find("</p:spPr>").unwrap()];
    let from = props.find("</a:xfrm>").unwrap() + "</a:xfrm>".len();
    props[from..].to_owned()
}

#[test]
fn looks_change_only_where_they_were_changed() {
    const HILL: &str = "山 17";
    let mut deck = Deck::rich();
    let hill = deck.shape(3, HILL).id;
    let read = geometry(deck.shape(3, HILL)).clone();
    // On this slide accent 1 is not that of the presentation.
    let red = Color::rgb(0xC0, 0x39, 0x2B);
    let wave = PatternFill {
        pattern: Pattern::Wave,
        ink: red,
        paper: Color::theme(ThemeSlot::Background1),
    };
    assert_eq!(read.fill, Fill::Pattern(wave));
    let line = read.outline.clone().unwrap();
    assert_eq!((line.cap, &line.dash), (Cap::Round, &Dash::SystemDot));
    let shadow = read.effects.shadow.unwrap();
    assert_eq!((shadow.blur, shadow.direction), (50_800, 45.0));

    let old = look_of(&unpack(&deck.source), SLIDE_4, HILL);
    let mut written = |change: &dyn Fn(&mut Geometry)| {
        deck.edit(|tx| {
            tx.update_shape(hill, |shape| {
                if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                    change(geometry);
                }
            })
            .unwrap();
        });
        let changed = deck.changed();
        assert!(changed.is_subset(&set(&[SLIDE_4, "ppt/slides/_rels/slide4.xml.rels"])));
        let back = import(&deck.bytes()).unwrap().presentation;
        let back = back.slides()[3].shapes.iter().find(|s| s.name == HILL);
        let (back, now) = (geometry(back.unwrap()), geometry(deck.shape(3, HILL)));
        assert_eq!((&back.outline, &back.effects), (&now.outline, &now.effects));
        let written = look_of(&deck.save(), SLIDE_4, HILL);
        deck.undo_all();
        assert_eq!(deck.bytes(), deck.source);
        written
    };
    let thicker = written(&|hill| hill.outline.as_mut().unwrap().width = 38_100);
    assert_eq!(thicker, old.replace("w=\"28575\"", "w=\"38100\""));
    let double = written(&|hill| hill.outline.as_mut().unwrap().compound = Compound::Double);
    assert_eq!(
        double,
        old.replace(" cap=\"rnd\"", " cap=\"rnd\" cmpd=\"dbl\"")
    );
    let arrow = written(&|hill| {
        hill.outline.as_mut().unwrap().tail = LineEndKind::Stealth.into();
    });
    let ends = "<a:prstDash val=\"sysDot\"/><a:tailEnd type=\"stealth\" w=\"med\" len=\"med\"/>";
    assert_eq!(arrow, old.replace("<a:prstDash val=\"sysDot\"/>", ends));
    let blue = "<a:fgClr><a:srgbClr val=\"0000FF\"/></a:fgClr>";
    let inked = written(&|hill| {
        hill.fill = Fill::Pattern(PatternFill {
            ink: Color::rgb(0, 0, 255),
            ..wave
        });
    });
    assert_eq!(
        inked,
        old.replace("<a:fgClr><a:schemeClr val=\"accent1\"/></a:fgClr>", blue)
    );
    let softer = written(&|hill| hill.effects.shadow.as_mut().unwrap().blur = 101_600);
    assert_eq!(
        softer,
        old.replace("blurRad=\"50800\"", "blurRad=\"101600\"")
    );
    let bare = written(&|hill| {
        hill.fill = Fill::None;
        hill.effects = Effects::default();
    });
    assert!(bare.contains("</a:custGeom><a:noFill/><a:ln w=\"28575\""));
    assert!(bare.ends_with("</a:ln><a:effectLst></a:effectLst>"));
    let round = written(&|hill| {
        let mut gradient = Gradient::linear(red, Color::WHITE, 0.0);
        gradient.shape = GradientShape::Circle {
            focus: Insets::point(0.5, 0.5),
        };
        hill.fill = gradient.into();
    });
    assert!(round.contains("<a:path path=\"circle\"><a:fillToRect"));
    assert!(!round.contains("pattFill"));
}

#[test]
fn a_picture_filling_a_shape_keeps_what_was_done_to_it() {
    const HILL: &str = "山 17";
    let duotone = "<a:duotone><a:prstClr val=\"black\"/><a:schemeClr val=\"accent2\"/></a:duotone>";
    let blip = format!("<a:blip r:embed=\"rId9\">{duotone}</a:blip>");
    let filled = format!(
        "<a:blipFill dpi=\"0\" rotWithShape=\"1\">{blip}<a:srcRect/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"
    );
    let pattern = "<a:pattFill prst=\"wave\"><a:fgClr><a:schemeClr val=\"accent1\"/></a:fgClr><a:bgClr><a:schemeClr val=\"bg1\"/></a:bgClr></a:pattFill>";
    let slide_rels = "ppt/slides/_rels/slide4.xml.rels";
    let rel = "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/image1.png\"/></Relationships>";
    let mut deck = Deck::open(rich_with(
        &[
            (SLIDE_4, pattern, &filled),
            (slide_rels, "</Relationships>", rel),
        ],
        &[],
    ));
    let hill = deck.shape(3, HILL).id;
    let Fill::Picture(picture) = geometry(deck.shape(3, HILL)).fill.clone() else {
        panic!()
    };
    let other = deck
        .pres
        .images()
        .keys()
        .copied()
        .find(|id| id.0 != picture.picture.0)
        .unwrap();
    let old = look_of(&unpack(&deck.source), SLIDE_4, HILL);
    let before = rels(&unpack(&deck.source), SLIDE_4);
    let mut written = |change: &dyn Fn(&mut PictureFill)| {
        let mut picture = picture.clone();
        change(&mut picture);
        deck.edit(|tx| tx.set_fill(hill, *picture).unwrap());
        let parts = deck.save();
        deck.undo_all();
        assert_eq!(deck.bytes(), deck.source);
        let used = rels(&parts, SLIDE_4);
        (look_of(&parts, SLIDE_4, HILL), used)
    };
    let (paler, used) = written(&|picture| picture.alpha = 0.5);
    let pale = format!("<a:blip r:embed=\"rId9\">{duotone}<a:alphaModFix amt=\"50000\"/></a:blip>");
    assert_eq!((paler, &used), (old.replace(&blip, &pale), &before));
    let (cut, used) = written(&|picture| picture.crop.left = 0.25);
    let rect = "<a:srcRect l=\"25000\"/>";
    assert_eq!((cut, &used), (old.replace("<a:srcRect/>", rect), &before));
    let (tiled, _) = written(&|picture| picture.mode = PictureMode::tiled());
    assert!(tiled.contains(&blip) && tiled.contains("<a:tile tx=\"0\""));
    assert!(!tiled.contains("stretch"));
    // Another picture looks as the one before it did, as 更改图片 leaves it.
    let (changed, used) = written(&|picture| picture.picture = PictureId(other.0));
    assert!(changed.contains("<a:duotone>") && !changed.contains("rId9"));
    assert!(!used.iter().any(|(id, _, _)| id == "rId9"));
    deck.edit(|tx| tx.set_fill(hill, None).unwrap());
    let bare = look_of(&deck.save(), SLIDE_4, HILL);
    assert!(bare.contains("</a:custGeom><a:noFill/><a:ln"), "{bare}");
}

/// How `a:solidFill` in a slide's shape says its colour.
fn spelled(slide: &Element, shape: &str) -> String {
    let shape = tree(slide)
        .elements()
        .find(|elem| attrs(elem, "p:cNvPr", "name").first().map(String::as_str) == Some(shape))
        .unwrap();
    let fill = shape.child("p:spPr").unwrap().child("a:solidFill").unwrap();
    let color = fill.elements().next().unwrap();
    let mut said = vec![format!("{} {}", color.name, color.attr("val").unwrap())];
    said.extend(
        color
            .elements()
            .map(|e| format!("{} {}", e.name, e.attr("val").unwrap())),
    );
    said.join(", ")
}

#[test]
fn colours_of_the_theme_stay_its_colours() {
    let mut deck = Deck::rich();
    // Letters in accent 3, and a line in accent 1 of the other master,
    // which is not the presentation's accent 1.
    let glow = &deck.shape(1, "内容 2").text().unwrap().paragraphs[2].runs[1];
    let accent = glow.format.color.unwrap();
    assert_eq!(accent, Color::theme(ThemeSlot::Accent3));
    assert_eq!(
        accent.to_hex(),
        deck.pres.theme().colors.accents[2].to_hex()
    );
    let line = geometry(deck.shape(3, "山 17"))
        .outline
        .clone()
        .unwrap()
        .color()
        .unwrap();
    assert_eq!(line, Color::rgb(0xC0, 0x39, 0x2B));

    let (second, fourth) = (deck.id(1), deck.id(3));
    let frame = Frame::new(0, 0, 900_000, 900_000);
    let pale = ThemeColor::lighter(ThemeSlot::Accent2, 0.4);
    let glass = Color::theme(ThemeSlot::Text1).with_alpha(Share::of(0.35));
    deck.edit(|tx| {
        for (slide, name, color) in [
            (second, "浅色", Color::theme(pale)),
            (second, "玻璃", glass),
            (second, "红色", Color::rgb(200, 0, 0)),
            (fourth, "另一套", Color::theme(pale)),
        ] {
            let shape = tx.add_geometry(slide, "rect", frame).unwrap();
            tx.set_fill(shape, Some(color)).unwrap();
            tx.update_shape(shape, |shape| shape.name = name.into())
                .unwrap();
        }
    });
    let bytes = deck.bytes();
    let parts = unpack(&bytes);
    let slide = xml(&parts, SLIDE_2);
    assert_eq!(
        spelled(&slide, "浅色"),
        "a:schemeClr accent2, a:lumMod 60000, a:lumOff 40000"
    );
    assert_eq!(spelled(&slide, "玻璃"), "a:schemeClr tx1, a:alpha 35000");
    assert_eq!(spelled(&slide, "红色"), "a:srgbClr C80000");
    // There the name would be for another colour.
    let slide = xml(&parts, SLIDE_4);
    let look = geometry(deck.slide(3).shapes.last().unwrap())
        .fill
        .color()
        .unwrap();
    assert_eq!(
        spelled(&slide, "另一套"),
        format!("a:srgbClr {}", look.to_hex())
    );

    // They read back as what they were, and a second save changes nothing.
    let mut read = Deck::open(bytes);
    for name in ["浅色", "玻璃", "红色"] {
        let fill = |deck: &Deck| geometry(deck.shape(1, name)).fill.color().unwrap();
        assert_eq!(
            (fill(&read), fill(&read).to_hex()),
            (fill(&deck), fill(&deck).to_hex())
        );
    }

    // Another theme changes their looks and not the slide.
    let mut theme = read.pres.theme().clone();
    theme.colors.accents[1] = Color::rgb(0, 128, 128);
    read.edit(|tx| tx.apply_theme(theme).unwrap());
    assert!(!read.changed().contains(SLIDE_2));
    // Changing one that is there writes the theme's as well.
    let button = read.shape(2, "按钮 6").id;
    let dark = ThemeColor::darker(ThemeSlot::Accent6, 0.25);
    read.edit(|tx| tx.set_fill(button, Some(Color::theme(dark))).unwrap());
    let slide = xml(&read.save(), SLIDE_3);
    assert_eq!(
        spelled(&slide, "按钮 6"),
        "a:schemeClr accent6, a:lumMod 75000"
    );
}

#[test]
fn fonts_of_the_theme_stay_its_fonts() {
    let mut deck = Deck::rich();
    let shape = deck.shape(1, "内容 2").clone();
    let mut paragraphs = shape.text().unwrap().paragraphs.clone();
    for run in &mut paragraphs[0].runs {
        run.format.font = Some(ThemeFonts::HEADING_LATIN.into());
        run.format.font_east_asian = Some(ThemeFonts::HEADING_EAST_ASIAN.into());
    }
    deck.edit(|tx| tx.set_paragraphs(shape.id, paragraphs).unwrap());
    let bytes = deck.bytes();
    let markup = text(&unpack(&bytes), SLIDE_2);
    assert!(markup.contains("<a:latin typeface=\"+mj-lt\"/><a:ea typeface=\"+mj-ea\"/>"));
    let mut read = Deck::open(bytes);
    let run = |deck: &Deck| {
        let body = deck.shape(1, "内容 2").text().unwrap().clone();
        body.paragraphs[0].runs[0].format.clone()
    };
    assert_eq!(run(&read), run(&deck));
    // Other fonts for the theme leave the slide alone.
    let mut theme = read.pres.theme().clone();
    theme.fonts.heading.latin = "Verdana".into();
    read.edit(|tx| tx.apply_theme(theme).unwrap());
    assert!(!read.changed().contains(SLIDE_2));
}

#[test]
fn another_size_scales_the_layouts() {
    let mut deck = Deck::rich();
    deck.edit(|tx| tx.set_slide_size(SlideSize::STANDARD).unwrap());
    let parts = deck.save();
    let size = xml(&parts, DECK);
    assert_eq!(attrs(&size, "p:sldSz", "cx"), ["9144000"]);
    assert_eq!(attrs(&size, "p:sldSz", "cy"), ["6858000"]);
    let master = text(&parts, "ppt/slideMasters/slideMaster1.xml");
    assert!(
        master.contains("<a:off x=\"450000\" y=\"300000\"/><a:ext cx=\"8175000\" cy=\"900000\"/>")
    );
}

// ----- Tables ------------------------------------------------------------------------

#[test]
fn tables_keep_what_kernova_does_not_show() {
    let mut deck = Deck::rich();
    let shape = deck.shape(4, "表格 2").clone();
    let mut now = table(&shape);
    let blank = |like: &TableCell| TableCell {
        text: TextBody::default(),
        row_span: 1,
        column_span: 1,
        ..like.clone()
    };
    // A row after the last one, and a column between the last two.
    let mut row = now.rows[2].clone();
    row.cells = row.cells.iter().map(blank).collect();
    row.cells[0].text.paragraphs = vec![plain("冬")];
    now.rows.push(row);
    now.columns.insert(2, 800_000);
    for row in &mut now.rows {
        let cell = blank(&row.cells[1]);
        row.cells.insert(2, cell);
    }
    now.rows[0].cells[1].column_span = 3;
    now.rows[2].cells[1].text.paragraphs[0].runs[0].text = "30".into();
    deck.edit(|tx| {
        tx.update_shape(shape.id, |shape| shape.kind = ShapeKind::Table(now.clone()))
            .unwrap();
    });
    let slide = xml(&deck.save(), SLIDE_5);
    assert_eq!(
        attrs(&slide, "a:gridCol", "w"),
        ["1500000", "2000000", "800000", "2500000"]
    );
    // What was there has its number still, and what is new has none.
    assert_eq!(attrs(&slide, "a16:rowId", "val"), ["1", "2", "3"]);
    assert_eq!(attrs(&slide, "a16:colId", "val").len(), 3);
    assert_eq!(attrs(&slide, "a:lnL", "w"), ["38100"]);
    assert_eq!(attrs(&slide, "a:tcPr", "marL"), ["45720"]);
    assert_eq!(all(&slide, "a:tint").len(), 1);
    assert_eq!(attrs(&slide, "a:tc", "gridSpan"), ["3"]);
    assert_eq!(attrs(&slide, "a:tc", "hMerge").len(), 2);
    let texts: Vec<String> = all(&slide, "a:tr")
        .into_iter()
        .map(|row| {
            let cells = all(row, "a:tc").into_iter();
            let cells: Vec<String> = cells
                .map(|cell| all(cell, "a:t").iter().map(|t| t.text()).collect())
                .collect();
            cells.join(",")
        })
        .collect();
    assert_eq!(texts, ["季节,天气,,", ",雨,,风", "春,30,,1", "冬,,,"]);

    // The first row goes, and what spanned from it.
    let mut now = table(&shape);
    now.rows.remove(0);
    deck.undo_all();
    deck.edit(|tx| {
        tx.update_shape(shape.id, |shape| shape.kind = ShapeKind::Table(now))
            .unwrap();
    });
    let slide = xml(&deck.save(), SLIDE_5);
    assert_eq!(attrs(&slide, "a16:rowId", "val"), ["2", "3"]);
    assert!(attrs(&slide, "a:tc", "vMerge").is_empty());
}

// ----- From another file ----------------------------------------------------------------

#[test]
fn slides_from_another_file_bring_what_is_theirs() {
    let other = Deck::rich();
    let blank = export(&{
        let mut pres = Presentation::new();
        pres.edit(Origin::User, |tx| tx.add_slide(0, Layout::Title))
            .unwrap();
        pres
    })
    .unwrap();
    let mut deck = Deck::open(blank);
    let images: Vec<_> = other.pres.images().clone().into_iter().collect();
    let with_links = other.slide(3).clone();
    let mut from = other.slide(2).clone();
    let table = other.shape(4, "表格 2").clone();
    let links = other.shape(3, "链接 18").clone();
    let first = deck.id(0);
    deck.edit(|tx| {
        for shape in &mut from.shapes {
            if let ShapeKind::Picture(picture) = &mut shape.kind {
                let data = images.iter().find(|(id, _)| *id == picture.image).unwrap();
                picture.image = tx.add_image(data.1.clone()).unwrap();
            }
        }
        tx.insert_slide(1, from).unwrap();
        tx.insert_slide(2, with_links).unwrap();
        tx.add_shape(first, table).unwrap();
        tx.add_shape(first, links).unwrap();
    });
    // The file it came from may be closed by then.
    drop(other);
    let parts = deck.save();
    let slide = slides(&parts)[1].clone();
    assert!(text(&parts, &slide).contains("p14:prism"));
    let chart = target(&parts, &slide, "chart").unwrap();
    assert!(target(&parts, &chart, "package").is_some());
    let data = target(&parts, &slide, "diagramData").unwrap();
    assert!(!text(&parts, &data).contains("hlinkClick"));
    assert!(rels(&parts, &data).is_empty());
    // Its layout is this file's.
    let layout = target(&parts, &slide, "slideLayout").unwrap();
    assert_eq!(xml(&parts, &layout).attr("type"), Some("obj"));
    assert_eq!(
        parts
            .keys()
            .filter(|name| name.contains("slideMaster1.xml"))
            .count(),
        2
    );
    // The table's own style is known here as well.
    let styles = text(&parts, "ppt/tableStyles.xml");
    assert!(styles.contains("{11111111-2222-4333-8444-555555555555}"));
    // A link to a slide of the other file is only text, on a shape of its
    // own as on a slide that came whole.
    for (slide, links) in [(0, 1), (2, 2)] {
        let part = slides(&parts)[slide].clone();
        let root = xml(&parts, &part);
        assert_eq!(all(&root, "a:hlinkClick").len(), links);
        let known: Vec<String> = rels(&parts, &part).into_iter().map(|rel| rel.0).collect();
        let used = attrs(&root, "a:hlinkClick", "r:id");
        assert!(used.iter().all(|id| id.is_empty() || known.contains(id)));
    }
    // The title looks as it did there.
    let read = import(&deck.bytes()).unwrap().presentation;
    let title = |pres: &Presentation| {
        let shape = pres.slides()[1].title_shape().unwrap().clone();
        shape.text().unwrap().paragraphs[0].runs[0].format.clone()
    };
    assert_eq!(title(&read), title(&deck.pres));
}

// ----- Kinds of file -------------------------------------------------------------------------

fn with_macros() -> Vec<u8> {
    rich_with(
        &[
            (
                "[Content_Types].xml",
                "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
                "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml",
            ),
            (
                "[Content_Types].xml",
                "</Types>",
                "<Override PartName=\"/ppt/vbaProject.bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/></Types>",
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                "</Relationships>",
                "<Relationship Id=\"rId99\" Type=\"http://schemas.microsoft.com/office/2006/relationships/vbaProject\" Target=\"vbaProject.bin\"/></Relationships>",
            ),
        ],
        &[("ppt/vbaProject.bin", "not run")],
    )
}

#[test]
fn macros_stay_in_a_file_that_may_have_them() {
    let deck = Deck::open(with_macros());
    assert!(has_macros(&deck.pres));
    assert!(import(&deck.source).unwrap().kept.join("").contains("宏"));
    let same = export_as(&deck.pres, FileKind::MacroPresentation).unwrap();
    assert_eq!(same.bytes, deck.source);
    let without = unpack(&export_as(&deck.pres, FileKind::Presentation).unwrap().bytes);
    assert!(!without.contains_key("ppt/vbaProject.bin"));
    assert!(!text(&without, "[Content_Types].xml").contains("macroEnabled"));
    assert_eq!(without[SLIDE_3], unpack(&deck.source)[SLIDE_3]);
    let show = unpack(&export_as(&deck.pres, FileKind::Show).unwrap().bytes);
    assert!(text(&show, "[Content_Types].xml").contains("slideshow.main+xml"));
    assert!(!has_macros(&Deck::rich().pres));
}

#[test]
fn a_signature_goes_with_the_first_change() {
    let source = rich_with(
        &[
            (
                "[Content_Types].xml",
                "</Types>",
                "<Override PartName=\"/_xmlsignatures/origin.sigs\" ContentType=\"application/vnd.openxmlformats-package.digital-signature-origin\"/><Override PartName=\"/_xmlsignatures/sig1.xml\" ContentType=\"application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml\"/></Types>",
            ),
            (
                "_rels/.rels",
                "</Relationships>",
                "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin\" Target=\"_xmlsignatures/origin.sigs\"/></Relationships>",
            ),
        ],
        &[
            ("_xmlsignatures/origin.sigs", ""),
            ("_xmlsignatures/sig1.xml", "<Signature/>"),
            (
                "_xmlsignatures/_rels/origin.sigs.rels",
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature\" Target=\"sig1.xml\"/></Relationships>",
            ),
        ],
    );
    let mut deck = Deck::open(source);
    assert_eq!(deck.bytes(), deck.source);
    let title = deck.shape(1, "标题 1").id;
    deck.edit(|tx| tx.set_text(title, "改了").unwrap());
    let Exported {
        bytes,
        signature_removed,
        ..
    } = export_as(&deck.pres, FileKind::Presentation).unwrap();
    assert!(signature_removed);
    assert!(
        !unpack(&bytes)
            .keys()
            .any(|name| name.contains("_xmlsignatures"))
    );
}

/// A slide that cannot be read is not shown, and is not lost either.
#[test]
fn a_slide_kernova_cannot_read_stays_where_it_is() {
    let source = rich_with(&[(SLIDE_3, "</p:cSld>", "</p:cSl>")], &[]);
    let mut deck = Deck::open(source);
    assert_eq!(deck.pres.slides().len(), 5);
    let second = deck.id(1);
    deck.edit(|tx| tx.move_slide(second, 0).unwrap());
    let parts = deck.save();
    assert_eq!(slides(&parts)[..3], [SLIDE_2, SLIDE_3, SLIDE_1]);
    assert_eq!(parts[SLIDE_3], unpack(&deck.source)[SLIDE_3]);
}

#[test]
fn ids_are_for_the_shape_that_is_asked_for() {
    // Two shapes on two slides may have the same number in the file.
    let deck = Deck::rich();
    let (a, b): (ShapeId, ShapeId) = (deck.shape(1, "标题 1").id, deck.shape(2, "标题 1").id);
    assert_ne!(a, b);
}
