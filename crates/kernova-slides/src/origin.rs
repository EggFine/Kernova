//! Where a slide or a shape was read from.

use kernova_document::SourceFile;
use std::fmt;

/// The slide or shape of a file that a slide or shape was read from.
///
/// A PowerPoint file says more of a shape than [`Shape`](crate::Shape)
/// holds: its shadow, its animation, that it is a chart. Saving takes that
/// from the file the shape came from. Copies keep their origin, in another
/// presentation as well, so a copy has it too.
///
/// It is not part of the content: shapes that show the same are equal
/// wherever they came from, and Kernova's own files keep it beside the
/// presentation.
#[derive(Clone, Default)]
pub struct FileOrigin(Option<(SourceFile, u64)>);

impl FileOrigin {
    /// Number `id` of the slides, or of the shapes, in `source`: from 1, in
    /// the order the file has them.
    pub fn new(source: SourceFile, id: u64) -> Self {
        FileOrigin(Some((source, id)))
    }

    pub fn source(&self) -> Option<&SourceFile> {
        self.0.as_ref().map(|(source, _)| source)
    }

    pub fn id(&self) -> Option<u64> {
        self.0.as_ref().map(|(_, id)| *id)
    }

    /// The number in `source`, for what came from that very file.
    pub fn within(&self, source: &SourceFile) -> Option<u64> {
        let (from, id) = self.0.as_ref()?;
        from.is(source).then_some(*id)
    }
}

impl PartialEq for FileOrigin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl fmt::Debug for FileOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.id() {
            Some(id) => write!(f, "FileOrigin({id})"),
            None => f.write_str("FileOrigin"),
        }
    }
}
