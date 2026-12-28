//! Editable Excel charts. Excel reads the native series, axes and caches.
//! The non-visual extension keeps details of Kernova's chart for a return
//! trip. Only frames carrying this extension are managed here. Foreign
//! frames stay in the original drawing, including unsupported chart types.
use crate::XlsxError;
use kernova_chart::{
    Chart,
    model::{Categories, Grouping, Kind, Numbers, Words},
};
use kernova_ooxml::{
    edit::Editor,
    tree::{Elem, Tree},
    xml::{Element, Writer},
};
use kernova_sheet::{Anchor, Corner, Object, Sheet, Workbook};

const EXT: &str = "{852C7794-BA71-48CF-A7ED-CA03E215636E}";
const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const ART: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const LIMIT: usize = 4 * 1024 * 1024;

pub(crate) fn read(anchor: &Element) -> Option<Object> {
    let nv = anchor
        .child("xdr:graphicFrame")?
        .child("xdr:nvGraphicFramePr")?
        .child("xdr:cNvPr")?;
    let ext = nv
        .child("a:extLst")?
        .children_named("a:ext")
        .find(|e| e.attr("uri") == Some(EXT))?;
    let data = ext.elements().next()?.text();
    if data.len() > LIMIT {
        return None;
    }
    let mut obj: Object = serde_json::from_str(&data).ok()?;
    if !supported(&obj) || !obj.images().is_empty() {
        return None;
    }
    obj.name = nv.attr("name")?.to_owned();
    Some(obj)
}
fn supported(object: &Object) -> bool {
    let Some(chart) = object.chart() else {
        return false;
    };
    (chart.groups.len() > 1 && chart.parts().is_some())
        || chart.groups.len() == 1
            && matches!(
                chart.groups[0].kind,
                Kind::Bar(_) | Kind::Line(_) | Kind::Area(_) | Kind::Scatter | Kind::Pie(_)
            )
}
fn val(w: &mut Writer, tag: &str, value: &str) {
    w.empty(tag, &[("val", value)])
}
fn text(w: &mut Writer, tag: &str, value: &str) {
    w.text_element(tag, &[], value)
}
fn data(
    w: &mut Writer,
    source: &str,
    format: Option<&str>,
    points: impl ExactSizeIterator<Item = Option<String>>,
) {
    let (reference, cache, literal) = if format.is_some() {
        ("c:numRef", "c:numCache", "c:numLit")
    } else {
        ("c:strRef", "c:strCache", "c:strLit")
    };
    let linked = !source.is_empty();
    if linked {
        w.open(reference, &[]);
        text(w, "c:f", source.trim_start_matches('='));
        w.open(cache, &[]);
    } else {
        w.open(literal, &[]);
    }
    if let Some(fmt) = format {
        text(
            w,
            "c:formatCode",
            if fmt.is_empty() { "General" } else { fmt },
        );
    }
    val(w, "c:ptCount", &points.len().to_string());
    for (i, value) in points.enumerate() {
        if let Some(s) = value {
            w.open("c:pt", &[("idx", &i.to_string())]);
            text(w, "c:v", &s);
            w.close("c:pt");
        }
    }
    if linked {
        w.close(cache);
        w.close(reference);
    } else {
        w.close(literal);
    }
}
fn numbers(w: &mut Writer, n: &Numbers) {
    data(
        w,
        &n.source,
        Some(&n.format),
        n.values
            .iter()
            .map(|v| v.filter(|x| x.is_finite()).map(|x| x.to_string())),
    );
}
fn solid(w: &mut Writer, color: &str) {
    w.open("a:solidFill", &[]);
    val(w, "a:srgbClr", color);
    w.close("a:solidFill");
}
fn xml(chart: &Chart, palette: &kernova_sheet::Palette) -> Vec<u8> {
    let mut w = Writer::new();
    w.open(
        "c:chartSpace",
        &[("xmlns:c", CHART), ("xmlns:a", ART), ("xmlns:r", REL)],
    );
    w.open("c:chart", &[]);
    if let Some(title) = &chart.title {
        let label = match &title.words {
            Words::Typed(runs) => runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            Words::Linked { text, .. } => text.clone(),
            Words::Auto => String::new(),
        };
        if !label.is_empty() {
            w.open("c:title", &[]);
            w.open("c:tx", &[]);
            w.open("c:rich", &[]);
            w.empty("a:bodyPr", &[]);
            w.empty("a:lstStyle", &[]);
            w.open("a:p", &[]);
            w.open("a:r", &[]);
            text(&mut w, "a:t", &label);
            w.close("a:r");
            w.close("a:p");
            w.close("c:rich");
            w.close("c:tx");
            w.close("c:title");
        }
    }
    w.open("c:plotArea", &[]);
    let primary = chart.groups[0].axes.clone();
    let mut planes = Vec::new();
    let mut index = 0usize;
    for group in &chart.groups {
        let secondary = !group.axes.is_empty() && group.axes != primary;
        let (category, value) = if secondary { ("3", "4") } else { ("1", "2") };
        let scatter = matches!(group.kind, Kind::Scatter);
        let pie = matches!(group.kind, Kind::Pie(_));
        let horizontal = matches!(&group.kind,Kind::Bar(b) if b.sideways);
        let grouping = |g: Grouping, standard| match g {
            Grouping::Standard => standard,
            Grouping::Stacked => "stacked",
            Grouping::Percent => "percentStacked",
        };
        let tag = match &group.kind {
            Kind::Bar(b) => {
                w.open("c:barChart", &[]);
                val(&mut w, "c:barDir", if horizontal { "bar" } else { "col" });
                val(&mut w, "c:grouping", grouping(b.grouping, "clustered"));
                "c:barChart"
            }
            Kind::Line(l) => {
                w.open("c:lineChart", &[]);
                val(&mut w, "c:grouping", grouping(l.grouping, "standard"));
                "c:lineChart"
            }
            Kind::Area(area) => {
                w.open("c:areaChart", &[]);
                val(&mut w, "c:grouping", grouping(area.grouping, "standard"));
                "c:areaChart"
            }
            Kind::Pie(_) => {
                w.open("c:pieChart", &[]);
                "c:pieChart"
            }
            _ => {
                w.open("c:scatterChart", &[]);
                val(&mut w, "c:scatterStyle", "marker");
                "c:scatterChart"
            }
        };
        val(
            &mut w,
            "c:varyColors",
            if group.vary_colors || pie { "1" } else { "0" },
        );
        for s in &group.series {
            let i = index;
            index += 1;
            w.open("c:ser", &[]);
            val(&mut w, "c:idx", &i.to_string());
            val(&mut w, "c:order", &i.to_string());
            if !s.name.source.is_empty() || !s.name.text.is_empty() {
                w.open("c:tx", &[]);
                if s.name.source.is_empty() {
                    text(&mut w, "c:v", &s.name.text);
                } else {
                    data(
                        &mut w,
                        &s.name.source,
                        None,
                        std::iter::once(Some(s.name.text.clone())),
                    );
                }
                w.close("c:tx");
            }
            // A new workbook need not have a theme part. Depending on a
            // reader's default accents can produce a white plot and legend.
            let color = |point| chart.series_ink(group, s, point).resolved(palette).to_hex();
            let ink = color(None);
            let linear = scatter || matches!(group.kind, Kind::Line(_));
            w.open("c:spPr", &[]);
            if linear {
                w.open("a:ln", &[("w", "28575")]);
                if scatter {
                    w.empty("a:noFill", &[]);
                } else {
                    solid(&mut w, &ink);
                }
                w.close("a:ln");
            } else {
                solid(&mut w, &ink);
            }
            w.close("c:spPr");
            if linear {
                w.open("c:marker", &[]);
                val(&mut w, "c:symbol", "circle");
                w.open("c:spPr", &[]);
                solid(&mut w, &ink);
                w.close("c:spPr");
                w.close("c:marker");
            } else if group.vary_colors || !s.points.is_empty() {
                for n in 0..s.values.values.len() {
                    if !group.vary_colors && !s.points.contains_key(&(n as u32)) {
                        continue;
                    }
                    w.open("c:dPt", &[]);
                    val(&mut w, "c:idx", &n.to_string());
                    w.open("c:spPr", &[]);
                    solid(&mut w, &color(Some(n)));
                    w.close("c:spPr");
                    w.close("c:dPt");
                }
            }
            if !pie {
                for line in &s.trendlines {
                    use kernova_chart::model::Trend;
                    w.open("c:trendline", &[]);
                    if let Some(name) = &line.name {
                        text(&mut w, "c:name", name);
                    }
                    let kind = match line.trend {
                        Trend::Linear => "linear",
                        Trend::Exponential => "exp",
                        Trend::Logarithmic => "log",
                        Trend::Power => "power",
                        Trend::Polynomial(_) => "poly",
                        Trend::MovingAverage(_) => "movingAvg",
                    };
                    val(&mut w, "c:trendlineType", kind);
                    match line.trend {
                        Trend::Polynomial(order) => {
                            val(&mut w, "c:order", &order.clamp(2, 6).to_string())
                        }
                        Trend::MovingAverage(period) => {
                            val(&mut w, "c:period", &period.clamp(2, 255).to_string())
                        }
                        _ => {}
                    }
                    for (key, n) in [("c:forward", line.forward), ("c:backward", line.backward)] {
                        if n > 0. && n.is_finite() {
                            val(&mut w, key, &n.to_string());
                        }
                    }
                    if let Some(n) = line.intercept.filter(|n| n.is_finite()) {
                        val(&mut w, "c:intercept", &n.to_string());
                    }
                    if line.show_r_squared {
                        val(&mut w, "c:dispRSqr", "1");
                    }
                    if line.show_equation {
                        val(&mut w, "c:dispEq", "1");
                    }
                    w.close("c:trendline");
                }
            }
            let (x, y) = if scatter {
                ("c:xVal", "c:yVal")
            } else {
                ("c:cat", "c:val")
            };
            match &s.categories {
                Categories::Names { source, levels } if !scatter && !levels.is_empty() => {
                    w.open(x, &[]);
                    data(&mut w, source, None, levels[0].iter().cloned());
                    w.close(x);
                }
                Categories::Numbers(n) => {
                    w.open(x, &[]);
                    numbers(&mut w, n);
                    w.close(x);
                }
                _ => {}
            }
            w.open(y, &[]);
            numbers(&mut w, &s.values);
            w.close(y);
            w.close("c:ser");
        }
        if !pie {
            val(&mut w, "c:axId", category);
            val(&mut w, "c:axId", value);
            if !planes.iter().any(|&(id, _, _, _, _)| id == category) {
                planes.push((category, value, horizontal, scatter, secondary));
            }
        }
        w.close(tag);
    }
    for (category, value, horizontal, scatter, secondary) in planes {
        for (cat, id, other, on_left) in [
            (!scatter, category, value, horizontal),
            (false, value, category, !horizontal),
        ] {
            let tag = if cat { "c:catAx" } else { "c:valAx" };
            w.open(tag, &[]);
            val(&mut w, "c:axId", id);
            w.open("c:scaling", &[]);
            val(&mut w, "c:orientation", "minMax");
            w.close("c:scaling");
            val(&mut w, "c:delete", if secondary && cat { "1" } else { "0" });
            val(
                &mut w,
                "c:axPos",
                match (on_left, secondary) {
                    (true, false) => "l",
                    (false, false) => "b",
                    (true, true) => "r",
                    (false, true) => "t",
                },
            );
            if id == "2" {
                w.empty("c:majorGridlines", &[]);
            }
            val(&mut w, "c:crossAx", other);
            val(
                &mut w,
                "c:crosses",
                if secondary { "max" } else { "autoZero" },
            );
            w.close(tag);
        }
    }
    w.close("c:plotArea");
    if chart.legend.is_some() {
        w.open("c:legend", &[]);
        val(&mut w, "c:legendPos", "b");
        w.close("c:legend");
    }
    val(&mut w, "c:plotVisOnly", "1");
    w.close("c:chart");
    w.close("c:chartSpace");
    w.finish().into_bytes()
}

fn corner(w: &mut Writer, tag: &str, c: Corner) {
    w.open(tag, &[]);
    for (name, value) in [
        ("xdr:col", i64::from(c.cell.col)),
        ("xdr:colOff", c.x),
        ("xdr:row", i64::from(c.cell.row)),
        ("xdr:rowOff", c.y),
    ] {
        text(w, name, &value.to_string());
    }
    w.close(tag);
}
fn frame(object: &Object, id: u32, rel: &str) -> Result<Elem, XlsxError> {
    let mut w = Writer::new();
    let tag = match object.anchor {
        Anchor::Cells { .. } => "xdr:twoCellAnchor",
        Anchor::Cell { .. } => "xdr:oneCellAnchor",
        Anchor::Page { .. } => "xdr:absoluteAnchor",
    };
    w.open(
        tag,
        &[
            ("xmlns:xdr", DRAW),
            ("xmlns:a", ART),
            ("xmlns:c", CHART),
            ("xmlns:r", REL),
        ],
    );
    match object.anchor {
        Anchor::Cells { from, to } => {
            corner(&mut w, "xdr:from", from);
            corner(&mut w, "xdr:to", to);
        }
        Anchor::Cell {
            from,
            width,
            height,
        } => {
            corner(&mut w, "xdr:from", from);
            w.empty(
                "xdr:ext",
                &[("cx", &width.to_string()), ("cy", &height.to_string())],
            );
        }
        Anchor::Page {
            x,
            y,
            width,
            height,
        } => {
            w.empty("xdr:pos", &[("x", &x.to_string()), ("y", &y.to_string())]);
            w.empty(
                "xdr:ext",
                &[("cx", &width.to_string()), ("cy", &height.to_string())],
            );
        }
    }
    w.open("xdr:graphicFrame", &[("macro", "")]);
    w.open("xdr:nvGraphicFramePr", &[]);
    w.open(
        "xdr:cNvPr",
        &[
            ("id", &id.to_string()),
            ("name", &object.name),
            ("descr", &object.description),
            ("hidden", if object.hidden { "1" } else { "0" }),
        ],
    );
    let data = serde_json::to_string(object).map_err(|e| XlsxError::Invalid(e.to_string()))?;
    if data.len() > LIMIT {
        return Err(XlsxError::TooLarge(object.name.clone()));
    }
    w.open("a:extLst", &[]);
    w.open("a:ext", &[("uri", EXT)]);
    w.text_element("kn:model", &[("xmlns:kn", "urn:kernova:chart:1")], &data);
    w.close("a:ext");
    w.close("a:extLst");
    w.close("xdr:cNvPr");
    w.empty("xdr:cNvGraphicFramePr", &[]);
    w.close("xdr:nvGraphicFramePr");
    w.open("xdr:xfrm", &[]);
    w.empty("a:off", &[("x", "0"), ("y", "0")]);
    w.empty("a:ext", &[("cx", "0"), ("cy", "0")]);
    w.close("xdr:xfrm");
    w.open("a:graphic", &[]);
    w.open("a:graphicData", &[("uri", CHART)]);
    w.empty("c:chart", &[("r:id", rel)]);
    w.close("a:graphicData");
    w.close("a:graphic");
    w.close("xdr:graphicFrame");
    w.empty(
        "xdr:clientData",
        &[("fPrintsWithSheet", if object.unprinted { "0" } else { "1" })],
    );
    w.close(tag);
    Ok(Tree::parse(w.finish().as_bytes(), &[])
        .map_err(XlsxError::Invalid)?
        .root)
}

fn owned(anchor: &Elem) -> bool {
    anchor
        .at(&[
            "xdr:graphicFrame",
            "xdr:nvGraphicFramePr",
            "xdr:cNvPr",
            "a:extLst",
        ])
        .is_some_and(|list| {
            list.children_named("a:ext")
                .any(|e| e.attr("uri") == Some(EXT))
        })
}

pub(crate) fn same(before: Option<&Sheet>, sheet: &Sheet) -> bool {
    let was = before.map(Sheet::objects).unwrap_or_default();
    was.into_iter()
        .filter(|o| o.chart().is_some())
        .eq(sheet.objects().into_iter().filter(|o| o.chart().is_some()))
}

pub(crate) fn attach(
    editor: &mut Editor<'_>,
    book: &Workbook,
    sheet: &Sheet,
    part: &str,
    root: &mut Elem,
) -> Result<(), XlsxError> {
    let objects: Vec<_> = sheet
        .objects()
        .into_iter()
        .filter(|o| supported(o) && o.images().is_empty())
        .collect();
    let old = root
        .child("x:drawing")
        .and_then(|d| d.attr("r:id"))
        .map(str::to_owned);
    let (path, mut tree) = if let Some(rel) = old {
        let path = editor
            .relationships(part)?
            .into_iter()
            .find(|r| r.id == rel && !r.external && r.kind.ends_with("/drawing"))
            .ok_or_else(|| XlsxError::Invalid("找不到工作表的绘图。".into()))?
            .target;
        let tree = editor
            .tree(&path, &[])?
            .ok_or_else(|| XlsxError::Invalid("找不到工作表的绘图。".into()))?;
        (path, tree)
    } else {
        if objects.is_empty() {
            return Ok(());
        }
        let path = editor.add(
            "xl/drawings/drawing1.xml",
            "application/vnd.openxmlformats-officedocument.drawing+xml",
            vec![],
        )?;
        let id = editor.relate(part, &format!("{REL}/drawing"), &path, false)?;
        root.insert_ordered(
            Elem::new(root.scope(), "x:drawing").with("r:id", id),
            crate::patch::sheet::WORKSHEET,
        );
        let tree = Tree::parse(
            format!(r#"<xdr:wsDr xmlns:xdr="{DRAW}" xmlns:a="{ART}" xmlns:r="{REL}"/>"#).as_bytes(),
            &[],
        )
        .map_err(XlsxError::Invalid)?;
        (path, tree)
    };
    let mut gone = std::collections::HashSet::new();
    tree.root.items_mut().retain(|item| {
        if let Some(anchor) = item.as_elem().filter(|e| owned(e)) {
            if let Some(id) = anchor
                .at(&["xdr:graphicFrame", "a:graphic", "a:graphicData", "c:chart"])
                .and_then(|e| e.attr("r:id"))
            {
                gone.insert(id.to_owned());
            }
            false
        } else {
            true
        }
    });
    // Some workbooks share relationship targets with another anchor.
    tree.root.walk(&mut |e| {
        if let Some(id) = e.attr("r:id") {
            gone.remove(id);
        }
    });
    if !gone.is_empty() {
        editor.unrelate(&path, |r| {
            gone.contains(&r.id) && r.kind.ends_with("/chart")
        })?;
    }
    let mut id = 1u32;
    tree.root.walk(&mut |e| {
        if e.is("xdr:cNvPr")
            && let Some(num) = e.attr("id").and_then(|s| s.parse::<u32>().ok())
        {
            id = id.max(num);
        }
    });
    for object in objects {
        let Some(chart) = book.chart(object.id) else {
            continue;
        };
        let target = editor.add(
            "xl/charts/chart1.xml",
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
            xml(&chart, &book.theme().palette()),
        )?;
        let link = editor.relate(&path, &format!("{REL}/chart"), &target, false)?;
        id = id
            .checked_add(1)
            .ok_or_else(|| XlsxError::Invalid("图表编号过大。".into()))?;
        tree.root.push(frame(object, id, &link)?);
    }
    if tree.root.elements().next().is_none() {
        root.remove("x:drawing");
        editor.unrelate(part, |r| r.target == path)?;
    } else {
        editor.put_tree(&path, &tree)?;
    }
    Ok(())
}
pub(crate) fn fresh(book: &Workbook, bytes: Vec<u8>) -> Result<Vec<u8>, XlsxError> {
    if book
        .sheets()
        .iter()
        .all(|s| same(None, s) && s.props().pivot.is_none() && s.props().tables.is_empty())
    {
        return Ok(bytes);
    }
    let mut editor = Editor::open(&bytes)?;
    for (i, sheet) in book.sheets().iter().enumerate() {
        if same(None, sheet) {
            continue;
        }
        let part = format!("xl/worksheets/sheet{}.xml", i + 1);
        if let Some(mut t) = editor.tree(&part, &["x:sheetData"])? {
            attach(&mut editor, book, sheet, &part, &mut t.root)?;
            editor.put_tree(&part, &t)?;
        }
    }
    crate::pivots::write(&mut editor, book, "xl/workbook.xml")?;
    crate::table_objects::write(&mut editor, book, "xl/workbook.xml")?;
    Ok(editor.finish()?.bytes)
}
