//! EUROCONVERT: between the euro and the currencies it took the place of,
//! at the rates fixed for good.

use super::rounding::{Way, round};
use crate::formula::functions::Args;
use crate::formula::value::{Res, number};
use crate::{CellError, Value};

/// How much of each currency makes a euro, and how many decimals an amount
/// of it has. The rates are those of Council Regulation (EC) No 2866/98
/// and of the regulations that added a country to it: 1478/2000 (GRD),
/// 1086/2006 (SIT), 1134/2007 (MTL), 1135/2007 (CYP), 694/2008 (SKK),
/// 671/2010 (EEK), 870/2013 (LVL), 851/2014 (LTL), 2022/1208 (HRK) and the
/// one for the lev, which was tied to the euro at the mark's rate. Excel
/// knows only the countries up to Slovenia.
const RATES: &[(&str, f64, f64)] = &[
    ("ATS", 13.7603, 2.0),
    ("BEF", 40.3399, 0.0),
    ("BGN", 1.95583, 2.0),
    ("CYP", 0.585274, 2.0),
    ("DEM", 1.95583, 2.0),
    ("EEK", 15.6466, 2.0),
    ("ESP", 166.386, 0.0),
    ("EUR", 1.0, 2.0),
    ("FIM", 5.94573, 2.0),
    ("FRF", 6.55957, 2.0),
    ("GRD", 340.750, 0.0),
    ("HRK", 7.53450, 2.0),
    ("IEP", 0.787564, 2.0),
    ("ITL", 1936.27, 0.0),
    ("LTL", 3.45280, 2.0),
    ("LUF", 40.3399, 0.0),
    ("LVL", 0.702804, 2.0),
    ("MTL", 0.429300, 2.0),
    ("NLG", 2.20371, 2.0),
    ("PTE", 200.482, 0.0),
    ("SIT", 239.640, 2.0),
    ("SKK", 30.1260, 2.0),
];

fn rate(a: &Args, i: usize) -> Res<(&'static str, f64, f64)> {
    let code = a.text(i)?;
    RATES
        .iter()
        .find(|(name, ..)| name.eq_ignore_ascii_case(code.trim()))
        .copied()
        .ok_or(CellError::Value)
}

pub(super) fn convert(a: &Args) -> Res<Value> {
    let amount = a.num(0)?;
    let (from, from_rate, _) = rate(a, 1)?;
    let (to, to_rate, decimals) = rate(a, 2)?;
    let full = a.truth_or(3, false)?;
    let digits = a.opt_num(4)?.map(f64::trunc);
    if digits.is_some_and(|digits| digits < 3.0) {
        return Err(CellError::Value);
    }
    if from == to {
        return Ok(number(amount));
    }
    let mut euros = amount / from_rate;
    if let Some(digits) = digits
        && from != "EUR"
        && digits < 16.0
    {
        // To so many significant digits.
        let kept = digits as usize - 1;
        euros = format!("{euros:.kept$e}").parse().unwrap_or(euros);
    }
    let result = euros * to_rate;
    Ok(number(if full {
        result
    } else {
        round(result, decimals, Way::Nearest)
    }))
}
