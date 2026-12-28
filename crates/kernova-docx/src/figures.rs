//! WordprocessingShape text/geometry and single-series charts. A drawing we
//! cannot edit remains an opaque object in the source-preservation writer.
use crate::xml::{Element, Writer};
use kernova_document::{
    ImageData,
    figure::{Figure, Geometry, Plot},
};

const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
pub(crate) const REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
pub(crate) const MIME: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";

pub(crate) fn chart(data: &ImageData) -> Option<&Figure> {
    data.figure
        .as_deref()
        .filter(|f| matches!(f, Figure::Chart { .. }) && f.valid())
}

fn paint(w: &mut Writer, color: Option<u32>) {
    if let Some(rgb) = color {
        w.open("a:solidFill", &[]);
        w.empty("a:srgbClr", &[("val", &format!("{:06X}", rgb & 0xffffff))]);
        w.close("a:solidFill");
    } else {
        w.empty("a:noFill", &[]);
    }
}

pub(crate) fn write(w: &mut Writer, figure: &Figure, rel: &str, cx: &str, cy: &str) {
    match figure {
        Figure::Shape {
            kind,
            text,
            fill,
            border,
            points,
            ink,
        } => {
            w.open("a:graphicData", &[("uri", WPS)]);
            w.open("wps:wsp", &[("xmlns:wps", WPS)]);
            w.empty(
                "wps:cNvSpPr",
                &[("txBox", if *kind == Geometry::TextBox { "1" } else { "0" })],
            );
            w.open("wps:spPr", &[]);
            w.open("a:xfrm", &[]);
            w.empty("a:off", &[("x", "0"), ("y", "0")]);
            w.empty("a:ext", &[("cx", cx), ("cy", cy)]);
            w.close("a:xfrm");
            let preset = match kind {
                Geometry::Rectangle | Geometry::TextBox => "rect",
                Geometry::Rounded => "roundRect",
                Geometry::Ellipse => "ellipse",
                Geometry::Diamond => "diamond",
            };
            w.open("a:prstGeom", &[("prst", preset)]);
            w.empty("a:avLst", &[]);
            w.close("a:prstGeom");
            paint(w, *fill);
            w.open("a:ln", &[("w", "15875")]);
            paint(w, *border);
            w.close("a:ln");
            w.close("wps:spPr");
            w.open("wps:txbx", &[]);
            w.open("w:txbxContent", &[]);
            for line in text.split('\n') {
                w.open("w:p", &[]);
                w.open("w:pPr", &[]);
                w.empty("w:spacing", &[("w:before", "0"), ("w:after", "0")]);
                w.empty(
                    "w:jc",
                    &[(
                        "w:val",
                        if *kind == Geometry::TextBox {
                            "left"
                        } else {
                            "center"
                        },
                    )],
                );
                w.close("w:pPr");
                w.open("w:r", &[]);
                w.open("w:rPr", &[]);
                w.empty("w:color", &[("w:val", &format!("{:06X}", ink & 0xffffff))]);
                w.empty(
                    "w:sz",
                    &[("w:val", &((*points * 2.).round() as u32).to_string())],
                );
                w.close("w:rPr");
                w.text_element("w:t", &[("xml:space", "preserve")], line);
                w.close("w:r");
                w.close("w:p");
            }
            w.close("w:txbxContent");
            w.close("wps:txbx");
            w.empty(
                "wps:bodyPr",
                &[("anchor", "ctr"), ("lIns", "76200"), ("rIns", "76200")],
            );
            w.close("wps:wsp");
            w.close("a:graphicData");
        }
        Figure::Chart { .. } => {
            w.open("a:graphicData", &[("uri", CHART)]);
            w.empty("c:chart", &[("xmlns:c", CHART), ("r:id", rel)]);
            w.close("a:graphicData");
        }
    }
}

fn value(w: &mut Writer, name: &str, v: &str) {
    w.empty(name, &[("val", v)]);
}
pub(crate) fn part(figure: &Figure) -> String {
    let Figure::Chart {
        kind,
        title,
        values,
    } = figure
    else {
        unreachable!()
    };
    let mut w = Writer::new();
    w.open(
        "c:chartSpace",
        &[("xmlns:c", CHART), ("xmlns:a", crate::vocab::NS_A)],
    );
    w.open("c:chart", &[]);
    if !title.is_empty() {
        w.open("c:title", &[]);
        w.open("c:tx", &[]);
        w.open("c:rich", &[]);
        w.empty("a:bodyPr", &[]);
        w.empty("a:lstStyle", &[]);
        w.open("a:p", &[]);
        w.open("a:r", &[]);
        w.text_element("a:t", &[], title);
        w.close("a:r");
        w.close("a:p");
        w.close("c:rich");
        w.close("c:tx");
        w.close("c:title");
    }
    w.open("c:plotArea", &[]);
    let name = match kind {
        Plot::Columns => "c:barChart",
        Plot::Line => "c:lineChart",
        Plot::Pie => "c:pieChart",
    };
    w.open(name, &[]);
    match kind {
        Plot::Columns => {
            value(&mut w, "c:barDir", "col");
            value(&mut w, "c:grouping", "clustered");
        }
        Plot::Line => value(&mut w, "c:grouping", "standard"),
        Plot::Pie => value(&mut w, "c:varyColors", "1"),
    }
    w.open("c:ser", &[]);
    value(&mut w, "c:idx", "0");
    value(&mut w, "c:order", "0");
    for (key, lit) in [("c:cat", "c:strLit"), ("c:val", "c:numLit")] {
        w.open(key, &[]);
        w.open(lit, &[]);
        value(&mut w, "c:ptCount", &values.len().to_string());
        for (idx, (label, number)) in values.iter().enumerate() {
            w.open("c:pt", &[("idx", &idx.to_string())]);
            let n = number.to_string();
            w.text_element("c:v", &[], if key == "c:cat" { label } else { &n });
            w.close("c:pt");
        }
        w.close(lit);
        w.close(key);
    }
    w.close("c:ser");
    if *kind != Plot::Pie {
        value(&mut w, "c:axId", "10");
        value(&mut w, "c:axId", "20");
    }
    w.close(name);
    if *kind != Plot::Pie {
        for (axis, id, pos, cross) in [("c:catAx", "10", "b", "20"), ("c:valAx", "20", "l", "10")] {
            w.open(axis, &[]);
            value(&mut w, "c:axId", id);
            w.empty("c:scaling", &[]);
            value(&mut w, "c:axPos", pos);
            value(&mut w, "c:crossAx", cross);
            w.close(axis);
        }
    }
    w.close("c:plotArea");
    w.close("c:chart");
    w.close("c:chartSpace");
    w.finish()
}

fn path<'a>(mut e: &'a Element, names: &[&str]) -> Option<&'a Element> {
    for name in names {
        e = e.child(name)?;
    }
    Some(e)
}
fn collect(node: &Element, tag: &str, result: &mut String) {
    if node.is(tag) {
        result.push_str(&node.text());
    } else {
        for child in node.elements() {
            collect(child, tag, result);
        }
    }
}

pub(crate) fn shape(node: &Element) -> Option<Figure> {
    let p = node.child("wps:spPr")?;
    if p.child("a:xfrm")
        .and_then(|e| e.attr("rot"))
        .is_some_and(|v| v != "0")
    {
        return None;
    }
    let kind = match p.child("a:prstGeom")?.attr("prst")? {
        "rect"
            if node
                .child("wps:cNvSpPr")
                .is_some_and(|n| matches!(n.attr("txBox"), Some("true" | "1" | "on"))) =>
        {
            Geometry::TextBox
        }
        "rect" => Geometry::Rectangle,
        "roundRect" => Geometry::Rounded,
        "ellipse" => Geometry::Ellipse,
        "diamond" => Geometry::Diamond,
        _ => return None,
    };
    let color = |el: &Element| {
        u32::from_str_radix(path(el, &["a:solidFill", "a:srgbClr"])?.attr("val")?, 16).ok()
    };
    let mut paragraphs = vec![];
    let mut points = 14.;
    let mut ink = 0x103f44;
    if let Some(content) = path(node, &["wps:txbx", "w:txbxContent"]) {
        if content.elements().any(|n| !n.is("w:p")) {
            return None;
        }
        for p in content.children_named("w:p") {
            let mut line = String::new();
            collect(p, "w:t", &mut line);
            paragraphs.push(line);
            if let Some(r) = path(p, &["w:r", "w:rPr"]) {
                if let Some(value) = r
                    .child("w:sz")
                    .and_then(|e| e.attr("w:val"))
                    .and_then(|v| v.parse::<u32>().ok())
                {
                    points = value as f32 / 2.;
                }
                if let Some(value) = r
                    .child("w:color")
                    .and_then(|e| e.attr("w:val"))
                    .and_then(|v| u32::from_str_radix(v, 16).ok())
                {
                    ink = value;
                }
            }
        }
    }
    let figure = Figure::Shape {
        kind,
        text: paragraphs.join("\n"),
        fill: color(p),
        border: p.child("a:ln").and_then(color),
        ink,
        points,
    };
    figure.valid().then_some(figure)
}

pub(crate) fn read_chart(space: &Element) -> Option<Figure> {
    let chart = space.child("c:chart")?;
    let area = chart.child("c:plotArea")?;
    let mut plots = area.elements().filter(|v| v.name.ends_with("Chart"));
    let plot = plots.next()?;
    if plots.next().is_some() || plot.children_named("c:ser").count() != 1 {
        return None;
    }
    let kind = match plot.name.as_str() {
        "c:barChart" if plot.child("c:barDir")?.attr("val") == Some("col") => Plot::Columns,
        "c:lineChart" => Plot::Line,
        "c:pieChart" => Plot::Pie,
        _ => return None,
    };
    let mut title = String::new();
    if let Some(t) = chart.child("c:title") {
        collect(t, "a:t", &mut title);
    }
    let series = plot.child("c:ser")?;
    let read = |key, kind| {
        let node = series.child(key)?.child(kind)?;
        let mut result = vec![];
        for (i, p) in node.children_named("c:pt").enumerate() {
            if i >= 64 || p.attr("idx")?.parse::<usize>().ok() != Some(i) {
                return None;
            }
            result.push(p.child("c:v")?.text());
        }
        Some(result)
    };
    let labels = read("c:cat", "c:strLit")?;
    let numbers = read("c:val", "c:numLit")?;
    if labels.len() != numbers.len() {
        return None;
    }
    let values = labels
        .into_iter()
        .zip(numbers)
        .map(|(s, v)| Some((s, v.parse().ok()?)))
        .collect::<Option<Vec<_>>>()?;
    let figure = Figure::Chart {
        kind,
        title,
        values,
    };
    figure.valid().then_some(figure)
}
