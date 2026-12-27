use kernova_sheet::{
    CellRange, Origin, Workbook,
    analysis::{Comparison, Highlight},
};
use kernova_xlsx::{export, export_source, import};

#[test]
fn numeric_rules_survive_fresh_and_incremental_writes() {
    let mut book = Workbook::new();
    let range: CellRange = "B2:D10".parse().unwrap();
    let mut rules = vec![Highlight {
        range,
        comparison: Comparison::AtLeast,
        threshold: 1.5,
        rgb: 0xacdef0,
    }];
    let sheet = book.active();
    book.edit(Origin::User, |tx| tx.highlights(sheet, rules.clone()))
        .unwrap();
    let mut bytes = export(&book).unwrap();
    for step in 0..3 {
        let mut reopened = import(&bytes).unwrap().workbook;
        let id = reopened.active();
        assert_eq!(reopened.sheet(id).unwrap().props().highlights, rules);
        match step {
            0 => rules.push(Highlight {
                range,
                comparison: Comparison::Less,
                threshold: -7.,
                rgb: 0x114477,
            }),
            1 => rules.clear(),
            _ => break,
        }
        reopened
            .edit(Origin::User, |tx| tx.highlights(id, rules.clone()))
            .unwrap();
        bytes = export_source(&reopened).unwrap().unwrap().bytes;
    }
}
