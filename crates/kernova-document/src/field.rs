//! Fields: text the document works out, such as the number of a page.
//!
//! A field is one [`IMAGE_CHAR`](crate::IMAGE_CHAR) in a run whose
//! [`RunProps::field`](crate::RunProps::field) says what it shows, as an
//! image is, so it moves, copies and undoes with the text around it.

use crate::NumberFormat;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub kind: FieldKind,
    /// How its number is written. `None` is the section's way for the number
    /// of a page, and digits for others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<NumberFormat>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    /// The number of the page it is on.
    PageNumber,
    /// How many pages the document has.
    PageCount,
    /// How many pages the section it is in has.
    SectionPageCount,
    /// The number of the section it is in, from 1.
    SectionNumber,
}

impl FieldKind {
    pub const ALL: [FieldKind; 4] = [
        FieldKind::PageNumber,
        FieldKind::PageCount,
        FieldKind::SectionPageCount,
        FieldKind::SectionNumber,
    ];
}

impl From<FieldKind> for Field {
    fn from(kind: FieldKind) -> Self {
        Field { kind, format: None }
    }
}
