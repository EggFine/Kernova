use crate::{ShapeId, SlideId};
use kernova_document::ImageId;
use kernova_shapes::ShapeError;

/// Why an edit could not be made. A failed
/// [`Presentation::edit`](crate::Presentation::edit) leaves the
/// presentation as it was.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EditError {
    #[error("slide {0} does not exist")]
    SlideNotFound(SlideId),
    #[error("shape {0} does not exist")]
    ShapeNotFound(ShapeId),
    #[error("the comment does not exist")]
    CommentNotFound,
    #[error("image {0} does not exist")]
    UnknownImage(ImageId),
    #[error("the data is not a picture in a format Kernova knows")]
    NotAPicture,
    /// The shape is not of the kind the edit works on, such as text set on
    /// a picture. The second field names what the shape lacks.
    #[error("shape {0} has no {1}")]
    WrongShapeKind(ShapeId, &'static str),
    #[error("{0} is not a valid index here")]
    InvalidIndex(usize),
    #[error("cell ({row}, {column}) is outside table {shape}")]
    CellOutOfRange {
        shape: ShapeId,
        row: usize,
        column: usize,
    },
    #[error("{0:?} is not a preset geometry")]
    UnknownGeometry(String),
    #[error("the frame is outside the range a slide can hold")]
    InvalidFrame,
    #[error("each side of a slide must be between 1 and 56 inches")]
    InvalidSlideSize,
    /// Content outside what the model allows. The message is a whole
    /// sentence.
    #[error("{0}")]
    Invalid(&'static str),
    #[error("an edit cannot change a shape's id")]
    IdChanged,
    #[error("the change does not match the current presentation")]
    Mismatch,
}

impl From<ShapeError> for EditError {
    fn from(error: ShapeError) -> Self {
        match error {
            ShapeError::UnknownGeometry(name) => EditError::UnknownGeometry(name),
            ShapeError::InvalidFrame => EditError::InvalidFrame,
            ShapeError::Invalid(why) => EditError::Invalid(why),
        }
    }
}
