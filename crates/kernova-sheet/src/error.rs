use crate::{CellRef, ObjectId, SheetId, StyleId};
use kernova_document::ImageId;
use kernova_shapes::ShapeError;

/// Why an edit could not be made. A failed
/// [`Workbook::edit`](crate::Workbook::edit) leaves the workbook as it
/// was.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EditError {
    #[error("工作表 {0} 不存在")]
    SheetNotFound(SheetId),
    #[error("单元格 {0} 超出了工作表的范围")]
    OutOfRange(CellRef),
    #[error("{0}")]
    InvalidFormula(String),
    #[error(
        "工作表名称“{0}”无效：名称须为 1 到 31 个字符，不能含有 : \\ / ? * [ ]，也不能以单引号开头或结尾"
    )]
    InvalidSheetName(String),
    #[error("已经有名为“{0}”的工作表")]
    DuplicateSheetName(String),
    #[error("工作簿至少要有一张工作表")]
    LastSheet,
    #[error("工作簿至少要有一张可见的工作表")]
    LastVisibleSheet,
    #[error("样式 {0} 不存在")]
    UnknownStyle(StyleId),
    #[error("图形 {0} 不存在")]
    ObjectNotFound(ObjectId),
    #[error("这条批注不存在")]
    CommentNotFound,
    #[error("图片 {0} 不存在")]
    UnknownImage(ImageId),
    #[error("图形的位置、大小或样式不在允许的范围内")]
    InvalidObject(#[from] ShapeError),
    #[error("{0} 不是这里可用的位置")]
    InvalidIndex(usize),
    /// Content outside what the model allows. The message is a whole
    /// sentence.
    #[error("{0}")]
    Invalid(&'static str),
    #[error("这项更改与当前的工作簿不符")]
    Mismatch,
}

/// Why a workbook could not be read from Kernova's JSON.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidWorkbook(pub String);
