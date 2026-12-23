//! Shapes as DrawingML has them: a preset geometry with its look and its
//! text, a picture, and where they lie.

use crate::ShapeError;
use crate::text::TextBody;
use kernova_document::{Color, ImageId};
use kernova_drawing::custom::Freeform;
use kernova_drawing::style::{Effects, Fill, Insets, Outline, PictureFill, PictureId};
use kernova_drawing::{Adjustment, Form, PictureLook, freeform_if_sound};
use serde::{Deserialize, Serialize};

/// The largest coordinate or length, in EMU, that Office Open XML can hold.
pub const MAX_COORDINATE: i64 = 27_273_042_316_900;
/// The widest outline, in EMU (1584 points).
pub const MAX_LINE_WIDTH: i64 = 20_116_800;

/// The preset geometries of DrawingML (`a:prstGeom`), by the names
/// PresentationML uses.
pub const PRESET_GEOMETRIES: &[&str] = &[
    "line",
    "lineInv",
    "triangle",
    "rtTriangle",
    "rect",
    "diamond",
    "parallelogram",
    "trapezoid",
    "nonIsoscelesTrapezoid",
    "pentagon",
    "hexagon",
    "heptagon",
    "octagon",
    "decagon",
    "dodecagon",
    "star4",
    "star5",
    "star6",
    "star7",
    "star8",
    "star10",
    "star12",
    "star16",
    "star24",
    "star32",
    "roundRect",
    "round1Rect",
    "round2SameRect",
    "round2DiagRect",
    "snipRoundRect",
    "snip1Rect",
    "snip2SameRect",
    "snip2DiagRect",
    "plaque",
    "ellipse",
    "teardrop",
    "homePlate",
    "chevron",
    "pieWedge",
    "pie",
    "blockArc",
    "donut",
    "noSmoking",
    "rightArrow",
    "leftArrow",
    "upArrow",
    "downArrow",
    "stripedRightArrow",
    "notchedRightArrow",
    "bentUpArrow",
    "leftRightArrow",
    "upDownArrow",
    "leftUpArrow",
    "leftRightUpArrow",
    "quadArrow",
    "leftArrowCallout",
    "rightArrowCallout",
    "upArrowCallout",
    "downArrowCallout",
    "leftRightArrowCallout",
    "upDownArrowCallout",
    "quadArrowCallout",
    "bentArrow",
    "uturnArrow",
    "circularArrow",
    "leftCircularArrow",
    "leftRightCircularArrow",
    "curvedRightArrow",
    "curvedLeftArrow",
    "curvedUpArrow",
    "curvedDownArrow",
    "swooshArrow",
    "cube",
    "can",
    "lightningBolt",
    "heart",
    "sun",
    "moon",
    "smileyFace",
    "irregularSeal1",
    "irregularSeal2",
    "foldedCorner",
    "bevel",
    "frame",
    "halfFrame",
    "corner",
    "diagStripe",
    "chord",
    "arc",
    "leftBracket",
    "rightBracket",
    "leftBrace",
    "rightBrace",
    "bracketPair",
    "bracePair",
    "straightConnector1",
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
    "callout1",
    "callout2",
    "callout3",
    "accentCallout1",
    "accentCallout2",
    "accentCallout3",
    "borderCallout1",
    "borderCallout2",
    "borderCallout3",
    "accentBorderCallout1",
    "accentBorderCallout2",
    "accentBorderCallout3",
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "cloudCallout",
    "cloud",
    "ribbon",
    "ribbon2",
    "ellipseRibbon",
    "ellipseRibbon2",
    "leftRightRibbon",
    "verticalScroll",
    "horizontalScroll",
    "wave",
    "doubleWave",
    "plus",
    "flowChartProcess",
    "flowChartDecision",
    "flowChartInputOutput",
    "flowChartPredefinedProcess",
    "flowChartInternalStorage",
    "flowChartDocument",
    "flowChartMultidocument",
    "flowChartTerminator",
    "flowChartPreparation",
    "flowChartManualInput",
    "flowChartManualOperation",
    "flowChartConnector",
    "flowChartPunchedCard",
    "flowChartPunchedTape",
    "flowChartSummingJunction",
    "flowChartOr",
    "flowChartCollate",
    "flowChartSort",
    "flowChartExtract",
    "flowChartMerge",
    "flowChartOfflineStorage",
    "flowChartOnlineStorage",
    "flowChartMagneticTape",
    "flowChartMagneticDisk",
    "flowChartMagneticDrum",
    "flowChartDisplay",
    "flowChartDelay",
    "flowChartAlternateProcess",
    "flowChartOffpageConnector",
    "actionButtonBlank",
    "actionButtonHome",
    "actionButtonHelp",
    "actionButtonInformation",
    "actionButtonForwardNext",
    "actionButtonBackPrevious",
    "actionButtonEnd",
    "actionButtonBeginning",
    "actionButtonReturn",
    "actionButtonDocument",
    "actionButtonSound",
    "actionButtonMovie",
    "gear6",
    "gear9",
    "funnel",
    "mathPlus",
    "mathMinus",
    "mathMultiply",
    "mathDivide",
    "mathEqual",
    "mathNotEqual",
    "cornerTabs",
    "squareTabs",
    "plaqueTabs",
    "chartX",
    "chartStar",
    "chartPlus",
];

/// Whether `name` is one of the [`PRESET_GEOMETRIES`].
pub fn is_preset_geometry(name: &str) -> bool {
    PRESET_GEOMETRIES.contains(&name)
}

/// Where a shape is on its page, in EMU (914 400 to the inch, 12 700 to
/// the point) from the page's top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    /// Clockwise rotation about the frame's centre, in degrees, from 0 up
    /// to 360. PPTX keeps it to 1/60000 of a degree.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub rotation: f64,
    /// Mirrored left to right, before the rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip_h: bool,
    /// Mirrored top to bottom, before the rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip_v: bool,
}

fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

impl Frame {
    /// An unrotated frame.
    pub fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Frame {
            x,
            y,
            width,
            height,
            ..Frame::default()
        }
    }

    /// Brings the rotation into `0..360`.
    pub fn normalize(&mut self) {
        if self.rotation.is_finite() {
            self.rotation = self.rotation.rem_euclid(360.0);
            if self.rotation >= 360.0 {
                self.rotation = 0.0;
            }
        }
    }

    pub fn check(&self) -> Result<(), ShapeError> {
        let coordinate = |v: i64| (-MAX_COORDINATE..=MAX_COORDINATE).contains(&v);
        let length = |v: i64| (0..=MAX_COORDINATE).contains(&v);
        if coordinate(self.x)
            && coordinate(self.y)
            && length(self.width)
            && length(self.height)
            && self.rotation.is_finite()
            && (0.0..360.0).contains(&self.rotation)
        {
            Ok(())
        } else {
            Err(ShapeError::InvalidFrame)
        }
    }

    pub fn repair(&mut self) {
        self.x = self.x.clamp(-MAX_COORDINATE, MAX_COORDINATE);
        self.y = self.y.clamp(-MAX_COORDINATE, MAX_COORDINATE);
        self.width = self.width.clamp(0, MAX_COORDINATE);
        self.height = self.height.clamp(0, MAX_COORDINATE);
        if !self.rotation.is_finite() {
            self.rotation = 0.0;
        }
        self.normalize();
    }
}

/// The most adjustment values a shape may have.
pub const MAX_ADJUSTMENTS: usize = 16;

/// A shape drawn from a preset geometry or as a freeform, which may hold
/// text: a text box, a rectangle, an ellipse, a line, a placeholder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Geometry {
    /// One of the [`PRESET_GEOMETRIES`], such as `rect`, `roundRect`,
    /// `ellipse` or `line`. `rect` for a freeform.
    pub preset: String,
    /// Values that change the preset's shape; none keeps its defaults. A
    /// freeform keeps its own, and has none here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Adjustment>,
    /// What a freeform is drawn as, in place of the preset.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "freeform_if_sound"
    )]
    pub custom: Option<Freeform>,
    #[serde(skip_serializing_if = "Fill::is_none")]
    pub fill: Fill,
    /// `None` is no line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(skip_serializing_if = "Effects::is_none")]
    pub effects: Effects,
    pub text: TextBody,
    /// A text box, which PowerPoint grows to fit its text.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub text_box: bool,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry {
            preset: "rect".into(),
            adjustments: Vec::new(),
            custom: None,
            fill: Fill::None,
            outline: None,
            effects: Effects::default(),
            text: TextBody::default(),
            text_box: false,
        }
    }
}

impl Geometry {
    /// Makes it a preset, with the preset's own proportions.
    pub fn set_preset(&mut self, preset: &str) {
        // One preset's adjustments mean nothing to another.
        if self.preset != preset {
            self.adjustments.clear();
        }
        self.preset = preset.to_owned();
        self.custom = None;
    }

    /// Makes it a freeform.
    pub fn set_custom(&mut self, custom: Freeform) {
        self.set_preset("rect");
        self.adjustments.clear();
        self.custom = Some(custom);
    }

    /// What the shape and its line are filled with.
    pub fn fills(&self) -> impl Iterator<Item = &Fill> {
        std::iter::once(&self.fill).chain(self.outline.as_ref().map(|outline| &outline.ink))
    }

    pub fn fills_mut(&mut self) -> impl Iterator<Item = &mut Fill> {
        std::iter::once(&mut self.fill).chain(self.outline.as_mut().map(|outline| &mut outline.ink))
    }

    /// Whether it is a line or a connector, which goes from one end to the
    /// other rather than around anything.
    pub fn is_line(&self) -> bool {
        let connectors = ["straightConnector", "bentConnector", "curvedConnector"];
        self.preset == "line" || connectors.iter().any(|kind| self.preset.starts_with(kind))
    }

    /// Goes through every colour of the shape and its text.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        for fill in self.fills_mut() {
            fill.each_color(f);
        }
        self.effects.each_color(f);
        self.text.each_color(f);
    }

    /// Whether it is as shapes first were: a preset, filled with a colour
    /// or nothing, lined with a colour, and without effects.
    pub fn is_plain(&self) -> bool {
        self.custom.is_none()
            && (self.fill.is_none() || self.fill.color().is_some())
            && self.outline.iter().all(Outline::is_plain)
            && self.effects.is_none()
    }

    /// Checks everything but whether the pictures that fill it exist.
    pub fn check(&self) -> Result<(), ShapeError> {
        if !is_preset_geometry(&self.preset) {
            return Err(ShapeError::UnknownGeometry(self.preset.clone()));
        }
        if self.adjustments.len() > MAX_ADJUSTMENTS
            || !self.adjustments.iter().all(|a| is_guide_name(&a.name))
        {
            return Err(ShapeError::Invalid(
                "a shape may have 16 adjustments, named with 1 to 16 letters or digits",
            ));
        }
        if self.custom.is_some() && (self.preset != "rect" || !self.adjustments.is_empty()) {
            return Err(ShapeError::Invalid(
                "a freeform keeps its adjustments to itself and has no preset but rect",
            ));
        }
        check_fill(&self.fill)?;
        check_outline(self.outline.as_ref())?;
        check_effects(&self.effects)?;
        self.text.check()
    }

    /// Makes [`Geometry::check`] pass by clamping, defaulting or dropping
    /// what it would refuse.
    pub fn repair(&mut self) {
        if !is_preset_geometry(&self.preset) {
            self.preset = "rect".into();
            self.adjustments.clear();
        }
        if self.custom.is_some() {
            self.preset = "rect".into();
            self.adjustments.clear();
        }
        self.adjustments.retain(|a| is_guide_name(&a.name));
        self.adjustments.truncate(MAX_ADJUSTMENTS);
        self.fill.repair();
        repair_outline(self.outline.as_mut());
        self.effects.repair();
        self.text.repair();
    }
}

/// How much of a picture is cut off at each side, as a fraction of its
/// width or height; negative values add space instead. PPTX keeps them to
/// 1/100000.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl From<Crop> for Insets {
    fn from(crop: Crop) -> Self {
        Insets {
            left: crop.left as f32,
            top: crop.top as f32,
            right: crop.right as f32,
            bottom: crop.bottom as f32,
        }
    }
}

impl Crop {
    pub fn is_none(&self) -> bool {
        *self == Crop::default()
    }

    pub fn check(&self) -> Result<(), ShapeError> {
        let side = |v: f64| v.is_finite() && (-10.0..1.0).contains(&v);
        if side(self.left)
            && side(self.top)
            && side(self.right)
            && side(self.bottom)
            && self.left + self.right < 1.0
            && self.top + self.bottom < 1.0
        {
            Ok(())
        } else {
            Err(ShapeError::Invalid(
                "a crop must leave some of the picture and stay within ten times its size",
            ))
        }
    }
}

/// A picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// The picture's data, among the file's pictures.
    pub image: ImageId,
    #[serde(default, skip_serializing_if = "Crop::is_none")]
    pub crop: Crop,
    /// What it is cut to, its line, its effects and its colours.
    #[serde(default, skip_serializing_if = "PictureLook::is_plain")]
    pub look: PictureLook,
}

impl From<ImageId> for Picture {
    /// The whole picture, looking as it does.
    fn from(image: ImageId) -> Self {
        Picture {
            image,
            crop: Crop::default(),
            look: PictureLook::default(),
        }
    }
}

impl Picture {
    /// Every picture it shows: itself, and what is behind it or its line is
    /// made of.
    pub fn images(&self) -> impl Iterator<Item = ImageId> {
        std::iter::once(self.image).chain(self.look.fills().filter_map(image_of))
    }

    /// Checks everything but whether the pictures exist.
    pub fn check(&self) -> Result<(), ShapeError> {
        self.crop.check()?;
        let look = &self.look;
        if !look.form.is_sound() {
            return Err(ShapeError::UnknownGeometry(look.form.preset.clone()));
        }
        check_fill(&look.fill)?;
        check_outline(look.outline.as_ref())?;
        check_effects(&look.effects)?;
        if !(look.colors.is_sound() && (0.0..=1.0).contains(&look.alpha)) {
            return Err(ShapeError::Invalid(
                "a picture's brightness and contrast must be from -1 to 1, and its opacity from 0 to 1",
            ));
        }
        Ok(())
    }

    /// Makes [`Picture::check`] pass by clamping, defaulting or dropping
    /// what it would refuse.
    pub fn repair(&mut self) {
        if self.crop.check().is_err() {
            self.crop = Crop::default();
        }
        let look = &mut self.look;
        if !look.form.is_sound() {
            look.form = Form::default();
        }
        look.fill.repair();
        repair_outline(look.outline.as_mut());
        look.effects.repair();
        look.colors.repair();
        look.alpha = match look.alpha.is_finite() {
            true => look.alpha.clamp(0.0, 1.0),
            false => 1.0,
        };
    }
}

fn check_outline(outline: Option<&Outline>) -> Result<(), ShapeError> {
    let Some(outline) = outline else {
        return Ok(());
    };
    if !(0..=MAX_LINE_WIDTH).contains(&outline.width) {
        return Err(ShapeError::Invalid(
            "an outline must be 0 to 1584 points wide",
        ));
    }
    check_fill(&outline.ink)?;
    match outline.is_sound() {
        true => Ok(()),
        false => Err(ShapeError::Invalid(
            "an outline's dashes and corners must be numbers from 0 to 1000",
        )),
    }
}

fn repair_outline(outline: Option<&mut Outline>) {
    if let Some(outline) = outline {
        outline.width = outline.width.clamp(0, MAX_LINE_WIDTH);
        outline.repair();
    }
}

fn check_effects(effects: &Effects) -> Result<(), ShapeError> {
    match effects.is_sound() {
        true => Ok(()),
        false => Err(ShapeError::Invalid(
            "a shape's effects must reach at most 2000 points and their shares be from 0 to 1",
        )),
    }
}

/// A picture over all of what it fills.
pub fn picture_fill(image: ImageId) -> PictureFill {
    PictureId(image.0).into()
}

/// The picture a fill shows, if it is one: its number among the file's
/// pictures.
pub fn image_of(fill: &Fill) -> Option<ImageId> {
    fill.picture().map(|picture| ImageId(picture.0))
}

/// Checks a fill as an edit leaves it, but not whether its picture exists.
pub fn check_fill(fill: &Fill) -> Result<(), ShapeError> {
    match (fill.is_sound(), fill) {
        (true, _) => Ok(()),
        (false, Fill::Gradient(_)) => Err(ShapeError::Invalid(
            "a gradient needs 2 to 10 stops in order, at places from 0 to 1",
        )),
        (false, _) => Err(ShapeError::Invalid(
            "a picture filling a shape must keep some of itself, at a size above 0",
        )),
    }
}

/// Whether the text can name an adjustment guide.
fn is_guide_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_brought_into_range() {
        let mut frame = Frame {
            rotation: -90.0,
            ..Frame::new(0, 0, 10, 10)
        };
        frame.normalize();
        assert_eq!(frame.rotation, 270.0);
        frame.rotation = 720.0;
        frame.normalize();
        assert_eq!(frame.rotation, 0.0);
        assert_eq!(frame.check(), Ok(()));
        frame.width = -1;
        assert_eq!(frame.check(), Err(ShapeError::InvalidFrame));
        frame.repair();
        assert_eq!(frame.width, 0);
        frame.rotation = f64::NAN;
        assert!(frame.check().is_err());
        frame.repair();
        assert_eq!(frame.check(), Ok(()));
    }

    /// A triangle, as a file has it.
    fn triangle() -> Freeform {
        let custom = r#"{"paths": [{"width": 2, "height": 1, "fill": "normal", "outlined": true,
            "steps": [{"moveTo": [1, 0]}, {"lineTo": [2, 1]}, {"lineTo": [0, 1]}, "close"]}]}"#;
        serde_json::from_str(custom).unwrap()
    }

    #[test]
    fn a_freeform_takes_the_place_of_the_preset() {
        let mut shape = Geometry::default();
        shape.set_preset("roundRect");
        shape.adjustments.push(Adjustment {
            name: "adj".into(),
            value: 0,
        });
        shape.set_custom(triangle());
        assert_eq!(
            (shape.preset.as_str(), shape.adjustments.len()),
            ("rect", 0)
        );
        assert_eq!(shape.check(), Ok(()));
        assert!(!shape.is_plain() && !shape.is_line());

        let json = serde_json::to_string(&shape).unwrap();
        assert_eq!(serde_json::from_str::<Geometry>(&json).unwrap(), shape);
        // One that cannot be read is its rectangle; the rest of it stays.
        let broken = json.replace(r#"{"lineTo":[2,1]}"#, r#"{"lineTo":["nobody",1]}"#);
        assert_ne!(broken, json);
        let read: Geometry = serde_json::from_str(&broken).unwrap();
        assert_eq!(read, Geometry::default());

        shape.preset = "ellipse".into();
        assert!(shape.check().is_err());
        shape.repair();
        assert_eq!(shape.check(), Ok(()));
        shape.set_preset("rect");
        assert_eq!(shape, Geometry::default());
    }

    #[test]
    fn presets() {
        assert_eq!(PRESET_GEOMETRIES.len(), 187);
        assert!(is_preset_geometry("roundRect"));
        assert!(!is_preset_geometry("roundrect"));
        let mut names = PRESET_GEOMETRIES.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), PRESET_GEOMETRIES.len());
    }
}
