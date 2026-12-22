//! Comments: the notes of old, the threads that came after them, and the
//! boxes both are shown in, which are drawn in VML.

use super::drawings::{Geometry, Tie, follow_box};
use super::follow::Follow;
use kernova_ooxml::tree::Elem;
use kernova_sheet::{CellRef, SheetId};
use std::ops::Range;

/// A note a cut took to another sheet: its element, who wrote it, and its
/// box.
pub(super) struct Taken {
    pub note: Elem,
    pub author: String,
    pub shape: Option<String>,
}

/// Follows the notes of a comments part. Those whose cells are gone go
/// too; those a cut took to another sheet are given back.
pub(super) fn follow_notes(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
) -> Vec<(SheetId, CellRef, Taken)> {
    let authors: Vec<String> = root
        .child("x:authors")
        .map(|list| list.elements().map(Elem::text).collect())
        .unwrap_or_default();
    let mut taken = Vec::new();
    let ignorable = root.ignorable();
    let Some(list) = root.child_mut("x:commentList") else {
        return taken;
    };
    list.items_mut().retain_mut(|item| {
        let Some(note) = item.as_elem_mut() else {
            return true;
        };
        let Some(at) = note.attr("ref").and_then(|at| at.parse::<CellRef>().ok()) else {
            return true;
        };
        let Some((sheet, now)) = follow.cell(id, at) else {
            return false;
        };
        if now != at {
            note.set_attr("ref", now.to_string());
        }
        if sheet != id {
            let author = note
                .attr("authorId")
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|index| authors.get(index).cloned())
                .unwrap_or_default();
            taken.push((
                sheet,
                at,
                Taken {
                    note: note.without(&ignorable),
                    author,
                    shape: None,
                },
            ));
        }
        sheet == id
    });
    taken
}

/// Follows a part whose items name their cell with `ref`, such as threaded
/// comments. Items of cells that a cut took elsewhere are given back.
pub(super) fn follow_cells(
    root: &mut Elem,
    name: &str,
    attribute: &str,
    follow: &Follow<'_>,
    id: SheetId,
) -> Vec<(SheetId, Elem)> {
    let mut taken = Vec::new();
    root.items_mut().retain_mut(|item| {
        let Some(elem) = item.as_elem_mut().filter(|elem| elem.is(name)) else {
            return true;
        };
        let Some(at) = elem
            .attr(attribute)
            .and_then(|at| at.parse::<CellRef>().ok())
        else {
            return true;
        };
        let Some((sheet, now)) = follow.cell(id, at) else {
            return false;
        };
        if now != at {
            elem.set_attr(attribute, now.to_string());
        }
        if sheet != id {
            taken.push((sheet, elem.clone()));
        }
        sheet == id
    });
    taken
}

/// Puts a note into a comments part.
pub(super) fn add_note(root: &mut Elem, taken: &Taken) {
    let scope = root.scope().clone();
    const ORDER: &[&str] = &["x:authors", "x:commentList", "x:extLst"];
    let authors = root.child_or_insert("x:authors", ORDER);
    let known = authors
        .elements()
        .position(|author| author.text() == taken.author);
    let index = known.unwrap_or_else(|| {
        let mut author = Elem::new(&scope, "x:author");
        author.set_text(&taken.author);
        authors.push(author);
        authors.elements().count() - 1
    });
    let mut note = taken.note.portable(&scope);
    note.set_attr("authorId", index.to_string());
    root.child_or_insert("x:commentList", ORDER).push(note);
}

/// A VML drawing with no shapes, for a sheet that has had no notes.
/// `block` numbers its shapes: one for each sheet.
pub(super) fn empty_vml(block: u32) -> String {
    format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\"\n \
         xmlns:o=\"urn:schemas-microsoft-com:office:office\"\n \
         xmlns:x=\"urn:schemas-microsoft-com:office:excel\">\n \
         <o:shapelayout v:ext=\"edit\">\n  <o:idmap v:ext=\"edit\" data=\"{block}\"/>\n \
         </o:shapelayout>\n \
         <v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\"\n  \
         path=\"m,l,21600r21600,l21600,xe\">\n  <v:stroke joinstyle=\"miter\"/>\n  \
         <v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/>\n </v:shapetype>\n</xml>"
    )
}

/// Where the content of the element `name` is in `text`.
fn inside(text: &str, name: &str) -> Option<Range<usize>> {
    let open = text.find(&format!("<{name}>"))? + name.len() + 2;
    let end = open + text[open..].find(&format!("</{name}>"))?;
    Some(open..end)
}

/// The shapes of a VML drawing. Excel writes it with line breaks that
/// XML does not allow, so it is not read as XML.
fn shapes(text: &str) -> Vec<Range<usize>> {
    const END: &str = "</v:shape>";
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("<v:shape").map(|i| from + i) {
        let after = start + "<v:shape".len();
        // Not a `v:shapetype`.
        if !text[after..].starts_with(|c: char| c.is_whitespace() || c == '>') {
            from = after;
            continue;
        }
        let Some(end) = text[after..].find(END).map(|i| after + i + END.len()) else {
            break;
        };
        found.push(start..end);
        from = end;
    }
    found
}

/// Follows the shapes of a VML drawing: boxes of notes go where their
/// notes go, and buttons and other controls where their cells do. The
/// boxes of `taken` notes are put with them.
pub(super) fn follow_vml(
    text: &str,
    follow: &Follow<'_>,
    id: SheetId,
    old: &Geometry<'_>,
    new: &Geometry<'_>,
    taken: &mut [(SheetId, CellRef, Taken)],
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for range in shapes(text) {
        let shape = &text[range.clone()];
        let after = match note_cell(shape) {
            Some(at) => match follow.cell(id, at) {
                None => None,
                Some((sheet, now)) => {
                    let moved = move_note(shape, at, now);
                    if sheet == id {
                        Some(moved)
                    } else {
                        if let Some((_, _, note)) = taken.iter_mut().find(|(_, was, _)| *was == at)
                        {
                            note.shape = Some(moved);
                        }
                        None
                    }
                }
            },
            None => Some(move_control(shape, follow, id, old, new)),
        };
        out.push_str(&text[from..range.start]);
        from = range.end;
        if let Some(shape) = after {
            out.push_str(&shape);
        }
    }
    out.push_str(&text[from..]);
    out
}

/// Whether a VML drawing has any shape in it.
pub(super) fn has_shapes(text: &str) -> bool {
    !shapes(text).is_empty()
}

/// The cell a note's box belongs to.
fn note_cell(shape: &str) -> Option<CellRef> {
    if !shape.contains("ObjectType=\"Note\"") {
        return None;
    }
    let number = |name: &str| shape[inside(shape, name)?].trim().parse::<u32>().ok();
    Some(CellRef::new(number("x:Row")?, number("x:Column")?))
}

fn replace(shape: &str, name: &str, with: &str) -> String {
    match inside(shape, name) {
        Some(range) => format!("{}{with}{}", &shape[..range.start], &shape[range.end..]),
        None => shape.to_owned(),
    }
}

/// The eight numbers of an anchor: column, offset, row, offset, for each
/// corner, the offsets in pixels.
fn anchor(shape: &str) -> Option<[i64; 8]> {
    let numbers: Vec<i64> = shape[inside(shape, "x:Anchor")?]
        .split(',')
        .map(|n| n.trim().parse())
        .collect::<Result<_, _>>()
        .ok()?;
    numbers.try_into().ok()
}

fn write_anchor(numbers: [i64; 8]) -> String {
    let texts: Vec<String> = numbers.iter().map(i64::to_string).collect();
    format!("\n    {}", texts.join(", "))
}

fn move_note(shape: &str, was: CellRef, now: CellRef) -> String {
    if was == now {
        return shape.to_owned();
    }
    let mut out = shape.to_owned();
    if let Some(mut numbers) = anchor(shape) {
        let cols = i64::from(now.col) - i64::from(was.col);
        let rows = i64::from(now.row) - i64::from(was.row);
        for (index, by) in [(0, cols), (2, rows), (4, cols), (6, rows)] {
            numbers[index] = (numbers[index] + by).max(0);
        }
        out = replace(&out, "x:Anchor", &write_anchor(numbers));
    }
    out = replace(&out, "x:Row", &now.row.to_string());
    replace(&out, "x:Column", &now.col.to_string())
}

fn move_control(
    shape: &str,
    follow: &Follow<'_>,
    id: SheetId,
    old: &Geometry<'_>,
    new: &Geometry<'_>,
) -> String {
    const PIXEL: i64 = 9_525;
    let mut out = shape.to_owned();
    if let Some(n) = anchor(shape) {
        let place = |index: usize| (n[index].max(0) as u32, n[index + 1] * PIXEL);
        let was = ((place(0), place(2)), (place(4), place(6)));
        if let Some((from, to)) = follow_box(follow, id, was, Tie::Place, old, new) {
            let numbers = [from.0, from.1, to.0, to.1]
                .iter()
                .flat_map(|(index, offset)| [i64::from(*index), offset / PIXEL])
                .collect::<Vec<_>>()
                .try_into()
                .expect("eight numbers");
            out = replace(&out, "x:Anchor", &write_anchor(numbers));
        }
    }
    for name in ["x:FmlaLink", "x:FmlaRange", "x:FmlaPict"] {
        if let Some(range) = inside(&out, name) {
            let Ok(text) = quick_xml::escape::unescape(&out[range]) else {
                continue;
            };
            let text = text.into_owned();
            let now = follow.formula(&text, id);
            if now != text {
                out = replace(&out, name, &super::strings::escape(&now));
            }
        }
    }
    out
}

/// Puts a note's box into a VML drawing, as a shape of this one.
pub(super) fn add_shape(text: &str, shape: &str, number: u32) -> String {
    let shape = match shape.find("id=\"") {
        Some(start) => {
            let from = start + 4;
            let end = from + shape[from..].find('"').unwrap_or(0);
            format!("{}_x0000_s{number}{}", &shape[..from], &shape[end..])
        }
        None => shape.to_owned(),
    };
    match text.rfind("</xml>") {
        Some(end) => format!("{}{shape}{}", &text[..end], &text[end..]),
        None => text.to_owned(),
    }
}

/// A box for a note that came without one.
pub(super) fn new_shape(at: CellRef) -> String {
    let (row, col) = (at.row, at.col);
    format!(
        "<v:shape id=\"\" type=\"#_x0000_t202\" \
         style='position:absolute;margin-left:80pt;margin-top:5pt;width:104pt;height:64pt;\
         z-index:1;visibility:hidden' fillcolor=\"infoBackground [80]\" \
         strokecolor=\"none [81]\" o:insetmode=\"auto\">\n  \
         <v:fill color2=\"infoBackground [80]\"/>\n  \
         <v:shadow color=\"none [81]\" obscured=\"t\"/>\n  \
         <v:path o:connecttype=\"none\"/>\n  \
         <v:textbox style='mso-direction-alt:auto'>\n   <div style='text-align:left'></div>\n  \
         </v:textbox>\n  <x:ClientData ObjectType=\"Note\">\n   <x:MoveWithCells/>\n   \
         <x:SizeWithCells/>\n   <x:Anchor>\n    {}, 15, {}, 10, {}, 31, {}, 9</x:Anchor>\n   \
         <x:AutoFill>False</x:AutoFill>\n   <x:Row>{row}</x:Row>\n   <x:Column>{col}</x:Column>\n  \
         </x:ClientData>\n </v:shape>",
        col + 1,
        row.saturating_sub(1),
        col + 3,
        row.saturating_sub(1) + 4,
    )
}

/// The numbers of the shapes in a VML drawing, for one that is free, and
/// the block of numbers it uses.
pub(super) fn next_number(text: &str) -> u32 {
    let numbers = text
        .match_indices("_x0000_s")
        .filter_map(|(at, mark)| {
            text[at + mark.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .ok()
        })
        .max();
    let block = text
        .find("<o:idmap")
        .and_then(|at| {
            let rest = &text[at..];
            let from = rest.find("data=\"")? + 6;
            rest[from..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .ok()
        })
        .unwrap_or(1);
    numbers.map_or(block * 1024 + 1, |last| last + 1)
}
