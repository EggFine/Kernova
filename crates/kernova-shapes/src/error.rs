/// Why a shape cannot be as it is.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ShapeError {
    #[error("{0:?} is not a preset geometry")]
    UnknownGeometry(String),
    #[error("the frame is outside the range a file can hold")]
    InvalidFrame,
    /// Content outside what the model allows. The message is a whole
    /// sentence.
    #[error("{0}")]
    Invalid(&'static str),
}
