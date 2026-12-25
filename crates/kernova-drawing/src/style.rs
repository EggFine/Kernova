//! What a shape's surface looks like: fill, outline and effects, with
//! DrawingML's names and units where a file has them.
//!
//! Lengths are in EMU, 12 700 to the point, as files hold them; shares are
//! from 0 to 1 and angles in degrees, clockwise.

mod saved;
mod surface;

use kernova_theme::{Color, Share};
use serde::{Deserialize, Serialize};

pub use surface::MAX_STOPS;

/// EMU in a point.
pub const EMU_PER_POINT: f32 = 12_700.0;

/// A length in EMU, in points.
pub fn points(emu: i64) -> f32 {
    emu as f32 / EMU_PER_POINT
}

/// How far a rectangle's sides are in from another's, as shares of its
/// width and height; negative is out. DrawingML's relative rectangles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Insets {
    pub fn is_none(&self) -> bool {
        *self == Insets::default()
    }

    /// A point: where all four sides meet, at shares of the way across and
    /// down.
    pub fn point(x: f32, y: f32) -> Self {
        Insets {
            left: x,
            top: y,
            right: 1.0 - x,
            bottom: 1.0 - y,
        }
    }
}

/// A picture in the document the shape is in, by its number there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PictureId(pub u64);

/// What the inside of a shape, or the ink of a line, is made of.
///
/// In a file a plain fill is its colour alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Fill {
    #[default]
    None,
    Solid(Color),
    Gradient(Gradient),
    Pattern(PatternFill),
    /// Boxed, since it says much more than the others, which there are
    /// thousands of on a chart.
    Picture(Box<PictureFill>),
}

impl From<Color> for Fill {
    fn from(color: Color) -> Self {
        Fill::Solid(color)
    }
}

/// A colour at a place along a gradient.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stop {
    /// From 0 at its start to 1 at its end.
    pub at: f32,
    pub color: Color,
}

/// Colours running into each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gradient {
    pub stops: Vec<Stop>,
    pub shape: GradientShape,
    /// Whether it turns with the shape, rather than staying upright.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub turns: bool,
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

impl Gradient {
    /// From one colour to another in the direction `angle`, in degrees
    /// clockwise: 0 goes from left to right and 90 from the top down.
    pub fn linear(from: Color, to: Color, angle: f32) -> Self {
        Gradient {
            stops: vec![
                Stop {
                    at: 0.0,
                    color: from,
                },
                Stop { at: 1.0, color: to },
            ],
            shape: GradientShape::Linear {
                angle,
                scaled: false,
            },
            turns: true,
        }
    }
}

/// The way a gradient runs. Those that are not linear run outwards from
/// `focus`, a rectangle in the shape's box, to the box's corners.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GradientShape {
    /// Straight across, in the direction `angle`. `scaled`
    /// slants the angle with the box, so that 45° goes corner to corner.
    Linear { angle: f32, scaled: bool },
    /// In circles.
    Circle { focus: Insets },
    /// In rectangles.
    Rectangle { focus: Insets },
    /// In the shape's own outline.
    Path { focus: Insets },
}

/// One of DrawingML's hatches in two colours.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternFill {
    pub pattern: Pattern,
    pub ink: Color,
    pub paper: Color,
}

macro_rules! patterns {
    ($($name:ident = $written:literal,)*) => {
        /// DrawingML's preset patterns, each eight dots square.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Pattern {
            $(#[serde(rename = $written)] $name,)*
        }

        impl Pattern {
            /// Every pattern, in the order PowerPoint's gallery shows them.
            pub const ALL: &'static [Pattern] = &[$(Pattern::$name,)*];

            /// The name files use, such as `pct5`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Pattern::$name => $written,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Pattern> {
                Pattern::ALL.iter().copied().find(|pattern| pattern.name() == name)
            }
        }
    };
}

patterns! {
    Percent5 = "pct5",
    Percent10 = "pct10",
    Percent20 = "pct20",
    Percent25 = "pct25",
    Percent30 = "pct30",
    Percent40 = "pct40",
    Percent50 = "pct50",
    Percent60 = "pct60",
    Percent70 = "pct70",
    Percent75 = "pct75",
    Percent80 = "pct80",
    Percent90 = "pct90",
    LightDownDiagonal = "ltDnDiag",
    LightUpDiagonal = "ltUpDiag",
    DarkDownDiagonal = "dkDnDiag",
    DarkUpDiagonal = "dkUpDiag",
    WideDownDiagonal = "wdDnDiag",
    WideUpDiagonal = "wdUpDiag",
    LightVertical = "ltVert",
    LightHorizontal = "ltHorz",
    NarrowVertical = "narVert",
    NarrowHorizontal = "narHorz",
    DarkVertical = "dkVert",
    DarkHorizontal = "dkHorz",
    DashedDownDiagonal = "dashDnDiag",
    DashedUpDiagonal = "dashUpDiag",
    DashedHorizontal = "dashHorz",
    DashedVertical = "dashVert",
    SmallConfetti = "smConfetti",
    LargeConfetti = "lgConfetti",
    ZigZag = "zigZag",
    Wave = "wave",
    DiagonalBrick = "diagBrick",
    HorizontalBrick = "horzBrick",
    Weave = "weave",
    Plaid = "plaid",
    Divot = "divot",
    DottedGrid = "dotGrid",
    DottedDiamond = "dotDmnd",
    Shingle = "shingle",
    Trellis = "trellis",
    Sphere = "sphere",
    SmallGrid = "smGrid",
    LargeGrid = "lgGrid",
    SmallCheck = "smCheck",
    LargeCheck = "lgCheck",
    OutlinedDiamond = "openDmnd",
    SolidDiamond = "solidDmnd",
    Horizontal = "horz",
    Vertical = "vert",
    DownDiagonal = "dnDiag",
    UpDiagonal = "upDiag",
    Cross = "cross",
    DiagonalCross = "diagCross",
}

/// A picture filling a shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureFill {
    #[serde(rename = "image")]
    pub picture: PictureId,
    /// What is cut off the picture's sides first.
    #[serde(default, skip_serializing_if = "Insets::is_none")]
    pub crop: Insets,
    #[serde(default, skip_serializing_if = "is_default")]
    pub mode: PictureMode,
    #[serde(default = "opaque", skip_serializing_if = "is_opaque")]
    pub alpha: f32,
    #[serde(default, skip_serializing_if = "PictureColors::is_none")]
    pub colors: PictureColors,
    /// Whether it turns with the shape.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub turns: bool,
}

fn opaque() -> f32 {
    1.0
}

fn is_opaque(alpha: &f32) -> bool {
    *alpha == 1.0
}

impl From<PictureId> for PictureFill {
    /// The whole picture over the whole shape.
    fn from(picture: PictureId) -> Self {
        PictureFill {
            picture,
            crop: Insets::default(),
            mode: PictureMode::default(),
            alpha: 1.0,
            colors: PictureColors::default(),
            turns: true,
        }
    }
}

/// How a picture's colours are changed as it is drawn: Office's 校正 and
/// 重新着色, the first before the second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PictureColors {
    /// From -1 to 1; 0 is as the picture is.
    #[serde(skip_serializing_if = "is_default")]
    pub brightness: f32,
    /// From -1, one grey all over, to 1, black and white.
    #[serde(skip_serializing_if = "is_default")]
    pub contrast: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recolor: Option<Recolor>,
}

/// What a picture is made of in place of its own colours.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Recolor {
    Grayscale,
    /// Black where it is darker than the threshold, white elsewhere.
    BlackAndWhite {
        threshold: f32,
    },
    /// Its shades between one colour and another.
    Duotone {
        dark: Color,
        light: Color,
    },
}

impl PictureColors {
    /// PowerPoint's 冲蚀: so pale that text over it can be read.
    pub const WASHOUT: PictureColors = PictureColors {
        brightness: 0.7,
        contrast: -0.7,
        recolor: None,
    };

    pub fn is_none(&self) -> bool {
        *self == PictureColors::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureMode {
    /// One picture over the shape's box, its sides moved in by `into`.
    Stretch { into: Insets },
    /// Copies side by side: moved by an offset in EMU and scaled from the
    /// picture's own size.
    Tile {
        x: i64,
        y: i64,
        scale_x: f32,
        scale_y: f32,
        mirror: Mirror,
        align: Corner,
    },
}

impl Default for PictureMode {
    fn default() -> Self {
        PictureMode::Stretch {
            into: Insets::default(),
        }
    }
}

impl PictureMode {
    /// Copies at the picture's own size, from the shape's top left corner.
    pub fn tiled() -> Self {
        PictureMode::Tile {
            x: 0,
            y: 0,
            scale_x: 1.0,
            scale_y: 1.0,
            mirror: Mirror::None,
            align: Corner::TopLeft,
        }
    }
}

/// Which way every other copy of a tiled picture is turned over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mirror {
    #[default]
    None,
    Horizontal,
    Vertical,
    Both,
}

/// One of the nine points of a rectangle something is placed by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Corner {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Corner {
    /// How far across and down the rectangle it is.
    pub fn shares(self) -> (f32, f32) {
        let (x, y) = match self {
            Corner::TopLeft => (0, 0),
            Corner::Top => (1, 0),
            Corner::TopRight => (2, 0),
            Corner::Left => (0, 1),
            Corner::Center => (1, 1),
            Corner::Right => (2, 1),
            Corner::BottomLeft => (0, 2),
            Corner::Bottom => (1, 2),
            Corner::BottomRight => (2, 2),
        };
        (x as f32 / 2.0, y as f32 / 2.0)
    }
}

/// The line around a shape, or the line a line shape is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Outline {
    #[serde(rename = "color")]
    pub ink: Fill,
    /// In EMU; 12 700 is one point.
    pub width: i64,
    #[serde(skip_serializing_if = "is_default")]
    pub dash: Dash,
    #[serde(skip_serializing_if = "is_default")]
    pub compound: Compound,
    #[serde(skip_serializing_if = "is_default")]
    pub cap: Cap,
    #[serde(skip_serializing_if = "is_default")]
    pub join: Join,
    /// The end at the line's start.
    #[serde(skip_serializing_if = "is_default")]
    pub head: LineEnd,
    /// The end at the line's end.
    #[serde(skip_serializing_if = "is_default")]
    pub tail: LineEnd,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Default for Outline {
    /// A black line of one point.
    fn default() -> Self {
        Outline::new(Color::BLACK, 12_700)
    }
}

impl Outline {
    /// A solid line of a colour and a width in EMU.
    pub fn new(ink: impl Into<Fill>, width: i64) -> Self {
        Outline {
            ink: ink.into(),
            width,
            dash: Dash::Solid,
            compound: Compound::Single,
            cap: Cap::Flat,
            join: Join::default(),
            head: LineEnd::default(),
            tail: LineEnd::default(),
        }
    }
}

/// Dashes of a line, as DrawingML's preset dashes; their lengths are
/// multiples of the line's width.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Dash {
    #[default]
    Solid,
    Dot,
    Dash,
    LongDash,
    DashDot,
    LongDashDot,
    LongDashDotDot,
    SystemDash,
    SystemDot,
    SystemDashDot,
    SystemDashDotDot,
    /// Dashes and the gaps after them.
    Custom(Vec<(f32, f32)>),
}

impl Dash {
    /// Dashes and gaps in turn, in line widths; empty for a solid line.
    pub fn lengths(&self) -> Vec<f32> {
        let fixed: &[f32] = match self {
            Dash::Solid => &[],
            Dash::Dot => &[1.0, 3.0],
            Dash::Dash => &[4.0, 3.0],
            Dash::LongDash => &[8.0, 3.0],
            Dash::DashDot => &[4.0, 3.0, 1.0, 3.0],
            Dash::LongDashDot => &[8.0, 3.0, 1.0, 3.0],
            Dash::LongDashDotDot => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
            Dash::SystemDash => &[3.0, 1.0],
            Dash::SystemDot => &[1.0, 1.0],
            Dash::SystemDashDot => &[3.0, 1.0, 1.0, 1.0],
            Dash::SystemDashDotDot => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            Dash::Custom(pairs) => {
                return pairs
                    .iter()
                    .flat_map(|(dash, gap)| [dash.max(0.0), gap.max(0.0)])
                    .collect();
            }
        };
        fixed.to_vec()
    }
}

/// A line made of several thinner ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Compound {
    #[default]
    Single,
    Double,
    ThickThin,
    ThinThick,
    Triple,
}

impl Compound {
    /// The lines side by side, as where the middle of each is across the
    /// whole width, from -0.5 on the left to 0.5 on the right, and its
    /// width; both as shares of the whole.
    pub fn lines(self) -> &'static [(f32, f32)] {
        match self {
            Compound::Single => &[(0.0, 1.0)],
            Compound::Double => &[(-1.0 / 3.0, 1.0 / 3.0), (1.0 / 3.0, 1.0 / 3.0)],
            Compound::ThickThin => &[(-0.2, 0.6), (0.4, 0.2)],
            Compound::ThinThick => &[(-0.4, 0.2), (0.2, 0.6)],
            Compound::Triple => &[
                (-5.0 / 12.0, 1.0 / 6.0),
                (0.0, 1.0 / 3.0),
                (5.0 / 12.0, 1.0 / 6.0),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cap {
    #[default]
    Flat,
    Square,
    Round,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Join {
    Round,
    Bevel,
    /// Pointed, up to a limit in half line widths.
    Miter(f32),
}

impl Default for Join {
    /// Pointed, as the lines of the Office theme are.
    fn default() -> Self {
        Join::Miter(8.0)
    }
}

/// What a line's end looks like.
///
/// In a file an end of the usual size is its kind alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LineEnd {
    pub kind: LineEndKind,
    pub width: EndSize,
    pub length: EndSize,
}

impl From<LineEndKind> for LineEnd {
    fn from(kind: LineEndKind) -> Self {
        LineEnd {
            kind,
            ..LineEnd::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineEndKind {
    #[default]
    None,
    Triangle,
    Stealth,
    Diamond,
    Oval,
    /// Two open strokes.
    Arrow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl EndSize {
    /// In line widths.
    pub fn widths(self) -> f32 {
        match self {
            EndSize::Small => 2.0,
            EndSize::Medium => 3.0,
            EndSize::Large => 5.0,
        }
    }
}

/// The effects around and in a shape.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Effects {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_shadow: Option<InnerShadow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
    /// How far in the edges fade out, in EMU.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soft_edge: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reflection: Option<Reflection>,
}

impl Effects {
    pub fn is_none(&self) -> bool {
        *self == Effects::default()
    }
}

/// A shadow the shape throws: its outline moved, scaled, slanted and
/// blurred.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shadow {
    pub color: Color,
    pub blur: i64,
    pub distance: i64,
    pub direction: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub skew_x: f32,
    pub skew_y: f32,
    /// The point that scaling and slanting leave where it is.
    pub align: Corner,
    /// Whether it turns with the shape, rather than falling the same way
    /// however that is turned.
    pub turns: bool,
}

impl Default for Shadow {
    /// PowerPoint's 偏移：右下.
    fn default() -> Self {
        Shadow {
            color: Color::BLACK.with_alpha(Share::of(0.4)),
            blur: 50_800,
            distance: 38_100,
            direction: 45.0,
            scale_x: 1.0,
            scale_y: 1.0,
            skew_x: 0.0,
            skew_y: 0.0,
            align: Corner::TopLeft,
            turns: false,
        }
    }
}

/// A shadow on the shape's inside, as if cut out of the page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InnerShadow {
    pub color: Color,
    pub blur: i64,
    pub distance: i64,
    pub direction: f32,
}

impl Default for InnerShadow {
    /// PowerPoint's 内部：左上.
    fn default() -> Self {
        InnerShadow {
            color: Color::BLACK.with_alpha(Share::of(0.5)),
            blur: 63_500,
            distance: 50_800,
            direction: 225.0,
        }
    }
}

/// Light around the shape's edge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Glow {
    pub color: Color,
    pub radius: i64,
}

/// The shape seen again below itself, fading out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reflection {
    pub blur: i64,
    pub distance: i64,
    /// How opaque it is where it starts and where it ends.
    pub start_alpha: f32,
    pub end_alpha: f32,
    /// How far down the shape it ends, as a share of the shape's height.
    pub end: f32,
}

impl Default for Reflection {
    /// PowerPoint's 半映像：接触.
    fn default() -> Self {
        Reflection {
            blur: 6_350,
            distance: 0,
            start_alpha: 0.5,
            end_alpha: 0.003,
            end: 0.55,
        }
    }
}

/// How a whole shape looks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ShapeStyle {
    pub fill: Fill,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(skip_serializing_if = "Effects::is_none")]
    pub effects: Effects,
    /// What is behind a fill that lets something through, a picture above
    /// all.
    #[serde(skip_serializing_if = "Fill::is_none")]
    pub behind: Fill,
    /// Whether the outline goes around the shape, as a picture's does,
    /// rather than half over it.
    #[serde(skip_serializing_if = "is_default")]
    pub line_outside: bool,
}
