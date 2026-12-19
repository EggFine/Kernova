use serde::{Deserialize, Serialize};

/// Page margins, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
    /// Distance from the top edge of the page to the header.
    pub header: f32,
    /// Distance from the bottom edge of the page to the footer.
    pub footer: f32,
}

/// Paper size and margins of the document's pages, in points (1/72 inch).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSetup {
    pub width: f32,
    pub height: f32,
    pub margins: Margins,
}

impl PageSetup {
    /// A4 portrait with Word's default margins for Chinese documents:
    /// 2.54 cm top and bottom, 3.17 cm left and right.
    pub fn a4() -> Self {
        PageSetup {
            width: mm(210.0),
            height: mm(297.0),
            margins: Margins {
                top: 72.0,
                right: 89.85,
                bottom: 72.0,
                left: 89.85,
                header: mm(15.0),
                footer: mm(17.5),
            },
        }
    }

    /// US Letter portrait with 1 inch margins.
    pub fn letter() -> Self {
        PageSetup {
            width: 612.0,
            height: 792.0,
            margins: Margins {
                top: 72.0,
                right: 72.0,
                bottom: 72.0,
                left: 72.0,
                header: 36.0,
                footer: 36.0,
            },
        }
    }

    /// The same paper turned sideways, keeping each margin on its edge's new
    /// position.
    pub fn rotated(self) -> Self {
        let m = self.margins;
        PageSetup {
            width: self.height,
            height: self.width,
            margins: Margins {
                top: m.left,
                right: m.top,
                bottom: m.right,
                left: m.bottom,
                ..m
            },
        }
    }

    pub fn is_landscape(&self) -> bool {
        self.width > self.height
    }

    /// Width available to text between the left and right margins.
    pub fn content_width(&self) -> f32 {
        (self.width - self.margins.left - self.margins.right).max(0.0)
    }

    /// Height available to text between the top and bottom margins.
    pub fn content_height(&self) -> f32 {
        (self.height - self.margins.top - self.margins.bottom).max(0.0)
    }
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup::a4()
    }
}

fn mm(value: f32) -> f32 {
    value * 72.0 / 25.4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a4_matches_docx_twips() {
        let page = PageSetup::a4();
        assert_eq!((page.width * 20.0).round(), 11906.0);
        assert_eq!((page.height * 20.0).round(), 16838.0);
        assert!(!page.is_landscape());
        assert!(page.rotated().is_landscape());
    }
}
