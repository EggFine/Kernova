//! CONVERT and its units. How big each is follows Excel, which keeps the
//! constants of CODATA 2006 for the electron volt and the atomic mass unit;
//! the others are exact by definition.

use super::toolpak;
use crate::formula::functions::Args;
use crate::formula::value::Res;
use crate::{CellError, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Mass,
    Distance,
    Time,
    Pressure,
    Force,
    Energy,
    Power,
    Magnetism,
    Temperature,
    Volume,
    Area,
    Information,
    Speed,
}
use Kind::*;

/// What may be written in front of a unit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Prefix {
    None,
    /// `k`, `m` and the like. The number is how many times over it counts:
    /// a `km2` is a square of a kilometre each way, a million `m2`.
    Metric(i32),
    /// Those and `ki`, `Mi`.
    Binary,
}
use Prefix::{Binary, Metric, None as Plain};

/// The names of a unit, how big one is and what goes in front of it.
type Unit = (&'static [&'static str], f64, Prefix);

const INCH: f64 = 0.0254;
const FOOT: f64 = 0.3048;
const YARD: f64 = 0.9144;
const MILE: f64 = 1609.344;
const NAUTICAL_MILE: f64 = 1852.0;
const LIGHT_YEAR: f64 = 9_460_730_472_580_800.0;
/// A point, 1/72 inch.
const POINT: f64 = INCH / 72.0;
const POUND: f64 = 453.592_37;
/// In m³: 231 cubic inches.
const GALLON: f64 = 0.003_785_411_784;
const UK_GALLON: f64 = 0.004_546_09;
const CUBIC_FOOT: f64 = 0.028_316_846_592;
/// 550 foot-pounds a second.
const HORSEPOWER: f64 = 745.699_871_582_270_2;

const UNITS: &[(Kind, &[Unit])] = &[
    (
        // In grams.
        Mass,
        &[
            (&["g"], 1.0, Metric(1)),
            (&["sg"], 14_593.902_937_206_4, Plain),
            (&["lbm"], POUND, Plain),
            (&["u"], 1.660_538_782e-24, Metric(1)),
            (&["ozm"], POUND / 16.0, Plain),
            (&["grain"], POUND / 7000.0, Plain),
            (&["cwt", "shweight"], POUND * 100.0, Plain),
            (&["uk_cwt", "lcwt", "hweight"], POUND * 112.0, Plain),
            (&["stone"], POUND * 14.0, Plain),
            (&["ton"], POUND * 2000.0, Plain),
            (&["uk_ton", "LTON", "brton"], POUND * 2240.0, Plain),
        ],
    ),
    (
        // In metres.
        Distance,
        &[
            (&["m"], 1.0, Metric(1)),
            (&["mi"], MILE, Plain),
            (&["Nmi"], NAUTICAL_MILE, Plain),
            (&["in"], INCH, Plain),
            (&["ft"], FOOT, Plain),
            (&["yd"], YARD, Plain),
            (&["ang"], 1e-10, Metric(1)),
            (&["ell"], 1.143, Plain),
            (&["ly"], LIGHT_YEAR, Metric(1)),
            (&["parsec", "pc"], 30_856_775_812_815_500.0, Metric(1)),
            (&["Picapt", "Pica"], POINT, Plain),
            (&["pica"], INCH / 6.0, Plain),
            (&["survey_mi"], 5280.0 * 1200.0 / 3937.0, Plain),
        ],
    ),
    (
        // In seconds.
        Time,
        &[
            (&["yr"], 31_557_600.0, Plain),
            (&["day", "d"], 86_400.0, Plain),
            (&["hr"], 3600.0, Plain),
            (&["mn", "min"], 60.0, Plain),
            (&["sec", "s"], 1.0, Metric(1)),
        ],
    ),
    (
        // In pascals.
        Pressure,
        &[
            (&["Pa", "p"], 1.0, Metric(1)),
            (&["atm", "at"], 101_325.0, Metric(1)),
            (&["mmHg"], 133.322, Metric(1)),
            (&["psi"], 6_894.757_293_168_361, Plain),
            (&["Torr"], 101_325.0 / 760.0, Plain),
        ],
    ),
    (
        // In newtons.
        Force,
        &[
            (&["N"], 1.0, Metric(1)),
            (&["dyn", "dy"], 1e-5, Metric(1)),
            (&["lbf"], 4.448_221_615_260_5, Plain),
            (&["pond"], 0.009_806_65, Metric(1)),
        ],
    ),
    (
        // In joules.
        Energy,
        &[
            (&["J"], 1.0, Metric(1)),
            (&["e"], 1e-7, Metric(1)),
            (&["c"], 4.184, Metric(1)),
            (&["cal"], 4.1868, Metric(1)),
            (&["eV", "ev"], 1.602_176_487e-19, Metric(1)),
            (&["HPh", "hh"], HORSEPOWER * 3600.0, Plain),
            (&["Wh", "wh"], 3600.0, Metric(1)),
            (&["flb"], 1.355_817_948_331_400_4, Plain),
            (&["BTU", "btu"], 1_055.055_852_62, Plain),
        ],
    ),
    (
        // In watts.
        Power,
        &[
            (&["HP", "h"], HORSEPOWER, Plain),
            (&["PS"], 735.498_75, Plain),
            (&["W", "w"], 1.0, Metric(1)),
        ],
    ),
    (
        // In teslas.
        Magnetism,
        &[(&["T"], 1.0, Metric(1)), (&["ga"], 1e-4, Metric(1))],
    ),
    (
        // See `degrees`.
        Temperature,
        &[
            (&["C", "cel"], 1.0, Plain),
            (&["F", "fah"], 1.0, Plain),
            (&["K", "kel"], 1.0, Metric(1)),
            (&["Rank"], 1.0, Plain),
            (&["Reau"], 1.0, Plain),
        ],
    ),
    (
        // In cubic metres.
        Volume,
        &[
            (&["tsp"], GALLON / 768.0, Plain),
            (&["tspm"], 5e-6, Plain),
            (&["tbs"], GALLON / 256.0, Plain),
            (&["oz"], GALLON / 128.0, Plain),
            (&["cup"], GALLON / 16.0, Plain),
            (&["pt", "us_pt"], GALLON / 8.0, Plain),
            (&["uk_pt"], UK_GALLON / 8.0, Plain),
            (&["qt"], GALLON / 4.0, Plain),
            (&["uk_qt"], UK_GALLON / 4.0, Plain),
            (&["gal"], GALLON, Plain),
            (&["uk_gal"], UK_GALLON, Plain),
            (&["l", "L", "lt"], 0.001, Metric(1)),
            (&["ang3", "ang^3"], 1e-30, Metric(3)),
            (&["barrel"], GALLON * 42.0, Plain),
            (&["bushel"], 0.035_239_070_166_88, Plain),
            (&["ft3", "ft^3"], CUBIC_FOOT, Plain),
            (&["in3", "in^3"], INCH * INCH * INCH, Plain),
            (
                &["ly3", "ly^3"],
                LIGHT_YEAR * LIGHT_YEAR * LIGHT_YEAR,
                Plain,
            ),
            (&["m3", "m^3"], 1.0, Metric(3)),
            (&["mi3", "mi^3"], MILE * MILE * MILE, Plain),
            (&["yd3", "yd^3"], YARD * YARD * YARD, Plain),
            (
                &["Nmi3", "Nmi^3"],
                NAUTICAL_MILE * NAUTICAL_MILE * NAUTICAL_MILE,
                Plain,
            ),
            (
                &["Picapt3", "Picapt^3", "Pica3", "Pica^3"],
                POINT * POINT * POINT,
                Plain,
            ),
            (&["GRT", "regton"], CUBIC_FOOT * 100.0, Plain),
            (&["MTON"], CUBIC_FOOT * 40.0, Plain),
        ],
    ),
    (
        // In square metres.
        Area,
        &[
            (&["uk_acre"], 4_046.856_422_4, Plain),
            // 43,560 square feet of the survey foot, 1200/3937 m.
            (
                &["us_acre"],
                43_560.0 * (1200.0 / 3937.0) * (1200.0 / 3937.0),
                Plain,
            ),
            (&["ang2", "ang^2"], 1e-20, Metric(2)),
            (&["ar"], 100.0, Metric(1)),
            (&["ft2", "ft^2"], FOOT * FOOT, Plain),
            (&["ha"], 10_000.0, Plain),
            (&["in2", "in^2"], INCH * INCH, Plain),
            (&["ly2", "ly^2"], LIGHT_YEAR * LIGHT_YEAR, Plain),
            (&["m2", "m^2"], 1.0, Metric(2)),
            (&["Morgen"], 2500.0, Plain),
            (&["mi2", "mi^2"], MILE * MILE, Plain),
            (&["Nmi2", "Nmi^2"], NAUTICAL_MILE * NAUTICAL_MILE, Plain),
            (
                &["Picapt2", "Pica2", "Pica^2", "Picapt^2"],
                POINT * POINT,
                Plain,
            ),
            (&["yd2", "yd^2"], YARD * YARD, Plain),
        ],
    ),
    (
        // In bits.
        Information,
        &[(&["bit"], 1.0, Binary), (&["byte"], 8.0, Binary)],
    ),
    (
        // In metres a second. An admiralty knot is 6080 feet an hour.
        Speed,
        &[
            (&["admkn"], 6080.0 * FOOT / 3600.0, Plain),
            (&["kn"], NAUTICAL_MILE / 3600.0, Plain),
            (&["m/h", "m/hr"], 1.0 / 3600.0, Metric(1)),
            (&["m/s", "m/sec"], 1.0, Metric(1)),
            (&["mph"], MILE / 3600.0, Plain),
        ],
    ),
];

const PREFIXES: &[(&str, f64)] = &[
    ("Y", 1e24),
    ("Z", 1e21),
    ("E", 1e18),
    ("P", 1e15),
    ("T", 1e12),
    ("G", 1e9),
    ("M", 1e6),
    ("k", 1e3),
    ("h", 1e2),
    ("da", 1e1),
    ("e", 1e1),
    ("d", 1e-1),
    ("c", 1e-2),
    ("m", 1e-3),
    ("u", 1e-6),
    ("n", 1e-9),
    ("p", 1e-12),
    ("f", 1e-15),
    ("a", 1e-18),
    ("z", 1e-21),
    ("y", 1e-24),
];

const BINARY_PREFIXES: &[(&str, i32)] = &[
    ("Yi", 80),
    ("Zi", 70),
    ("Ei", 60),
    ("Pi", 50),
    ("Ti", 40),
    ("Gi", 30),
    ("Mi", 20),
    ("ki", 10),
];

/// A unit as found by what is written.
#[derive(Clone, Copy, Debug)]
struct Found {
    kind: Kind,
    /// The first of its names.
    name: &'static str,
    size: f64,
}

/// The unit of this very name, and what may go in front of it.
fn named(text: &str) -> Option<(Found, Prefix)> {
    UNITS.iter().find_map(|(kind, units)| {
        let (names, size, prefix) = units.iter().find(|(names, ..)| names.contains(&text))?;
        let found = Found {
            kind: *kind,
            name: names[0],
            size: *size,
        };
        Some((found, *prefix))
    })
}

/// The unit written, with or without something in front of it. A unit of
/// the whole name goes first: `ft` is a foot and not a femto-something.
fn unit(text: &str) -> Res<Found> {
    if let Some((found, _)) = named(text) {
        return Ok(found);
    }
    let metric = PREFIXES.iter().find_map(|(prefix, times)| {
        let (found, allowed) = named(text.strip_prefix(prefix)?)?;
        let times = match allowed {
            Plain => return None,
            Metric(power) => libm::pow(*times, f64::from(power)),
            Binary => *times,
        };
        Some(Found {
            size: found.size * times,
            ..found
        })
    });
    let binary = || {
        BINARY_PREFIXES.iter().find_map(|(prefix, power)| {
            let (found, allowed) = named(text.strip_prefix(prefix)?)?;
            (allowed == Binary).then(|| Found {
                size: libm::scalbn(found.size, *power),
                ..found
            })
        })
    };
    metric.or_else(binary).ok_or(CellError::Na)
}

/// A temperature scale: its degrees in one of Celsius, where it has the
/// ice point, and whether it starts from absolute zero.
fn degrees(name: &str) -> (f64, f64, bool) {
    match name {
        "F" => (1.8, 32.0, false),
        "K" => (1.0, 273.15, true),
        "Rank" => (1.8, 491.67, true),
        "Reau" => (0.8, 0.0, false),
        _ => (1.0, 0.0, false),
    }
}

fn temperature(value: f64, from: Found, to: Found) -> f64 {
    let value = value * from.size;
    let ((from_degree, from_ice, from_zero), (to_degree, to_ice, to_zero)) =
        (degrees(from.name), degrees(to.name));
    let result = if from_zero && to_zero || from.name == to.name {
        value / from_degree * to_degree
    } else {
        (value - from_ice) / from_degree * to_degree + to_ice
    };
    result / to.size
}

pub(super) fn convert(a: &Args) -> Res<Value> {
    let value = toolpak::num(a, 0)?;
    let from = unit(&toolpak::text(a, 1)?)?;
    let to = unit(&toolpak::text(a, 2)?)?;
    if from.kind != to.kind {
        return Err(CellError::Na);
    }
    Ok(if from.kind == Temperature {
        temperature(value, from, to)
    } else if from.size == to.size {
        value
    } else {
        value * from.size / to.size
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_unit_has_two_meanings() {
        let mut names: Vec<&str> = UNITS
            .iter()
            .flat_map(|(_, units)| units.iter().flat_map(|unit| unit.0.iter().copied()))
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    /// Every unit a prefix may go before reads as that with each prefix,
    /// but where the two together are another unit's name.
    #[test]
    fn prefixes_go_with_metric_units() {
        for (kind, units) in UNITS {
            for (names, size, prefix) in *units {
                let Metric(power) = prefix else { continue };
                for name in *names {
                    for (before, times) in PREFIXES {
                        let text = format!("{before}{name}");
                        let found = unit(&text).unwrap();
                        if named(&text).is_some() || found.name != names[0] {
                            continue;
                        }
                        assert_eq!(found.kind, *kind, "{text}");
                        let wanted = size * times.powi(*power);
                        assert!((found.size / wanted - 1.0).abs() < 1e-12, "{text}");
                    }
                }
            }
        }
    }
}
