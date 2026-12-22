//! Writing a document as a DOCX package.

use crate::DocxError;
use crate::package::PackageWriter;
use crate::units::{MAX_TWIPS, half_points, line_240ths, twips, unsigned_twips};
use crate::vocab::*;
use crate::xml::Writer;
use kernova_document::{
    Alignment, Document, ImageId, InlineImage, LineSpacing, ListId, ListKind, PagePart, PageText,
    Paragraph, ParagraphProps, Run, RunProps, Style, StyleId, StyleKind, TableDef, VerticalAlign,
};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) fn export(doc: &Document) -> Result<Vec<u8>, DocxError> {
    let numbering = NumberingIds::new(doc);
    let mut links = Links::default();
    let mut pictures = Pictures::new(doc);
    let pages = page_parts(doc);
    let document_xml = document_part(doc, &numbering, &mut links, &mut pictures, &pages);
    let has_numbering = !numbering.ids.is_empty();

    let mut package = PackageWriter::new();
    package.add(
        "[Content_Types].xml",
        &content_types(has_numbering, &pictures.formats(doc), &pages),
    )?;
    package.add("_rels/.rels", &package_rels())?;
    package.add("docProps/core.xml", &core_properties(doc))?;
    package.add("docProps/app.xml", &app_properties())?;
    package.add("word/document.xml", &document_xml)?;
    package.add(
        "word/_rels/document.xml.rels",
        &document_rels(has_numbering, &links, &pictures, &pages),
    )?;
    for part in &pages {
        package.add(&format!("word/{}", part.name), &part.xml)?;
    }
    for (id, (_, part)) in &pictures.parts {
        if let Some(image) = doc.image(*id) {
            package.add_stored(&format!("word/{part}"), &image.bytes)?;
        }
    }
    package.add("word/styles.xml", &styles_part(doc))?;
    package.add("word/settings.xml", &settings_part())?;
    if has_numbering {
        package.add("word/numbering.xml", &numbering_part(doc, &numbering))?;
    }
    Ok(package.finish()?)
}

/// Relationship ids of the parts the main document always refers to.
const RID_STYLES: &str = "rId1";
const RID_SETTINGS: &str = "rId2";
const RID_NUMBERING: &str = "rId3";

/// External hyperlink targets and their relationship ids.
#[derive(Default)]
struct Links {
    ids: HashMap<String, String>,
    ordered: Vec<(String, String)>,
}

impl Links {
    fn id(&mut self, target: &str) -> String {
        if let Some(id) = self.ids.get(target) {
            return id.clone();
        }
        let id = format!("rId{}", 10 + self.ordered.len());
        self.ids.insert(target.to_owned(), id.clone());
        self.ordered.push((id.clone(), target.to_owned()));
        id
    }
}

/// A header or footer part.
struct PageTextPart {
    id: String,
    name: String,
    footer: bool,
    /// `default`, or `first` for the first page's.
    which: &'static str,
    xml: String,
}

/// The header and footer parts: the pages' own and, when the first page
/// shows neither, an empty pair for it.
fn page_parts(doc: &Document) -> Vec<PageTextPart> {
    let header_footer = doc.header_footer();
    let mut parts = Vec::new();
    let mut add = |footer: bool, which: &'static str, text: Option<&PageText>| {
        let kind = if footer { "footer" } else { "header" };
        let n = parts.len() + 1;
        parts.push(PageTextPart {
            id: format!("rIdPage{n}"),
            name: format!("{kind}{n}.xml"),
            footer,
            which,
            xml: page_text_part(footer, text),
        });
    };
    if let Some(header) = &header_footer.header {
        add(false, "default", Some(header));
    }
    if let Some(footer) = &header_footer.footer {
        add(true, "default", Some(footer));
    }
    if header_footer.different_first_page && !header_footer.is_empty() {
        add(false, "first", None);
        add(true, "first", None);
    }
    parts
}

/// A header or footer part: one paragraph, small text as Word's Header
/// style has, with the page number and count as fields.
fn page_text_part(footer: bool, text: Option<&PageText>) -> String {
    let mut w = Writer::new();
    let root = if footer { "w:ftr" } else { "w:hdr" };
    w.open(root, &[("xmlns:w", NS_W), ("xmlns:r", NS_R)]);
    w.open("w:p", &[]);
    if let Some(text) = text {
        let alignment = match text.alignment {
            Alignment::Center => Some("center"),
            Alignment::Right => Some("right"),
            _ => None,
        };
        if let Some(alignment) = alignment {
            w.open("w:pPr", &[]);
            w.empty("w:jc", &[("w:val", alignment)]);
            w.close("w:pPr");
        }
        let run = |w: &mut Writer, shown: &str| {
            w.open("w:r", &[]);
            w.open("w:rPr", &[]);
            w.empty("w:sz", &[("w:val", "18")]);
            w.empty("w:szCs", &[("w:val", "18")]);
            w.close("w:rPr");
            w.text_element("w:t", &[("xml:space", "preserve")], shown);
            w.close("w:r");
        };
        for part in &text.parts {
            match part {
                PagePart::Text(shown) => run(&mut w, shown),
                PagePart::PageNumber | PagePart::PageCount => {
                    let instruction = if *part == PagePart::PageNumber {
                        " PAGE "
                    } else {
                        " NUMPAGES "
                    };
                    w.open("w:fldSimple", &[("w:instr", instruction)]);
                    run(&mut w, "1");
                    w.close("w:fldSimple");
                }
            }
        }
    }
    w.close("w:p");
    w.close(root);
    w.finish()
}

/// The pictures the document shows, each a part of the package.
struct Pictures {
    /// The relationship id and the part name, from `word/`, of each picture.
    parts: BTreeMap<ImageId, (String, String)>,
    /// The last `wp:docPr` id given; each drawing needs its own.
    last_drawing: u32,
}

impl Pictures {
    fn new(doc: &Document) -> Self {
        let parts = doc
            .referenced_images()
            .into_iter()
            .filter_map(|id| Some((id, doc.image(id)?)))
            .zip(1..)
            .map(|((id, image), n)| {
                let part = format!("media/image{n}.{}", image.format.extension());
                (id, (format!("rIdImage{n}"), part))
            })
            .collect();
        Pictures {
            parts,
            last_drawing: 0,
        }
    }

    /// The extension and content type of each picture format in use.
    fn formats(&self, doc: &Document) -> BTreeMap<&'static str, &'static str> {
        self.parts
            .keys()
            .filter_map(|id| doc.image(*id))
            .map(|image| (image.format.extension(), image.format.mime_type()))
            .collect()
    }
}

/// `w:numId` for each list; `0` means "no list" in DOCX, so they start at 1.
struct NumberingIds {
    ids: BTreeMap<ListId, usize>,
}

impl NumberingIds {
    fn new(doc: &Document) -> Self {
        let ids = doc
            .lists()
            .keys()
            .zip(1..)
            .map(|(id, n)| (*id, n))
            .collect();
        NumberingIds { ids }
    }
}

fn content_types(
    has_numbering: bool,
    pictures: &BTreeMap<&str, &str>,
    pages: &[PageTextPart],
) -> String {
    const MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let mut w = Writer::new();
    w.open("Types", &[("xmlns", NS_CONTENT_TYPES)]);
    for (extension, content_type) in pictures {
        w.empty(
            "Default",
            &[("Extension", extension), ("ContentType", content_type)],
        );
    }
    w.empty(
        "Default",
        &[
            ("Extension", "rels"),
            (
                "ContentType",
                "application/vnd.openxmlformats-package.relationships+xml",
            ),
        ],
    );
    w.empty(
        "Default",
        &[("Extension", "xml"), ("ContentType", "application/xml")],
    );
    let mut parts = vec![
        ("/word/document.xml", format!("{MAIN}.document.main+xml")),
        ("/word/styles.xml", format!("{MAIN}.styles+xml")),
        ("/word/settings.xml", format!("{MAIN}.settings+xml")),
    ];
    if has_numbering {
        parts.push(("/word/numbering.xml", format!("{MAIN}.numbering+xml")));
    }
    let page_names: Vec<String> = pages.iter().map(|p| format!("/word/{}", p.name)).collect();
    for (part, name) in pages.iter().zip(&page_names) {
        let kind = if part.footer { "footer" } else { "header" };
        parts.push((name.as_str(), format!("{MAIN}.{kind}+xml")));
    }
    parts.push((
        "/docProps/core.xml",
        "application/vnd.openxmlformats-package.core-properties+xml".into(),
    ));
    parts.push((
        "/docProps/app.xml",
        "application/vnd.openxmlformats-officedocument.extended-properties+xml".into(),
    ));
    for (part, content_type) in &parts {
        w.empty(
            "Override",
            &[("PartName", part), ("ContentType", content_type)],
        );
    }
    w.close("Types");
    w.finish()
}

fn relationships(rels: &[(&str, &str, &str, bool)]) -> String {
    let mut w = Writer::new();
    w.open("Relationships", &[("xmlns", NS_RELS)]);
    for (id, kind, target, external) in rels {
        let mut attrs = vec![("Id", *id), ("Type", *kind), ("Target", *target)];
        if *external {
            attrs.push(("TargetMode", "External"));
        }
        w.empty("Relationship", &attrs);
    }
    w.close("Relationships");
    w.finish()
}

fn package_rels() -> String {
    relationships(&[
        ("rId1", REL_OFFICE_DOCUMENT, "word/document.xml", false),
        ("rId2", REL_CORE, "docProps/core.xml", false),
        ("rId3", REL_EXTENDED, "docProps/app.xml", false),
    ])
}

fn document_rels(
    has_numbering: bool,
    links: &Links,
    pictures: &Pictures,
    pages: &[PageTextPart],
) -> String {
    let mut rels = vec![
        (RID_STYLES, REL_STYLES, "styles.xml", false),
        (RID_SETTINGS, REL_SETTINGS, "settings.xml", false),
    ];
    if has_numbering {
        rels.push((RID_NUMBERING, REL_NUMBERING, "numbering.xml", false));
    }
    let targets: Vec<(String, String)> = links
        .ordered
        .iter()
        .map(|(id, target)| (id.clone(), encode_uri(target)))
        .collect();
    for (id, target) in &targets {
        rels.push((id, REL_HYPERLINK, target, true));
    }
    for (id, part) in pictures.parts.values() {
        rels.push((id, REL_IMAGE, part, false));
    }
    for part in pages {
        let kind = if part.footer { REL_FOOTER } else { REL_HEADER };
        rels.push((&part.id, kind, &part.name, false));
    }
    relationships(&rels)
}

/// Escapes the characters that may not appear in a URI, which Word rejects
/// in hyperlink targets. Everything else, including non-ASCII text, is kept.
fn encode_uri(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    for ch in target.trim().chars() {
        if ch.is_control()
            || matches!(
                ch,
                ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}'
            )
        {
            let mut buf = [0; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn core_properties(doc: &Document) -> String {
    let meta = doc.meta();
    let mut w = Writer::new();
    w.open(
        "cp:coreProperties",
        &[
            ("xmlns:cp", NS_CORE),
            ("xmlns:dc", NS_DC),
            ("xmlns:dcterms", NS_DCTERMS),
            ("xmlns:xsi", NS_XSI),
        ],
    );
    let fields = [
        ("dc:title", &meta.title),
        ("dc:subject", &meta.subject),
        ("dc:creator", &meta.author),
        ("cp:keywords", &meta.keywords),
        ("dc:description", &meta.description),
    ];
    for (name, value) in fields {
        if let Some(value) = value {
            w.text_element(name, &[], value);
        }
    }
    w.close("cp:coreProperties");
    w.finish()
}

fn app_properties() -> String {
    let mut w = Writer::new();
    w.open("Properties", &[("xmlns", NS_EXTENDED)]);
    w.text_element("Application", &[], "Kernova");
    w.close("Properties");
    w.finish()
}

fn settings_part() -> String {
    let mut w = Writer::new();
    w.open("w:settings", &[("xmlns:w", NS_W)]);
    w.empty("w:defaultTabStop", &[("w:val", "420")]);
    w.empty(
        "w:characterSpacingControl",
        &[("w:val", "compressPunctuation")],
    );
    w.open("w:compat", &[]);
    w.empty(
        "w:compatSetting",
        &[
            ("w:name", "compatibilityMode"),
            ("w:uri", "http://schemas.microsoft.com/office/word"),
            ("w:val", "15"),
        ],
    );
    w.close("w:compat");
    w.close("w:settings");
    w.finish()
}

fn document_part(
    doc: &Document,
    numbering: &NumberingIds,
    links: &mut Links,
    pictures: &mut Pictures,
    pages: &[PageTextPart],
) -> String {
    let mut w = Writer::new();
    w.open(
        "w:document",
        &[
            ("xmlns:w", NS_W),
            ("xmlns:r", NS_R),
            ("xmlns:wp", NS_WP),
            ("xmlns:a", NS_A),
            ("xmlns:pic", NS_PIC),
        ],
    );
    w.open("w:body", &[]);
    let paragraphs: Vec<&Paragraph> = doc.paragraphs().map(|(_, p)| p).collect();
    let mut index = 0;
    while index < paragraphs.len() {
        let table = paragraphs[index]
            .cell
            .and_then(|cell| Some((cell.table, doc.table(cell.table)?)));
        let Some((id, table)) = table else {
            write_paragraph(&mut w, paragraphs[index], numbering, links, pictures);
            index += 1;
            continue;
        };
        let end = paragraphs[index..]
            .iter()
            .position(|p| p.cell.is_none_or(|cell| cell.table != id))
            .map_or(paragraphs.len(), |len| index + len);
        let mut context = Context {
            numbering,
            links,
            pictures,
        };
        write_table(&mut w, table, &paragraphs[index..end], &mut context);
        index = end;
    }
    // Word wants a paragraph after a table that ends the body.
    if paragraphs.last().is_some_and(|p| p.cell.is_some()) {
        w.empty("w:p", &[]);
    }
    write_section(&mut w, doc, pages);
    w.close("w:body");
    w.close("w:document");
    w.finish()
}

/// What writing paragraphs needs besides the writer.
struct Context<'a> {
    numbering: &'a NumberingIds,
    links: &'a mut Links,
    pictures: &'a mut Pictures,
}

/// A table with its grid, borders and heading rows, and the paragraphs of
/// its cells, which are in reading order.
fn write_table(w: &mut Writer, table: &TableDef, paragraphs: &[&Paragraph], context: &mut Context) {
    let border = if table.borders { "single" } else { "nil" };
    w.open("w:tbl", &[]);
    w.open("w:tblPr", &[]);
    w.empty("w:tblW", &[("w:w", "0"), ("w:type", "auto")]);
    w.open("w:tblBorders", &[]);
    for side in [
        "w:top",
        "w:left",
        "w:bottom",
        "w:right",
        "w:insideH",
        "w:insideV",
    ] {
        w.empty(
            side,
            &[
                ("w:val", border),
                ("w:sz", "4"),
                ("w:space", "0"),
                ("w:color", "auto"),
            ],
        );
    }
    w.close("w:tblBorders");
    w.empty("w:tblLayout", &[("w:type", "fixed")]);
    w.close("w:tblPr");
    w.open("w:tblGrid", &[]);
    let widths: Vec<String> = table
        .columns
        .iter()
        .map(|column| unsigned_twips(column.width).max(1).to_string())
        .collect();
    for width in &widths {
        w.empty("w:gridCol", &[("w:w", width)]);
    }
    w.close("w:tblGrid");
    let in_cell = |paragraph: &&Paragraph, row: u64, column: u64| {
        paragraph
            .cell
            .is_some_and(|cell| cell.row == row && cell.column == column)
    };
    let mut rest = paragraphs;
    let grid = table.area_grid();
    for (row_index, row) in table.rows.iter().enumerate() {
        w.open("w:tr", &[]);
        if row.header {
            w.open("w:trPr", &[]);
            w.empty("w:tblHeader", &[]);
            w.close("w:trPr");
        }
        for (column_index, column) in table.columns.iter().enumerate() {
            let (rows, columns) = grid.area_at(row_index, column_index);
            // Columns a merged cell takes after its first are part of it.
            if column_index != columns.start {
                continue;
            }
            let width: f32 = table.columns[columns.clone()].iter().map(|c| c.width).sum();
            let width = unsigned_twips(width).max(1).to_string();
            let span = columns.len().to_string();
            w.open("w:tc", &[]);
            w.open("w:tcPr", &[]);
            w.empty("w:tcW", &[("w:w", &width), ("w:type", "dxa")]);
            if columns.len() > 1 {
                w.empty("w:gridSpan", &[("w:val", &span)]);
            }
            if rows.len() > 1 {
                if row_index == rows.start {
                    w.empty("w:vMerge", &[("w:val", "restart")]);
                } else {
                    w.empty("w:vMerge", &[]);
                }
            }
            w.close("w:tcPr");
            // Below its first row a merged cell holds only an empty paragraph.
            if row_index != rows.start {
                w.empty("w:p", &[]);
                w.close("w:tc");
                continue;
            }
            let count = rest
                .iter()
                .take_while(|p| in_cell(p, row.id, column.id))
                .count();
            // A cell must end with a paragraph.
            if count == 0 {
                w.empty("w:p", &[]);
            }
            for paragraph in &rest[..count] {
                write_paragraph(
                    w,
                    paragraph,
                    context.numbering,
                    context.links,
                    context.pictures,
                );
            }
            rest = &rest[count..];
            w.close("w:tc");
        }
        w.close("w:tr");
    }
    w.close("w:tbl");
}

fn write_section(w: &mut Writer, doc: &Document, pages: &[PageTextPart]) {
    let page = doc.page();
    let width = unsigned_twips(page.width).max(1);
    let height = unsigned_twips(page.height).max(1);
    let (width, height) = (width.to_string(), height.to_string());
    let m = page.margins;
    let margins = [
        ("w:top", twips(m.top)),
        ("w:right", unsigned_twips(m.right)),
        ("w:bottom", twips(m.bottom)),
        ("w:left", unsigned_twips(m.left)),
        ("w:header", unsigned_twips(m.header)),
        ("w:footer", unsigned_twips(m.footer)),
        ("w:gutter", 0),
    ]
    .map(|(name, value)| (name, value.to_string()));

    w.open("w:sectPr", &[]);
    // Header references come first, then footer references.
    for footer in [false, true] {
        for part in pages.iter().filter(|part| part.footer == footer) {
            let name = if footer {
                "w:footerReference"
            } else {
                "w:headerReference"
            };
            w.empty(name, &[("w:type", part.which), ("r:id", &part.id)]);
        }
    }
    let mut size = vec![("w:w", width.as_str()), ("w:h", height.as_str())];
    if page.is_landscape() {
        size.push(("w:orient", "landscape"));
    }
    w.empty("w:pgSz", &size);
    let margins: Vec<(&str, &str)> = margins.iter().map(|(k, v)| (*k, v.as_str())).collect();
    w.empty("w:pgMar", &margins);
    if doc.header_footer().different_first_page {
        w.empty("w:titlePg", &[]);
    }
    w.close("w:sectPr");
}

fn write_paragraph(
    w: &mut Writer,
    paragraph: &Paragraph,
    numbering: &NumberingIds,
    links: &mut Links,
    pictures: &mut Pictures,
) {
    w.open("w:p", &[]);
    let style = (paragraph.style != StyleId::NORMAL).then_some(&paragraph.style);
    let list = paragraph
        .list
        .and_then(|list| Some((*numbering.ids.get(&list.list)?, list.level.min(8))));
    write_paragraph_props(
        w,
        &paragraph.props,
        ParagraphExtras {
            style,
            list,
            ..Default::default()
        },
    );
    let runs = &paragraph.runs;
    let mut i = 0;
    while i < runs.len() {
        let link = runs[i].props.link.as_deref().map(str::trim);
        let Some(link) = link.filter(|link| !link.is_empty() && *link != "#") else {
            write_run(w, &runs[i], pictures);
            i += 1;
            continue;
        };
        let end = runs[i..]
            .iter()
            .position(|run| run.props.link != runs[i].props.link)
            .map_or(runs.len(), |n| i + n);
        match link.strip_prefix('#') {
            Some(anchor) => w.open("w:hyperlink", &[("w:anchor", anchor)]),
            None => {
                let id = links.id(link);
                w.open("w:hyperlink", &[("r:id", &id)]);
            }
        }
        for run in &runs[i..end] {
            write_run(w, run, pictures);
        }
        w.close("w:hyperlink");
        i = end;
    }
    w.close("w:p");
}

fn write_run(w: &mut Writer, run: &Run, pictures: &mut Pictures) {
    w.open("w:r", &[]);
    write_run_props(w, &run.props, true);
    if let Some(image) = &run.props.image {
        for _ in run.text.chars() {
            write_drawing(w, image, pictures);
        }
        w.close("w:r");
        return;
    }
    let mut text = String::new();
    let flush = |w: &mut Writer, text: &mut String| {
        if !text.is_empty() {
            w.text_element("w:t", &[("xml:space", "preserve")], text);
            text.clear();
        }
    };
    for ch in run.text.chars() {
        match ch {
            '\n' => {
                flush(w, &mut text);
                w.empty("w:br", &[]);
            }
            '\t' => {
                flush(w, &mut text);
                w.empty("w:tab", &[]);
            }
            '\u{c}' => {
                flush(w, &mut text);
                w.empty("w:br", &[("w:type", "page")]);
            }
            '\r' => {}
            ch => text.push(ch),
        }
    }
    flush(w, &mut text);
    w.close("w:r");
}

/// Paragraph properties that live outside [`ParagraphProps`].
#[derive(Default)]
struct ParagraphExtras<'a> {
    style: Option<&'a StyleId>,
    /// `w:numId` and level.
    list: Option<(usize, u8)>,
    bottom_border: bool,
    outline_level: Option<u8>,
}

fn on_off(w: &mut Writer, name: &str, value: Option<bool>) {
    match value {
        Some(true) => w.empty(name, &[]),
        Some(false) => w.empty(name, &[("w:val", "0")]),
        None => {}
    }
}

/// Writes `w:pPr`, in the child order the schema demands, or nothing if
/// there is nothing to say.
fn write_paragraph_props(w: &mut Writer, props: &ParagraphProps, extras: ParagraphExtras<'_>) {
    let mut p = Writer::fragment();
    if let Some(style) = extras.style {
        p.empty("w:pStyle", &[("w:val", style.as_str())]);
    }
    on_off(&mut p, "w:keepNext", props.keep_with_next);
    on_off(&mut p, "w:keepLines", props.keep_lines);
    on_off(&mut p, "w:pageBreakBefore", props.page_break_before);
    on_off(&mut p, "w:widowControl", props.widow_control);
    if let Some((num_id, level)) = extras.list {
        p.open("w:numPr", &[]);
        p.empty("w:ilvl", &[("w:val", &level.to_string())]);
        p.empty("w:numId", &[("w:val", &num_id.to_string())]);
        p.close("w:numPr");
    }
    if extras.bottom_border {
        p.open("w:pBdr", &[]);
        p.empty(
            "w:bottom",
            &[
                ("w:val", "single"),
                ("w:sz", "6"),
                ("w:space", "1"),
                ("w:color", "auto"),
            ],
        );
        p.close("w:pBdr");
    }

    let mut spacing: Vec<(&str, String)> = Vec::new();
    if let Some(before) = props.space_before {
        spacing.push(("w:before", unsigned_twips(before).to_string()));
    }
    if let Some(after) = props.space_after {
        spacing.push(("w:after", unsigned_twips(after).to_string()));
    }
    match props.line_spacing {
        Some(LineSpacing::Multiple(multiple)) => {
            spacing.push(("w:line", line_240ths(multiple).to_string()));
            spacing.push(("w:lineRule", "auto".into()));
        }
        Some(LineSpacing::Exact(points)) => {
            spacing.push(("w:line", unsigned_twips(points).max(1).to_string()));
            spacing.push(("w:lineRule", "exact".into()));
        }
        Some(LineSpacing::AtLeast(points)) => {
            spacing.push(("w:line", unsigned_twips(points).to_string()));
            spacing.push(("w:lineRule", "atLeast".into()));
        }
        None => {}
    }
    if !spacing.is_empty() {
        let attrs: Vec<(&str, &str)> = spacing.iter().map(|(k, v)| (*k, v.as_str())).collect();
        p.empty("w:spacing", &attrs);
    }

    let mut ind: Vec<(&str, String)> = Vec::new();
    if let Some(left) = props.indent_left {
        ind.push(("w:left", twips(left).to_string()));
    }
    if let Some(right) = props.indent_right {
        ind.push(("w:right", twips(right).to_string()));
    }
    if let Some(first) = props.first_line_indent {
        let value = twips(first);
        if value < 0 {
            ind.push(("w:hanging", (-value).min(MAX_TWIPS).to_string()));
        } else {
            ind.push(("w:firstLine", value.to_string()));
        }
    }
    if !ind.is_empty() {
        let attrs: Vec<(&str, &str)> = ind.iter().map(|(k, v)| (*k, v.as_str())).collect();
        p.empty("w:ind", &attrs);
    }

    if let Some(alignment) = props.alignment {
        let value = match alignment {
            Alignment::Left => "left",
            Alignment::Center => "center",
            Alignment::Right => "right",
            Alignment::Justify => "both",
        };
        p.empty("w:jc", &[("w:val", value)]);
    }
    if let Some(level) = extras.outline_level {
        p.empty("w:outlineLvl", &[("w:val", &level.min(8).to_string())]);
    }
    if !p.is_empty() {
        w.open("w:pPr", &[]);
        w.raw(p);
        w.close("w:pPr");
    }
}

fn highlight_name(color: kernova_document::Color) -> Option<&'static str> {
    HIGHLIGHT_COLORS
        .iter()
        .find(|(_, named)| *named == color)
        .map(|(name, _)| *name)
}

/// Writes `w:rPr`, in the child order the schema demands, or nothing if
/// there is nothing to say.
/// The largest extent DrawingML allows, in EMU.
const MAX_EXTENT_EMU: u64 = 27_273_042_316_900;

/// An inline image as DrawingML, in the form Word writes a picture placed
/// in line with text.
fn write_drawing(w: &mut Writer, image: &InlineImage, pictures: &mut Pictures) {
    let Some((rel, part)) = pictures.parts.get(&image.image).cloned() else {
        return;
    };
    pictures.last_drawing += 1;
    let id = pictures.last_drawing.to_string();
    // DrawingML extents run from 0 to 27 273 042 316 900; Word refuses the
    // file over anything else, NaN and infinity included.
    let emu = |points: f32| {
        let emu = (points as f64 * 12_700.0).round();
        let emu = if emu.is_nan() { 0.0 } else { emu };
        (emu.clamp(0.0, MAX_EXTENT_EMU as f64) as u64).to_string()
    };
    let (cx, cy) = (emu(image.width), emu(image.height));
    let name = format!("图片 {id}");
    let file = part.rsplit('/').next().unwrap_or_default().to_owned();
    w.open("w:drawing", &[]);
    w.open(
        "wp:inline",
        &[
            ("distT", "0"),
            ("distB", "0"),
            ("distL", "0"),
            ("distR", "0"),
        ],
    );
    w.empty("wp:extent", &[("cx", &cx), ("cy", &cy)]);
    w.empty("wp:docPr", &[("id", &id), ("name", &name)]);
    w.open("wp:cNvGraphicFramePr", &[]);
    w.empty("a:graphicFrameLocks", &[("noChangeAspect", "1")]);
    w.close("wp:cNvGraphicFramePr");
    w.open("a:graphic", &[]);
    w.open("a:graphicData", &[("uri", NS_PIC)]);
    w.open("pic:pic", &[]);
    w.open("pic:nvPicPr", &[]);
    w.empty("pic:cNvPr", &[("id", "0"), ("name", &file)]);
    w.empty("pic:cNvPicPr", &[]);
    w.close("pic:nvPicPr");
    w.open("pic:blipFill", &[]);
    w.empty("a:blip", &[("r:embed", &rel)]);
    w.open("a:stretch", &[]);
    w.empty("a:fillRect", &[]);
    w.close("a:stretch");
    w.close("pic:blipFill");
    w.open("pic:spPr", &[]);
    w.open("a:xfrm", &[]);
    w.empty("a:off", &[("x", "0"), ("y", "0")]);
    w.empty("a:ext", &[("cx", &cx), ("cy", &cy)]);
    w.close("a:xfrm");
    w.open("a:prstGeom", &[("prst", "rect")]);
    w.empty("a:avLst", &[]);
    w.close("a:prstGeom");
    w.close("pic:spPr");
    w.close("pic:pic");
    w.close("a:graphicData");
    w.close("a:graphic");
    w.close("wp:inline");
    w.close("w:drawing");
}

fn write_run_props(w: &mut Writer, props: &RunProps, with_style: bool) {
    let mut r = Writer::fragment();
    if with_style && let Some(style) = &props.style {
        r.empty("w:rStyle", &[("w:val", style.as_str())]);
    }
    let mut fonts = Vec::new();
    if let Some(font) = &props.font_family {
        fonts.push(("w:ascii", font.as_str()));
        fonts.push(("w:hAnsi", font.as_str()));
    }
    if let Some(font) = &props.font_family_east_asia {
        fonts.push(("w:eastAsia", font.as_str()));
    }
    if !fonts.is_empty() {
        r.empty("w:rFonts", &fonts);
    }
    on_off(&mut r, "w:b", props.bold);
    on_off(&mut r, "w:bCs", props.bold);
    on_off(&mut r, "w:i", props.italic);
    on_off(&mut r, "w:iCs", props.italic);
    on_off(&mut r, "w:strike", props.strikethrough);
    if let Some(color) = props.color {
        r.empty("w:color", &[("w:val", &color.to_hex())]);
    }
    if let Some(size) = props.font_size {
        let size = half_points(size).to_string();
        r.empty("w:sz", &[("w:val", &size)]);
        r.empty("w:szCs", &[("w:val", &size)]);
    }
    let highlight = props.highlight.map(|color| (color, highlight_name(color)));
    if let Some((_, Some(name))) = highlight {
        r.empty("w:highlight", &[("w:val", name)]);
    }
    match props.underline {
        Some(true) => r.empty("w:u", &[("w:val", "single")]),
        Some(false) => r.empty("w:u", &[("w:val", "none")]),
        None => {}
    }
    if let Some((color, None)) = highlight {
        r.empty(
            "w:shd",
            &[
                ("w:val", "clear"),
                ("w:color", "auto"),
                ("w:fill", &color.to_hex()),
            ],
        );
    }
    if let Some(align) = props.vertical_align {
        let value = match align {
            VerticalAlign::Baseline => "baseline",
            VerticalAlign::Superscript => "superscript",
            VerticalAlign::Subscript => "subscript",
        };
        r.empty("w:vertAlign", &[("w:val", value)]);
    }
    if !r.is_empty() {
        w.open("w:rPr", &[]);
        w.raw(r);
        w.close("w:rPr");
    }
}

fn styles_part(doc: &Document) -> String {
    let mut w = Writer::new();
    w.open("w:styles", &[("xmlns:w", NS_W)]);
    w.open("w:docDefaults", &[]);
    w.open("w:rPrDefault", &[]);
    w.open("w:rPr", &[]);
    w.empty(
        "w:lang",
        &[
            ("w:val", "en-US"),
            ("w:eastAsia", "zh-CN"),
            ("w:bidi", "ar-SA"),
        ],
    );
    w.close("w:rPr");
    w.close("w:rPrDefault");
    // Word has widow control on unless told otherwise.
    w.open("w:pPrDefault", &[]);
    w.open("w:pPr", &[]);
    on_off(&mut w, "w:widowControl", Some(false));
    w.close("w:pPr");
    w.close("w:pPrDefault");
    w.close("w:docDefaults");

    let styles = doc.styles();
    // Normal first, as Word writes it; the rest in id order.
    let ordered = styles
        .get(&StyleId::NORMAL)
        .into_iter()
        .chain(styles.iter().filter(|style| style.id != StyleId::NORMAL));
    let mut names = HashSet::new();
    for style in ordered {
        write_style(&mut w, doc, style, &mut names);
    }
    w.close("w:styles");
    w.finish()
}

fn write_style(w: &mut Writer, doc: &Document, style: &Style, names: &mut HashSet<String>) {
    let builtin_name = word_builtin_name(&style.id);
    let is_builtin = builtin_name.is_some();
    let mut name = builtin_name.unwrap_or_else(|| style.name.trim().to_owned());
    if name.is_empty() {
        name = style.id.as_str().to_owned();
    }
    // Word expects names to be unique; a custom style that took a built-in
    // name would hide the built-in one.
    let taken = |name: &str, names: &HashSet<String>| {
        names.contains(&name.to_lowercase())
            || (!is_builtin && builtin_for_name(name, style.kind).is_some())
    };
    if taken(&name, names) {
        name = format!("{name} ({})", style.id);
    }
    names.insert(name.to_lowercase());

    let kind = match style.kind {
        StyleKind::Paragraph => "paragraph",
        StyleKind::Character => "character",
    };
    let mut attrs = vec![("w:type", kind)];
    if style.id == StyleId::NORMAL {
        attrs.push(("w:default", "1"));
    }
    if !is_builtin {
        attrs.push(("w:customStyle", "1"));
    }
    attrs.push(("w:styleId", style.id.as_str()));
    w.open("w:style", &attrs);
    w.empty("w:name", &[("w:val", &name)]);
    let existing = |id: &Option<StyleId>| {
        id.as_ref()
            .filter(|id| **id != style.id)
            .and_then(|id| doc.styles().get(id))
            .filter(|target| target.kind == style.kind)
    };
    if style.id != StyleId::NORMAL
        && let Some(based_on) = existing(&style.based_on)
    {
        w.empty("w:basedOn", &[("w:val", based_on.id.as_str())]);
    }
    if style.kind == StyleKind::Paragraph
        && let Some(next) = style.next.as_ref().and_then(|id| doc.styles().get(id))
        && next.kind == StyleKind::Paragraph
    {
        w.empty("w:next", &[("w:val", next.id.as_str())]);
    }
    let priority = match style.id.as_str() {
        "Title" => Some("10"),
        "Quote" => Some("29"),
        "Hyperlink" => Some("99"),
        id if id.starts_with("Heading") && is_builtin => Some("9"),
        _ => None,
    };
    if let Some(priority) = priority {
        w.empty("w:uiPriority", &[("w:val", priority)]);
    }
    if style.id == StyleId::HYPERLINK {
        w.empty("w:unhideWhenUsed", &[]);
    } else {
        w.empty("w:qFormat", &[]);
    }
    if style.kind == StyleKind::Paragraph {
        write_paragraph_props(
            w,
            &style.paragraph,
            ParagraphExtras {
                bottom_border: style.id == StyleId::HORIZONTAL_RULE,
                outline_level: style.outline_level,
                ..Default::default()
            },
        );
    }
    write_run_props(w, &style.run, false);
    w.close("w:style");
}

fn numbering_part(doc: &Document, numbering: &NumberingIds) -> String {
    const BULLETS: [&str; 3] = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
    const FORMATS: [&str; 3] = ["decimal", "lowerLetter", "lowerRoman"];
    let mut w = Writer::new();
    w.open("w:numbering", &[("xmlns:w", NS_W)]);
    for (list_id, num_id) in &numbering.ids {
        let Some(list) = doc.list(*list_id) else {
            continue;
        };
        let abstract_id = (num_id - 1).to_string();
        w.open("w:abstractNum", &[("w:abstractNumId", &abstract_id)]);
        w.empty(
            "w:nsid",
            &[("w:val", &format!("{:08X}", 0x4B4E_0000 + num_id))],
        );
        w.empty("w:multiLevelType", &[("w:val", "hybridMultilevel")]);
        for level in 0..9usize {
            let ilvl = level.to_string();
            w.open("w:lvl", &[("w:ilvl", &ilvl)]);
            // The list's start number is that of its top level; nested
            // levels count from 1, as nested Markdown and HTML lists do.
            let start = if level == 0 { list.start } else { 1 };
            w.empty("w:start", &[("w:val", &start.to_string())]);
            let (format, text) = match list.kind {
                ListKind::Bullet => ("bullet", BULLETS[level % 3].to_owned()),
                ListKind::Ordered => (FORMATS[level % 3], format!("%{}.", level + 1)),
            };
            w.empty("w:numFmt", &[("w:val", format)]);
            w.empty("w:lvlText", &[("w:val", &text)]);
            w.empty("w:lvlJc", &[("w:val", "left")]);
            w.open("w:pPr", &[]);
            let left = (420 * (level + 1)).to_string();
            w.empty("w:ind", &[("w:left", &left), ("w:hanging", "420")]);
            w.close("w:pPr");
            w.close("w:lvl");
        }
        w.close("w:abstractNum");
    }
    for num_id in numbering.ids.values() {
        w.open("w:num", &[("w:numId", &num_id.to_string())]);
        w.empty("w:abstractNumId", &[("w:val", &(num_id - 1).to_string())]);
        w.close("w:num");
    }
    w.close("w:numbering");
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_encoding_keeps_valid_targets() {
        assert_eq!(
            encode_uri("https://例子.cn/a?b=1&c=2"),
            "https://例子.cn/a?b=1&c=2"
        );
        assert_eq!(encode_uri(" https://x.org/a b "), "https://x.org/a%20b");
    }

    #[test]
    fn paragraph_props_follow_schema_order() {
        let mut w = Writer::fragment();
        let props = ParagraphProps {
            alignment: Some(Alignment::Justify),
            indent_left: Some(21.0),
            first_line_indent: Some(-10.5),
            space_before: Some(6.0),
            line_spacing: Some(LineSpacing::Multiple(1.5)),
            page_break_before: Some(false),
            keep_with_next: Some(true),
            ..Default::default()
        };
        let style = StyleId::heading(1);
        write_paragraph_props(
            &mut w,
            &props,
            ParagraphExtras {
                style: Some(&style),
                list: Some((2, 1)),
                ..Default::default()
            },
        );
        assert_eq!(
            w.finish(),
            "<w:pPr><w:pStyle w:val=\"Heading1\"/><w:keepNext/><w:pageBreakBefore w:val=\"0\"/>\
             <w:numPr><w:ilvl w:val=\"1\"/><w:numId w:val=\"2\"/></w:numPr>\
             <w:spacing w:before=\"120\" w:line=\"360\" w:lineRule=\"auto\"/>\
             <w:ind w:left=\"420\" w:hanging=\"210\"/><w:jc w:val=\"both\"/></w:pPr>"
        );
    }

    #[test]
    fn run_props_follow_schema_order() {
        let mut w = Writer::fragment();
        let props = RunProps {
            style: Some(StyleId::INLINE_CODE),
            bold: Some(false),
            italic: Some(true),
            underline: Some(true),
            strikethrough: Some(true),
            vertical_align: Some(VerticalAlign::Superscript),
            font_family: Some("Times New Roman".into()),
            font_family_east_asia: Some("宋体".into()),
            font_size: Some(12.0),
            color: Some(kernova_document::Color::rgb(0xFF, 0, 0)),
            highlight: Some(kernova_document::Color::rgb(1, 2, 3)),
            link: None,
            image: None,
        };
        write_run_props(&mut w, &props, true);
        assert_eq!(
            w.finish(),
            "<w:rPr><w:rStyle w:val=\"InlineCode\"/>\
             <w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:eastAsia=\"宋体\"/>\
             <w:b w:val=\"0\"/><w:bCs w:val=\"0\"/><w:i/><w:iCs/><w:strike/>\
             <w:color w:val=\"FF0000\"/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/>\
             <w:u w:val=\"single\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"010203\"/>\
             <w:vertAlign w:val=\"superscript\"/></w:rPr>"
        );
    }
}
