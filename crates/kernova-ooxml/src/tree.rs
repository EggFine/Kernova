//! An XML tree that writes back what it did not change exactly as it was.
//!
//! [`xml`](crate::xml) reads a part for its meaning: prefixes, comments and
//! the way things were written are gone. This tree keeps, for every tag and
//! every piece of text, the characters it was read from. Writing it gives
//! those characters back, so a part with one attribute changed differs from
//! the original in that tag and nowhere else.
//!
//! Names are canonical, as in [`xml`](crate::xml): `x:row` is a row of a
//! worksheet whatever prefix the file uses, and in a Strict file too. Names
//! given to the tree are canonical as well, and are written with the prefix
//! the file has for that namespace, or with one declared on the spot.

use crate::xml::{self, MAX_DEPTH, escape_into, namespace_uri, short_prefix};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

/// Characters of the part as it was read.
#[derive(Clone)]
struct Raw {
    source: Arc<str>,
    range: Range<usize>,
}

impl Raw {
    fn as_str(&self) -> &str {
        &self.source[self.range.clone()]
    }
}

impl fmt::Debug for Raw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// The namespace prefixes in scope in an element.
#[derive(Debug, Default)]
pub struct Scope {
    outer: Option<Arc<Scope>>,
    /// Prefixes and their namespaces; the empty prefix is the default
    /// namespace.
    bindings: Vec<(String, String)>,
}

impl Scope {
    /// A scope that binds `prefixes`, by their fixed names, to themselves:
    /// for a part made from nothing.
    pub fn of(prefixes: &[&str]) -> Arc<Scope> {
        Arc::new(Scope {
            outer: None,
            bindings: prefixes
                .iter()
                .filter_map(|short| {
                    Some(((*short).to_owned(), namespace_uri(short, false)?.to_owned()))
                })
                .collect(),
        })
    }

    fn uri(&self, prefix: &str) -> Option<&str> {
        let mut scope = Some(self);
        while let Some(here) = scope {
            if let Some((_, uri)) = here.bindings.iter().rev().find(|(p, _)| p == prefix) {
                return Some(uri);
            }
            scope = here.outer.as_deref();
        }
        None
    }

    /// Whether the file is written in Strict OOXML.
    pub fn strict(&self) -> bool {
        let mut scope = Some(self);
        while let Some(here) = scope {
            if here
                .bindings
                .iter()
                .any(|(_, uri)| uri.starts_with("http://purl.oclc.org/ooxml/"))
            {
                return true;
            }
            scope = here.outer.as_deref();
        }
        false
    }

    /// The prefix the file has for the namespace with the fixed prefix
    /// `short`. An attribute needs one that is not empty.
    fn prefix_for(&self, short: &str, attribute: bool) -> Option<String> {
        let mut scope = Some(self);
        while let Some(here) = scope {
            for (prefix, uri) in here.bindings.iter().rev() {
                if short_prefix(uri) == Some(short)
                    && !(attribute && prefix.is_empty())
                    // Not hidden by a declaration further in.
                    && self.uri(prefix) == Some(uri)
                {
                    return Some(prefix.clone());
                }
            }
            scope = here.outer.as_deref();
        }
        None
    }

    fn canonical(&self, qname: &str, attribute: bool) -> String {
        let (prefix, local) = match qname.split_once(':') {
            Some((prefix, local)) => (prefix, local),
            None if attribute => return qname.to_owned(),
            None => ("", qname),
        };
        if prefix == "xml" {
            return qname.to_owned();
        }
        match self.uri(prefix) {
            Some("") | None if prefix.is_empty() => local.to_owned(),
            None => qname.to_owned(),
            Some(uri) => match short_prefix(uri) {
                Some(short) => format!("{short}:{local}"),
                None => format!("{{{uri}}}{local}"),
            },
        }
    }
}

/// An attribute.
#[derive(Clone, Debug)]
struct Attr {
    name: Arc<str>,
    qname: Arc<str>,
    value: String,
}

/// The attribute that says where an element stands in its part; see
/// [`Elem::to_placed_xml`]. No attribute of a file can have this name.
pub const PLACE: &str = "#";

/// An element.
#[derive(Clone, Debug)]
pub struct Elem {
    name: Arc<str>,
    qname: Arc<str>,
    attrs: Vec<Attr>,
    children: Items,
    scope: Arc<Scope>,
    /// Whether `scope` is this element's own, declared on it.
    declares: bool,
    /// The start tag as read, while nothing in it has changed.
    start: Option<Raw>,
    /// The end tag as read; none for an element written `<a/>`.
    end: Option<Raw>,
}

/// What an element holds. Copies of it share it until one of them changes,
/// so that a copy of an element costs little however much is in it.
#[derive(Clone, Debug, Default)]
struct Items(Option<Arc<Vec<Item>>>);

impl std::ops::Deref for Items {
    type Target = [Item];

    fn deref(&self) -> &[Item] {
        self.0.as_ref().map_or(&[], |items| items)
    }
}

impl Items {
    fn own(&mut self) -> &mut Vec<Item> {
        Arc::make_mut(self.0.get_or_insert_default())
    }

    fn own_items(&mut self) -> &mut [Item] {
        match &mut self.0 {
            Some(items) => Arc::make_mut(items).as_mut_slice(),
            None => &mut [],
        }
    }
}

/// The namespaces that a part lets readers ignore, as the start of names in
/// them. See [`Elem::ignorable`].
#[derive(Clone, Debug, Default)]
pub struct Ignorable(Vec<String>);

/// What an element holds.
#[derive(Clone, Debug)]
pub enum Item {
    Elem(Elem),
    Text(Text),
    /// Anything else, as it was: comments, processing instructions, and the
    /// content of elements read as opaque.
    Other(Other),
}

/// Text, with its character references and CDATA sections.
#[derive(Clone, Debug)]
pub struct Text(TextKind);

#[derive(Clone, Debug)]
enum TextKind {
    Raw(Raw),
    New(String),
}

/// Markup kept as it was read.
#[derive(Clone, Debug)]
pub struct Other(OtherKind);

#[derive(Clone, Debug)]
enum OtherKind {
    Raw(Raw),
    New(String),
}

impl Other {
    /// Markup to write as it is given. It must be well formed and use the
    /// prefixes in scope where it is put.
    pub fn new(markup: String) -> Self {
        Other(OtherKind::New(markup))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            OtherKind::Raw(raw) => raw.as_str(),
            OtherKind::New(text) => text,
        }
    }
}

impl Text {
    pub fn new(text: impl Into<String>) -> Self {
        Text(TextKind::New(text.into()))
    }

    /// The text itself, its references resolved.
    pub fn value(&self) -> Cow<'_, str> {
        match &self.0 {
            TextKind::New(text) => Cow::Borrowed(text),
            TextKind::Raw(raw) => {
                let raw = raw.as_str();
                if raw.contains(['&', '<', '\r']) {
                    Cow::Owned(resolve_text(raw))
                } else {
                    Cow::Borrowed(raw)
                }
            }
        }
    }
}

/// Resolves the references, CDATA sections and line ends of raw text, as
/// [`xml::parse`] does.
fn resolve_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut reader = Reader::from_str(raw);
    loop {
        match reader.read_event() {
            Ok(Event::Text(text)) => out.push_str(&text.xml10_content()),
            Ok(Event::CData(data)) => out.push_str(&data.xml10_content()),
            Ok(Event::GeneralRef(reference)) => match reference.resolve_char_ref() {
                Ok(Some(ch)) => out.push(ch),
                Ok(None) => match quick_xml::escape::resolve_predefined_entity(&reference) {
                    Some(replacement) => out.push_str(replacement),
                    None => {
                        out.push('&');
                        out.push_str(&reference);
                        out.push(';');
                    }
                },
                Err(_) => out.push('\u{FFFD}'),
            },
            Ok(Event::Eof) | Err(_) => return out,
            Ok(_) => {}
        }
    }
}

impl From<Elem> for Item {
    fn from(elem: Elem) -> Self {
        Item::Elem(elem)
    }
}

impl From<Text> for Item {
    fn from(text: Text) -> Self {
        Item::Text(text)
    }
}

impl Item {
    pub fn as_elem(&self) -> Option<&Elem> {
        match self {
            Item::Elem(elem) => Some(elem),
            _ => None,
        }
    }

    pub fn as_elem_mut(&mut self) -> Option<&mut Elem> {
        match self {
            Item::Elem(elem) => Some(elem),
            _ => None,
        }
    }

    /// Whether this is an element with the name.
    pub fn is(&self, name: &str) -> bool {
        self.as_elem().is_some_and(|elem| elem.is(name))
    }

    fn write(&self, out: &mut String) {
        match self {
            Item::Elem(elem) => elem.write(out),
            Item::Text(Text(TextKind::Raw(raw))) => out.push_str(raw.as_str()),
            Item::Text(Text(TextKind::New(text))) => escape_into(out, text, false),
            Item::Other(other) => out.push_str(other.as_str()),
        }
    }
}

/// What becomes of an element. See [`Elem::edit`].
pub enum Edit {
    Keep,
    Drop,
    Change(Elem),
}

/// What an element holds after an [edit](Elem::edit), if that is something
/// else.
fn edited(items: &[Item], f: &mut dyn FnMut(&Elem) -> Edit) -> Option<Vec<Item>> {
    let mut new: Option<Vec<Item>> = None;
    for (index, item) in items.iter().enumerate() {
        let mut before = || items[..index].to_vec();
        let changed = match item {
            Item::Elem(elem) => match f(elem) {
                Edit::Drop => {
                    new.get_or_insert_with(before);
                    continue;
                }
                Edit::Change(mut elem) => {
                    elem.edit(f);
                    Some(elem)
                }
                Edit::Keep => edited(&elem.children, f).map(|items| {
                    let mut elem = elem.clone();
                    elem.children = Items(Some(Arc::new(items)));
                    elem
                }),
            },
            _ => None,
        };
        match changed {
            Some(elem) => new.get_or_insert_with(&mut before).push(elem.into()),
            None => {
                if let Some(new) = &mut new {
                    new.push(item.clone());
                }
            }
        }
    }
    new
}

impl Elem {
    /// A new element to put where `scope` is in scope. Its name is
    /// canonical, such as `w:p`.
    pub fn new(scope: &Arc<Scope>, name: &str) -> Self {
        let mut elem = Elem {
            name: name.into(),
            qname: name.into(),
            attrs: Vec::new(),
            children: Items::default(),
            scope: scope.clone(),
            declares: false,
            start: None,
            end: None,
        };
        elem.qname = elem.write_as(name, false).into();
        elem
    }

    /// The name to write for a canonical one, declaring its namespace here
    /// if it is not in scope.
    fn write_as(&mut self, name: &str, attribute: bool) -> String {
        let Some((short, local)) = name.split_once(':') else {
            return name.to_owned();
        };
        if short == "xml" {
            return name.to_owned();
        }
        if let Some(prefix) = self.scope.prefix_for(short, attribute) {
            return if prefix.is_empty() {
                local.to_owned()
            } else {
                format!("{prefix}:{local}")
            };
        }
        if let Some(uri) = namespace_uri(short, self.scope.strict()) {
            self.declare(short, uri);
        }
        name.to_owned()
    }

    /// The prefix a namespace has here, by the canonical one, such as `p14`,
    /// for an attribute that names it, as `Requires` does. It is declared on
    /// this element if it is not in scope.
    pub fn prefix_of(&mut self, short: &str) -> String {
        if let Some(prefix) = self.scope.prefix_for(short, true) {
            return prefix.to_owned();
        }
        if let Some(uri) = namespace_uri(short, self.scope.strict()) {
            self.declare(short, uri);
        }
        short.to_owned()
    }

    /// Lets readers of the part, whose root this is, ignore what is in the
    /// namespace with the canonical prefix, if they do not know it.
    pub fn let_ignore(&mut self, short: &str) {
        let prefix = self.prefix_of(short);
        let known = self.attr("mc:Ignorable").unwrap_or_default();
        if !known.split_whitespace().any(|word| word == prefix) {
            let all = format!("{known} {prefix}").trim_start().to_owned();
            self.set_attr("mc:Ignorable", all);
        }
    }

    /// Declares a prefix on this element.
    fn declare(&mut self, prefix: &str, uri: &str) {
        let binding = (prefix.to_owned(), uri.to_owned());
        self.scope = Arc::new(if self.declares {
            let mut bindings = self.scope.bindings.clone();
            bindings.push(binding);
            Scope {
                outer: self.scope.outer.clone(),
                bindings,
            }
        } else {
            Scope {
                outer: Some(self.scope.clone()),
                bindings: vec![binding],
            }
        });
        self.declares = true;
        self.start = None;
    }

    /// Leaves out what this element declares itself of the namespace with the
    /// canonical prefix `short`, where the element around it does the same.
    pub fn declare_less(&mut self, short: &str, around: &Scope) {
        if !self.declares {
            return;
        }
        let is_needless = |(prefix, uri): &(String, String)| {
            short_prefix(uri) == Some(short) && around.uri(prefix) == Some(uri)
        };
        let bindings = &self.scope.bindings;
        if !bindings.iter().any(is_needless) {
            return;
        }
        let rest = bindings.iter().filter(|binding| !is_needless(binding));
        let rest: Vec<(String, String)> = rest.cloned().collect();
        self.declares = !rest.is_empty();
        self.scope = match (&self.scope.outer, self.declares) {
            (Some(outer), false) => outer.clone(),
            (outer, _) => Arc::new(Scope {
                outer: outer.clone(),
                bindings: rest,
            }),
        };
        self.start = None;
    }

    /// The prefixes in scope for what this element holds.
    pub fn scope(&self) -> &Arc<Scope> {
        &self.scope
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is(&self, name: &str) -> bool {
        &*self.name == name
    }

    /// Gives it another name; what it says and holds stays.
    pub fn rename(&mut self, name: &str) {
        if self.is(name) {
            return;
        }
        self.name = name.into();
        self.qname = self.write_as(name, false).into();
        self.start = None;
        self.end = None;
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|attr| &*attr.name == name)
            .map(|attr| attr.value.as_str())
    }

    /// The attributes with their canonical names.
    pub fn attrs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.attrs
            .iter()
            .map(|attr| (&*attr.name, attr.value.as_str()))
    }

    /// Sets an attribute, in its place if the element has it.
    pub fn set_attr(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some(attr) = self.attrs.iter_mut().find(|attr| &*attr.name == name) {
            if attr.value != value {
                attr.value = value;
                self.start = None;
            }
            return;
        }
        let qname = self.write_as(name, true).into();
        self.attrs.push(Attr {
            name: name.into(),
            qname,
            value,
        });
        self.start = None;
    }

    /// Sets an attribute, or takes it off with `None`.
    pub fn put_attr(&mut self, name: &str, value: Option<&str>) {
        match value {
            Some(value) => self.set_attr(name, value),
            None => self.remove_attr(name),
        }
    }

    pub fn remove_attr(&mut self, name: &str) {
        let before = self.attrs.len();
        self.attrs.retain(|attr| &*attr.name != name);
        if self.attrs.len() != before {
            self.start = None;
        }
    }

    /// The same element with an attribute, for building one.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.set_attr(name, value);
        self
    }

    /// The same element holding something more, for building one.
    pub fn holding(mut self, item: impl Into<Item>) -> Self {
        self.children.own().push(item.into());
        self
    }

    pub fn items(&self) -> &[Item] {
        &self.children
    }

    /// What the element holds, to change at will: what is not touched is
    /// still written as it was.
    pub fn items_mut(&mut self) -> &mut Vec<Item> {
        self.children.own()
    }

    pub fn elements(&self) -> impl DoubleEndedIterator<Item = &Elem> {
        self.children.iter().filter_map(Item::as_elem)
    }

    pub fn elements_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Elem> {
        let items = self.children.own_items().iter_mut();
        items.filter_map(Item::as_elem_mut)
    }

    pub fn child(&self, name: &str) -> Option<&Elem> {
        self.elements().find(|elem| elem.is(name))
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Elem> {
        let index = self.children.iter().position(|item| item.is(name))?;
        self.children.own_items()[index].as_elem_mut()
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Elem> {
        self.elements().filter(move |elem| elem.is(name))
    }

    /// The children named `name` of a list whose places count, as
    /// [`xml::Element::entries`] finds them.
    pub fn entries<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Elem> {
        self.elements().flat_map(move |elem| {
            let inside = elem.is("mc:AlternateContent").then(|| {
                elem.child("mc:Fallback")
                    .or_else(|| elem.child("mc:Choice"))
            });
            std::iter::once(elem)
                .chain(
                    inside
                        .flatten()
                        .into_iter()
                        .flat_map(|choice| choice.elements()),
                )
                .filter(move |elem| elem.is(name))
        })
    }

    /// The element down a path of names.
    pub fn at(&self, path: &[&str]) -> Option<&Elem> {
        path.iter().try_fold(self, |elem, name| elem.child(name))
    }

    pub fn at_mut(&mut self, path: &[&str]) -> Option<&mut Elem> {
        let mut elem = self;
        for name in path {
            elem = elem.child_mut(name)?;
        }
        Some(elem)
    }

    /// The text directly inside the element.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for item in self.children.iter() {
            if let Item::Text(text) = item {
                out.push_str(&text.value());
            }
        }
        out
    }

    /// Makes `text` all the element holds, if it is not already.
    pub fn set_text(&mut self, text: &str) {
        if self
            .children
            .iter()
            .all(|item| matches!(item, Item::Text(_)))
            && self.text() == text
        {
            return;
        }
        self.children = Items::default();
        if !text.is_empty() {
            self.children.own().push(Text::new(text).into());
        }
    }

    pub fn push(&mut self, item: impl Into<Item>) {
        self.children.own().push(item.into());
    }

    /// Takes out the child elements with the name.
    pub fn remove(&mut self, name: &str) {
        if self.children.iter().any(|item| item.is(name)) {
            self.children.own().retain(|item| !item.is(name));
        }
    }

    /// Puts a child element where the schema wants it. `order` lists the
    /// names of the children in the order the schema gives; the element goes
    /// before the first child that comes after it there. One of the same
    /// name stays ahead of it.
    pub fn insert_ordered(&mut self, elem: Elem, order: &[&str]) {
        let rank = |name: &str| order.iter().position(|known| *known == name);
        let place = rank(elem.name()).and_then(|own| {
            self.children.iter().position(|item| {
                item.as_elem()
                    .and_then(|child| rank(child.name()))
                    .is_some_and(|other| other > own)
            })
        });
        // What the schema does not order, such as an extension list Kernova
        // has not heard of, comes last; go ahead of it only when known.
        match place {
            Some(index) => self.children.own().insert(index, elem.into()),
            None => self.children.own().push(elem.into()),
        }
    }

    /// The child with the name, put in its place by `order` if missing.
    pub fn child_or_insert(&mut self, name: &str, order: &[&str]) -> &mut Elem {
        if self.child(name).is_none() {
            let elem = Elem::new(&self.scope, name);
            self.insert_ordered(elem, order);
        }
        self.child_mut(name).expect("it was put there")
    }

    /// Replaces the child of the same name, or puts a new one in its place
    /// by `order`.
    pub fn put(&mut self, elem: Elem, order: &[&str]) {
        match self.children.iter().position(|item| item.is(elem.name())) {
            Some(index) => self.children.own()[index] = elem.into(),
            None => self.insert_ordered(elem, order),
        }
    }

    /// Calls `f` for this element and every one inside it, outermost first.
    pub fn walk(&self, f: &mut dyn FnMut(&Elem)) {
        f(self);
        for child in self.elements() {
            child.walk(f);
        }
    }

    pub fn walk_mut(&mut self, f: &mut dyn FnMut(&mut Elem)) {
        f(self);
        for child in self.elements_mut() {
            child.walk_mut(f);
        }
    }

    /// Whether this element or one inside it satisfies `f`.
    pub fn any(&self, f: &dyn Fn(&Elem) -> bool) -> bool {
        f(self) || self.elements().any(|child| child.any(f))
    }

    /// Takes out, at any depth, the elements `f` picks.
    pub fn prune(&mut self, f: &mut dyn FnMut(&Elem) -> bool) {
        self.edit(&mut |elem| match f(elem) {
            true => Edit::Drop,
            false => Edit::Keep,
        });
    }

    /// Does to each element in this one, at any depth, what `f` says: first
    /// to an element, then to those that it holds then. What stays as it is
    /// goes on sharing with copies of it.
    pub fn edit(&mut self, f: &mut dyn FnMut(&Elem) -> Edit) {
        if let Some(items) = edited(&self.children, f) {
            *self.children.own() = items;
        }
    }

    /// Where the element stands in the part it was read from, in bytes. One
    /// that was made, or whose own tag has changed, stands nowhere.
    pub fn place(&self) -> Option<Range<usize>> {
        let start = &self.start.as_ref()?.range;
        let end = self.end.as_ref().map_or(start, |end| &end.range);
        Some(start.start..end.end)
    }

    /// The element's meaning, for code that reads [`xml`](crate::xml)
    /// trees.
    pub fn to_xml(&self) -> xml::Element {
        self.meaning(false)
    }

    /// The same with the [place](Elem::place) of each element, such as
    /// `120-245`, in an attribute [`PLACE`] ahead of its others, so that what
    /// is read from it can be found in the part again.
    pub fn to_placed_xml(&self) -> xml::Element {
        self.meaning(true)
    }

    fn meaning(&self, placed: bool) -> xml::Element {
        let place = self.place().filter(|_| placed);
        let place = place.map(|place| (PLACE.to_owned(), format!("{}-{}", place.start, place.end)));
        let attrs = self.attrs.iter();
        let attrs = attrs.map(|attr| (attr.name.to_string(), attr.value.clone()));
        xml::Element {
            name: self.name.to_string(),
            attrs: place.into_iter().chain(attrs).collect(),
            children: self
                .children
                .iter()
                .filter_map(|item| match item {
                    Item::Elem(elem) => Some(xml::Node::Element(elem.meaning(placed))),
                    Item::Text(text) => Some(xml::Node::Text(text.value().into_owned())),
                    Item::Other(_) => None,
                })
                .collect(),
        }
    }

    /// What the part, whose root this is, marks as something that readers
    /// may ignore.
    pub fn ignorable(&self) -> Ignorable {
        let prefixes = self.attr("mc:Ignorable").unwrap_or_default();
        Ignorable(
            prefixes
                .split_whitespace()
                .filter_map(|prefix| self.scope.uri(prefix))
                .map(|uri| match short_prefix(uri) {
                    Some(short) => format!("{short}:"),
                    None => format!("{{{uri}}}"),
                })
                .collect(),
        )
    }

    /// The element without what its part lets readers ignore. Another part
    /// it goes to does not say so, and readers would stumble over it.
    pub fn without(&self, ignorable: &Ignorable) -> Elem {
        let mut copy = self.clone();
        if ignorable.0.is_empty() {
            return copy;
        }
        let is_one = |name: &str| ignorable.0.iter().any(|start| name.starts_with(&**start));
        copy.prune(&mut |elem| is_one(elem.name()));
        copy.walk_mut(&mut |elem| {
            let extra: Vec<String> = elem
                .attrs()
                .map(|(name, _)| name)
                .filter(|name| is_one(name))
                .map(str::to_owned)
                .collect();
            for name in extra {
                elem.remove_attr(&name);
            }
        });
        copy
    }

    /// A copy to put in another part: it declares every prefix that it
    /// needs from around it and that `there` does not have as the same
    /// namespace.
    pub fn portable(&self, there: &Scope) -> Elem {
        let mut used = Vec::new();
        self.prefixes(&mut used);
        let mut copy = self.clone();
        for prefix in used {
            if let Some(uri) = self.scope.uri(&prefix)
                && there.uri(&prefix) != Some(uri)
                && !(copy.declares && copy.scope.bindings.iter().any(|(p, _)| *p == prefix))
            {
                let uri = uri.to_owned();
                copy.declare(&prefix, &uri);
            }
        }
        copy
    }

    /// The prefixes used in the element without being declared in it.
    fn prefixes(&self, used: &mut Vec<String>) {
        fn note(used: &mut Vec<String>, prefix: &str) {
            if prefix != "xml" && !used.iter().any(|known| known == prefix) {
                used.push(prefix.to_owned());
            }
        }
        let mut inside = Vec::new();
        note(
            &mut inside,
            self.qname.split_once(':').map_or("", |(prefix, _)| prefix),
        );
        for attr in &self.attrs {
            if let Some((prefix, _)) = attr.qname.split_once(':') {
                note(&mut inside, prefix);
            }
            // Attributes whose value is a list of prefixes.
            if matches!(
                &*attr.name,
                "Requires" | "mc:Ignorable" | "mc:MustUnderstand" | "mc:ProcessContent"
            ) {
                for word in attr.value.split_whitespace() {
                    note(&mut inside, word.split(':').next().unwrap_or_default());
                }
            }
        }
        for item in self.children.iter() {
            match item {
                Item::Elem(elem) => elem.prefixes(&mut inside),
                Item::Text(_) => {}
                Item::Other(other) => {
                    // Opaque markup: anything that looks like a prefix.
                    let text = other.as_str();
                    for (at, _) in text.match_indices(':') {
                        let start = text[..at]
                            .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')))
                            .map_or(0, |i| {
                                i + text[i..].chars().next().map_or(1, char::len_utf8)
                            });
                        note(&mut inside, &text[start..at]);
                    }
                }
            }
        }
        for prefix in inside {
            let own = self.declares && self.scope.bindings.iter().any(|(p, _)| *p == prefix);
            if !own {
                note(used, &prefix);
            }
        }
    }

    fn write(&self, out: &mut String) {
        let empty = self.children.is_empty() && self.end.is_none();
        match &self.start {
            Some(raw) => {
                let tag = raw.as_str();
                match tag.strip_suffix("/>") {
                    // It was empty and is not any more.
                    Some(open) if !empty => {
                        out.push_str(open.trim_end());
                        out.push('>');
                    }
                    _ => out.push_str(tag),
                }
            }
            None => {
                out.push('<');
                out.push_str(&self.qname);
                if self.declares {
                    for (prefix, uri) in &self.scope.bindings {
                        out.push_str(" xmlns");
                        if !prefix.is_empty() {
                            out.push(':');
                            out.push_str(prefix);
                        }
                        out.push_str("=\"");
                        escape_into(out, uri, true);
                        out.push('"');
                    }
                }
                for attr in &self.attrs {
                    out.push(' ');
                    out.push_str(&attr.qname);
                    out.push_str("=\"");
                    escape_into(out, &attr.value, true);
                    out.push('"');
                }
                out.push_str(if empty { "/>" } else { ">" });
            }
        }
        for item in self.children.iter() {
            item.write(out);
        }
        match &self.end {
            Some(raw) => out.push_str(raw.as_str()),
            None if empty => {}
            None => {
                out.push_str("</");
                out.push_str(&self.qname);
                out.push('>');
            }
        }
    }

    /// The element as markup, on its own.
    pub fn to_markup(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    /// Reads markup written with canonical prefixes, such as
    /// `<w:p><w:r/></w:p>`, as elements for this element to hold. Names
    /// without a prefix take `default`, a fixed prefix or empty for none.
    ///
    /// # Panics
    ///
    /// If the markup is not well formed: it is Kernova's own.
    pub fn fragment(&self, markup: &str, default: &str) -> Vec<Item> {
        fragment(markup, default, &self.scope)
    }
}

/// See [`Elem::fragment`].
pub fn fragment(markup: &str, default: &str, scope: &Arc<Scope>) -> Vec<Item> {
    let mut reader = Reader::from_str(markup);
    let mut stack: Vec<Elem> = Vec::new();
    let mut items = Vec::new();
    let full = |name: &str| {
        if name.contains(':') || default.is_empty() {
            name.to_owned()
        } else {
            format!("{default}:{name}")
        }
    };
    let begin = |start: &BytesStart<'_>, scope: &Arc<Scope>| {
        let mut elem = Elem::new(scope, &full(start.name().as_ref()));
        for attribute in start.attributes().with_checks(false).flatten() {
            let key: &str = attribute.key.as_ref();
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(Cow::into_owned)
                .unwrap_or_default();
            elem.set_attr(key, value);
        }
        elem
    };
    loop {
        let item: Item = match reader.read_event().expect("Kernova's own markup") {
            Event::Start(start) => {
                let scope = stack.last().map_or(scope, |outer| &outer.scope).clone();
                stack.push(begin(&start, &scope));
                continue;
            }
            Event::Empty(start) => {
                let scope = stack.last().map_or(scope, |outer| &outer.scope).clone();
                begin(&start, &scope).into()
            }
            Event::End(_) => stack.pop().expect("a start tag").into(),
            Event::Text(text) => Text::new(text.xml10_content().into_owned()).into(),
            Event::CData(data) => Text::new(data.xml10_content().into_owned()).into(),
            Event::GeneralRef(reference) => {
                let text = match reference.resolve_char_ref() {
                    Ok(Some(ch)) => ch.to_string(),
                    _ => quick_xml::escape::resolve_predefined_entity(&reference)
                        .unwrap_or_default()
                        .to_owned(),
                };
                Text::new(text).into()
            }
            Event::Eof => break,
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => continue,
        };
        let holder = match stack.last_mut() {
            Some(outer) => outer.children.own(),
            None => &mut items,
        };
        // Text comes in pieces around its references.
        if let (
            Some(Item::Text(Text(TextKind::New(last)))),
            Item::Text(Text(TextKind::New(more))),
        ) = (holder.last_mut(), &item)
        {
            last.push_str(more);
        } else {
            holder.push(item);
        }
    }
    items
}

/// A whole part.
#[derive(Clone, Debug)]
pub struct Tree {
    /// What comes before the root element: the declaration and comments.
    before: String,
    pub root: Elem,
    after: String,
}

impl Tree {
    /// Reads a part. The content of elements named in `opaque` is kept as
    /// one piece of markup, for big ones that are read another way.
    pub fn parse(bytes: &[u8], opaque: &[&str]) -> Result<Tree, String> {
        let source: Arc<str> = xml::decode(bytes).into();
        let mut names = Names::default();
        let mut reader = Reader::from_str(&source);
        let mut stack: Vec<Elem> = Vec::new();
        let mut root: Option<Elem> = None;
        let mut root_from = 0;
        let mut root_to = 0;
        let empty = Arc::new(Scope::default());
        loop {
            let from = reader.buffer_position() as usize;
            let event = reader
                .read_event()
                .map_err(|error| format!("{error} (at byte {})", reader.error_position()))?;
            let to = reader.buffer_position() as usize;
            let raw = |range: Range<usize>| Raw {
                source: source.clone(),
                range,
            };
            match event {
                Event::Start(_) | Event::Empty(_) if root.is_some() => {
                    return Err("content after the root element".into());
                }
                Event::Start(start) => {
                    if stack.len() >= MAX_DEPTH {
                        return Err("elements are nested too deeply".into());
                    }
                    if stack.is_empty() {
                        root_from = from;
                    }
                    let scope = stack.last().map_or(&empty, |outer| &outer.scope).clone();
                    let mut elem = names.open(&start, &scope, raw(from..to));
                    if opaque.contains(&&*elem.name) {
                        reader.read_to_end(start.name()).map_err(|error| {
                            format!("{error} (at byte {})", reader.error_position())
                        })?;
                        let after = reader.buffer_position() as usize;
                        let end = source[..after].rfind("</").unwrap_or(after);
                        if end > to {
                            elem.children
                                .own()
                                .push(Item::Other(Other(OtherKind::Raw(raw(to..end)))));
                        }
                        elem.end = Some(raw(end..after));
                        match stack.last_mut() {
                            Some(outer) => outer.children.own().push(elem.into()),
                            None => {
                                root_to = after;
                                root = Some(elem);
                            }
                        }
                    } else {
                        stack.push(elem);
                    }
                }
                Event::Empty(start) => {
                    let scope = stack.last().map_or(&empty, |outer| &outer.scope).clone();
                    let elem = names.open(&start, &scope, raw(from..to));
                    match stack.last_mut() {
                        Some(outer) => outer.children.own().push(elem.into()),
                        None => {
                            (root_from, root_to) = (from, to);
                            root = Some(elem);
                        }
                    }
                }
                Event::End(_) => {
                    let mut elem = stack.pop().ok_or("an end tag without a start tag")?;
                    elem.end = Some(raw(from..to));
                    match stack.last_mut() {
                        Some(outer) => outer.children.own().push(elem.into()),
                        None => {
                            root_to = to;
                            root = Some(elem);
                        }
                    }
                }
                Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                    let Some(outer) = stack.last_mut() else {
                        continue;
                    };
                    match outer.children.own().last_mut() {
                        Some(Item::Text(Text(TextKind::Raw(last)))) if last.range.end == from => {
                            last.range.end = to;
                        }
                        _ => outer
                            .children
                            .own()
                            .push(Item::Text(Text(TextKind::Raw(raw(from..to))))),
                    }
                }
                Event::Comment(_) | Event::PI(_) => {
                    if let Some(outer) = stack.last_mut() {
                        outer
                            .children
                            .own()
                            .push(Item::Other(Other(OtherKind::Raw(raw(from..to)))));
                    }
                }
                Event::Decl(_) | Event::DocType(_) => {}
                Event::Eof => break,
            }
        }
        if !stack.is_empty() {
            return Err("the XML ends before all elements are closed".into());
        }
        let root = root.ok_or("the XML has no root element")?;
        // The part is written as UTF-8 whatever it was read as.
        let utf8 = std::str::from_utf8(bytes).is_ok();
        let before = if utf8 {
            source[..root_from].to_owned()
        } else {
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n".to_owned()
        };
        Ok(Tree {
            before,
            root,
            after: source[root_to..].to_owned(),
        })
    }

    /// A new part with this root, which declares all that it was made with.
    pub fn new(mut root: Elem) -> Tree {
        if !root.declares || root.scope.outer.is_some() {
            let mut bindings: Vec<(String, String)> = Vec::new();
            let mut scope = Some(&*root.scope);
            while let Some(here) = scope {
                for binding in here.bindings.iter().rev() {
                    if !bindings.iter().any(|(known, _)| *known == binding.0) {
                        bindings.push(binding.clone());
                    }
                }
                scope = here.outer.as_deref();
            }
            bindings.reverse();
            root.declares = !bindings.is_empty();
            root.start = None;
            root.scope = Arc::new(Scope {
                outer: None,
                bindings,
            });
        }
        Tree {
            before: "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n".to_owned(),
            root,
            after: String::new(),
        }
    }

    /// The part's characters.
    pub fn write(&self) -> String {
        let mut out = String::with_capacity(self.before.len() + self.after.len() + 1024);
        out.push_str(&self.before);
        self.root.write(&mut out);
        out.push_str(&self.after);
        out
    }
}

/// Names seen so far, each kept once.
#[derive(Default)]
struct Names {
    known: HashMap<String, Arc<str>>,
    /// Canonical names by the name as written, for the scope they were
    /// worked out in.
    canonical: HashMap<(usize, bool, String), Arc<str>>,
}

impl Names {
    fn keep(&mut self, name: &str) -> Arc<str> {
        if let Some(known) = self.known.get(name) {
            return known.clone();
        }
        let kept: Arc<str> = name.into();
        self.known.insert(name.to_owned(), kept.clone());
        kept
    }

    fn canonical(&mut self, scope: &Arc<Scope>, qname: &str, attribute: bool) -> Arc<str> {
        // Scopes live as long as the tree being read, so an address names
        // one of them.
        let key = (Arc::as_ptr(scope) as usize, attribute, qname.to_owned());
        if let Some(known) = self.canonical.get(&key) {
            return known.clone();
        }
        let name = self.keep(&scope.canonical(qname, attribute));
        self.canonical.insert(key, name.clone());
        name
    }

    fn open(&mut self, start: &BytesStart<'_>, outer: &Arc<Scope>, raw: Raw) -> Elem {
        let mut bindings = Vec::new();
        let mut attrs = Vec::new();
        for attribute in start.attributes().with_checks(false).flatten() {
            let key: &str = attribute.key.as_ref();
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(Cow::into_owned)
                .unwrap_or_else(|_| attribute.value.clone().into_owned());
            if key == "xmlns" {
                bindings.push((String::new(), value));
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                bindings.push((prefix.to_owned(), value));
            } else {
                attrs.push((key.to_owned(), value));
            }
        }
        let declares = !bindings.is_empty();
        let scope = if declares {
            Arc::new(Scope {
                outer: Some(outer.clone()),
                bindings,
            })
        } else {
            outer.clone()
        };
        let qname = start.name();
        let qname: &str = qname.as_ref();
        Elem {
            name: self.canonical(&scope, qname, false),
            qname: self.keep(qname),
            attrs: attrs
                .into_iter()
                .map(|(key, value)| Attr {
                    name: self.canonical(&scope, &key, true),
                    qname: self.keep(&key),
                    value,
                })
                .collect(),
            children: Items::default(),
            scope,
            declares,
            start: Some(raw),
            end: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<!-- made by hand -->\n<s:worksheet xmlns:s=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"\n   xmlns:r = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships' xmlns:u=\"urn:x\" u:a='1 &amp; 2'>\n  <s:sheetData ><s:row r='1'/><s:row  r=\"2\"><s:c><s:v>a&#x20;&lt;<![CDATA[<b>]]></s:v></s:c></s:row></s:sheetData>\n  <?pi x?><u:odd/><s:drawing r:id=\"rId1\" />\n</s:worksheet>\n<!-- end -->";

    #[test]
    fn untouched_parts_come_back_as_they_were() {
        for opaque in [&[][..], &["x:sheetData"][..]] {
            let tree = Tree::parse(SHEET.as_bytes(), opaque).unwrap();
            assert_eq!(tree.write(), SHEET);
        }
        let with_bom = format!("\u{feff}{SHEET}");
        let tree = Tree::parse(with_bom.as_bytes(), &[]).unwrap();
        assert_eq!(tree.write(), SHEET);
    }

    #[test]
    fn names_are_canonical_and_text_is_resolved() {
        let tree = Tree::parse(SHEET.as_bytes(), &[]).unwrap();
        assert!(tree.root.is("x:worksheet"));
        assert_eq!(tree.root.attr("{urn:x}a"), Some("1 & 2"));
        let drawing = tree.root.child("x:drawing").unwrap();
        assert_eq!(drawing.attr("r:id"), Some("rId1"));
        let rows: Vec<_> = tree
            .root
            .child("x:sheetData")
            .unwrap()
            .children_named("x:row")
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].at(&["x:c", "x:v"]).unwrap().text(), "a <<b>");
        assert_eq!(
            tree.root.to_xml(),
            xml::parse(SHEET.as_bytes()).unwrap(),
            "the meaning is what the other reader gives"
        );
    }

    #[test]
    fn a_change_rewrites_only_its_own_tag() {
        let mut tree = Tree::parse(SHEET.as_bytes(), &[]).unwrap();
        let data = tree.root.child_mut("x:sheetData").unwrap();
        let row = data.elements_mut().next().unwrap();
        row.set_attr("r", "1");
        assert_eq!(
            tree.write(),
            SHEET,
            "setting the same value changes nothing"
        );
        let data = tree.root.child_mut("x:sheetData").unwrap();
        let row = data.elements_mut().next().unwrap();
        row.set_attr("r", "7");
        assert_eq!(
            tree.write(),
            SHEET.replace("<s:row r='1'/>", "<s:row r=\"7\"/>")
        );
        // Something put into an element that was empty.
        let cell = Elem::new(&tree.root.scope().clone(), "x:c").with("r", "A7");
        let data = tree.root.child_mut("x:sheetData").unwrap();
        data.elements_mut().next().unwrap().push(cell);
        assert_eq!(
            tree.write(),
            SHEET.replace("<s:row r='1'/>", "<s:row r=\"7\"><s:c r=\"A7\"/></s:row>")
        );
    }

    #[test]
    fn new_elements_use_the_prefixes_of_the_file() {
        let source = r#"<worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><sheetData/></worksheet>"#;
        let mut tree = Tree::parse(source.as_bytes(), &[]).unwrap();
        let drawing = Elem::new(&tree.root.scope().clone(), "x:drawing").with("r:id", "rId1");
        tree.root.push(drawing);
        assert_eq!(
            tree.write(),
            r#"<worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><sheetData/><drawing xmlns:r="http://purl.oclc.org/ooxml/officeDocument/relationships" r:id="rId1"/></worksheet>"#
        );
    }

    #[test]
    fn fragments_take_the_scope_they_go_into() {
        let tree = Tree::parse(SHEET.as_bytes(), &[]).unwrap();
        let items = tree
            .root
            .fragment(r#"<c r="A1" t="str"><v>1 &lt; 2 &amp; 3</v></c>"#, "x");
        let [Item::Elem(cell)] = &items[..] else {
            panic!("one element")
        };
        assert_eq!(
            cell.to_markup(),
            r#"<s:c r="A1" t="str"><s:v>1 &lt; 2 &amp; 3</s:v></s:c>"#
        );
        let items = tree.root.fragment("<a:off x=\"1\"/>", "");
        assert_eq!(
            items[0].as_elem().unwrap().to_markup(),
            r#"<a:off xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" x="1"/>"#
        );
    }

    #[test]
    fn children_go_where_the_schema_wants_them() {
        let source = "<a><b/><d/><zz/></a>";
        let mut tree = Tree::parse(source.as_bytes(), &[]).unwrap();
        let order = ["b", "c", "d", "e"];
        let scope = tree.root.scope().clone();
        tree.root.insert_ordered(Elem::new(&scope, "c"), &order);
        tree.root.put(Elem::new(&scope, "b").with("x", "1"), &order);
        tree.root.child_or_insert("d", &order).set_attr("y", "2");
        assert_eq!(tree.write(), "<a><b x=\"1\"/><c/><d y=\"2\"/><zz/></a>");
        tree.root.remove("c");
        tree.root.prune(&mut |elem| elem.is("zz"));
        assert_eq!(tree.write(), "<a><b x=\"1\"/><d y=\"2\"/></a>");
    }

    #[test]
    fn a_portable_copy_brings_its_namespaces() {
        let source = r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:q="urn:q" xmlns:z="urn:z"><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="q"><q:thing/></mc:Choice></mc:AlternateContent></p:sld>"#;
        let tree = Tree::parse(source.as_bytes(), &[]).unwrap();
        let there = Scope::of(&["p"]);
        let copy = tree.root.elements().next().unwrap().portable(&there);
        let markup = copy.to_markup();
        assert!(markup.contains(r#"xmlns:q="urn:q""#), "{markup}");
        assert!(!markup.contains("urn:z"), "{markup}");
        xml::parse(markup.as_bytes()).unwrap();
    }

    #[test]
    fn utf16_parts_are_written_as_utf8() {
        let text = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a>中</a>";
        let mut bytes = b"\xFF\xFE".to_vec();
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let tree = Tree::parse(&bytes, &[]).unwrap();
        assert_eq!(
            tree.write(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a>中</a>"
        );
    }

    #[test]
    fn broken_parts_are_refused() {
        for bad in ["", "<a>", "<a></b>", "<a/><b/>", "</a>"] {
            assert!(Tree::parse(bad.as_bytes(), &[]).is_err(), "{bad:?}");
        }
        let deep = "<a>".repeat(400) + &"</a>".repeat(400);
        assert!(Tree::parse(deep.as_bytes(), &[]).is_err());
    }
}
