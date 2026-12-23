//! Custom geometries: shapes drawn freely, and the ones files bring along
//! as formulas (`a:custGeom`).
//!
//! Kept as DrawingML writes them, so that a shape goes back into an Office
//! file as it came, handles and all.

use crate::formula::{Expr, FormulaError, Names, degrees, drawingml_formula, drawingml_value};
use crate::geometry::{Command, Definition, Drawn, HandleAt, PathAt, Shade, SiteAt};
use crate::path::{Path, Rect, Segment};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const EMU: f64 = 12_700.0;

/// The most values, paths and steps a file's shape may have: enough for any
/// drawing, and too few to run out of memory over.
const MOST: usize = 60_000;

/// A coordinate or an angle: a number, or the name of a guide.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(i64),
    Guide(String),
}

impl Value {
    /// As a file writes it.
    pub fn parse(text: &str) -> Self {
        match text.trim().parse() {
            Ok(number) => Value::Number(number),
            Err(_) => Value::Guide(text.trim().to_owned()),
        }
    }

    fn read(&self, names: &Names) -> Result<Expr, FormulaError> {
        match self {
            Value::Number(number) => Ok(Expr::Number(*number as f64)),
            Value::Guide(name) => drawingml_value(name, names),
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Number(number) => number.fmt(f),
            Value::Guide(name) => f.write_str(name),
        }
    }
}

/// A named value, and the formula that works it out: `*/ w adj 100000`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Guide {
    pub name: String,
    pub formula: String,
}

/// A step along a path. Lengths are in EMU, or in the path's own
/// coordinates where it has a size.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    MoveTo([Value; 2]),
    LineTo([Value; 2]),
    QuadTo([Value; 4]),
    CubicTo([Value; 6]),
    /// Radii, start angle and sweep, in 1/60000 of a degree.
    ArcTo([Value; 4]),
    Close,
}

/// One path of a custom geometry.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomPath {
    /// The size of the coordinates the steps are in; zero where they are
    /// the shape's own.
    #[serde(skip_serializing_if = "is_zero")]
    pub width: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub height: i64,
    pub fill: Shade,
    pub outlined: bool,
    pub steps: Vec<Step>,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}

impl Default for CustomPath {
    fn default() -> Self {
        CustomPath {
            width: 0,
            height: 0,
            fill: Shade::Normal,
            outlined: true,
            steps: Vec::new(),
        }
    }
}

/// Where a connector can be glued: the direction it leaves in, in 1/60000
/// of a degree, and the place.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CustomSite {
    pub angle: Value,
    pub x: Value,
    pub y: Value,
}

/// The adjustment a handle changes, and how far.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Travel {
    pub adjustment: String,
    pub low: Value,
    pub high: Value,
}

/// A yellow handle.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomHandle {
    /// Whether it moves about a middle, by radius and angle, rather than
    /// across and down.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub polar: bool,
    /// What moving it across (or outwards) changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<Travel>,
    /// What moving it down (or around) changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<Travel>,
    pub x: Value,
    pub y: Value,
}

/// A geometry of a shape's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomGeometry {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Guide>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub handles: Vec<CustomHandle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<CustomSite>,
    /// Where text goes: left, top, right and bottom. All of the shape where
    /// there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<[Value; 4]>,
    pub paths: Vec<CustomPath>,
}

impl CustomGeometry {
    /// A shape that is `paths` when it is `width` by `height` points large,
    /// and scales with its size.
    pub fn from_paths<'a>(
        paths: impl IntoIterator<Item = (&'a Path, Shade, bool)>,
        width: f32,
        height: f32,
    ) -> Self {
        let emu = |length: f32| Value::Number((f64::from(length) * EMU).round() as i64);
        let steps = |path: &Path| {
            path.segments
                .iter()
                .map(|segment| match *segment {
                    Segment::MoveTo(x, y) => Step::MoveTo([emu(x), emu(y)]),
                    Segment::LineTo(x, y) => Step::LineTo([emu(x), emu(y)]),
                    Segment::CubicTo(x1, y1, x2, y2, x, y) => {
                        Step::CubicTo([x1, y1, x2, y2, x, y].map(emu))
                    }
                    Segment::Close => Step::Close,
                })
                .collect()
        };
        let whole = |length: f32| (f64::from(length) * EMU).round() as i64;
        CustomGeometry {
            paths: paths
                .into_iter()
                .map(|(path, fill, outlined)| CustomPath {
                    width: whole(width),
                    height: whole(height),
                    fill,
                    outlined,
                    steps: steps(path),
                })
                .collect(),
            ..CustomGeometry::default()
        }
    }

    /// A freeform out of what another geometry draws at a size: "Convert to
    /// Freeform". The text area and the connection sites stay where they
    /// are.
    pub fn from_drawn(drawn: &Drawn, width: f32, height: f32) -> Self {
        let paths = drawn.paths.iter();
        let mut custom = CustomGeometry::from_paths(
            paths.map(|part| (&part.path, part.shade, part.outlined)),
            width,
            height,
        );
        // Places that scale with the shape are written as shares of it.
        let mut place = |name: String, at: f32, whole: f32, side: &str| {
            let share = if whole > 0.0 { at / whole } else { 0.0 };
            custom.guides.push(Guide {
                name: name.clone(),
                formula: format!("*/ {side} {} 100000", (share * 1e5).round() as i64),
            });
            Value::Guide(name)
        };
        let Rect {
            x,
            y,
            width: wide,
            height: high,
        } = drawn.text;
        let text = [
            place("textLeft".into(), x, width, "w"),
            place("textTop".into(), y, height, "h"),
            place("textRight".into(), x + wide, width, "w"),
            place("textBottom".into(), y + high, height, "h"),
        ];
        let sites = drawn.sites.iter().enumerate();
        custom.sites = sites
            .map(|(i, site)| CustomSite {
                angle: Value::Number((f64::from(site.angle) * 60_000.0).round() as i64),
                x: place(format!("connectX{i}"), site.x, width, "w"),
                y: place(format!("connectY{i}"), site.y, height, "h"),
            })
            .collect();
        custom.text = Some(text);
        custom
    }

    /// Reads the formulas. A mistake in one says which.
    pub fn definition(&self) -> Result<Definition, FormulaError> {
        let steps: usize = self.paths.iter().map(|path| path.steps.len()).sum();
        let count = self.adjustments.len()
            + self.guides.len()
            + self.handles.len()
            + self.sites.len()
            + self.paths.len();
        if count + steps > MOST {
            return Err(FormulaError(format!(
                "a shape of {} pieces is too large",
                count + steps
            )));
        }
        let mut names = Names::new();
        let mut definition = Definition::new(EMU);
        for Guide { name, formula } in &self.adjustments {
            let value = formula.trim().strip_prefix("val").unwrap_or(formula);
            let value = value.trim().parse::<f64>().map_err(|_| {
                FormulaError(format!("adjustment {name:?} is not a number: {formula:?}"))
            })?;
            definition.adjustments.push((
                name.clone(),
                value.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
            ));
            names.add(name);
        }
        for Guide { name, formula } in &self.guides {
            let guide = drawingml_formula(formula, &names)
                .map_err(|error| FormulaError(format!("guide {name:?}: {error}")))?;
            definition.guides.push(guide);
            names.add(name);
        }
        let read = |value: &Value| value.read(&names);
        if let Some([l, t, r, b]) = &self.text {
            definition.set_text([read(l)?, read(t)?, read(r)?, read(b)?]);
        }
        for site in &self.sites {
            definition.sites.push(SiteAt {
                angle: degrees(read(&site.angle)?),
                x: read(&site.x)?,
                y: read(&site.y)?,
            });
        }
        for handle in &self.handles {
            let travels = handle.first.iter().chain(&handle.second);
            definition.handles.push(HandleAt {
                x: read(&handle.x)?,
                y: read(&handle.y)?,
                moves: travels
                    .filter_map(|travel| {
                        // PowerPoint leaves a handle alone whose adjustment
                        // the shape does not have.
                        let mut known = self.adjustments.iter();
                        let at = known.position(|guide| guide.name == travel.adjustment)?;
                        Some((at, travel))
                    })
                    .map(|(at, travel)| Ok((at, read(&travel.low)?, read(&travel.high)?)))
                    .collect::<Result<_, FormulaError>>()?,
            });
        }
        for path in &self.paths {
            let sized = path.width > 0 || path.height > 0;
            definition.paths.push(PathAt {
                shade: path.fill,
                outlined: path.outlined,
                size: sized.then_some((path.width as f64, path.height as f64)),
                commands: path
                    .steps
                    .iter()
                    .map(|step| {
                        Ok(match step {
                            Step::MoveTo(to) => Command::Move(all(to, read)?),
                            Step::LineTo(to) => Command::Line(all(to, read)?),
                            Step::QuadTo(to) => Command::Quadratic(all(to, read)?),
                            Step::CubicTo(to) => Command::Cubic(all(to, read)?),
                            Step::ArcTo(arc) => {
                                let [rx, ry, start, sweep] = all(arc, read)?;
                                Command::Arc([rx, ry, degrees(start), degrees(sweep)])
                            }
                            Step::Close => Command::Close,
                        })
                    })
                    .collect::<Result<_, FormulaError>>()?,
            });
        }
        Ok(definition)
    }
}

/// A geometry of a shape's own as shapes hold it: its formulas read once,
/// and as quick to copy as a number.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "CustomGeometry", into = "CustomGeometry")]
pub struct Freeform(Arc<(CustomGeometry, Definition)>);

impl Freeform {
    /// Reads the formulas. A mistake in one says which.
    pub fn new(custom: CustomGeometry) -> Result<Self, FormulaError> {
        let definition = custom.definition()?;
        Ok(Freeform(Arc::new((custom, definition))))
    }

    /// As a file writes it.
    pub fn custom(&self) -> &CustomGeometry {
        &self.0.0
    }

    /// What draws it.
    pub fn definition(&self) -> &Definition {
        &self.0.1
    }

    /// The same shape with one of its adjustments at another value, as
    /// dragging its handle leaves it.
    pub fn adjusted(&self, name: &str, value: i32) -> Result<Self, FormulaError> {
        let mut custom = self.custom().clone();
        for guide in &mut custom.adjustments {
            if guide.name == name {
                guide.formula = format!("val {value}");
            }
        }
        Freeform::new(custom)
    }
}

impl PartialEq for Freeform {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.custom() == other.custom()
    }
}

impl Eq for Freeform {}

impl std::fmt::Debug for Freeform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.custom().fmt(f)
    }
}

impl TryFrom<CustomGeometry> for Freeform {
    type Error = FormulaError;

    fn try_from(custom: CustomGeometry) -> Result<Self, FormulaError> {
        Freeform::new(custom)
    }
}

impl From<Freeform> for CustomGeometry {
    fn from(freeform: Freeform) -> Self {
        Arc::unwrap_or_clone(freeform.0).0
    }
}

fn all<const N: usize>(
    values: &[Value; N],
    read: impl Fn(&Value) -> Result<Expr, FormulaError>,
) -> Result<[Expr; N], FormulaError> {
    let mut read_values = [const { Expr::Number(0.0) }; N];
    for (into, value) in read_values.iter_mut().zip(values) {
        *into = read(value)?;
    }
    Ok(read_values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::preset;

    fn guide(name: &str, formula: &str) -> Guide {
        Guide {
            name: name.into(),
            formula: formula.into(),
        }
    }

    fn at(values: [&str; 2]) -> [Value; 2] {
        values.map(Value::parse)
    }

    /// A rectangle with its top right corner cut by an adjustment, as a
    /// file has it.
    fn cut() -> CustomGeometry {
        CustomGeometry {
            adjustments: vec![guide("adj", "val 25000")],
            guides: vec![
                guide("a", "pin 0 adj 50000"),
                guide("cut", "*/ ss a 100000"),
                guide("x", "+- r 0 cut"),
            ],
            handles: vec![CustomHandle {
                polar: false,
                first: Some(Travel {
                    adjustment: "adj".into(),
                    low: Value::Number(0),
                    high: Value::Number(50_000),
                }),
                second: None,
                x: Value::parse("x"),
                y: Value::parse("t"),
            }],
            sites: vec![CustomSite {
                angle: Value::parse("3cd4"),
                x: Value::parse("hc"),
                y: Value::parse("t"),
            }],
            text: Some(["l", "cut", "x", "b"].map(Value::parse)),
            paths: vec![CustomPath {
                steps: vec![
                    Step::MoveTo(at(["l", "t"])),
                    Step::LineTo(at(["x", "t"])),
                    Step::LineTo(at(["r", "cut"])),
                    Step::LineTo(at(["r", "b"])),
                    Step::LineTo(at(["l", "b"])),
                    Step::Close,
                ],
                ..CustomPath::default()
            }],
        }
    }

    #[test]
    fn formulas_place_the_paths_the_text_and_the_handles() {
        let definition = cut().definition().unwrap();
        let drawn = definition.draw(200.0, 100.0, []);
        let path = &drawn.paths[0].path;
        assert!(path.contains(150.0, 5.0) && !path.contains(195.0, 5.0));
        assert_eq!(drawn.text, Rect::new(0.0, 25.0, 175.0, 75.0));
        assert_eq!((drawn.sites[0].x, drawn.sites[0].angle), (100.0, 270.0));
        assert_eq!(definition.handles(200.0, 100.0, [])[0].x, 175.0);
        let dragged = definition.drag_handle(200.0, 100.0, [], 0, (160.0, 0.0));
        assert_eq!(dragged[0].value, 40_000);
    }

    #[test]
    fn a_shape_holds_only_formulas_that_can_be_read() {
        let freeform = Freeform::new(cut()).unwrap();
        let json = serde_json::to_string(&freeform).unwrap();
        assert_eq!(json, serde_json::to_string(&cut()).unwrap());
        assert_eq!(serde_json::from_str::<Freeform>(&json).unwrap(), freeform);

        let dragged = freeform.adjusted("adj", 40_000).unwrap();
        assert_ne!(dragged, freeform);
        assert_eq!(dragged.definition().draw(200.0, 100.0, []).text.y, 40.0);

        let mut wrong = cut();
        wrong.guides[1].formula = "*/ ss nobody 100000".into();
        let json = serde_json::to_string(&wrong).unwrap();
        let error = serde_json::from_str::<Freeform>(&json).unwrap_err();
        assert!(error.to_string().contains("cut"), "{error}");
    }

    #[test]
    fn a_path_with_its_own_size_stretches_to_the_shape() {
        let custom = CustomGeometry {
            paths: vec![CustomPath {
                width: 10,
                height: 10,
                steps: vec![
                    Step::MoveTo(at(["0", "0"])),
                    Step::LineTo(at(["10", "0"])),
                    Step::LineTo(at(["10", "10"])),
                    Step::Close,
                ],
                ..CustomPath::default()
            }],
            ..CustomGeometry::default()
        };
        let drawn = custom.definition().unwrap().draw(60.0, 30.0, []);
        assert_eq!(drawn.bounds(), Some(Rect::new(0.0, 0.0, 60.0, 30.0)));
    }

    #[test]
    fn a_preset_turned_into_a_freeform_looks_the_same() {
        for name in ["heart", "can", "leftArrow", "cloudCallout", "gear6"] {
            let before = preset(name).unwrap().draw(120.0, 80.0, []);
            let custom = CustomGeometry::from_drawn(&before, 120.0, 80.0);
            let after = custom.definition().unwrap().draw(120.0, 80.0, []);
            assert_eq!(before.paths.len(), after.paths.len());
            for (a, b) in before.paths.iter().zip(&after.paths) {
                assert_eq!((a.shade, a.outlined), (b.shade, b.outlined));
                let (a, b) = (a.path.bounds().unwrap(), b.path.bounds().unwrap());
                assert!((a.x - b.x).abs() < 0.01 && (a.width - b.width).abs() < 0.01);
            }
            assert!((before.text.right() - after.text.right()).abs() < 0.01);
            assert_eq!(before.sites.len(), after.sites.len());
        }
    }

    #[test]
    fn mistakes_are_named_and_huge_shapes_refused() {
        let mut custom = cut();
        custom.guides[1].formula = "*/ ss nowhere 100000".into();
        let error = custom.definition().unwrap_err().to_string();
        assert!(
            error.contains("cut") && error.contains("nowhere"),
            "{error}"
        );
        custom = cut();
        custom.paths[0].steps = vec![Step::Close; MOST];
        assert!(custom.definition().is_err());
    }

    #[test]
    fn it_reads_back_as_it_was_written() {
        let text = serde_json::to_string(&cut()).unwrap();
        assert!(text.contains(r#"["x","t"]"#), "{text}");
        assert_eq!(
            serde_json::from_str::<CustomGeometry>(&text).unwrap(),
            cut()
        );
    }
}
