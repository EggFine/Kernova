//! A small, self-contained SmartArt process. Only import this layout for
//! editing. Other relationship sets, including vendor styles, stay opaque.
use crate::{
    PptxError,
    export::template,
    vocab::{NS_A, NS_R, URI_DIAGRAM},
    xml::{Element, Writer},
};
use kernova_ooxml::{edit::Editor, tree::Elem};
use kernova_slides::Shape;
const LAYOUT: &str = "urn:kernova:process:1";
const STYLE: &str = "urn:kernova:flat:1";
const COLOR: &str = "urn:kernova:accent:1";
pub fn read(root: &Element) -> Option<String> {
    let points = root.child("dgm:ptLst")?;
    let doc = points
        .children_named("dgm:pt")
        .find(|p| p.attr("type") == Some("doc"))?;
    if doc.child("dgm:prSet")?.attr("loTypeId") != Some(LAYOUT) {
        return None;
    }
    let labels = points
        .children_named("dgm:pt")
        .filter(|p| matches!(p.attr("type"), None | Some("node")))
        .filter_map(|p| p.child("dgm:t"))
        .map(|t| {
            t.children_named("a:p")
                .flat_map(|p| p.children_named("a:r"))
                .filter_map(|r| r.child("a:t"))
                .map(Element::text)
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    (!labels.is_empty()).then(|| labels.join("\n"))
}

fn model(labels: &[&str], drawing_id: &str) -> String {
    let mut w = Writer::new();
    w.open(
        "dgm:dataModel",
        &[("xmlns:dgm", URI_DIAGRAM), ("xmlns:a", NS_A)],
    );
    w.open("dgm:ptLst", &[]);
    w.open("dgm:pt", &[("modelId", "0"), ("type", "doc")]);
    w.empty(
        "dgm:prSet",
        &[
            ("loTypeId", LAYOUT),
            ("qsTypeId", STYLE),
            ("csTypeId", COLOR),
        ],
    );
    w.close("dgm:pt");
    for (i, name) in labels.iter().enumerate() {
        w.open(
            "dgm:pt",
            &[("modelId", &(i + 1).to_string()), ("type", "node")],
        );
        w.open("dgm:t", &[]);
        w.empty("a:bodyPr", &[]);
        w.open("a:p", &[]);
        w.open("a:r", &[]);
        w.text_element("a:t", &[], name);
        w.close("a:r");
        w.close("a:p");
        w.close("dgm:t");
        w.close("dgm:pt");
    }
    w.close("dgm:ptLst");
    w.open("dgm:cxnLst", &[]);
    for i in 0..labels.len() {
        w.empty(
            "dgm:cxn",
            &[
                ("modelId", &(labels.len() + i + 1).to_string()),
                ("type", "parOf"),
                ("srcId", "0"),
                ("destId", &(i + 1).to_string()),
                ("srcOrd", &i.to_string()),
                ("destOrd", "0"),
            ],
        );
    }
    w.close("dgm:cxnLst");
    w.empty("dgm:bg", &[]);
    w.empty("dgm:whole", &[]);
    w.open("dgm:extLst", &[]);
    w.open("a:ext", &[("uri", DSP)]);
    w.empty(
        "dsp:dataModelExt",
        &[
            ("xmlns:dsp", DSP),
            ("relId", drawing_id),
            ("minVer", URI_DIAGRAM),
        ],
    );
    w.close("a:ext");
    w.close("dgm:extLst");
    w.close("dgm:dataModel");
    w.finish()
}
fn design(tag: &str, uid: &str, content: &str) -> String {
    format!(
        r#"<dgm:{tag} xmlns:dgm="{URI_DIAGRAM}" xmlns:a="{NS_A}" uniqueId="{uid}"><dgm:title lang="en-US" val="Process"/><dgm:desc lang="en-US" val="Process"/>{content}</dgm:{tag}>"#
    )
}
fn layout() -> String {
    design(
        "layoutDef",
        LAYOUT,
        r#"<dgm:layoutNode name="process"><dgm:alg type="lin"><dgm:param type="linDir" val="fromL"/></dgm:alg><dgm:forEach axis="ch" ptType="node"><dgm:layoutNode name="step" styleLbl="node0"><dgm:alg type="tx"/><dgm:shape type="chevron"/><dgm:presOf axis="self"/></dgm:layoutNode></dgm:forEach></dgm:layoutNode>"#,
    )
}
fn colors() -> String {
    design(
        "colorsDef",
        COLOR,
        r#"<dgm:styleLbl name="node0"><dgm:fillClrLst><a:schemeClr val="accent1"/></dgm:fillClrLst><dgm:txFillClrLst><a:schemeClr val="lt1"/></dgm:txFillClrLst></dgm:styleLbl>"#,
    )
}
fn style() -> String {
    design(
        "styleDef",
        STYLE,
        r#"<dgm:styleLbl name="node0"><dgm:style><a:lnRef idx="1"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></dgm:style></dgm:styleLbl>"#,
    )
}
pub fn write(
    editor: &mut Editor,
    part: &str,
    node: &mut Elem,
    s: &Shape,
    id: &str,
) -> Result<(), PptxError> {
    let text = s.plain_text();
    let labels = text.split('\n').collect::<Vec<_>>();
    let preview = drawing(&labels, s, id);
    if let Some(dm) = node
        .at(&["a:graphic", "a:graphicData", "dgm:relIds"])
        .and_then(|e| e.attr("r:dm"))
        && let Some(r) = editor
            .relationships(part)?
            .into_iter()
            .find(|r| r.id == dm && !r.external && r.kind.ends_with("/diagramData"))
        && let Some(original) = editor.read_xml(&r.target)?
        && let Some(source) = read(&original)
        && let Some(link) = original
            .child("dgm:extLst")
            .and_then(|n| n.child("a:ext"))
            .and_then(|n| n.child("dsp:dataModelExt"))
            .and_then(|n| n.attr("relId"))
        && let Some(shared) = editor
            .relationships(part)?
            .into_iter()
            .find(|rel| rel.id == link && rel.kind == DRAW && !rel.external)
    {
        if source != text {
            editor.put(&r.target, model(&labels, link).into_bytes())?;
        }
        editor.put(&shared.target, preview.into_bytes())?;
        return Ok(());
    }
    let target = editor.add(
        "ppt/diagrams/drawing1.xml",
        "application/vnd.ms-office.drawingml.diagramDrawing+xml",
        preview.into_bytes(),
    )?;
    let link = editor.relate(part, DRAW, &target, false)?;
    let data = model(&labels, &link);
    let mut w = Writer::fragment();
    w.open("p:graphicFrame", &[]);
    w.open("p:nvGraphicFramePr", &[]);
    w.empty("p:cNvPr", &[("id", id), ("name", &s.name)]);
    w.empty("p:cNvGraphicFramePr", &[]);
    w.empty("p:nvPr", &[]);
    w.close("p:nvGraphicFramePr");
    template::xfrm(&mut w, "p:xfrm", &s.frame);
    w.open("a:graphic", &[]);
    w.open("a:graphicData", &[("uri", URI_DIAGRAM)]);
    let mut ids = vec![];
    for (label, kind, mime, xml) in [
        ("data", "diagramData", "Data", data),
        ("layout", "diagramLayout", "Layout", layout()),
        ("quickStyle", "diagramQuickStyle", "Style", style()),
        ("colors", "diagramColors", "Colors", colors()),
    ] {
        let dest = editor.add(
            &format!("ppt/diagrams/{label}1.xml"),
            &format!("application/vnd.openxmlformats-officedocument.drawingml.diagram{mime}+xml"),
            xml.into_bytes(),
        )?;
        ids.push(editor.relate(part, &format!("{NS_R}/{kind}"), &dest, false)?);
    }
    w.empty(
        "dgm:relIds",
        &[
            ("xmlns:dgm", URI_DIAGRAM),
            ("r:dm", &ids[0]),
            ("r:lo", &ids[1]),
            ("r:qs", &ids[2]),
            ("r:cs", &ids[3]),
        ],
    );
    w.close("a:graphicData");
    w.close("a:graphic");
    w.close("p:graphicFrame");
    let replacement = node.fragment(&w.finish(), "");
    *node = replacement
        .first()
        .and_then(|n| n.as_elem())
        .cloned()
        .ok_or_else(|| PptxError::Invalid("无法写入流程图。".into()))?;
    Ok(())
}

const DSP: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";
const DRAW: &str = "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing";

fn drawing(labels: &[&str], s: &Shape, owner: &str) -> String {
    let mut w = Writer::new();
    let n = labels.len().max(1) as i64;
    let width = (s.frame.width / n).max(1);
    let height = s.frame.height;
    w.open("dsp:drawing", &[("xmlns:dsp", DSP), ("xmlns:a", NS_A)]);
    w.open("dsp:spTree", &[]);
    // Some readers resolve diagram ids in the slide-wide object table.
    let base = 1_000_000 + (owner.parse::<u32>().unwrap_or(0) % 50_000) * 65_536;
    w.open("dsp:nvGrpSpPr", &[]);
    w.empty("dsp:cNvPr", &[("id", &base.to_string()), ("name", "")]);
    w.empty("dsp:cNvGrpSpPr", &[]);
    w.close("dsp:nvGrpSpPr");
    w.empty("dsp:grpSpPr", &[]);
    for (i, label) in labels.iter().enumerate() {
        let id = (base as usize + i + 1).to_string();
        w.open(
            "dsp:sp",
            &[(
                "modelId",
                &format!("{{{:08X}-0000-4000-8000-000000000000}}", i + 1),
            )],
        );
        w.open("dsp:nvSpPr", &[]);
        w.empty("dsp:cNvPr", &[("id", &id), ("name", &format!("Step {id}"))]);
        w.empty("dsp:cNvSpPr", &[]);
        w.close("dsp:nvSpPr");
        w.open("dsp:spPr", &[]);
        template::xfrm(
            &mut w,
            "a:xfrm",
            &kernova_slides::Frame::new(i as i64 * width, 0, width * 97 / 100, height),
        );
        w.open("a:prstGeom", &[("prst", "chevron")]);
        w.empty("a:avLst", &[]);
        w.close("a:prstGeom");
        w.open("a:solidFill", &[]);
        w.empty("a:srgbClr", &[("val", "126F82")]);
        w.close("a:solidFill");
        w.open("a:ln", &[]);
        w.empty("a:noFill", &[]);
        w.close("a:ln");
        w.close("dsp:spPr");
        w.open("dsp:txBody", &[]);
        w.empty("a:bodyPr", &[("anchor", "ctr")]);
        w.empty("a:lstStyle", &[]);
        w.open("a:p", &[]);
        w.empty("a:pPr", &[("algn", "ctr")]);
        w.open("a:r", &[]);
        w.open("a:rPr", &[("lang", "zh-CN"), ("sz", "1800")]);
        w.open("a:solidFill", &[]);
        w.empty("a:srgbClr", &[("val", "FFFFFF")]);
        w.close("a:solidFill");
        w.close("a:rPr");
        w.text_element("a:t", &[], label);
        w.close("a:r");
        w.close("a:p");
        w.close("dsp:txBody");
        w.close("dsp:sp");
    }
    w.close("dsp:spTree");
    w.close("dsp:drawing");
    w.finish()
}
