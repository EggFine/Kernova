//! Word 97–2003. The importer shares the DOCX reader. The writer produces
//! a compound binary file with its own text, formatting and pictures.

mod records;
mod write;
pub(super) use write::export;

use crate::{FormatError, Imported};
use kernova_ooxml::{OpcError, edit::Editor, tree::Elem};
use records::Records;
use std::collections::HashMap;
use std::io::Cursor;

const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;
const DAMAGED: FormatError =
    FormatError::LegacyWord("文件损坏或格式不受支持。请用原应用将它另存为 .docx 后重试。");

/// Excel and PowerPoint used the same container. Check its directory
/// without decoding the document just to identify an unnamed file.
pub(super) fn is_word(bytes: &[u8]) -> bool {
    bytes.starts_with(OLE)
        && bytes.len() as u64 <= MAX_FILE_SIZE
        && cfb::CompoundFile::open(Cursor::new(bytes))
            .is_ok_and(|file| file.is_stream("/WordDocument"))
}

pub(super) fn check_size(size: u64) -> Result<(), FormatError> {
    if size > MAX_FILE_SIZE {
        return Err(FormatError::LegacyWord("文件大小超过 256 MB。"));
    }
    Ok(())
}

/// rwml generates decimal lists without w:start. Its lists count from
/// one, but Word interprets a missing start as zero. Set it in the new
/// package so that the editor and the saved DOCX show the same numbers.
fn list_starts(editor: &mut Editor<'_>) -> Result<(), OpcError> {
    const PART: &str = "word/numbering.xml";
    let Some(mut tree) = editor.tree(PART, &[])? else {
        return Ok(());
    };
    for list in tree.root.elements_mut().filter(|e| e.is("w:abstractNum")) {
        for level in list.elements_mut().filter(|e| e.is("w:lvl")) {
            if level.child("w:start").is_none()
                && level.child("w:numFmt").and_then(|e| e.attr("w:val")) == Some("decimal")
            {
                level
                    .child_or_insert("w:start", &["w:start", "w:numFmt"])
                    .set_attr("w:val", "1");
            }
        }
    }
    editor.put_tree(PART, &tree)
}

pub(super) fn import(bytes: &[u8]) -> Result<Imported, FormatError> {
    check_size(bytes.len() as u64)?;
    // Do not send a renamed ZIP through a second DOCX parser.
    if !bytes.starts_with(OLE) {
        return Err(FormatError::LegacyWord(
            "文件内容与 .doc 扩展名不符，请检查原文件格式。",
        ));
    }
    if let Some(document) = std::panic::catch_unwind(|| write::restore(bytes)).unwrap_or(None) {
        return Ok(Imported {
            document,
            warnings: Vec::new(),
            kept: Vec::new(),
        });
    }
    let records = Records::read(bytes);
    let marked = records
        .as_ref()
        .and_then(|r| r.drawings.marked(bytes, &r.edge_drawings));
    let input = marked.as_deref().unwrap_or(bytes);
    let package =
        std::panic::catch_unwind(|| rwml::Document::open(input).map(|document| document.to_docx()))
            .map_err(|_| DAMAGED)?
            .map_err(|error| match error {
                rwml::Error::Encrypted { .. } => {
                    FormatError::LegacyWord("文件已加密，请先在原应用中解密。")
                }
                rwml::Error::UnsupportedVersion(_) => {
                    FormatError::LegacyWord("暂不支持 Word 6.0/95，请先另存为 .docx。")
                }
                _ => DAMAGED,
            })?;
    let (package, warnings) = repair(records, &package, marked.is_some()).map_err(|_| DAMAGED)?;
    let mut imported = kernova_docx::import(&package)?;
    imported.warnings.extend(warnings);
    imported
        .document
        .set_source(Some(kernova_document::SourceFile::from_binary_word(
            package,
            bytes.to_vec(),
        )));
    if let Ok(file) = cfb::CompoundFile::open(Cursor::new(bytes)) {
        let has = |names: &[&str]| {
            file.walk().any(|entry| {
                names
                    .iter()
                    .any(|name| entry.name().eq_ignore_ascii_case(name))
            })
        };
        if has(&["Macros", "VBA", "_VBA_PROJECT_CUR"]) {
            imported
                .warnings
                .push("旧版 Word 宏未导入，编辑后保存将移除宏。".into());
        }
        if has(&["ObjectPool", "_signatures", "DigitalSignature"]) {
            imported
                .warnings
                .push("嵌入对象或数字签名可能无法保留。".into());
        }
    }
    Ok(imported)
}

fn repair(
    records: Option<Records>,
    package: &[u8],
    marked: bool,
) -> Result<(Vec<u8>, Vec<String>), OpcError> {
    const PART: &str = "word/document.xml";
    let mut editor = Editor::open(package)?;
    list_starts(&mut editor)?;
    let mut warnings = Vec::new();
    let mut document = editor.tree(PART, &[])?;
    if let Some(records) = records
        && let Some(tree) = document.as_mut()
        && let Some(body) = tree.root.child_mut("w:body")
    {
        // Bind each PICF to the actual image in the generated package.
        // In particular, don't shift sizes when a drawing wasn't converted.
        let mut sizes = HashMap::new();
        let images = editor
            .relationships(PART)?
            .into_iter()
            .filter(|rel| !rel.external && rel.kind.ends_with("/image"));
        for (image, picture) in images.zip(&records.pictures) {
            if let Some(bytes) = editor.read(&image.target)?
                && records.matches(picture, &bytes)
            {
                sizes.insert(image.id, (picture.cx, picture.cy));
            }
        }
        restore_tables(body, &records.rows);
        restore_runs(body, &records, &sizes);
        if marked && !records.drawings.restore(&mut editor, body)? {
            warnings.push("部分浮动图片的锚点无法恢复，请保留原文件。".into());
        }
        if marked && !records.edge_drawings.restore_edges(&mut editor)? {
            warnings.push("部分页眉或页脚图片无法恢复，请保留原文件。".into());
        }
        records.lists.repair(&mut editor, body)?;
        restore_body(body, &records);
        if records.note_counts != [0, 0] {
            let mut marks = [0, 0];
            body.walk(&mut |e| match e.name() {
                "w:footnoteReference" => marks[0] += 1,
                "w:endnoteReference" => marks[1] += 1,
                _ => {}
            });
            if marks != records.note_counts {
                warnings.push("部分脚注或尾注没有恢复到原来的引用位置，请另存副本。".into());
            }
        }
        if records.has_review {
            match records
                .review
                .as_ref()
                .and_then(|review| review.apply(body))
            {
                Some(Some(comments)) => {
                    let target = editor.add(
                        "word/comments.xml",
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml",
                        comments.write().into_bytes(),
                    )?;
                    editor.relate(
                        PART,
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments",
                        &target,
                        false,
                    )?;
                }
                Some(None) => {}
                None => warnings
                    .push("部分批注或修订可能作为普通文字显示，保存会改变其原有标记。".into()),
            }
        }
    }
    if let Some(mut tree) = document {
        order_sections(&mut tree.root);
        editor.put_tree(PART, &tree)?;
    }
    Ok((editor.finish()?.bytes, warnings))
}

// rwml emits titlePg before pgSz and pgNumType after textDirection.
// Only normalize the converter's own output. An unedited DOCX can be
// saved straight from this package, without running the DOCX writer.
fn order_sections(node: &mut Elem) {
    if node.is("w:sectPr") {
        // CT_SectPr, restricted to the properties emitted by rwml. Preserve
        // the relative order of references of each kind (first/even/default).
        node.items_mut()
            .sort_by_key(|item| match item.as_elem().map(Elem::name) {
                Some("w:headerReference") => 0,
                Some("w:footerReference") => 1,
                Some("w:type") => 2,
                Some("w:pgSz") => 3,
                Some("w:pgMar") => 4,
                Some("w:pgNumType") => 5,
                Some("w:cols") => 6,
                Some("w:titlePg") => 7,
                Some("w:textDirection") => 8,
                Some("w:bidi") => 9,
                Some("w:docGrid") => 10,
                _ => 11,
            });
    } else {
        for child in node.elements_mut() {
            order_sections(child);
        }
    }
}

/// rwml supplies a grid by default. Remove it only where the original
/// row and cell counts match and every TC80 is explicitly borderless.
fn restore_tables(body: &mut Elem, rows: &[records::Row]) {
    let tables = body.elements().filter(|e| e.is("w:tbl"));
    let count = tables
        .flat_map(|table| table.elements())
        .filter(|e| e.is("w:tr"))
        .count();
    if count != rows.len() {
        return;
    }
    let mut rows = rows;
    for table in body.elements_mut().filter(|e| e.is("w:tbl")) {
        let (here, rest) = rows.split_at(table.children_named("w:tr").count());
        rows = rest;
        let Some(widths) = here.first().and_then(|row| row.widths.as_ref()) else {
            continue;
        };
        if !table.children_named("w:tr").zip(here).all(|(row, cells)| {
            cells.widths.as_ref() == Some(widths)
                && row.children_named("w:tc").count() == widths.len()
        }) {
            continue;
        }
        if let Some(props) = table.child_mut("w:tblPr") {
            props.remove("w:tblBorders");
        }
        if let Some((x, y)) = here[0].position
            && widths.len() == 1
            && widths[0] <= x.unsigned_abs()
            && here.iter().all(|row| row.position == Some((x, y)))
        {
            let props = table.child_or_insert("w:tblPr", &["w:tblPr", "w:tblGrid"]);
            position_table(props, x.into(), y.into());
            for row in table.elements_mut().filter(|e| e.is("w:tr")) {
                if let Some(cell) = row.child_mut("w:tc") {
                    cell.child_or_insert("w:tcPr", &["w:tcPr", "w:p"])
                        .child_or_insert("w:textDirection", &[])
                        .set_attr("w:val", "tbRl");
                }
            }
        }
        // The converter normalizes all tables to 9000 twips, even on
        // landscape paper. Preserve the original editable grid.
        if let Some(grid) = table.child_mut("w:tblGrid")
            && grid.children_named("w:gridCol").count() == widths.len()
        {
            for (col, twips) in grid
                .elements_mut()
                .filter(|e| e.is("w:gridCol"))
                .zip(widths)
            {
                col.set_attr("w:w", twips.to_string());
            }
        }
    }
}

fn position_table(props: &mut Elem, x: i32, y: i32) {
    let anchor = props.child_or_insert("w:tblpPr", &["w:tblpPr", "w:tblW"]);
    anchor.set_attr("w:horzAnchor", "margin");
    anchor.set_attr("w:vertAnchor", "margin");
    anchor.set_attr("w:tblpX", x.to_string());
    anchor.set_attr("w:tblpY", y.to_string());
}

fn restore_runs(elem: &mut Elem, records: &Records, sizes: &HashMap<String, (u32, u32)>) {
    if elem.is("w:r")
        && let Some(text) = elem.child("w:t")
    {
        let faces = records
            .runs
            .get(&text.text())
            .copied()
            .flatten()
            .unwrap_or_default();
        if records.fonts.is_empty() && faces == records::Faces::default() {
            return;
        }
        let defaults = records.default_faces;
        let font = |id: u16| records.fonts.get(usize::from(id));
        let props = elem.child_or_insert("w:rPr", &["w:rPr", "w:t"]);
        let fonts = props.child_or_insert(
            "w:rFonts",
            &[
                "w:rStyle",
                "w:rFonts",
                "w:b",
                "w:i",
                "w:strike",
                "w:color",
                "w:sz",
                "w:u",
                "w:highlight",
                "w:vertAlign",
            ],
        );
        if fonts.attr("w:ascii").is_none()
            && let Some(name) = faces.latin.or(defaults.latin).and_then(font)
        {
            fonts.set_attr("w:ascii", name);
            fonts.set_attr("w:hAnsi", name);
        }
        if fonts.attr("w:eastAsia").is_none()
            && let Some(name) = faces.east_asia.or(defaults.east_asia).and_then(font)
        {
            fonts.set_attr("w:eastAsia", name);
        }
        let order = [
            "w:rStyle",
            "w:rFonts",
            "w:b",
            "w:i",
            "w:strike",
            "w:color",
            "w:spacing",
            "w:w",
            "w:position",
            "w:sz",
            "w:highlight",
            "w:u",
            "w:vertAlign",
        ];
        for (name, value) in [
            ("w:w", faces.width.map(i32::from)),
            ("w:spacing", faces.spacing.map(i32::from)),
            ("w:position", faces.position.map(i32::from)),
        ] {
            if let Some(value) = value {
                props
                    .child_or_insert(name, &order)
                    .set_attr("w:val", value.to_string());
            }
        }
    }
    if elem.is("wp:inline")
        && let Some(id) = elem
            .at(&[
                "a:graphic",
                "a:graphicData",
                "pic:pic",
                "pic:blipFill",
                "a:blip",
            ])
            .and_then(|blip| blip.attr("r:embed"))
        && let Some((cx, cy)) = sizes.get(id)
    {
        for path in [
            &["wp:extent"][..],
            &[
                "a:graphic",
                "a:graphicData",
                "pic:pic",
                "pic:spPr",
                "a:xfrm",
                "a:ext",
            ],
        ] {
            if let Some(extent) = elem.at_mut(path) {
                extent.set_attr("cx", cx.to_string());
                extent.set_attr("cy", cy.to_string());
            }
        }
    }
    for child in elem.elements_mut() {
        restore_runs(child, records, sizes);
    }
}

fn contents(elem: &Elem) -> String {
    if elem.is("w:t") {
        return elem.text();
    }
    elem.elements().map(contents).collect()
}

fn restore_body(body: &mut Elem, records: &Records) {
    use records::Part;
    let mut blocks = body.elements().filter(|e| e.is("w:p") || e.is("w:tbl"));
    for part in &records.main {
        let ok = match part {
            Part::Text => blocks.next().is_some_and(|e| e.is("w:p")),
            Part::Table => blocks.next().is_some_and(|e| e.is("w:tbl")),
            Part::Blank { .. } => true,
        };
        if !ok {
            return;
        }
    }
    let margin = match (blocks.next(), &records.margin) {
        (Some(table), Some(margin))
            if table.is("w:tbl")
                && blocks.next().is_none()
                && table
                    .child("w:tblGrid")
                    .is_some_and(|g| g.children_named("w:gridCol").count() == 1)
                && contents(table) == margin.text
                && margin_rows(table, records).is_some()
                && matches!(records.main.first(), Some(Part::Text)) =>
        {
            Some(margin)
        }
        (None, _) => None,
        _ => return,
    };
    drop(blocks);
    if records.main.is_empty() {
        return;
    }
    let pitch = body
        .at(&["w:sectPr", "w:docGrid"])
        .filter(|grid| matches!(grid.attr("w:type"), Some("lines" | "linesAndChars")))
        .and_then(|grid| grid.attr("w:linePitch")?.parse::<u32>().ok())
        .filter(|pitch| (1..=31680).contains(pitch));
    let mut items = std::mem::take(body.items_mut()).into_iter();
    let mut restored = Vec::new();
    for part in &records.main {
        if let Part::Blank { size, multiple, .. } = *part {
            let mut p = Elem::new(body.scope(), "w:p");
            if let Some(pitch) = pitch
                && (1..=2400).contains(&multiple)
            {
                // Half-point character size, a grid pitch in twips and
                // automatic line spacing in 240ths of a line.
                let lines = (u32::from(size) * 10).div_ceil(pitch).max(1);
                let height = (lines * pitch * u32::from(multiple) / 240).clamp(1, 31680);
                let spacing = p
                    .child_or_insert("w:pPr", &[])
                    .child_or_insert("w:spacing", &[]);
                spacing.set_attr("w:lineRule", "exact");
                spacing.set_attr("w:line", height.to_string());
            }
            restored.push(p.into());
        } else {
            for item in items.by_ref() {
                let block = item.is("w:p") || item.is("w:tbl");
                restored.push(item);
                if block {
                    break;
                }
            }
        }
    }
    restored.extend(items);
    if let Some(margin) = margin
        && let Some(at) = restored.iter().rposition(|item| item.is("w:tbl"))
        && let Some(first) = restored.iter().position(|item| item.is("w:p"))
        && let Some(table) = restored[at].as_elem_mut()
    {
        let rows = margin_rows(table, records).unwrap_or_default();
        let width = table
            .at(&["w:tblGrid", "w:gridCol"])
            .and_then(|c| c.attr("w:w"))
            .map(str::to_owned);
        let props = table.child_or_insert("w:tblPr", &["w:tblPr", "w:tblGrid"]);
        if let Some(width) = &width {
            let size = props.child_or_insert("w:tblW", &["w:tblW", "w:tblBorders", "w:tblLayout"]);
            size.set_attr("w:w", width);
            size.set_attr("w:type", "dxa");
            props
                .child_or_insert("w:tblLayout", &[])
                .set_attr("w:type", "fixed");
        }
        position_table(props, margin.x, margin.y);
        let mut room = margin.height;
        for (row, original) in table.elements_mut().filter(|e| e.is("w:tr")).zip(rows) {
            let height = u32::from(original.vertical_height.unwrap_or_default()).min(room);
            if height > 0 {
                let size = row
                    .child_or_insert("w:trPr", &["w:trPr", "w:tc"])
                    .child_or_insert("w:trHeight", &["w:cantSplit", "w:trHeight", "w:tblHeader"]);
                size.set_attr("w:val", height.to_string());
                size.set_attr("w:hRule", "exact");
                room -= height;
            }
            if let Some(cell) = row.at_mut(&["w:tc", "w:tcPr"]) {
                if let Some(width) = &width {
                    let size = cell.child_or_insert("w:tcW", &["w:tcW", "w:textDirection"]);
                    size.set_attr("w:w", width);
                    size.set_attr("w:type", "dxa");
                }
                cell.child_or_insert("w:textDirection", &[])
                    .set_attr("w:val", "tbRl");
            }
        }
        let table = restored.remove(at);
        restored.insert(first + 1, table);
    }
    *body.items_mut() = restored;
}

fn margin_rows<'a>(table: &Elem, records: &'a Records) -> Option<&'a [records::Row]> {
    let count = table.children_named("w:tr").count();
    let start = records.rows.len().checked_sub(count)?;
    let rows = &records.rows[start..];
    rows.iter()
        .all(|row| row.vertical_height.is_some() && row.widths.is_some())
        .then_some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_ooxml::tree::Tree;
    use records::{Margin, Part, Row};

    #[test]
    fn conversion_orders_the_last_and_intermediate_sections() {
        let section = r#"<w:sectPr><w:type/><w:headerReference w:type="even"/><w:footerReference/>
            <w:headerReference w:type="default"/><w:titlePg/><w:pgSz/><w:pgMar/>
            <w:textDirection/><w:bidi/><w:pgNumType/><w:cols/><w:docGrid/></w:sectPr>"#;
        let xml = format!(
            r#"<w:body xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:p><w:pPr>{section}</w:pPr></w:p>{section}</w:body>"#
        );
        let mut tree = Tree::parse(xml.as_bytes(), &[]).unwrap();
        order_sections(&mut tree.root);
        for sect in [
            tree.root.at(&["w:p", "w:pPr", "w:sectPr"]).unwrap(),
            tree.root.child("w:sectPr").unwrap(),
        ] {
            assert_eq!(
                sect.elements().map(Elem::name).collect::<Vec<_>>(),
                [
                    "w:headerReference",
                    "w:headerReference",
                    "w:footerReference",
                    "w:type",
                    "w:pgSz",
                    "w:pgMar",
                    "w:pgNumType",
                    "w:cols",
                    "w:titlePg",
                    "w:textDirection",
                    "w:bidi",
                    "w:docGrid"
                ]
            );
            assert_eq!(
                sect.children_named("w:headerReference")
                    .filter_map(|reference| reference.attr("w:type"))
                    .collect::<Vec<_>>(),
                ["even", "default"]
            );
        }
    }

    #[test]
    fn moves_only_a_matching_margin_story_and_keeps_the_blank_line() {
        let xml = r#"<w:body xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:p><w:r><w:t>Title</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>Section</w:t></w:r></w:p>
            <w:tbl><w:tblPr><w:tblBorders/></w:tblPr><w:tblGrid><w:gridCol w:w="9000"/></w:tblGrid>
              <w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>Mark</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl>
            <w:sectPr><w:docGrid w:type="lines" w:linePitch="300"/></w:sectPr>
            </w:body>"#;
        for (note, matches) in [("Mark", true), ("Other", false)] {
            let mut data = Records::default();
            data.main.extend([
                Part::Text,
                Part::Blank {
                    at: 0,
                    size: 40,
                    multiple: 360,
                },
                Part::Text,
            ]);
            data.rows.push(Row {
                position: None,
                widths: Some(vec![480]),
                vertical_height: Some(1000),
            });
            data.margin = Some(Margin {
                x: -900,
                y: 0,
                height: 1200,
                text: note.into(),
            });

            let mut tree = Tree::parse(xml.as_bytes(), &[]).unwrap();
            let body = &mut tree.root;
            restore_tables(body, &data.rows);
            restore_body(body, &data);
            let table = body.child("w:tbl").unwrap();
            assert!(table.at(&["w:tblPr", "w:tblBorders"]).is_none());
            assert_eq!(table.at(&["w:tblPr", "w:tblpPr"]).is_some(), matches);
            assert!(contents(body).contains("Section"));
            if matches {
                assert!(body.elements().nth(1).unwrap().is("w:tbl"));
                let blank = body.children_named("w:p").nth(1).unwrap();
                assert_eq!(
                    blank.at(&["w:pPr", "w:spacing"]).unwrap().attr("w:line"),
                    Some("900")
                );
                assert_eq!(
                    table
                        .at(&["w:tr", "w:trPr", "w:trHeight"])
                        .unwrap()
                        .attr("w:val"),
                    Some("1000")
                );
            }
        }
    }
}
