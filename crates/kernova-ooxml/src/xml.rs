//! A small XML tree for reading package parts, and a writer for producing
//! them.
//!
//! Element and attribute names in the tree are canonical: the namespaces
//! Office files use are given fixed prefixes (`w:` for WordprocessingML,
//! `x:` for SpreadsheetML and `p:` for PresentationML, each in both its
//! Transitional and Strict flavours, `a:` for DrawingML, `r:` for
//! relationships, and so on), whatever prefixes the file declared. Names in other namespaces become
//! `{uri}local`, so they never match a name the importer looks for.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// Elements nested deeper than this are rejected, which keeps recursive
/// walks over the tree (and dropping it) well within the stack.
pub(crate) const MAX_DEPTH: usize = 256;

const NAMESPACES: &[(&str, &str)] = &[
    (
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
        "wp",
    ),
    (
        "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing",
        "wp",
    ),
    ("http://schemas.openxmlformats.org/drawingml/2006/main", "a"),
    ("http://purl.oclc.org/ooxml/drawingml/main", "a"),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/picture",
        "pic",
    ),
    ("http://purl.oclc.org/ooxml/drawingml/picture", "pic"),
    ("urn:schemas-microsoft-com:vml", "v"),
    (
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        "w",
    ),
    ("http://purl.oclc.org/ooxml/wordprocessingml/main", "w"),
    (
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
        "x",
    ),
    ("http://purl.oclc.org/ooxml/spreadsheetml/main", "x"),
    (
        "http://schemas.openxmlformats.org/presentationml/2006/main",
        "p",
    ),
    ("http://purl.oclc.org/ooxml/presentationml/main", "p"),
    (
        "http://schemas.openxmlformats.org/package/2006/content-types",
        "ct",
    ),
    (
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        "r",
    ),
    (
        "http://purl.oclc.org/ooxml/officeDocument/relationships",
        "r",
    ),
    (
        "http://schemas.openxmlformats.org/package/2006/relationships",
        "rel",
    ),
    (
        "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
        "cp",
    ),
    ("http://purl.org/dc/elements/1.1/", "dc"),
    ("http://purl.org/dc/terms/", "dcterms"),
    (
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
        "mc",
    ),
    (
        "http://schemas.openxmlformats.org/officeDocument/2006/math",
        "m",
    ),
    ("http://purl.oclc.org/ooxml/officeDocument/math", "m"),
    ("http://www.w3.org/XML/1998/namespace", "xml"),
    (
        "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
        "ap",
    ),
    (
        "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes",
        "vt",
    ),
    (
        "http://purl.oclc.org/ooxml/officeDocument/docPropsVTypes",
        "vt",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/chartex",
        "cx",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/slicer",
        "sle",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2012/timeslicer",
        "tsle",
    ),
    (
        "http://purl.oclc.org/ooxml/officeDocument/extendedProperties",
        "ap",
    ),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/chart",
        "c",
    ),
    ("http://purl.oclc.org/ooxml/drawingml/chart", "c"),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
        "xdr",
    ),
    (
        "http://purl.oclc.org/ooxml/drawingml/spreadsheetDrawing",
        "xdr",
    ),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/diagram",
        "dgm",
    ),
    ("http://purl.oclc.org/ooxml/drawingml/diagram", "dgm"),
    ("urn:schemas-microsoft-com:office:office", "o"),
    ("urn:schemas-microsoft-com:office:excel", "xvml"),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
        "wps",
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
        "wpg",
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas",
        "wpc",
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
        "wp14",
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordml",
        "w14",
    ),
    (
        "http://schemas.microsoft.com/office/word/2012/wordml",
        "w15",
    ),
    (
        "http://schemas.microsoft.com/office/word/2016/wordml/cid",
        "w16cid",
    ),
    (
        "http://schemas.microsoft.com/office/word/2018/wordml/cex",
        "w16cex",
    ),
    (
        "http://schemas.microsoft.com/office/word/2023/wordml/word16du",
        "w16du",
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main",
        "x14",
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main",
        "x15",
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray",
        "xda",
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments",
        "x18tc",
    ),
    ("http://schemas.microsoft.com/office/excel/2006/main", "xm"),
    (
        "http://schemas.microsoft.com/office/powerpoint/2010/main",
        "p14",
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2012/main",
        "p15",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/main",
        "a14",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/main",
        "a16",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2016/SVG/main",
        "asvg",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2008/diagram",
        "dsp",
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2015/09/main",
        "p159",
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/slidezoom",
        "pslz",
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/sectionzoom",
        "psez",
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/summaryzoom",
        "psuz",
    ),
];

/// The fixed prefix of a namespace, if Kernova knows it.
pub(crate) fn short_prefix(uri: &str) -> Option<&'static str> {
    NAMESPACES
        .iter()
        .find(|(known, _)| *known == uri)
        .map(|(_, short)| *short)
}

/// The namespace a fixed prefix stands for: its Strict form if `strict`
/// and it has one, or else its Transitional one.
pub(crate) fn namespace_uri(short: &str, strict: bool) -> Option<&'static str> {
    let is_strict = |uri: &str| uri.starts_with("http://purl.oclc.org/ooxml/");
    let mut found = NAMESPACES
        .iter()
        .filter(|(_, known)| *known == short)
        .map(|(uri, _)| *uri);
    let mut other = found.clone();
    found
        .find(|uri| is_strict(uri) == strict)
        .or_else(|| other.next())
}

/// An element with canonical names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub fn is(&self, name: &str) -> bool {
        self.name == name
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Child elements, skipping text.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|element| element.is(name))
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |element| element.is(name))
    }

    /// The children named `name` of a list whose places count, those in an
    /// `mc:AlternateContent` as well: of its choices the fallback, the one
    /// for readers that know nothing special.
    pub fn entries<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().flat_map(move |element| {
            let inside = element.is("mc:AlternateContent").then(|| {
                element
                    .child("mc:Fallback")
                    .or_else(|| element.child("mc:Choice"))
            });
            std::iter::once(element)
                .chain(
                    inside
                        .flatten()
                        .into_iter()
                        .flat_map(|choice| choice.elements()),
                )
                .filter(move |element| element.is(name))
        })
    }

    /// The text directly inside the element.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for node in &self.children {
            if let Node::Text(part) = node {
                text.push_str(part);
            }
        }
        text
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(Node::Text(last)) = self.children.last_mut() {
            last.push_str(text);
        } else {
            self.children.push(Node::Text(text.to_owned()));
        }
    }
}

/// Decodes the bytes of a part: UTF-8 with or without a byte order mark, or
/// UTF-16 with one. Invalid UTF-8 is replaced rather than rejected.
pub fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest);
    }
    let utf16 = |rest: &[u8], from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| from(*pair))
            .collect();
        Cow::Owned(String::from_utf16_lossy(&units))
    };
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return utf16(rest, u16::from_be_bytes);
    }
    String::from_utf8_lossy(bytes)
}

/// Namespace declarations in scope, innermost last. The empty prefix is the
/// default namespace.
#[derive(Default)]
struct Scopes {
    bindings: Vec<(String, String)>,
}

impl Scopes {
    fn uri(&self, prefix: &str) -> Option<&str> {
        self.bindings
            .iter()
            .rev()
            .find(|(bound, _)| bound == prefix)
            .map(|(_, uri)| uri.as_str())
    }

    /// The canonical form of a qualified name. Attributes without a prefix
    /// have no namespace; elements without one take the default namespace.
    fn canonical(&self, qname: &str, is_attribute: bool) -> String {
        let (prefix, local) = match qname.split_once(':') {
            Some((prefix, local)) => (prefix, local),
            None if is_attribute => return qname.to_owned(),
            None => ("", qname),
        };
        if prefix == "xml" {
            return format!("xml:{local}");
        }
        match self.uri(prefix) {
            Some("") | None if prefix.is_empty() => local.to_owned(),
            // An undeclared prefix: keep the name as written, which lets
            // files that forgot their declarations still be read.
            None => qname.to_owned(),
            Some(uri) => match short_prefix(uri) {
                Some(short) => format!("{short}:{local}"),
                None => format!("{{{uri}}}{local}"),
            },
        }
    }
}

/// Parses a part into a tree.
pub fn parse(bytes: &[u8]) -> Result<Element, String> {
    parse_with(bytes, "", "", &mut |_| {})
}

/// Parses a part into a tree without the elements `item` in `list`, which
/// go to `take` one at a time: the rows of a worksheet, of which there may
/// be a million.
pub fn parse_with(
    bytes: &[u8],
    list: &str,
    item: &str,
    take: &mut dyn FnMut(Element),
) -> Result<Element, String> {
    let text = decode(bytes);
    let mut reader = Reader::from_str(&text);
    let mut scopes = Scopes::default();
    // Open elements with the number of namespace bindings before each.
    let mut stack: Vec<(Element, usize)> = Vec::new();
    let mut root = None;
    let position = |reader: &Reader<&[u8]>| reader.error_position();
    loop {
        let event = reader
            .read_event()
            .map_err(|error| format!("{error} (at byte {})", position(&reader)))?;
        match event {
            Event::Start(_) | Event::Empty(_) if root.is_some() => {
                return Err("content after the root element".into());
            }
            Event::Start(start) => {
                if stack.len() >= MAX_DEPTH {
                    return Err("elements are nested too deeply".into());
                }
                let mark = scopes.bindings.len();
                let element = open(&start, &mut scopes);
                stack.push((element, mark));
            }
            Event::Empty(start) => {
                let mark = scopes.bindings.len();
                let element = open(&start, &mut scopes);
                scopes.bindings.truncate(mark);
                close(element, &mut stack, &mut root, list, item, take);
            }
            Event::End(_) => {
                let (element, mark) = stack
                    .pop()
                    .ok_or_else(|| "an end tag without a start tag".to_string())?;
                scopes.bindings.truncate(mark);
                close(element, &mut stack, &mut root, list, item, take);
            }
            Event::Text(text) => {
                if let Some((top, _)) = stack.last_mut() {
                    top.push_text(&text.xml10_content());
                }
            }
            Event::CData(data) => {
                if let Some((top, _)) = stack.last_mut() {
                    top.push_text(&data.xml10_content());
                }
            }
            Event::GeneralRef(reference) => {
                let Some((top, _)) = stack.last_mut() else {
                    continue;
                };
                match reference.resolve_char_ref() {
                    Ok(Some(ch)) => top.push_text(ch.encode_utf8(&mut [0; 4])),
                    Ok(None) => match quick_xml::escape::resolve_predefined_entity(&reference) {
                        Some(replacement) => top.push_text(replacement),
                        // Entities from a DTD are never expanded.
                        None => top.push_text(&format!("&{};", &*reference)),
                    },
                    Err(_) => top.push_text("\u{FFFD}"),
                }
            }
            Event::Eof => break,
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
        }
    }
    if !stack.is_empty() {
        return Err("the XML ends before all elements are closed".into());
    }
    root.ok_or_else(|| "the XML has no root element".into())
}

fn open(start: &BytesStart<'_>, scopes: &mut Scopes) -> Element {
    let mut raw = Vec::new();
    for attribute in start.attributes().with_checks(false).flatten() {
        let key = attribute.key.as_ref().to_owned();
        let value = attribute
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map(Cow::into_owned)
            .unwrap_or_else(|_| attribute.value.clone().into_owned());
        if key == "xmlns" {
            scopes.bindings.push((String::new(), value));
        } else if let Some(prefix) = key.strip_prefix("xmlns:") {
            scopes.bindings.push((prefix.to_owned(), value));
        } else {
            raw.push((key, value));
        }
    }
    let attrs = raw
        .into_iter()
        .map(|(key, value)| (scopes.canonical(&key, true), value))
        .collect();
    Element {
        name: scopes.canonical(start.name().as_ref(), false),
        attrs,
        children: Vec::new(),
    }
}

fn close(
    element: Element,
    stack: &mut [(Element, usize)],
    root: &mut Option<Element>,
    list: &str,
    item: &str,
    take: &mut dyn FnMut(Element),
) {
    match stack.last_mut() {
        Some((parent, _)) if element.is(item) && parent.is(list) => take(element),
        Some((parent, _)) => parent.children.push(Node::Element(element)),
        None => *root = Some(element),
    }
}

/// Builds XML text. Names are written as given; text and attribute values
/// are escaped, and characters XML 1.0 cannot hold are dropped.
pub struct Writer {
    out: String,
}

impl Default for Writer {
    fn default() -> Self {
        Writer::new()
    }
}

impl Writer {
    /// A writer for a whole part, starting with the XML declaration.
    pub fn new() -> Self {
        Writer {
            out: String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n"),
        }
    }

    /// A writer for a piece of markup to [`Writer::raw`] into another.
    pub fn fragment() -> Self {
        Writer { out: String::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// Appends markup made by a fragment writer.
    pub fn raw(&mut self, fragment: Writer) {
        self.out.push_str(&fragment.out);
    }

    fn tag(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.out.push('<');
        self.out.push_str(name);
        for (key, value) in attrs {
            self.out.push(' ');
            self.out.push_str(key);
            self.out.push_str("=\"");
            escape_into(&mut self.out, value, true);
            self.out.push('"');
        }
    }

    pub fn open(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.tag(name, attrs);
        self.out.push('>');
    }

    pub fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.tag(name, attrs);
        self.out.push_str("/>");
    }

    pub fn close(&mut self, name: &str) {
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push('>');
    }

    pub fn text(&mut self, text: &str) {
        escape_into(&mut self.out, text, false);
    }

    /// An element holding only text.
    pub fn text_element(&mut self, name: &str, attrs: &[(&str, &str)], text: &str) {
        self.open(name, attrs);
        self.text(text);
        self.close(name);
    }

    pub fn finish(self) -> String {
        self.out
    }
}

/// Whether XML 1.0 can hold the character at all.
pub fn is_xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

pub(crate) fn escape_into(out: &mut String, text: &str, attribute: bool) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            ch if is_xml_char(ch) => out.push(ch),
            _ => {}
        }
    }
}

/// What keeps a strict reader, as Office's is, from reading a part: markup
/// that does not hold together, or a prefix that nothing stands for.
pub(crate) fn markup_fault(bytes: &[u8]) -> Option<String> {
    let text = decode(bytes);
    let mut reader = Reader::from_str(&text);
    // The prefixes that are declared, and how deep.
    let mut declared: Vec<(String, usize)> = vec![("xml".to_owned(), 0)];
    let mut depth = 0;
    loop {
        let (start, is_empty) = match reader.read_event() {
            Ok(Event::Start(start)) => (start, false),
            Ok(Event::Empty(start)) => (start, true),
            Ok(Event::End(_)) => {
                declared.retain(|(_, at)| *at < depth);
                depth -= 1;
                continue;
            }
            Ok(Event::Eof) => return (depth > 0).then(|| "is not closed".to_owned()),
            Ok(_) => continue,
            Err(error) => return Some(error.to_string()),
        };
        depth += 1;
        let mut used = vec![start.name().as_ref().to_owned()];
        for attribute in start.attributes() {
            let attribute = match attribute {
                Ok(attribute) => attribute,
                Err(error) => return Some(error.to_string()),
            };
            let name = attribute.key.as_ref().to_owned();
            if let Some(prefix) = name.strip_prefix("xmlns:") {
                declared.push((prefix.to_owned(), depth));
                continue;
            }
            // These name prefixes, which have to be there as well.
            let is_choice = used[0].ends_with(":Choice") && name == "Requires";
            if is_choice || name.ends_with(":Ignorable") {
                let prefixes = attribute.value.split_whitespace();
                used.extend(prefixes.map(|own| format!("{own}:")));
            }
            used.push(name);
        }
        for name in used {
            if let Some((prefix, _)) = name.split_once(':')
                && !declared.iter().any(|(known, _)| known == prefix)
            {
                return Some(format!("{prefix} is not declared"));
            }
        }
        if is_empty {
            declared.retain(|(_, at)| *at < depth);
            depth -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_can_be_taken_one_by_one() {
        let part = br#"<s xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols/><sheetData><row r="1"><c/></row><row r="2"/><other/></sheetData><row r="3"/></s>"#;
        let mut rows = Vec::new();
        let root = super::parse_with(part, "x:sheetData", "x:row", &mut |row| {
            rows.push(row.attr("r").unwrap().to_owned());
        })
        .unwrap();
        assert_eq!(rows, ["1", "2"]);
        assert_eq!(root.elements().count(), 3);
        assert_eq!(root.child("x:sheetData").unwrap().elements().count(), 1);
    }

    #[test]
    fn canonicalizes_namespace_prefixes() {
        let xml = r#"<?xml version="1.0"?>
            <x:document xmlns:x="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                        xmlns:rel="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                        xmlns:o="urn:other">
              <x:p x:rsid="1" rel:id="rId1" plain="v"><o:thing/></x:p>
            </x:document>"#;
        let root = parse(xml.as_bytes()).unwrap();
        assert_eq!(root.name, "w:document");
        let p = root.child("w:p").unwrap();
        assert_eq!(p.attr("w:rsid"), Some("1"));
        assert_eq!(p.attr("r:id"), Some("rId1"));
        assert_eq!(p.attr("plain"), Some("v"));
        assert_eq!(p.elements().next().unwrap().name, "{urn:other}thing");
    }

    #[test]
    fn spreadsheet_and_presentation_namespaces() {
        let xml = r#"<workbook xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main">
              <sheets/></workbook>"#;
        assert_eq!(
            parse(xml.as_bytes())
                .unwrap()
                .child("x:sheets")
                .unwrap()
                .name,
            "x:sheets"
        );
        let xml =
            r#"<q:sld xmlns:q="http://schemas.openxmlformats.org/presentationml/2006/main"/>"#;
        assert_eq!(parse(xml.as_bytes()).unwrap().name, "p:sld");
    }

    #[test]
    fn default_namespace_and_entities() {
        let xml = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                   a &amp; b &#x4E2D;&#25991; &lt;<![CDATA[<c>]]></Types>";
        let root = parse(xml.as_bytes()).unwrap();
        assert_eq!(root.name, "rel:Types");
        assert_eq!(root.text(), "a & b 中文 <<c>");
    }

    #[test]
    fn finds_what_office_would_not_read() {
        let fault = |markup: &str| markup_fault(markup.as_bytes());
        assert_eq!(
            fault(
                r#"<?xml version="1.0"?><w:a xmlns:w="w"><w:b w:c="1" xml:space="x"/><c/></w:a>"#
            ),
            None
        );
        for (markup, found) in [
            ("<w:a/>", "w is not declared"),
            (r#"<a xmlns:w="w" r:id="1"/>"#, "r is not declared"),
            (r#"<a><b xmlns:w="w"/><w:c/></a>"#, "w is not declared"),
            (
                r#"<a xmlns:mc="m" mc:Ignorable="w14"/>"#,
                "w14 is not declared",
            ),
            (
                r#"<a xmlns:mc="m"><mc:Choice Requires="wps"/></a>"#,
                "wps is not declared",
            ),
            ("<a><b>", "is not closed"),
        ] {
            assert_eq!(fault(markup).as_deref(), Some(found), "{markup}");
        }
        assert!(fault("<a><b></a>").is_some());
        assert!(fault(r#"<a b="1" b="2"/>"#).is_some());
    }

    #[test]
    fn decodes_utf16_and_bom() {
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "<a>文</a>".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(parse(&utf16).unwrap().text(), "文");
        assert_eq!(parse(b"\xEF\xBB\xBF<a>x</a>").unwrap().text(), "x");
    }

    #[test]
    fn rejects_malformed_xml() {
        assert!(parse(b"<a><b></a>").is_err());
        assert!(parse(b"<a>").is_err());
        assert!(parse(b"").is_err());
        assert!(parse(b"<a/><b/>").is_err());
        let deep = "<a>".repeat(MAX_DEPTH + 1) + &"</a>".repeat(MAX_DEPTH + 1);
        assert!(parse(deep.as_bytes()).is_err());
    }

    #[test]
    fn writer_escapes_and_drops_invalid_characters() {
        let mut w = Writer::new();
        w.open("a", &[("k", "\"<&>\"")]);
        w.text("x<y & \u{1}z");
        w.close("a");
        let out = w.finish();
        assert!(out.ends_with("<a k=\"&quot;&lt;&amp;&gt;&quot;\">x&lt;y &amp; z</a>"));
        let root = parse(out.as_bytes()).unwrap();
        assert_eq!(root.attr("k"), Some("\"<&>\""));
        assert_eq!(root.text(), "x<y & z");
    }
}
