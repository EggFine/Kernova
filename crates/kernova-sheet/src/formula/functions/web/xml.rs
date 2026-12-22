//! An XML document as a tree of nodes, for XPath to go through.

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::rc::Rc;

/// Elements nested deeper than this are refused.
const DEEPEST: usize = 256;

/// A node by its place in the document's order.
pub(super) type NodeId = usize;

/// A name with the namespace it is in, empty for none.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Name {
    /// As it is written, prefix and all.
    pub full: String,
    pub space: Rc<str>,
}

impl Name {
    pub fn local(&self) -> &str {
        self.full.split_once(':').map_or(&self.full, |(_, l)| l)
    }
}

#[derive(Debug)]
pub(super) enum Kind {
    Root,
    Element(Name),
    Attribute(Name, String),
    Text(String),
    Comment(String),
    /// A processing instruction: its target and the rest.
    Instruction(String, String),
}

#[derive(Debug)]
pub(super) struct XmlNode {
    pub kind: Kind,
    pub parent: Option<NodeId>,
    /// Without attributes, which are not children.
    pub children: Vec<NodeId>,
    pub attributes: Vec<NodeId>,
}

/// The nodes in the order they stand in the text; the first is the
/// document itself.
#[derive(Debug)]
pub(super) struct Document {
    pub nodes: Vec<XmlNode>,
    /// The prefixes declared on the outermost element, for an XPath to use.
    pub prefixes: Vec<(String, Rc<str>)>,
}

/// The prefixes in force at an element, the innermost last.
type Spaces = Vec<(String, Rc<str>)>;

const XML_SPACE: &str = "http://www.w3.org/XML/1998/namespace";

/// The namespace a prefix stands for, if it is declared.
pub(super) fn space_of(spaces: &[(String, Rc<str>)], prefix: &str) -> Option<Rc<str>> {
    if prefix == "xml" {
        return Some(XML_SPACE.into());
    }
    spaces
        .iter()
        .rev()
        .find(|(name, _)| name == prefix)
        .map(|(_, space)| space.clone())
        .or_else(|| prefix.is_empty().then(|| "".into()))
}

impl Document {
    /// Reads a document, `None` if it is not well-formed or has a DTD,
    /// which Excel does not take either.
    pub fn read(source: &str) -> Option<Document> {
        let mut document = Document {
            nodes: Vec::new(),
            prefixes: Vec::new(),
        };
        document.add(Kind::Root, None);
        // The elements being read, each with how many prefixes were in
        // force outside it.
        let mut open: Vec<(NodeId, usize)> = vec![(0, 0)];
        let mut spaces = Spaces::new();
        let mut text = String::new();
        let mut reader = Reader::from_str(source.trim_start_matches('\u{feff}'));
        let mut elements = 0;
        loop {
            let event = reader.read_event().ok()?;
            match &event {
                Event::Text(part) => text.push_str(&part.xml10_content()),
                Event::CData(part) => text.push_str(&part.xml10_content()),
                Event::GeneralRef(entity) => {
                    text.push(match entity.resolve_char_ref().ok()? {
                        Some(c) => c,
                        None => match entity.as_ref() {
                            "amp" => '&',
                            "lt" => '<',
                            "gt" => '>',
                            "quot" => '"',
                            "apos" => '\'',
                            _ => return None,
                        },
                    });
                }
                _ => {
                    // Space between elements is not text.
                    if !text.trim().is_empty() {
                        if open.len() == 1 {
                            return None;
                        }
                        document.add(Kind::Text(std::mem::take(&mut text)), Some(open.last()?.0));
                    }
                    text.clear();
                }
            }
            let parent = open.last()?.0;
            match event {
                Event::Start(start) => {
                    let outside = spaces.len();
                    let element = document.element(&start, parent, &mut spaces)?;
                    elements += usize::from(open.len() == 1);
                    open.push((element, outside));
                    if open.len() > DEEPEST {
                        return None;
                    }
                }
                Event::Empty(start) => {
                    let outside = spaces.len();
                    document.element(&start, parent, &mut spaces)?;
                    elements += usize::from(open.len() == 1);
                    spaces.truncate(outside);
                }
                Event::End(_) => {
                    let (_, outside) = open.pop()?;
                    spaces.truncate(outside);
                }
                Event::Comment(part) => {
                    document.add(Kind::Comment(part.to_string()), Some(parent));
                }
                Event::PI(part) => {
                    let kind = Kind::Instruction(
                        part.target().to_owned(),
                        part.content().trim_start().to_owned(),
                    );
                    document.add(kind, Some(parent));
                }
                Event::DocType(_) => return None,
                Event::Eof => break,
                _ => {}
            }
        }
        (open.len() == 1 && elements == 1).then_some(document)
    }

    fn add(&mut self, kind: Kind, parent: Option<NodeId>) -> NodeId {
        let id = self.nodes.len();
        if let Some(parent) = parent {
            let parent = &mut self.nodes[parent];
            if matches!(kind, Kind::Attribute(..)) {
                parent.attributes.push(id);
            } else {
                parent.children.push(id);
            }
        }
        self.nodes.push(XmlNode {
            kind,
            parent,
            children: Vec::new(),
            attributes: Vec::new(),
        });
        id
    }

    /// Adds an element with its attributes, and the prefixes it declares to
    /// `spaces`.
    fn element(
        &mut self,
        start: &BytesStart,
        parent: NodeId,
        spaces: &mut Spaces,
    ) -> Option<NodeId> {
        let mut attributes: Vec<(String, String)> = Vec::new();
        for attribute in start.attributes() {
            let attribute = attribute.ok()?;
            let key: &str = attribute.key.as_ref();
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            if key == "xmlns" {
                spaces.push((String::new(), value.into()));
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                spaces.push((prefix.to_owned(), value.into()));
            } else {
                attributes.push((key.to_owned(), value));
            }
        }
        if parent == 0 {
            self.prefixes = spaces.clone();
        }
        let name = start.name();
        let full: &str = name.as_ref();
        let prefix = full.split_once(':').map_or("", |(prefix, _)| prefix);
        let element = self.add(
            Kind::Element(Name {
                full: full.to_owned(),
                space: space_of(spaces, prefix)?,
            }),
            Some(parent),
        );
        for (full, value) in attributes {
            // An attribute without a prefix is in no namespace.
            let space = match full.split_once(':') {
                Some((prefix, _)) => space_of(spaces, prefix)?,
                None => "".into(),
            };
            self.add(Kind::Attribute(Name { full, space }, value), Some(element));
        }
        Some(element)
    }

    /// The text of a node: for an element, all the text in it.
    pub fn text(&self, node: NodeId) -> String {
        match &self.nodes[node].kind {
            Kind::Attribute(_, text) | Kind::Text(text) | Kind::Comment(text) => text.clone(),
            Kind::Instruction(_, text) => text.clone(),
            Kind::Root | Kind::Element(_) => {
                let mut text = String::new();
                let mut left = vec![node];
                while let Some(node) = left.pop() {
                    if let Kind::Text(part) = &self.nodes[node].kind {
                        text.push_str(part);
                    }
                    left.extend(self.nodes[node].children.iter().rev());
                }
                text
            }
        }
    }

    pub fn name(&self, node: NodeId) -> Option<&Name> {
        match &self.nodes[node].kind {
            Kind::Element(name) | Kind::Attribute(name, _) => Some(name),
            _ => None,
        }
    }
}
