//! Writing a document as a DOCX package.

use crate::package::PackageWriter;
use crate::theme::{self, FILL_COLOR, TEXT_COLOR};
use crate::units::{MAX_TWIPS, half_points, line_240ths, twips, unsigned_twips};
use crate::vocab::*;
use crate::xml::Writer;
use crate::{DocxError, FileKind};
use comments::{Comments, ParagraphNames};
use kernova_document::{
    Alignment, BlockId, Color, Document, Field, ImageId, InlineImage, LineSpacing, ListDef, ListId,
    ListKind, ListRef, Paragraph, ParagraphProps, Position, Run, RunProps, SectionId, Style,
    StyleId, StyleKind, StyleListing, TableDef, VerticalAlign,
};
use sections::{PageTexts, write_section};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tracked::Tracked;

pub(crate) mod comments;
pub(crate) mod scholar;
pub(crate) mod sections;
pub(crate) mod tracked;

pub(crate) fn export(doc: &Document, kind: FileKind) -> Result<Vec<u8>, DocxError> {
    let doc = &*doc.for_file();
    let doc = &*doc.with_rows_marked(|_, _, _| true);
    let numbering = NumberingIds::new(doc);
    let tracked = Tracked::new(doc);
    let mut links = Links::default();
    let mut pictures = Pictures::new(doc);
    let page_texts = PageTexts::new(doc, &numbering, &tracked, &mut pictures);
    let comments = Comments::new(doc, &numbering, &tracked, &mut pictures);
    let body = Body {
        pages: &page_texts,
        comments: &comments,
    };
    let document_xml = document_part(doc, &numbering, &tracked, &mut links, &mut pictures, body);
    let document_xml = crate::groups::fresh(document_xml);
    let pages = page_texts
        .parts
        .iter()
        .map(|page| &page.part)
        .chain(page_texts.mark.as_ref());
    let notes = pictures.notes.parts();
    let parts: Vec<&SidePart> = pages.chain(&comments.parts).chain(&notes).collect();
    let has_numbering = !numbering.ids.is_empty();
    let has_theme = theme::is_needed(doc);

    let mut package = PackageWriter::new();
    package.add(
        "[Content_Types].xml",
        &content_types(
            kind,
            (has_numbering, has_theme),
            &pictures.formats(doc),
            &pictures,
            &parts,
        ),
    )?;
    package.add("_rels/.rels", &package_rels())?;
    package.add("docProps/core.xml", &core_properties(doc))?;
    package.add("docProps/app.xml", &app_properties())?;
    package.add("word/document.xml", &document_xml)?;
    package.add(
        "word/_rels/document.xml.rels",
        &document_rels((has_numbering, has_theme), &links, &pictures, &parts),
    )?;
    for part in parts {
        package.add(&format!("word/{}", part.name), &part.xml)?;
        if let Some(rels) = &part.rels {
            package.add(&format!("word/_rels/{}.rels", part.name), rels)?;
        }
    }
    for part in pictures.parts.values() {
        if let Some(chart) = crate::figures::chart(&part.data) {
            package.add(&format!("word/{}", part.path), &crate::figures::part(chart))?;
            continue;
        }
        package.add_stored(
            &format!("word/{}", part.path),
            &part.data.word_source().0.bytes,
        )?;
    }
    package.add("word/styles.xml", &styles_part(doc, !comments.is_empty()))?;
    package.add("word/settings.xml", &settings_part(doc))?;
    if has_numbering {
        package.add("word/numbering.xml", &numbering_part(doc, &numbering))?;
    }
    if has_theme {
        package.add("word/theme/theme1.xml", &theme::part(doc))?;
    }
    Ok(package.finish()?)
}

/// A part of the package that the main document names, beside those it always
/// does.
struct SidePart {
    /// The id the main document names it by.
    id: String,
    /// Its name, from `word/`.
    name: String,
    /// What Word calls such parts in their content type.
    content: &'static str,
    relation: &'static str,
    xml: String,
    /// Its own relationships, for its pictures and links.
    rels: Option<String>,
}

/// Relationship ids of the parts the main document always refers to.
const RID_STYLES: &str = "rId1";
const RID_SETTINGS: &str = "rId2";
const RID_NUMBERING: &str = "rId3";
const RID_THEME: &str = "rId4";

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

    /// The relationships of the part that has the links.
    fn rels(&self) -> Vec<(&str, &str, String, bool)> {
        let links = self.ordered.iter();
        links
            .map(|(id, target)| (id.as_str(), REL_HYPERLINK, encode_uri(target), true))
            .collect()
    }

    /// The relationships of a part that has the links and shows some of the
    /// pictures. None if it has neither.
    fn rels_with(&self, images: BTreeSet<ImageId>, pictures: &Pictures) -> Option<String> {
        let links = self.rels();
        let links = links
            .iter()
            .map(|(id, kind, target, external)| (*id, *kind, target.as_str(), *external));
        let images = images.iter().filter_map(|image| {
            let part = pictures.parts.get(image)?;
            Some((
                part.rel.as_str(),
                part.relation(),
                part.path.as_str(),
                false,
            ))
        });
        let rels: Vec<_> = links.chain(images).collect();
        (!rels.is_empty()).then(|| relationships(rels))
    }
}

struct PicturePart {
    rel: String,
    path: String,
    data: kernova_document::ImageData,
}

impl PicturePart {
    fn relation(&self) -> &'static str {
        if crate::figures::chart(&self.data).is_some() {
            crate::figures::REL
        } else {
            REL_IMAGE
        }
    }
}

/// The pictures the document shows, each a part of the package.
struct Pictures {
    /// The relationship id and the part name, from `word/`, of each picture.
    parts: BTreeMap<ImageId, PicturePart>,
    /// The last `wp:docPr` id given; each drawing needs its own.
    last_drawing: u32,
    notes: scholar::Notes,
}

impl Pictures {
    fn new(doc: &Document) -> Self {
        let parts = doc
            .referenced_images()
            .into_iter()
            .filter_map(|id| Some((id, doc.image(id)?)))
            .zip(1..)
            .map(|((id, image), n)| {
                let part = format!(
                    "media/image{n}.{}",
                    image.word_source().0.format.extension()
                );
                (
                    id,
                    PicturePart {
                        rel: format!("rIdImage{n}"),
                        path: if crate::figures::chart(image).is_some() {
                            format!("charts/chart{n}.xml")
                        } else {
                            part
                        },
                        data: image.clone(),
                    },
                )
            })
            .collect();
        Pictures {
            parts,
            last_drawing: 0,
            notes: Default::default(),
        }
    }

    /// The extension and content type of each picture format in use.
    fn formats(&self, doc: &Document) -> BTreeMap<&'static str, &'static str> {
        self.parts
            .keys()
            .filter_map(|id| doc.image(*id))
            .map(|image| image.word_source().0.format)
            .map(|format| (format.extension(), format.mime_type()))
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
    kind: FileKind,
    (has_numbering, has_theme): (bool, bool),
    pictures: &BTreeMap<&str, &str>,
    media: &Pictures,
    parts: &[&SidePart],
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
    let mut named = vec![
        ("/word/document.xml", kind.content_type().to_owned()),
        ("/word/styles.xml", format!("{MAIN}.styles+xml")),
        ("/word/settings.xml", format!("{MAIN}.settings+xml")),
    ];
    if has_numbering {
        named.push(("/word/numbering.xml", format!("{MAIN}.numbering+xml")));
    }
    if has_theme {
        named.push(("/word/theme/theme1.xml", theme::CONTENT_TYPE.to_owned()));
    }
    for part in media
        .parts
        .values()
        .filter(|p| p.relation() == crate::figures::REL)
    {
        w.empty(
            "Override",
            &[
                ("PartName", &format!("/word/{}", part.path)),
                ("ContentType", crate::figures::MIME),
            ],
        );
    }
    let names: Vec<String> = parts.iter().map(|p| format!("/word/{}", p.name)).collect();
    for (part, name) in parts.iter().zip(&names) {
        named.push((name.as_str(), format!("{MAIN}.{}+xml", part.content)));
    }
    named.push((
        "/docProps/core.xml",
        "application/vnd.openxmlformats-package.core-properties+xml".into(),
    ));
    named.push((
        "/docProps/app.xml",
        "application/vnd.openxmlformats-officedocument.extended-properties+xml".into(),
    ));
    for (part, content_type) in &named {
        w.empty(
            "Override",
            &[("PartName", part), ("ContentType", content_type)],
        );
    }
    w.close("Types");
    w.finish()
}

fn relationships<'a>(rels: impl IntoIterator<Item = (&'a str, &'a str, &'a str, bool)>) -> String {
    let mut w = Writer::new();
    w.open("Relationships", &[("xmlns", NS_RELS)]);
    for (id, kind, target, external) in rels {
        let mut attrs = vec![("Id", id), ("Type", kind), ("Target", target)];
        if external {
            attrs.push(("TargetMode", "External"));
        }
        w.empty("Relationship", &attrs);
    }
    w.close("Relationships");
    w.finish()
}

fn package_rels() -> String {
    relationships([
        ("rId1", REL_OFFICE_DOCUMENT, "word/document.xml", false),
        ("rId2", REL_CORE, "docProps/core.xml", false),
        ("rId3", REL_EXTENDED, "docProps/app.xml", false),
    ])
}

fn document_rels(
    (has_numbering, has_theme): (bool, bool),
    links: &Links,
    pictures: &Pictures,
    parts: &[&SidePart],
) -> String {
    let mut rels = vec![
        (RID_STYLES, REL_STYLES, "styles.xml", false),
        (RID_SETTINGS, REL_SETTINGS, "settings.xml", false),
    ];
    if has_numbering {
        rels.push((RID_NUMBERING, REL_NUMBERING, "numbering.xml", false));
    }
    if has_theme {
        rels.push((RID_THEME, REL_THEME, "theme/theme1.xml", false));
    }
    let links = links.rels();
    rels.extend(
        links
            .iter()
            .map(|(id, kind, target, external)| (*id, *kind, target.as_str(), *external)),
    );
    for part in pictures.parts.values() {
        rels.push((&part.rel, part.relation(), &part.path, false));
    }
    for part in parts {
        rels.push((&part.id, part.relation, &part.name, false));
    }
    relationships(rels)
}

/// Escapes the characters that may not appear in a URI, which Word rejects
/// in hyperlink targets. Everything else, including non-ASCII text, is kept.
pub(crate) fn encode_uri(target: &str) -> String {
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

pub(crate) fn settings_part(doc: &Document) -> String {
    let mut w = Writer::new();
    w.open("w:settings", &[("xmlns:w", NS_W)]);
    if doc.settings().remove_personal_information {
        w.empty("w:removePersonalInformation", &[]);
        w.empty("w:removeDateAndTime", &[]);
    }
    if doc.settings().track_changes {
        w.empty("w:trackRevisions", &[]);
    }
    w.empty("w:defaultTabStop", &[("w:val", "420")]);
    if doc.settings().different_even_pages {
        w.empty("w:evenAndOddHeaders", &[]);
    }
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
    tracked: &Tracked,
    links: &mut Links,
    pictures: &mut Pictures,
    body: Body,
) -> String {
    let mut w = Writer::new();
    w.open("w:document", &tracked.namespaces());
    if let Some(bg) = doc.settings().paper.background {
        w.empty(
            "w:background",
            &[("w:color", &format!("{:06X}", bg & 0xffffff))],
        );
    }
    w.open("w:body", &[]);
    let paragraphs: Vec<(BlockId, &Paragraph)> = doc.paragraphs().collect();
    let mut context = Context {
        body: Some(body),
        ..beside_the_body(doc, numbering, tracked, links, pictures)
    };
    write_paragraphs(&mut w, &paragraphs, &mut context);
    if let Some(last) = doc.section(SectionId::LAST) {
        write_section(&mut w, last, body.pages);
    }
    w.close("w:body");
    w.close("w:document");
    w.finish()
}

/// The namespaces of what paragraphs hold.
const NAMESPACES: [(&str, &str); 5] = [
    ("xmlns:w", NS_W),
    ("xmlns:r", NS_R),
    ("xmlns:wp", NS_WP),
    ("xmlns:a", NS_A),
    ("xmlns:pic", NS_PIC),
];

/// The paragraphs of a text, with those in tables in theirs.
fn write_paragraphs(w: &mut Writer, paragraphs: &[(BlockId, &Paragraph)], context: &mut Context) {
    let doc = context.doc;
    let mut index = 0;
    while index < paragraphs.len() {
        let (block, paragraph) = paragraphs[index];
        let table = paragraph
            .cell
            .and_then(|cell| Some((cell.table, doc.table(cell.table)?)));
        let Some((id, table)) = table else {
            write_paragraph(w, block, paragraph, context);
            index += 1;
            continue;
        };
        let end = paragraphs[index..]
            .iter()
            .position(|(_, p)| p.cell.is_none_or(|cell| cell.table != id))
            .map_or(paragraphs.len(), |len| index + len);
        write_table(w, table, &paragraphs[index..end], context);
        index = end;
    }
    // Word wants a paragraph after a table that ends a text.
    if paragraphs.last().is_some_and(|(_, p)| p.cell.is_some()) {
        open_paragraph(w, context);
        w.close("w:p");
    }
}

/// What writing paragraphs needs besides the writer.
struct Context<'a> {
    doc: &'a Document,
    numbering: &'a NumberingIds,
    tracked: &'a Tracked,
    links: &'a mut Links,
    pictures: &'a mut Pictures,
    /// What only the body has.
    body: Option<Body<'a>>,
    /// In a comment, the names its paragraphs get.
    names: Option<ParagraphNames<'a>>,
}

/// What the body has and other texts have not.
#[derive(Clone, Copy)]
struct Body<'a> {
    /// The headers and footers its sections name.
    pages: &'a PageTexts,
    comments: &'a Comments,
}

/// What writing the paragraphs of a text beside the body needs.
fn beside_the_body<'a>(
    doc: &'a Document,
    numbering: &'a NumberingIds,
    tracked: &'a Tracked,
    links: &'a mut Links,
    pictures: &'a mut Pictures,
) -> Context<'a> {
    Context {
        doc,
        numbering,
        tracked,
        links,
        pictures,
        body: None,
        names: None,
    }
}

/// Begins a paragraph, which has a name in a comment.
fn open_paragraph(w: &mut Writer, context: &mut Context) {
    match &mut context.names {
        Some(names) => w.open("w:p", &[("w14:paraId", &names.next())]),
        None => w.open("w:p", &[]),
    }
}

/// How a table is as a whole.
pub(crate) fn write_table_props(w: &mut Writer, table: &TableDef) {
    w.open("w:tblPr", &[]);
    if let Some(margin) = table.margin {
        w.empty(
            "w:tblpPr",
            &[
                ("w:horzAnchor", "margin"),
                ("w:vertAnchor", "margin"),
                ("w:tblpX", &twips(margin.x).to_string()),
                ("w:tblpY", &twips(margin.y).to_string()),
            ],
        );
    }
    w.empty("w:tblW", &[("w:w", "0"), ("w:type", "auto")]);
    write_table_borders(w, table.borders);
    w.empty("w:tblLayout", &[("w:type", "fixed")]);
    w.close("w:tblPr");
}

/// The lines around all cells of a table, or that there are none.
pub(crate) fn write_table_borders(w: &mut Writer, borders: bool) {
    let border = if borders { "single" } else { "nil" };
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
}

/// A table with its grid, borders and heading rows, and the paragraphs of
/// its cells, which are in reading order.
fn write_table(
    w: &mut Writer,
    table: &TableDef,
    paragraphs: &[(BlockId, &Paragraph)],
    context: &mut Context,
) {
    w.open("w:tbl", &[]);
    write_table_props(w, table);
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
    let in_cell = |(_, paragraph): &&(BlockId, &Paragraph), row: u64, column: u64| {
        paragraph
            .cell
            .is_some_and(|cell| cell.row == row && cell.column == column)
    };
    let mut rest = paragraphs;
    let grid = table.area_grid();
    for (row_index, row) in table.rows.iter().enumerate() {
        w.open("w:tr", &[]);
        if row.header || !row.tracked.is_empty() {
            w.open("w:trPr", &[]);
            if row.header {
                w.empty("w:tblHeader", &[]);
            }
            context.tracked.write_row(w, row);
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
            if table.margin.is_some() {
                w.empty("w:textDirection", &[("w:val", "tbRl")]);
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
            for (block, paragraph) in &rest[..count] {
                write_paragraph(w, *block, paragraph, context);
            }
            rest = &rest[count..];
            w.close("w:tc");
        }
        w.close("w:tr");
    }
    w.close("w:tbl");
}

fn write_paragraph(w: &mut Writer, block: BlockId, paragraph: &Paragraph, context: &mut Context) {
    let is_first = context.names.as_ref().is_some_and(|names| names.is_first());
    open_paragraph(w, context);
    let tracked = context.tracked;
    let list_id =
        |list: ListRef| Some((*context.numbering.ids.get(&list.list)?, list.level.min(8)));
    let (mark, was) = tracked.paragraph(paragraph, list_id);
    let section = (paragraph.section.zip(context.body)).and_then(|(id, body)| {
        let mut section = Writer::fragment();
        write_section(&mut section, context.doc.section(id)?, body.pages);
        Some(section)
    });
    write_paragraph_props(
        w,
        &paragraph.props,
        ParagraphExtras {
            style: written_style(&paragraph.style),
            list: paragraph.list.and_then(list_id),
            mark,
            section,
            was,
            ..Default::default()
        },
    );
    if is_first {
        comments::write_reference(w, "w:annotationRef", &[]);
    }
    let comments = context.body.map(|body| body.comments);
    let comments = comments.filter(|comments| !comments.is_empty());
    let (mut offset, mut at) = (0, 0);
    // What comments are on begins and ends where runs do.
    let mut write_run = |w: &mut Writer, run: Option<&Run>, pictures: &mut Pictures| {
        if run.is_some() {
            tracked.write_starts(w, block, at);
        }
        if let Some(comments) = comments {
            comments.write_starts(w, Position::new(block, offset));
        }
        if let Some(run) = run {
            tracked.around(w, &run.props, |w| write_run(w, run, tracked, pictures));
            offset += run.text.len();
            tracked.write_ends(w, block, at);
            at += 1;
        }
        if let Some(comments) = comments {
            comments.write_ends(w, Position::new(block, offset));
        }
    };
    let runs = &paragraph.runs;
    if runs.is_empty() {
        write_run(w, None, context.pictures);
    }
    let mut i = 0;
    while i < runs.len() {
        let link = runs[i].props.link.as_deref().map(str::trim);
        let Some(link) = link.filter(|link| !link.is_empty() && *link != "#") else {
            write_run(w, Some(&runs[i]), context.pictures);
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
                let id = context.links.id(link);
                w.open("w:hyperlink", &[("r:id", &id)]);
            }
        }
        for run in &runs[i..end] {
            write_run(w, Some(run), context.pictures);
        }
        w.close("w:hyperlink");
        i = end;
    }
    tracked.write_starts(w, block, runs.len());
    w.close("w:p");
    tracked.write_ends(w, block, runs.len());
}

/// Whether text is taken out, and says so in the name of its element. Text
/// that was moved away from there does not.
pub(crate) fn is_cut(props: &RunProps) -> bool {
    props.deleted().is_some_and(|edit| edit.moved.is_none())
}

/// The style to name on a paragraph: none for the usual one.
fn written_style(style: &StyleId) -> Option<&StyleId> {
    (*style != StyleId::NORMAL).then_some(style)
}

/// A field as Word writes it: its instruction and its result between marks,
/// each in a run that looks like the field. Word works out the result again
/// when it lays out the pages. `look` writes how its runs look.
pub(crate) fn write_field(
    w: &mut Writer,
    field: Field,
    is_deleted: bool,
    look: &dyn Fn(&mut Writer),
) {
    let format = field.format;
    let instruction = format!(
        " {}{} ",
        field_keyword(field.kind),
        format.map(field_switch).unwrap_or_default()
    );
    let result = format.unwrap_or_default().write(1);
    let mut run = |content: &dyn Fn(&mut Writer)| {
        w.open("w:r", &[]);
        look(w);
        content(w);
        w.close("w:r");
    };
    let mark =
        |kind: &'static str| move |w: &mut Writer| w.empty("w:fldChar", &[("w:fldCharType", kind)]);
    let preserve = [("xml:space", "preserve")];
    let [instruction_name, text_name] = match is_deleted {
        true => ["w:delInstrText", "w:delText"],
        false => ["w:instrText", "w:t"],
    };
    run(&mark("begin"));
    run(&|w| w.text_element(instruction_name, &preserve, &instruction));
    run(&mark("separate"));
    run(&|w| w.text_element(text_name, &preserve, &result));
    run(&mark("end"));
}

pub(crate) fn write_ruby(
    w: &mut Writer,
    ruby: &str,
    text: &str,
    props: &RunProps,
    tracked: Option<&Tracked>,
) {
    let text_name = if is_cut(props) { "w:delText" } else { "w:t" };
    w.open("w:ruby", &[]);
    w.open("w:rubyPr", &[]);
    for (key, value) in [
        ("w:rubyAlign", "center"),
        ("w:hps", "11"),
        ("w:hpsRaise", "21"),
        ("w:hpsBaseText", "21"),
        ("w:lid", "zh-CN"),
    ] {
        w.empty(key, &[("w:val", value)]);
    }
    w.close("w:rubyPr");
    for (tag, label) in [("w:rt", ruby), ("w:rubyBase", text)] {
        w.open(tag, &[]);
        w.open("w:r", &[]);
        if tag == "w:rubyBase" {
            write_run_props(w, props, true, tracked);
        }
        w.text_element(text_name, &[("xml:space", "preserve")], label);
        w.close("w:r");
        w.close(tag);
    }
    w.close("w:ruby");
}

fn write_run(w: &mut Writer, run: &Run, tracked: &Tracked, pictures: &mut Pictures) {
    if pictures.notes.write(w, run) {
        return;
    }
    if let Some(field) = run.props.field {
        for _ in run.text.chars() {
            let look = |w: &mut Writer| write_run_props(w, &run.props, true, Some(tracked));
            write_field(w, field, is_cut(&run.props), &look);
        }
        return;
    }
    let text_name = match is_cut(&run.props) {
        true => "w:delText",
        false => "w:t",
    };
    w.open("w:r", &[]);
    write_run_props(w, &run.props, true, Some(tracked));
    if let Some(image) = &run.props.image {
        for _ in run.text.chars() {
            write_drawing(w, image, run.props.wrap_polygon.as_deref(), pictures);
        }
        w.close("w:r");
        return;
    }
    if let Some(ruby) = run
        .props
        .typography
        .as_deref()
        .and_then(|t| t.ruby.as_deref())
        .filter(|s| !s.is_empty())
    {
        write_ruby(w, ruby, &run.text, &run.props, Some(tracked));
        w.close("w:r");
        return;
    }
    let mut text = String::new();
    let flush = |w: &mut Writer, text: &mut String| {
        if !text.is_empty() {
            w.text_element(text_name, &[("xml:space", "preserve")], text);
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
            '\u{e}' => {
                flush(w, &mut text);
                w.empty("w:br", &[("w:type", "column")]);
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
pub(crate) struct ParagraphExtras<'a> {
    pub style: Option<&'a StyleId>,
    /// `w:numId` and level.
    pub list: Option<(usize, u8)>,
    pub bottom_border: bool,
    pub outline_level: Option<u8>,
    /// What is said of the mark that ends it, written.
    pub mark: Option<Writer>,
    /// The settings of the section it ends, written.
    pub section: Option<Writer>,
    /// How it was formatted before, written.
    pub was: Option<Writer>,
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
pub(crate) fn write_paragraph_props(
    w: &mut Writer,
    props: &ParagraphProps,
    extras: ParagraphExtras<'_>,
) {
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
    let last = [extras.mark, extras.section, extras.was];
    for written in last.into_iter().flatten() {
        p.raw(written);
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

/// The largest extent DrawingML allows, in EMU.
const MAX_EXTENT_EMU: u64 = 27_273_042_316_900;

/// An inline image as DrawingML, in the form Word writes a picture placed
/// in line with text.
fn write_drawing(
    w: &mut Writer,
    image: &InlineImage,
    outline: Option<&kernova_document::WrapPolygon>,
    pictures: &mut Pictures,
) {
    let Some(part) = pictures.parts.get(&image.image) else {
        return;
    };
    pictures.last_drawing += 1;
    let file = part.path.rsplit('/').next().unwrap_or_default();
    write_picture(
        w,
        image,
        &part.rel,
        file,
        pictures.last_drawing,
        Some(&part.data),
        outline,
    );
}

/// The same for the picture related as `rel`, whose file is called `file`.
/// `id` is the number of the drawing.
pub(crate) fn write_picture(
    w: &mut Writer,
    image: &InlineImage,
    rel: &str,
    file: &str,
    id: u32,
    data: Option<&kernova_document::ImageData>,
    outline: Option<&kernova_document::WrapPolygon>,
) {
    use kernova_document::photo::Mask;
    let fx = data.map(|d| d.word_source().1).unwrap_or_default();
    let bytes = data.map(|d| &d.bytes);
    let id = id.to_string();
    // DrawingML extents run from 0 to 27 273 042 316 900; Word refuses the
    // file over anything else, NaN and infinity included.
    let emu = |points: f32| {
        let emu = (points as f64 * 12_700.0).round();
        let emu = if emu.is_nan() { 0.0 } else { emu };
        (emu.clamp(0.0, MAX_EXTENT_EMU as f64) as u64).to_string()
    };
    let (cx, cy) = (emu(image.width), emu(image.height));
    let mut name = format!("图片 {id}");
    if let Some(group) = image.placement.map(|p| p.group).filter(|g| *g != 0) {
        name.push_str(&format!(" [Kernova-group-{group}]"));
    }
    w.open("w:drawing", &[]);
    let frame = crate::anchor::open(w, image.placement, bytes, outline, &cx, &cy);
    w.empty("wp:docPr", &[("id", &id), ("name", &name)]);
    w.open("wp:cNvGraphicFramePr", &[]);
    w.empty("a:graphicFrameLocks", &[("noChangeAspect", "1")]);
    w.close("wp:cNvGraphicFramePr");
    w.open("a:graphic", &[]);
    if let Some(figure) = data.and_then(|d| d.figure.as_deref()).filter(|f| f.valid()) {
        crate::figures::write(w, figure, rel, &cx, &cy);
        w.close("a:graphic");
        w.close(frame);
        w.close("w:drawing");
        return;
    }
    w.open("a:graphicData", &[("uri", NS_PIC)]);
    w.open("pic:pic", &[]);
    w.open("pic:nvPicPr", &[]);
    w.empty("pic:cNvPr", &[("id", "0"), ("name", file)]);
    w.empty("pic:cNvPicPr", &[]);
    w.close("pic:nvPicPr");
    w.open("pic:blipFill", &[]);
    if fx.brightness != 0 || fx.contrast != 0 {
        w.open("a:blip", &[("r:embed", rel)]);
        w.empty(
            "a:lum",
            &[
                ("bright", &(i32::from(fx.brightness) * 1000).to_string()),
                ("contrast", &(i32::from(fx.contrast) * 1000).to_string()),
            ],
        );
        w.close("a:blip");
    } else {
        w.empty("a:blip", &[("r:embed", rel)]);
    }
    if fx.trim != [0.; 4] {
        let [l, t, r, b] = fx.trim.map(|v| ((v * 100000.).round() as u32).to_string());
        w.empty("a:srcRect", &[("l", &l), ("t", &t), ("r", &r), ("b", &b)]);
    }
    w.open("a:stretch", &[]);
    w.empty("a:fillRect", &[]);
    w.close("a:stretch");
    w.close("pic:blipFill");
    w.open("pic:spPr", &[]);
    let rotation = ((fx.degrees * 60000.).round() as i32).to_string();
    let mut attrs = Vec::new();
    if fx.degrees != 0. {
        attrs.push(("rot", rotation.as_str()))
    }
    if fx.flip_h {
        attrs.push(("flipH", "1"))
    }
    if fx.flip_v {
        attrs.push(("flipV", "1"))
    }
    w.open("a:xfrm", &attrs);
    w.empty("a:off", &[("x", "0"), ("y", "0")]);
    let size = if fx.degrees == 0. {
        (image.width, image.height)
    } else {
        data.map_or((image.width, image.height), |d| d.original().natural_size())
    };
    let (sx, sy) = fx.unrotated(image.width, image.height, size);
    w.empty("a:ext", &[("cx", &emu(sx)), ("cy", &emu(sy))]);
    w.close("a:xfrm");
    let geom = match fx.mask {
        Mask::Rectangle => "rect",
        Mask::Ellipse => "ellipse",
        Mask::RoundRect => "roundRect",
        Mask::Diamond => "diamond",
    };
    w.open("a:prstGeom", &[("prst", geom)]);
    w.empty("a:avLst", &[]);
    w.close("a:prstGeom");
    w.close("pic:spPr");
    w.close("pic:pic");
    w.close("a:graphicData");
    w.close("a:graphic");
    w.close(frame);
    w.close("w:drawing");
}

/// Writes `w:rPr`, in the child order the schema demands, or nothing if
/// there is nothing to say. `tracked` says how it was before, if that is
/// tracked.
pub(crate) fn write_run_props(
    w: &mut Writer,
    props: &RunProps,
    with_style: bool,
    tracked: Option<&Tracked>,
) {
    let mut r = Writer::fragment();
    if with_style && let Some(style) = &props.style {
        r.empty("w:rStyle", &[("w:val", style.as_str())]);
    }
    let mut fonts = Vec::new();
    if let Some(font) = &props.font_family {
        match theme::font_name(font) {
            Some(font) => fonts.extend([("w:asciiTheme", font), ("w:hAnsiTheme", font)]),
            None => fonts.extend([("w:ascii", font.as_str()), ("w:hAnsi", font.as_str())]),
        }
    }
    if let Some(font) = &props.font_family_east_asia {
        fonts.push(match theme::font_name(font) {
            Some(font) => ("w:eastAsiaTheme", font),
            None => ("w:eastAsia", font.as_str()),
        });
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
        let (look, names) = (color.to_hex(), theme::color_names(color, TEXT_COLOR));
        let mut color = vec![("w:val", look.as_str())];
        color.extend(names.iter().map(|(name, value)| (*name, value.as_str())));
        r.empty("w:color", &color);
    }
    if let Some(extra) = props.typography.as_deref() {
        if extra.spacing_twips != 0 {
            r.empty("w:spacing", &[("w:val", &extra.spacing_twips.to_string())]);
        }
        if let Some(scale) = extra.width {
            r.empty("w:w", &[("w:val", &scale.to_string())]);
        }
        if extra.rise_half_points != 0 {
            r.empty(
                "w:position",
                &[("w:val", &extra.rise_half_points.to_string())],
            );
        }
    }
    if let Some(size) = props.font_size {
        let size = half_points(size).to_string();
        r.empty("w:sz", &[("w:val", &size)]);
        r.empty("w:szCs", &[("w:val", &size)]);
    }
    // Styles have no highlight, but shading does the same.
    let name = |color: Color| {
        let is_fixed = color.theme_color().is_none();
        highlight_name(color).filter(|_| with_style && is_fixed)
    };
    let highlight = props.highlight.map(|color| (color, name(color)));
    if let Some((_, Some(name))) = highlight {
        r.empty("w:highlight", &[("w:val", name)]);
    }
    match props.underline {
        Some(true) => r.empty("w:u", &[("w:val", "single")]),
        Some(false) => r.empty("w:u", &[("w:val", "none")]),
        None => {}
    }
    if let Some((color, None)) = highlight {
        let (look, names) = (color.to_hex(), theme::color_names(color, FILL_COLOR));
        let mut shading = vec![("w:val", "clear"), ("w:color", "auto"), ("w:fill", &look)];
        shading.extend(names.iter().map(|(name, value)| (*name, value.as_str())));
        r.empty("w:shd", &shading);
    }
    if let Some(align) = props.vertical_align {
        let value = match align {
            VerticalAlign::Baseline => "baseline",
            VerticalAlign::Superscript => "superscript",
            VerticalAlign::Subscript => "subscript",
        };
        r.empty("w:vertAlign", &[("w:val", value)]);
    }
    if let Some(tracked) = tracked {
        tracked.write_was(&mut r, props);
    }
    if !r.is_empty() {
        w.open("w:rPr", &[]);
        w.raw(r);
        w.close("w:rPr");
    }
}

pub(crate) fn styles_part(doc: &Document, has_comments: bool) -> String {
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
    if has_comments && !styles.contains(&COMMENT_REFERENCE) {
        write_style(&mut w, doc, &comments::reference_style(), &mut names);
    }
    w.close("w:styles");
    w.finish()
}

/// A style, under a name that is not among `names` yet.
pub(crate) fn write_style(
    w: &mut Writer,
    doc: &Document,
    style: &Style,
    names: &mut HashSet<String>,
) {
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
    let listing = style.listing();
    let usual = usual_listing(&name).unwrap_or_else(|| StyleListing::usual(&style.id));
    if listing.priority > 0 || usual.priority > 0 {
        w.empty("w:uiPriority", &[("w:val", &listing.priority.to_string())]);
    }
    for (name, is_on) in [
        ("w:semiHidden", listing.hidden),
        ("w:unhideWhenUsed", listing.until_used),
        ("w:qFormat", listing.quick),
    ] {
        if is_on {
            w.empty(name, &[]);
        }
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
    write_run_props(w, &style.run, false, None);
    w.close("w:style");
}

fn numbering_part(doc: &Document, numbering: &NumberingIds) -> String {
    let mut w = Writer::new();
    w.open("w:numbering", &[("xmlns:w", NS_W)]);
    for (list_id, num_id) in &numbering.ids {
        let Some(list) = doc.list(*list_id) else {
            continue;
        };
        write_list(&mut w, list, num_id - 1, 0x4B4E_0000 + num_id);
    }
    for num_id in numbering.ids.values() {
        w.open("w:num", &[("w:numId", &num_id.to_string())]);
        w.empty("w:abstractNumId", &[("w:val", &(num_id - 1).to_string())]);
        w.close("w:num");
    }
    w.close("w:numbering");
    w.finish()
}

/// The `w:abstractNum` of a list. `nsid` tells it from those of others.
pub(crate) fn write_list(w: &mut Writer, list: &ListDef, id: usize, nsid: usize) {
    const BULLETS: [&str; 3] = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
    const FORMATS: [&str; 3] = ["decimal", "lowerLetter", "lowerRoman"];
    w.open("w:abstractNum", &[("w:abstractNumId", &id.to_string())]);
    w.empty("w:nsid", &[("w:val", &format!("{nsid:08X}"))]);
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
            ..RunProps::default()
        };
        write_run_props(&mut w, &props, true, None);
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
