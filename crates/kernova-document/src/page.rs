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

/// A standard paper size, in portrait.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperSize {
    name: &'static str,
    width: f32,
    height: f32,
}

impl PaperSize {
    /// The paper sizes Kernova offers, as Chinese Word lists the common ones.
    pub const ALL: &'static [PaperSize] = &[
        PaperSize::new("A4", mm(210.0), mm(297.0)),
        PaperSize::new("A3", mm(297.0), mm(420.0)),
        PaperSize::new("A5", mm(148.0), mm(210.0)),
        PaperSize::new("B5", mm(176.0), mm(250.0)),
        PaperSize::new("16开", mm(184.0), mm(260.0)),
        PaperSize::new("32开", mm(130.0), mm(184.0)),
        PaperSize::new("Letter", 612.0, 792.0),
        PaperSize::new("Legal", 612.0, 1008.0),
    ];

    const fn new(name: &'static str, width: f32, height: f32) -> Self {
        PaperSize {
            name,
            width,
            height,
        }
    }

    /// The paper's usual name, such as `A4` or `16开`.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Width in portrait, in points.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Height in portrait, in points.
    pub fn height(&self) -> f32 {
        self.height
    }

    /// The paper with this name, ignoring case and spaces.
    pub fn named(name: &str) -> Option<PaperSize> {
        let wanted: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        PaperSize::ALL
            .iter()
            .find(|paper| paper.name.eq_ignore_ascii_case(&wanted))
            .copied()
    }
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
    /// A4 portrait as the local Chinese Word starts a blank document (read
    /// over COM): 1 inch top and bottom, 1.25 inches left and right, which
    /// Word's page setup shows as 2.54 and 3.17 cm, and the header and
    /// footer 1.5 and 1.75 cm from the edge, to the twip Word keeps.
    pub fn a4() -> Self {
        PageSetup {
            width: mm(210.0),
            height: mm(297.0),
            margins: Margins {
                top: 72.0,
                right: 90.0,
                bottom: 72.0,
                left: 90.0,
                header: 42.55,
                footer: 49.6,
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

    /// This page in portrait or landscape, turning the paper and its
    /// margins as [`PageSetup::rotated`] does if it is the other way.
    pub fn with_landscape(self, landscape: bool) -> Self {
        if self.is_landscape() == landscape {
            self
        } else {
            self.rotated()
        }
    }

    /// The standard paper the page is, in either orientation.
    pub fn paper_size(&self) -> Option<PaperSize> {
        let close = |a: f32, b: f32| (a - b).abs() < 1.0;
        let (short, long) = if self.is_landscape() {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        PaperSize::ALL
            .iter()
            .find(|paper| close(paper.width, short) && close(paper.height, long))
            .copied()
    }

    /// The page on other paper, keeping its orientation and margins.
    pub fn with_paper(self, paper: PaperSize) -> Self {
        let (width, height) = if self.is_landscape() {
            (paper.height, paper.width)
        } else {
            (paper.width, paper.height)
        };
        PageSetup {
            width,
            height,
            ..self
        }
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

const fn mm(value: f32) -> f32 {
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
        // The twips the local Word writes for a new blank document.
        let twips = |points: f32| (points * 20.0).round();
        let m = page.margins;
        assert_eq!(
            [m.top, m.bottom, m.left, m.right, m.header, m.footer].map(twips),
            [1440.0, 1440.0, 1800.0, 1800.0, 851.0, 992.0]
        );
        assert!(!page.is_landscape());
        assert!(page.rotated().is_landscape());
    }

    #[test]
    fn papers_are_found_in_either_orientation() {
        let page = PageSetup::a4();
        assert_eq!(page.paper_size().map(|paper| paper.name()), Some("A4"));
        let wide = page.with_landscape(true);
        assert_eq!(wide.paper_size().map(|paper| paper.name()), Some("A4"));
        assert_eq!(wide.margins.top, page.margins.left);

        let a3 = wide.with_paper(PaperSize::named("a3").unwrap());
        assert!(a3.is_landscape());
        assert_eq!((a3.width, a3.height), (mm(420.0), mm(297.0)));
        assert_eq!(
            PaperSize::named("16 开").map(|paper| paper.name()),
            Some("16开")
        );
        assert_eq!(
            PageSetup {
                width: 500.0,
                ..page
            }
            .paper_size(),
            None
        );
    }
}
