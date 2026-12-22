//! XPath 1.0 over a [`Document`]: every axis but `namespace`, and the
//! functions of its core library.

mod parse;

use super::xml::{Document, Kind, Name, NodeId};
use parse::{Axis, Expr, Op, Step, Test, parse};
use std::cell::Cell;

/// The nodes a path finds, in the document's order. `None` if it is not
/// one XPath allows, does not find nodes (as `count(//a)` does not), or
/// goes on for too long.
pub(super) fn select(document: &Document, path: &str) -> Option<Vec<NodeId>> {
    let expr = parse(document, path)?;
    let search = Search {
        document,
        left: Cell::new(MOST_VISITS),
    };
    let whole = Context {
        node: 0,
        position: 1,
        size: 1,
    };
    match search.value(&expr, whole)? {
        Found::Nodes(nodes) => Some(nodes),
        _ => None,
    }
}

/// How many nodes a search may look at in all, which keeps paths such as
/// `//*//*//*` from going on for minutes.
const MOST_VISITS: usize = 3_000_000;

/// What an expression gives.
#[derive(Clone, Debug)]
enum Found {
    Nodes(Vec<NodeId>),
    Text(String),
    Number(f64),
    Truth(bool),
}

#[derive(Clone, Copy)]
struct Context {
    node: NodeId,
    position: usize,
    size: usize,
}

struct Search<'a> {
    document: &'a Document,
    /// How many more nodes may be looked at.
    left: Cell<usize>,
}

fn number_of(text: &str) -> f64 {
    let text = text.trim();
    let plain = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-');
    if text.is_empty() || !text.chars().all(plain) {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

fn text_of(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else {
        // Rust writes numbers in full, as XPath wants them.
        format!("{}", if n == 0.0 { 0.0 } else { n })
    }
}

fn round(n: f64) -> f64 {
    (n + 0.5).floor()
}

impl Search<'_> {
    fn visit(&self, count: usize) -> Option<()> {
        self.left.set(self.left.get().checked_sub(count + 1)?);
        Some(())
    }

    fn text(&self, found: &Found) -> String {
        match found {
            Found::Nodes(nodes) => nodes
                .first()
                .map_or(String::new(), |node| self.document.text(*node)),
            Found::Text(text) => text.clone(),
            Found::Number(n) => text_of(*n),
            Found::Truth(b) => b.to_string(),
        }
    }

    fn number(&self, found: &Found) -> f64 {
        match found {
            Found::Number(n) => *n,
            Found::Truth(b) => f64::from(u8::from(*b)),
            other => number_of(&self.text(other)),
        }
    }

    fn truth(&self, found: &Found) -> bool {
        match found {
            Found::Nodes(nodes) => !nodes.is_empty(),
            Found::Text(text) => !text.is_empty(),
            Found::Number(n) => *n != 0.0 && !n.is_nan(),
            Found::Truth(b) => *b,
        }
    }

    fn value(&self, expr: &Expr, at: Context) -> Option<Found> {
        self.visit(0)?;
        Some(match expr {
            Expr::Text(text) => Found::Text(text.clone()),
            Expr::Number(n) => Found::Number(*n),
            Expr::Negative(e) => Found::Number(-self.number(&self.value(e, at)?)),
            Expr::Two(op, a, b) => self.two(*op, a, b, at)?,
            Expr::Call(name, args) => {
                let args: Vec<Found> = args
                    .iter()
                    .map(|arg| self.value(arg, at))
                    .collect::<Option<_>>()?;
                self.call(name, &args, at)?
            }
            Expr::Path { absolute, steps } => {
                let from = if *absolute { 0 } else { at.node };
                Found::Nodes(self.go(vec![from], steps)?)
            }
            Expr::From {
                base,
                predicates,
                steps,
            } => {
                let Found::Nodes(mut nodes) = self.value(base, at)? else {
                    return None;
                };
                for predicate in predicates {
                    nodes = self.kept(nodes, predicate)?;
                }
                Found::Nodes(self.go(nodes, steps)?)
            }
        })
    }

    fn two(&self, op: Op, a: &Expr, b: &Expr, at: Context) -> Option<Found> {
        let left = self.value(a, at)?;
        if op == Op::Or && self.truth(&left) || op == Op::And && !self.truth(&left) {
            return Some(Found::Truth(op == Op::Or));
        }
        let right = self.value(b, at)?;
        Some(match op {
            Op::Or | Op::And => Found::Truth(self.truth(&right)),
            Op::Union => {
                let (Found::Nodes(mut nodes), Found::Nodes(more)) = (left, right) else {
                    return None;
                };
                nodes.extend(more);
                nodes.sort_unstable();
                nodes.dedup();
                Found::Nodes(nodes)
            }
            Op::Add | Op::Subtract | Op::Multiply | Op::Divide | Op::Modulo => {
                let (x, y) = (self.number(&left), self.number(&right));
                Found::Number(match op {
                    Op::Add => x + y,
                    Op::Subtract => x - y,
                    Op::Multiply => x * y,
                    Op::Divide => x / y,
                    _ => x % y,
                })
            }
            _ => Found::Truth(self.compare(op, &left, &right)?),
        })
    }

    /// Comparing sets of nodes asks whether any of them compares so.
    fn compare(&self, op: Op, a: &Found, b: &Found) -> Option<bool> {
        let one = |x: &Found, y: &Found| {
            if matches!(op, Op::Equal | Op::Not) {
                let same = match (x, y) {
                    (Found::Truth(_), _) | (_, Found::Truth(_)) => self.truth(x) == self.truth(y),
                    (Found::Number(_), _) | (_, Found::Number(_)) => {
                        self.number(x) == self.number(y)
                    }
                    _ => self.text(x) == self.text(y),
                };
                return same == (op == Op::Equal);
            }
            let (x, y) = (self.number(x), self.number(y));
            match op {
                Op::Less => x < y,
                Op::LessOrEqual => x <= y,
                Op::Greater => x > y,
                _ => x >= y,
            }
        };
        let texts = |nodes: &[NodeId]| -> Vec<Found> {
            nodes
                .iter()
                .map(|node| Found::Text(self.document.text(*node)))
                .collect()
        };
        Some(match (a, b) {
            (Found::Nodes(_), Found::Truth(_)) | (Found::Truth(_), Found::Nodes(_)) => {
                one(&Found::Truth(self.truth(a)), &Found::Truth(self.truth(b)))
            }
            (Found::Nodes(x), Found::Nodes(y)) => {
                self.visit(x.len().saturating_mul(y.len()))?;
                let (x, y) = (texts(x), texts(y));
                x.iter().any(|x| y.iter().any(|y| one(x, y)))
            }
            (Found::Nodes(x), _) => texts(x).iter().any(|x| one(x, b)),
            (_, Found::Nodes(y)) => texts(y).iter().any(|y| one(a, y)),
            _ => one(a, b),
        })
    }

    /// Where the steps lead from some nodes.
    fn go(&self, mut from: Vec<NodeId>, steps: &[Step]) -> Option<Vec<NodeId>> {
        for step in steps {
            let mut all = Vec::new();
            for node in from {
                let on_axis = self.axis(node, step.axis)?;
                self.visit(on_axis.len())?;
                let mut nodes: Vec<NodeId> = on_axis
                    .into_iter()
                    .filter(|&node| self.passes(node, step))
                    .collect();
                for predicate in &step.predicates {
                    nodes = self.kept(nodes, predicate)?;
                }
                all.extend(nodes);
            }
            all.sort_unstable();
            all.dedup();
            from = all;
        }
        Some(from)
    }

    /// The nodes for which a predicate holds, counted in the order given.
    fn kept(&self, nodes: Vec<NodeId>, predicate: &Expr) -> Option<Vec<NodeId>> {
        let size = nodes.len();
        let mut kept = Vec::new();
        for (i, node) in nodes.into_iter().enumerate() {
            let position = i + 1;
            let context = Context {
                node,
                position,
                size,
            };
            let found = self.value(predicate, context)?;
            let holds = match found {
                Found::Number(n) => n == position as f64,
                other => self.truth(&other),
            };
            if holds {
                kept.push(node);
            }
        }
        Some(kept)
    }

    /// Past the last node inside `node`.
    fn end(&self, node: NodeId) -> NodeId {
        let mut last = node;
        loop {
            let here = &self.document.nodes[last];
            match here.children.last().or(here.attributes.last()) {
                Some(next) => last = *next,
                None => return last + 1,
            }
        }
    }

    /// The nodes on an axis, nearest first.
    fn axis(&self, node: NodeId, axis: Axis) -> Option<Vec<NodeId>> {
        let nodes = &self.document.nodes;
        let plain = |id: &NodeId| !matches!(nodes[*id].kind, Kind::Attribute(..));
        let above = || std::iter::successors(nodes[node].parent, |&up| nodes[up].parent);
        let siblings = || match (plain(&node), nodes[node].parent) {
            (true, Some(parent)) => &nodes[parent].children[..],
            _ => &[],
        };
        self.visit(0)?;
        Some(match axis {
            Axis::Own => vec![node],
            Axis::Child => nodes[node].children.clone(),
            Axis::Attribute => nodes[node].attributes.clone(),
            Axis::Parent => nodes[node].parent.into_iter().collect(),
            Axis::Ancestor => above().collect(),
            Axis::AncestorOrSelf => std::iter::once(node).chain(above()).collect(),
            Axis::Descendant => (node + 1..self.end(node)).filter(plain).collect(),
            Axis::DescendantOrSelf => std::iter::once(node)
                .chain((node + 1..self.end(node)).filter(plain))
                .collect(),
            Axis::FollowingSibling => {
                let after = siblings().partition_point(|&id| id <= node);
                siblings()[after..].to_vec()
            }
            Axis::PrecedingSibling => {
                let before = siblings().partition_point(|&id| id < node);
                siblings()[..before].iter().rev().copied().collect()
            }
            Axis::Following => (self.end(node)..nodes.len()).filter(plain).collect(),
            Axis::Preceding => {
                let above: Vec<NodeId> = above().collect();
                (0..node)
                    .rev()
                    .filter(plain)
                    .filter(|id| !above.contains(id))
                    .collect()
            }
        })
    }

    fn passes(&self, node: NodeId, step: &Step) -> bool {
        let kind = &self.document.nodes[node].kind;
        // Names are of attributes on their axis and of elements on others.
        let named: Option<&Name> = match kind {
            Kind::Element(name) if step.axis != Axis::Attribute => Some(name),
            Kind::Attribute(name, _) if step.axis == Axis::Attribute => Some(name),
            _ => None,
        };
        match &step.test {
            Test::Node => true,
            Test::Text => matches!(kind, Kind::Text(_)),
            Test::Comment => matches!(kind, Kind::Comment(_)),
            Test::Instruction(target) => matches!(kind, Kind::Instruction(own, _)
                if target.as_ref().is_none_or(|target| target == own)),
            Test::Any(space) => {
                named.is_some_and(|name| space.as_ref().is_none_or(|space| *space == name.space))
            }
            Test::Named(space, local) => {
                named.is_some_and(|name| name.space == *space && name.local() == local)
            }
        }
    }

    fn call(&self, name: &str, args: &[Found], at: Context) -> Option<Found> {
        // Many take the node at hand where they are given nothing.
        let own;
        let first = match args.first() {
            Some(first) => first,
            None => {
                own = Found::Nodes(vec![at.node]);
                &own
            }
        };
        let text = |i: usize| args.get(i).map_or(String::new(), |arg| self.text(arg));
        let nodes = || match first {
            Found::Nodes(nodes) => Some(nodes),
            _ => None,
        };
        Some(match name {
            "last" => Found::Number(at.size as f64),
            "position" => Found::Number(at.position as f64),
            "count" => Found::Number(nodes()?.len() as f64),
            "sum" => {
                let numbers = nodes()?
                    .iter()
                    .map(|node| number_of(&self.document.text(*node)));
                Found::Number(numbers.sum())
            }
            "name" | "local-name" | "namespace-uri" => {
                let node = nodes()?.first();
                let own = node.and_then(|node| self.document.name(*node));
                let target = node.and_then(|node| match &self.document.nodes[*node].kind {
                    Kind::Instruction(target, _) if name != "namespace-uri" => Some(target.clone()),
                    _ => None,
                });
                Found::Text(match own {
                    Some(own) if name == "name" => own.full.clone(),
                    Some(own) if name == "local-name" => own.local().to_owned(),
                    Some(own) => own.space.to_string(),
                    None => target.unwrap_or_default(),
                })
            }
            "string" => Found::Text(self.text(first)),
            "concat" => Found::Text(args.iter().map(|arg| self.text(arg)).collect()),
            "starts-with" => Found::Truth(text(0).starts_with(&text(1))),
            "contains" => Found::Truth(text(0).contains(&text(1))),
            "substring-before" => Found::Text(
                text(0)
                    .split_once(&text(1))
                    .map_or(String::new(), |(before, _)| before.to_owned()),
            ),
            "substring-after" => Found::Text(
                text(0)
                    .split_once(&text(1))
                    .map_or(String::new(), |(_, after)| after.to_owned()),
            ),
            "substring" => {
                let from = round(self.number(&args[1]));
                let to = args
                    .get(2)
                    .map_or(f64::INFINITY, |arg| from + round(self.number(arg)));
                let kept = text(0)
                    .chars()
                    .enumerate()
                    .filter(|(i, _)| {
                        let place = (i + 1) as f64;
                        place >= from && place < to
                    })
                    .map(|(_, c)| c)
                    .collect();
                Found::Text(kept)
            }
            "string-length" => Found::Number(self.text(first).chars().count() as f64),
            "normalize-space" => Found::Text(
                self.text(first)
                    .split_ascii_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            "translate" => {
                let (from, to) = (text(1), text(2));
                let from: Vec<char> = from.chars().collect();
                let to: Vec<char> = to.chars().collect();
                let changed = text(0)
                    .chars()
                    .filter_map(|c| match from.iter().position(|f| *f == c) {
                        Some(i) => to.get(i).copied(),
                        None => Some(c),
                    })
                    .collect();
                Found::Text(changed)
            }
            "boolean" => Found::Truth(self.truth(first)),
            "not" => Found::Truth(!self.truth(first)),
            "true" => Found::Truth(true),
            "false" => Found::Truth(false),
            "lang" => Found::Truth(self.in_language(at.node, &text(0))),
            "number" => Found::Number(self.number(first)),
            "floor" => Found::Number(self.number(first).floor()),
            "ceiling" => Found::Number(self.number(first).ceil()),
            "round" => Found::Number(round(self.number(first))),
            _ => return None,
        })
    }

    /// Whether a node is in a language, by the nearest `xml:lang`.
    fn in_language(&self, node: NodeId, language: &str) -> bool {
        let nodes = &self.document.nodes;
        let language = language.to_ascii_lowercase();
        std::iter::successors(Some(node), |&up| nodes[up].parent)
            .find_map(|up| {
                nodes[up]
                    .attributes
                    .iter()
                    .find_map(|id| match &nodes[*id].kind {
                        Kind::Attribute(name, value) if name.full == "xml:lang" => Some(value),
                        _ => None,
                    })
            })
            .is_some_and(|value| {
                let value = value.to_ascii_lowercase();
                value
                    .strip_prefix(&language)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "<?xml version=\"1.0\"?>
        <shop xmlns:p='urn:p'><!-- 书 -->
          <book id='1' p:kind='a'><title>甲</title><price>30</price></book>
          <book id='2'><title>乙</title><price>12.5</price></book>
          <book id='3'><title>丙 &amp; 丁</title><price>40</price><p:note>x</p:note></book>
          <empty/>
        </shop>";

    fn texts(path: &str) -> Option<Vec<String>> {
        let document = Document::read(SHOP).unwrap();
        let nodes = select(&document, path)?;
        Some(nodes.into_iter().map(|node| document.text(node)).collect())
    }

    fn finds(path: &str, wanted: &[&str]) {
        let found = texts(path).unwrap_or_else(|| panic!("{path}"));
        assert_eq!(found, wanted, "{path}");
    }

    #[test]
    fn paths_find_what_they_should() {
        finds("//title", &["甲", "乙", "丙 & 丁"]);
        finds("/shop/book[2]/title", &["乙"]);
        finds("//book[last()]/@id", &["3"]);
        finds("//book[price>20]/title", &["甲", "丙 & 丁"]);
        finds("//book[@id='1' or price < 20][position()=2]/title", &["乙"]);
        finds("//book[not(@p:kind)]/@id", &["2", "3"]);
        finds("//p:note | //book[1]/price", &["30", "x"]);
        finds("//*[local-name()='note']", &["x"]);
        finds("//price[.=12.5]/preceding-sibling::title", &["乙"]);
        finds("//price[. = 40]/ancestor::book/@id", &["3"]);
        finds("//book[1]/following-sibling::*[1]/@id", &["2"]);
        finds("//title[contains(., '丁')]/../@*", &["3"]);
        finds("//book[count(*)=3]/title/text()", &["丙 & 丁"]);
        finds("(//price)[2]", &["12.5"]);
        finds("//book[position() mod 2 = 1]/@id", &["1", "3"]);
        finds("//book[string-length(title)=1]/@id", &["1", "2"]);
        finds("//book[sum(//price) > 80]/@id", &["1", "2", "3"]);
        finds("//comment()", &[" 书 "]);
        finds("//book[2]/following::title", &["丙 & 丁"]);
        finds("//book[3]/preceding::price[1]", &["12.5"]);
        finds("//empty", &[""]);
        finds("//nothing", &[]);
    }

    #[test]
    fn what_is_no_path_is_refused() {
        for path in [
            "",
            "//",
            "//book[",
            "count(//book)",
            "'x'",
            "1+1",
            "//q:x",
            "//book[foo()]",
            "$x",
            "//book]",
            "namespace::*",
        ] {
            assert!(texts(path).is_none(), "{path}");
        }
    }

    #[test]
    fn broken_xml_is_refused() {
        for source in [
            "",
            "text",
            "<a>",
            "<a></b>",
            "<a/><b/>",
            "<a x='1' x='2'/>",
            "<a>&nbsp;</a>",
            "<!DOCTYPE a [<!ENTITY b 'c'>]><a>&b;</a>",
            "<p:a/>",
            "<a/>x",
        ] {
            assert!(Document::read(source).is_none(), "{source}");
        }
        let deep = "<a>".repeat(300) + &"</a>".repeat(300);
        assert!(Document::read(&deep).is_none());
        assert!(Document::read("<a>&lt;&#65;&#x4e2d;<![CDATA[<&>]]></a>").is_some());
    }

    #[test]
    fn a_search_does_not_go_on_for_ever() {
        let wide = format!("<a>{}</a>", "<b><c/></b>".repeat(4000));
        let document = Document::read(&wide).unwrap();
        assert!(select(&document, "//*[count(//*[count(//*)>1])>1]").is_none());
        assert_eq!(
            select(&document, "//c").map(|nodes| nodes.len()),
            Some(4000)
        );
    }
}
