//! A part of a workbook by itself, for whoever may see only that part.

use crate::formula::parse;
use crate::objects::Objects;
use crate::{
    CellRange, CellRef, DefinedName, Object, Sheet, SheetId, SheetProps, Workbook, same_sheet_name,
};
use kernova_document::Metadata;

impl Workbook {
    /// The workbook with only one of its sheets, which keeps its id, and
    /// with nothing the rest of it says: no title or author, nor the names
    /// that refer to other sheets. A formula that reads another sheet keeps
    /// its value until an edit works it out anew. `None` when there is no
    /// such sheet.
    pub fn only_sheet(&self, id: SheetId) -> Option<Workbook> {
        let sheet = self.sheet(id)?.clone();
        Some(self.with_only(sheet, |_| true))
    }

    /// [`Workbook::only_sheet`] with only the cells `kept` picks: the others
    /// are empty, without comments and notes, and there is no filter, whose
    /// conditions say what is in them, nor the objects over them.
    pub fn excerpt(&self, id: SheetId, kept: impl Fn(CellRef) -> bool) -> Option<Workbook> {
        let sheet = self.sheet(id)?;
        let mut props = SheetProps {
            filter: None,
            ..sheet.props.clone()
        };
        props.comments.retain(|_, comment| kept(comment.on));
        props.notes.retain(|at, _| kept(*at));
        let cells = sheet.cells.iter().filter(|(at, _)| kept(*at));
        let sheet = Sheet {
            id,
            props,
            cells: cells.map(|(at, cell)| (at, cell.clone())).collect(),
            objects: Objects::default(),
        };
        // An array is there whole or not at all.
        Some(self.with_only(sheet, |range| range.iter().all(&kept)))
    }

    fn with_only(&self, mut sheet: Sheet, spilled: impl Fn(CellRange) -> bool) -> Workbook {
        // A workbook shows at least one of its sheets.
        sheet.props.hidden = false;
        let names = self
            .names
            .iter()
            .filter(|(_, defined)| defined.is_only_on(sheet.name()));
        let shown = sheet.objects.0.values().flat_map(Object::images);
        let images = shown.filter_map(|id| Some((id, self.images.get(&id)?.clone())));
        Workbook {
            meta: Metadata::default(),
            images: images.collect(),
            next_object_id: self.next_object_id,
            styles: self.styles.clone(),
            active: sheet.id,
            names: names
                .map(|(key, defined)| (key.clone(), defined.clone()))
                .collect(),
            next_sheet_id: self.next_sheet_id,
            theme: self.theme.clone(),
            calculation: self.calculation,
            // The file it came from holds all the rest.
            source: None,
            trail: crate::trail::Trail::default(),
            engine: self.engine.only(sheet.id, spilled),
            sheets: vec![sheet],
        }
    }
}

impl DefinedName {
    /// Whether all it refers to is on the sheet with this name.
    pub fn is_only_on(&self, sheet: &str) -> bool {
        let Ok(formula) = parse(&self.refers_to) else {
            return false;
        };
        let mut only = true;
        formula.visit_refs(&mut |reference| {
            let on = |on: &String| same_sheet_name(on, sheet);
            only &= reference.sheet.as_ref().is_some_and(on);
            only &= reference.last.as_ref().is_none_or(on);
        });
        formula.visit_names(&mut |_| only = false);
        only
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Origin, Value};

    fn at(cell: &str) -> CellRef {
        cell.parse().unwrap()
    }

    fn book() -> (Workbook, SheetId, SheetId) {
        let mut book = Workbook::new();
        let (sales, pay) = book
            .edit(Origin::User, |tx| {
                let sales = tx.workbook().sheets()[0].id();
                tx.rename_sheet(sales, "销售")?;
                let pay = tx.add_sheet(Some("工资"), None)?;
                for (cell, text) in [("A1", "品名"), ("B1", "金额"), ("A2", "茶"), ("B2", "3")]
                {
                    tx.set_input(sales, at(cell), text)?;
                }
                tx.set_input(pay, at("A1"), "7")?;
                tx.set_input(sales, at("C2"), "=B2*工资!A1")?;
                tx.define_name("合计", Some("=销售!$B$2"), sales)?;
                tx.define_name("机密", Some("=工资!$A$1"), sales)?;
                tx.set_meta(Metadata {
                    title: Some("内部".into()),
                    ..Metadata::default()
                })?;
                Ok((sales, pay))
            })
            .unwrap()
            .0;
        (book, sales, pay)
    }

    #[test]
    fn one_sheet_says_nothing_of_the_others() {
        let (book, sales, pay) = book();
        let only = book.only_sheet(sales).unwrap();
        assert_eq!(only.sheets().len(), 1);
        assert_eq!(only.sheet(sales), book.sheet(sales));
        assert_eq!(only.value(sales, at("C2")), Value::Number(21.));
        let names: Vec<_> = only.names().map(|defined| defined.name.as_str()).collect();
        assert_eq!(names, ["合计"]);
        assert_eq!(only.meta(), &Metadata::default());
        assert!(only.sheet(pay).is_none());
        assert!(book.only_sheet(SheetId(99)).is_none());
    }

    #[test]
    fn arrays_are_there_if_all_of_their_cells_are() {
        let (mut book, sales, pay) = book();
        book.edit(Origin::User, |tx| {
            tx.set_input(sales, at("E1"), "=SEQUENCE(3)")?;
            tx.set_input(pay, at("E1"), "=SEQUENCE(3,2)")
        })
        .unwrap();
        let only = book.only_sheet(sales).unwrap();
        assert_eq!(only.value(sales, at("E3")), Value::Number(3.));
        assert_eq!(only.value(sales, at("F1")), Value::Empty);
        let whole = book.excerpt(sales, |cell| cell.col > 1).unwrap();
        assert_eq!(whole.value(sales, at("E3")), Value::Number(3.));
        let cut = book.excerpt(sales, |cell| cell.row < 2).unwrap();
        assert_eq!(cut.value(sales, at("E2")), Value::Empty);
    }

    #[test]
    fn an_excerpt_has_only_the_cells_picked() {
        let (book, sales, _) = book();
        let mut excerpt = book.excerpt(sales, |cell| cell.col == 0).unwrap();
        let sheet = excerpt.sheet(sales).unwrap();
        let filled: Vec<_> = sheet.cells().map(|(cell, _)| cell.to_string()).collect();
        assert_eq!(filled, ["A1", "A2"]);
        // It is a workbook like any other, and a new sheet in it gets the id
        // it would get in the whole.
        let new = excerpt
            .edit(Origin::Ai, |tx| tx.add_sheet(None, None))
            .unwrap()
            .0;
        let mut whole = book.clone();
        let same = whole
            .edit(Origin::Ai, |tx| tx.add_sheet(None, None))
            .unwrap()
            .0;
        assert_eq!(new, same);
    }
}
