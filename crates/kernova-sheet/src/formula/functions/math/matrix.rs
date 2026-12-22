//! Matrices: MMULT, MDETERM, MINVERSE and MUNIT.

use super::wide::Wide;
use crate::formula::eval::Calc;
use crate::formula::functions::Args;
use crate::formula::value::{Array, MAX_ARRAY, Res, Val, number};
use crate::{CellError, Value};

/// Square matrices up to this size are worked out with 32 digits; bigger
/// ones would take too long that way.
const CAREFUL: usize = 64;
/// No more multiplications than this are begun.
const MOST_WORK: f64 = 2e10;

struct Matrix {
    rows: usize,
    cols: usize,
    /// Row by row.
    data: Vec<f64>,
}

impl Matrix {
    /// Every value has to be a number: an empty cell, text or a logical
    /// value is `#VALUE!`.
    fn read(calc: &mut Calc, val: &Val) -> Res<Matrix> {
        let array = calc.array(val)?;
        if calc.stopped() {
            return Err(CellError::Value);
        }
        // A whole column stops at the first empty cell.
        let mut data = Vec::new();
        for value in array.values() {
            match value {
                Value::Number(n) => data.push(*n),
                Value::Error(error) => return Err(*error),
                _ => return Err(CellError::Value),
            }
        }
        Ok(Matrix {
            rows: array.rows(),
            cols: array.cols(),
            data,
        })
    }

    fn square(calc: &mut Calc, val: &Val) -> Res<Matrix> {
        let matrix = Matrix::read(calc, val)?;
        if matrix.rows != matrix.cols {
            return Err(CellError::Value);
        }
        if (matrix.rows as f64).powi(3) > MOST_WORK {
            return Err(CellError::Num);
        }
        Ok(matrix)
    }

    fn row(&self, row: usize) -> &[f64] {
        &self.data[row * self.cols..(row + 1) * self.cols]
    }

    fn into_array(self) -> Res<Array> {
        let data = self.data.into_iter().map(number).collect();
        Array::new(self.rows, self.cols, data)
    }
}

pub(super) fn mmult(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(product(calc, &args[0], &args[1]))
}

fn product(calc: &mut Calc, a: &Val, b: &Val) -> Res<Array> {
    let a = Matrix::read(calc, a)?;
    let b = Matrix::read(calc, b)?;
    if a.cols != b.rows {
        return Err(CellError::Value);
    }
    if a.rows as f64 * b.rows as f64 * b.cols as f64 > MOST_WORK
        || a.rows as u64 * b.cols as u64 > MAX_ARRAY
    {
        return Err(CellError::Num);
    }
    let mut data = Vec::with_capacity(a.rows * b.cols);
    for r in 0..a.rows {
        let mut sums = vec![0.0; b.cols];
        for (i, x) in a.row(r).iter().enumerate() {
            for (sum, y) in sums.iter_mut().zip(b.row(i)) {
                *sum += x * y;
            }
        }
        data.extend(sums);
    }
    Matrix {
        rows: a.rows,
        cols: b.cols,
        data,
    }
    .into_array()
}

/// The numbers a matrix is worked out with: `f64`s, or for small matrices
/// ones of 32 digits.
trait Real:
    Copy + std::ops::Sub<Output = Self> + std::ops::Mul<Output = Self> + std::ops::Neg<Output = Self>
{
    /// What is left of a number after taking away one alike is noise and
    /// counts as 0 if it is no more than this part of it. Were it kept, a
    /// matrix without an inverse would seem to have one.
    const NOISE: f64;
    fn of(x: f64) -> Self;
    fn over(self, by: Self) -> Self;
    fn near(self) -> f64;
}

impl Real for f64 {
    const NOISE: f64 = 1e-13;

    fn of(x: f64) -> f64 {
        x
    }

    fn over(self, by: f64) -> f64 {
        self / by
    }

    fn near(self) -> f64 {
        self
    }
}

impl Real for Wide {
    const NOISE: f64 = 1e-26;

    fn of(x: f64) -> Wide {
        Wide::new(x)
    }

    fn over(self, by: Wide) -> Wide {
        Wide::over(self, by)
    }

    fn near(self) -> f64 {
        self.hi
    }
}

/// Clears each column in turn below its greatest value, and with `whole`
/// above it too, on rows of `width` values of which the first `n` are the
/// matrix. Returns the determinant's factors, or `None` for a matrix with
/// none but 0 left to divide by.
fn clear<T: Real>(rows: &mut [Vec<T>], whole: bool) -> Option<Vec<T>> {
    let n = rows.len();
    let mut factors = Vec::with_capacity(n);
    for col in 0..n {
        let size = |row: usize, rows: &[Vec<T>]| rows[row][col].near().abs();
        let pivot = (col..n).max_by(|a, b| size(*a, rows).total_cmp(&size(*b, rows)))?;
        if size(pivot, rows) == 0.0 {
            return None;
        }
        rows.swap(col, pivot);
        let by = rows[col][col];
        factors.push(if pivot == col { by } else { -by });
        let from = std::mem::take(&mut rows[col]);
        for (r, row) in rows.iter_mut().enumerate() {
            if r == col || r < col && !whole {
                continue;
            }
            let times = row[col].over(by);
            if times.near() == 0.0 {
                continue;
            }
            for (x, y) in row[col..].iter_mut().zip(&from[col..]) {
                let rest = *x - times * *y;
                *x = if rest.near().abs() <= x.near().abs() * T::NOISE {
                    T::of(0.0)
                } else {
                    rest
                };
            }
        }
        rows[col] = from;
    }
    Some(factors)
}

/// The matrix as whole numbers, each `10^places` times as big, if that is
/// what its decimal fractions make: 0.1 is then a tenth, and not the
/// binary fraction next to it.
fn as_whole(matrix: &Matrix) -> Option<(Vec<i128>, u32)> {
    'places: for places in 0..=6u32 {
        let times = 10f64.powi(places as i32);
        let mut whole = Vec::with_capacity(matrix.data.len());
        for x in &matrix.data {
            let near = (x * times).round();
            if near.abs() > 9e15 || near / times != *x {
                continue 'places;
            }
            whole.push(near as i128);
        }
        return Some((whole, places));
    }
    None
}

/// The determinant of whole numbers, exactly, or `None` if they grow too
/// big on the way (Bareiss's elimination without fractions).
fn exact_determinant(mut data: Vec<i128>, n: usize) -> Option<i128> {
    let mut sign = 1;
    let mut before = 1i128;
    for col in 0..n {
        let Some(pivot) = (col..n).find(|row| data[row * n + col] != 0) else {
            return Some(0);
        };
        if pivot != col {
            for k in 0..n {
                data.swap(col * n + k, pivot * n + k);
            }
            sign = -sign;
        }
        let by = data[col * n + col];
        for row in col + 1..n {
            let first = data[row * n + col];
            for k in col + 1..n {
                let kept = data[row * n + k].checked_mul(by)?;
                let gone = data[col * n + k].checked_mul(first)?;
                // This division leaves no rest.
                data[row * n + k] = kept.checked_sub(gone)? / before;
            }
        }
        before = by;
    }
    Some(sign * before)
}

fn determinant_of<T: Real>(matrix: &Matrix) -> f64 {
    let mut rows: Vec<Vec<T>> = (0..matrix.rows)
        .map(|r| matrix.row(r).iter().copied().map(T::of).collect())
        .collect();
    match clear(&mut rows, false) {
        Some(factors) => factors
            .into_iter()
            .reduce(|a, b| a * b)
            .map_or(1.0, Real::near),
        None => 0.0,
    }
}

/// The exact determinant, where the numbers allow it.
fn exactly(matrix: &Matrix) -> Option<f64> {
    if matrix.rows > CAREFUL {
        return None;
    }
    let (whole, places) = as_whole(matrix)?;
    let determinant = exact_determinant(whole, matrix.rows)?;
    let places = places as usize * matrix.rows;
    format!("{determinant}e-{places}").parse().ok()
}

pub(super) fn mdeterm(calc: &mut Calc, args: &[Val]) -> Val {
    let result = Matrix::square(calc, &args[0]).map(|matrix| {
        number(exactly(&matrix).unwrap_or_else(|| {
            if matrix.rows <= CAREFUL {
                determinant_of::<Wide>(&matrix)
            } else {
                determinant_of::<f64>(&matrix)
            }
        }))
    });
    Val::from(result)
}

/// The inverse, from the matrix with the unit matrix beside it.
fn inverse_of<T: Real>(matrix: &Matrix, times: f64) -> Res<Matrix> {
    let n = matrix.rows;
    let mut rows: Vec<Vec<T>> = (0..n)
        .map(|r| {
            let unit = (0..n).map(|c| f64::from(u8::from(c == r)));
            let row = matrix.row(r).iter().copied().chain(unit);
            row.map(T::of).collect()
        })
        .collect();
    clear(&mut rows, true).ok_or(CellError::Num)?;
    let mut data = Vec::with_capacity(n * n);
    for (r, row) in rows.iter().enumerate() {
        data.extend(row[n..].iter().map(|x| x.over(row[r]).near() * times));
    }
    Ok(Matrix {
        rows: n,
        cols: n,
        data,
    })
}

fn inverse(calc: &mut Calc, val: &Val) -> Res<Array> {
    let mut matrix = Matrix::square(calc, val)?;
    if exactly(&matrix) == Some(0.0) {
        return Err(CellError::Num);
    }
    if matrix.rows > CAREFUL {
        return inverse_of::<f64>(&matrix, 1.0)?.into_array();
    }
    let mut times = 1.0;
    if let Some((whole, places)) = as_whole(&matrix) {
        matrix.data = whole.into_iter().map(|n| n as f64).collect();
        times = 10f64.powi(places as i32);
    }
    inverse_of::<Wide>(&matrix, times)?.into_array()
}

pub(super) fn minverse(calc: &mut Calc, args: &[Val]) -> Val {
    Val::from(inverse(calc, &args[0]))
}

/// MUNIT. An array, so it is no function of single values.
pub(super) fn munit(_: &mut Calc, args: &[Val]) -> Val {
    let size = |val: &Val| -> Res<Array> {
        let value = match val {
            Val::V(value) => value.clone(),
            _ => Value::Empty,
        };
        let values = [value];
        let n = Args::new(&values, 0).int(0)?;
        if n < 1.0 {
            return Err(CellError::Value);
        }
        if n > 5000.0 {
            return Err(CellError::Num);
        }
        Array::build(n as usize, n as usize, |r, c| {
            Value::Number(f64::from(u8::from(r == c)))
        })
    };
    Val::from(size(&args[0]))
}
