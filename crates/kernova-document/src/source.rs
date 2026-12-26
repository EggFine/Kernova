//! The file a document was opened from, kept to save into.

use std::fmt;
use std::sync::Arc;

/// The Office file a document came from, as it was.
///
/// An Office file holds more than Kernova's documents do: charts, comments,
/// animations, macros. Saving starts from this file and changes only what
/// was edited, so that everything else stays in it. It is kept for as long
/// as the document is open, whatever is saved in the meantime, because an
/// undo can bring back content that a save has already left out.
///
/// It is not part of the document: two documents that read the same are
/// equal whatever they came from, and an edit does not change it. Copies
/// share the bytes.
#[derive(Clone)]
pub struct SourceFile(Arc<Inner>);

struct Inner {
    bytes: Vec<u8>,
    ids: Vec<u64>,
    /// Original Word 97 binary, when `bytes` is its converted OOXML.
    /// Used for unchanged saves and verified text edits, never serialized into another format.
    binary_word: Option<Vec<u8>>,
}

impl SourceFile {
    /// The file `bytes`, just opened.
    pub fn new(bytes: Vec<u8>) -> Self {
        SourceFile::with_ids(bytes, Vec::new())
    }

    /// The file `bytes`, whose parts (sheets, slides and shapes, or blocks)
    /// have the ids `ids` in the document, in the order the file has them.
    /// Opening a file numbers them afresh; one of Kernova's own files keeps
    /// the ids its document had.
    pub fn with_ids(bytes: Vec<u8>, ids: Vec<u64>) -> Self {
        SourceFile(Arc::new(Inner {
            bytes,
            ids,
            binary_word: None,
        }))
    }

    pub fn from_binary_word(converted: Vec<u8>, original: Vec<u8>) -> Self {
        Self(Arc::new(Inner {
            bytes: converted,
            ids: Vec::new(),
            binary_word: Some(original),
        }))
    }

    pub fn binary_word(&self) -> Option<&[u8]> {
        self.0.binary_word.as_deref()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0.bytes
    }

    /// The ids of the file's parts in the document; empty when they are
    /// numbered as opening the file numbers them.
    pub fn ids(&self) -> &[u64] {
        &self.0.ids
    }

    /// Whether both are the same file in memory.
    pub fn is(&self, other: &SourceFile) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for SourceFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SourceFile({} bytes)", self.0.bytes.len())
    }
}
