//! The editor's supported Office Math trees. Never flatten an unknown
//! operand into an editable, but different, mathematical expression.
use crate::xml::{Element, Writer};
use kernova_document::scholar::{Content, DEPTH, Delimiters, Equation as E, Operator, SIDE};

pub(crate) fn read(source: &Element) -> Option<Content> {
    let math = if source.is("m:oMathPara") {
        let mut items = source.children_named("m:oMath");
        let first = items.next()?;
        if items.next().is_some() {
            return None;
        }
        first
    } else {
        source
    };
    let e = read_row(math, 0)?;
    if !e.valid() {
        return None;
    }
    Some(e.content())
}

fn read_row(parent: &Element, depth: usize) -> Option<E> {
    if depth > DEPTH {
        return None;
    }
    let mut terms = vec![];
    for term in parent.elements() {
        let arg = |name| read_row(term.child(name)?, depth + 1);
        let value = match term.name.as_str() {
            "m:argPr" | "m:ctrlPr" => continue,
            "m:r" => {
                if term
                    .elements()
                    .any(|e| !matches!(e.name.as_str(), "m:t" | "m:rPr" | "w:rPr"))
                {
                    return None;
                }
                let text: String = term.children_named("m:t").map(Element::text).collect();
                if text.is_empty() {
                    continue;
                }
                if let Some(E::Text(t)) = terms.last_mut() {
                    t.push_str(&text);
                    continue;
                }
                E::Text(text)
            }
            "m:f" => {
                if term
                    .child("m:fPr")
                    .and_then(|p| p.child("m:type"))
                    .and_then(|v| v.attr("m:val"))
                    .is_some_and(|v| v != "bar")
                {
                    return None;
                }
                E::Fraction(arg("m:num")?.into(), arg("m:den")?.into())
            }
            "m:rad"
                if term
                    .child("m:deg")
                    .is_none_or(|d| d.elements().next().is_none()) =>
            {
                E::Root(arg("m:e")?.into())
            }
            "m:sSub" | "m:sSup" | "m:sSubSup" => E::Scripts {
                base: arg("m:e")?.into(),
                sub: if term.is("m:sSup") {
                    None
                } else {
                    Some(arg("m:sub")?.into())
                },
                sup: if term.is("m:sSub") {
                    None
                } else {
                    Some(arg("m:sup")?.into())
                },
            },
            "m:nary" => {
                let pr = term.child("m:naryPr");
                let op = match pr
                    .and_then(|p| p.child("m:chr"))
                    .and_then(|v| v.attr("m:val"))
                {
                    Some("∑") => Operator::Sum,
                    Some("∫") | None => Operator::Integral,
                    _ => return None,
                };
                if pr.is_some_and(|p| {
                    ["m:subHide", "m:supHide"].iter().any(|name| {
                        p.child(name).is_some_and(|v| {
                            !matches!(v.attr("m:val"), Some("0" | "false" | "off"))
                        })
                    })
                }) {
                    return None;
                }
                E::Nary {
                    op,
                    lower: arg("m:sub")?.into(),
                    upper: arg("m:sup")?.into(),
                    body: arg("m:e")?.into(),
                }
            }
            "m:m" => matrix(term, Delimiters::None, depth)?,
            "m:d" => {
                let delim = |name| term.child("m:dPr")?.child(name)?.attr("m:val");
                let delims = match (
                    delim("m:begChr").unwrap_or("("),
                    delim("m:endChr").unwrap_or(")"),
                ) {
                    ("[", "]") => Delimiters::Square,
                    ("(", ")") => Delimiters::Round,
                    _ => return None,
                };
                let mut items = term.children_named("m:e");
                let item = items.next()?;
                if items.next().is_some() || item.elements().count() != 1 {
                    return None;
                }
                matrix(item.child("m:m")?, delims, depth)?
            }
            _ => return None,
        };
        if terms.len() >= 1024 {
            return None;
        }
        terms.push(value);
    }
    E::row(terms)
}

fn matrix(term: &Element, delims: Delimiters, depth: usize) -> Option<E> {
    let mut rows = vec![];
    for row in term.children_named("m:mr") {
        if rows.len() >= SIDE {
            return None;
        }
        let mut cells = vec![];
        for cell in row.children_named("m:e") {
            if cells.len() >= SIDE {
                return None;
            }
            cells.push(read_row(cell, depth + 1)?);
        }
        rows.push(cells);
    }
    Some(E::Matrix(delims, rows))
}

fn part(w: &mut Writer, name: &str, expr: &E) {
    w.open(name, &[]);
    write(w, expr);
    w.close(name);
}

pub(crate) fn write(w: &mut Writer, expr: &E) {
    match expr {
        E::Text(text) => {
            w.open("m:r", &[]);
            w.text_element("m:t", &[("xml:space", "preserve")], text);
            w.close("m:r");
        }
        E::Row(row) => {
            for item in row {
                write(w, item)
            }
        }
        E::Fraction(top, bottom) => {
            w.open("m:f", &[]);
            part(w, "m:num", top);
            part(w, "m:den", bottom);
            w.close("m:f")
        }
        E::Root(text) => {
            w.open("m:rad", &[]);
            w.open("m:radPr", &[]);
            w.empty("m:degHide", &[("m:val", "1")]);
            w.close("m:radPr");
            w.empty("m:deg", &[]);
            part(w, "m:e", text);
            w.close("m:rad")
        }
        E::Scripts { base, sub, sup } => {
            let tag = if sub.is_none() {
                "m:sSup"
            } else if sup.is_none() {
                "m:sSub"
            } else {
                "m:sSubSup"
            };
            w.open(tag, &[]);
            part(w, "m:e", base);
            if let Some(sub) = sub {
                part(w, "m:sub", sub)
            }
            if let Some(sup) = sup {
                part(w, "m:sup", sup)
            }
            w.close(tag);
        }
        E::Nary {
            op,
            lower,
            upper,
            body,
        } => {
            w.open("m:nary", &[]);
            w.open("m:naryPr", &[]);
            let (symbol, limits) = match op {
                Operator::Sum => ("∑", "undOvr"),
                Operator::Integral => ("∫", "subSup"),
            };
            w.empty("m:chr", &[("m:val", symbol)]);
            w.empty("m:limLoc", &[("m:val", limits)]);
            w.close("m:naryPr");
            part(w, "m:sub", lower);
            part(w, "m:sup", upper);
            part(w, "m:e", body);
            w.close("m:nary");
        }
        E::Matrix(kind, rows) => {
            if *kind != Delimiters::None {
                let (l, r) = if *kind == Delimiters::Square {
                    ("[", "]")
                } else {
                    ("(", ")")
                };
                w.open("m:d", &[]);
                w.open("m:dPr", &[]);
                w.empty("m:begChr", &[("m:val", l)]);
                w.empty("m:endChr", &[("m:val", r)]);
                w.close("m:dPr");
                w.open("m:e", &[]);
            }
            w.open("m:m", &[]);
            w.open("m:mPr", &[]);
            w.open("m:mcs", &[]);
            w.open("m:mc", &[]);
            w.open("m:mcPr", &[]);
            w.empty("m:count", &[("m:val", &rows[0].len().to_string())]);
            w.empty("m:mcJc", &[("m:val", "center")]);
            w.close("m:mcPr");
            w.close("m:mc");
            w.close("m:mcs");
            w.close("m:mPr");
            for row in rows {
                w.open("m:mr", &[]);
                for cell in row {
                    part(w, "m:e", cell)
                }
                w.close("m:mr");
            }
            w.close("m:m");
            if *kind != Delimiters::None {
                w.close("m:e");
                w.close("m:d");
            }
        }
    }
}
