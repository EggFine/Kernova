//! Documents saved by released versions.

use kernova_document::Document;
use serde_json::Value;

/// Paragraphs in several styles, lists, pictures and three tables, one with
/// a merged cell, as Kernova 0.2.0 wrote them.
const SAVED_BY_0_2_0: &str = include_str!("files/document-0.2.0.json");

#[test]
fn a_document_of_0_2_0_opens_and_is_written_as_it_was() {
    let mut doc: Document = serde_json::from_str(SAVED_BY_0_2_0).unwrap();
    assert_eq!(doc.blocks().len(), 19);
    assert_eq!(doc.tables().len(), 3);
    assert!(doc.tables().values().any(|table| !table.merges.is_empty()));
    assert!(!doc.images().is_empty() && !doc.lists().is_empty());
    assert!(doc.settle().unwrap().is_empty());

    let written: Value = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    let saved: Value = serde_json::from_str(SAVED_BY_0_2_0).unwrap();
    assert_eq!(written, saved);
}
