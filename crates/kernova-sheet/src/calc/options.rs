//! 计算选项: when a workbook's formulas are calculated, and what becomes of
//! those that go round in a circle.

use serde::{Deserialize, Serialize};

/// How a workbook is calculated. Excel files keep the same in `calcPr`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Calculation {
    /// 手动: edits only calculate the formulas they put in cells, and the
    /// rest wait for F9.
    pub manual: bool,
    /// With `manual`, whether saving calculates what waits.
    pub before_saving: bool,
    /// 迭代计算: formulas that go round in a circle are worked out from
    /// their last values, again and again.
    pub iterate: bool,
    /// How many times at most: 1 to [`Calculation::MOST_ITERATIONS`].
    pub iterations: u32,
    /// They stop once no value changes by as much as this.
    pub least_change: f64,
    /// 使用 1904 日期系统: days are counted from 1904 and not from 1900, as
    /// Excel on the Mac did for new workbooks until 2011. Excel files say so
    /// in `workbookPr`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_1904: bool,
}

impl Calculation {
    pub const MOST_ITERATIONS: u32 = 32_767;

    pub fn is_default(&self) -> bool {
        *self == Calculation::default()
    }

    /// The same, within what Excel allows.
    pub(crate) fn sound(self) -> Calculation {
        Calculation {
            iterations: self.iterations.clamp(1, Self::MOST_ITERATIONS),
            least_change: if self.least_change.is_finite() {
                self.least_change.max(0.0)
            } else {
                Calculation::default().least_change
            },
            ..self
        }
    }
}

impl Default for Calculation {
    fn default() -> Self {
        Calculation {
            manual: false,
            before_saving: true,
            iterate: false,
            iterations: 100,
            least_change: 0.001,
            from_1904: false,
        }
    }
}
