//! Shared raster silhouette for line breaking and Office wrap polygons.
//! One bit covers 1/128 of the image width. Take the union over the height
//! of the entire line, so a sloping edge cannot cut into the glyphs.
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::ops::Range;
use std::sync::{Arc, Weak};

const N: usize = u128::BITS as usize;
const SOLID: u128 = u128::MAX;

#[derive(Debug, PartialEq)]
pub struct Contour([u128; N]);

type Entry = (Weak<[u8]>, Option<Arc<Contour>>);
thread_local! {
    // Don't decode again on every keypress, frame, or repeated occurrence.
    static CACHE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

fn span(left: usize, right: usize) -> u128 {
    (SOLID << left) & (SOLID >> (N - right))
}

fn envelope(bits: u128) -> u128 {
    if bits == 0 {
        0
    } else {
        span(
            bits.trailing_zeros() as usize,
            N - bits.leading_zeros() as usize,
        )
    }
}

impl Contour {
    /// Word's edited wrap points override the alpha channel, even for a JPEG.
    /// Use the even-odd fill rule so a doubled bridge into a hole cancels
    /// itself. Count shared vertices just once and clip at the picture edge.
    pub fn from_polygon(points: &[(i32, i32)]) -> Option<Self> {
        if !(4..=4096).contains(&points.len()) || points.first() != points.last() {
            return None;
        }
        let mut rows = [0; N];
        let mut crossings = Vec::new();
        let scale = N as f64 / 21600.;
        for (i, row) in rows.iter_mut().enumerate() {
            let y = (i as f64 + 0.5) / scale;
            crossings.clear();
            for edge in points.windows(2) {
                let [(x1, y1), (x2, y2)] = [edge[0], edge[1]];
                let (y1, y2) = (f64::from(y1), f64::from(y2));
                if (y1 > y) != (y2 > y) {
                    let (x1, x2) = (f64::from(x1), f64::from(x2));
                    crossings.push(
                        ((x1 + (x2 - x1) * (y - y1) / (y2 - y1)) * scale).clamp(0., N as f64),
                    );
                }
            }
            crossings.sort_unstable_by(f64::total_cmp);
            for &[left, right] in crossings.as_chunks::<2>().0 {
                if left < right {
                    *row |= span(left.floor() as usize, right.ceil() as usize);
                }
            }
        }
        (rows != [0; N]).then_some(Self(rows))
    }

    /// None denotes a solid rectangle or an unsupported/oversize bitmap.
    pub fn of(bytes: &Arc<[u8]>) -> Option<Arc<Self>> {
        let key = Arc::downgrade(bytes);
        CACHE.with_borrow_mut(|cache| {
            cache.retain(|(k, _)| k.strong_count() != 0);
            if let Some(i) = cache.iter().position(|(k, _)| k.ptr_eq(&key)) {
                let entry = cache.remove(i);
                let shape = entry.1.clone();
                cache.push(entry);
                return shape;
            }
            let shape = Self::decode(bytes).map(Arc::new);
            if cache.len() >= 32 {
                cache.remove(0);
            }
            cache.push((key, shape.clone()));
            shape
        })
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(96 << 20);
        reader.limits(limits);
        let decoder = reader.into_decoder().ok()?;
        let (w, h) = decoder.dimensions();
        if !decoder.color_type().has_alpha() || decoder.total_bytes() > 96 << 20 || w == 0 || h == 0
        {
            return None;
        }
        let bitmap = DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
        let (w, h) = (w as usize, h as usize);
        let mut rows = [0; N];
        let columns: Vec<_> = (0..w)
            .map(|x| span(x * N / w, ((x + 1) * N).div_ceil(w)))
            .collect();
        for (y, line) in bitmap.rows().enumerate() {
            let mut bits = 0;
            for (pixel, mask) in line.zip(&columns) {
                if pixel[3] >= 16 {
                    bits |= mask;
                }
            }
            for row in &mut rows[y * N / h..((y + 1) * N).div_ceil(h)] {
                *row |= bits;
            }
        }
        (rows != [SOLID; N]).then_some(Self(rows))
    }

    /// All occupied spans as fractions of the image width.
    pub fn spans(&self, band: Range<f32>, through: bool) -> impl Iterator<Item = Range<f32>> {
        let start = (band.start.clamp(0., 1.) * N as f32).floor() as usize;
        let end = (band.end.clamp(0., 1.) * N as f32).ceil() as usize;
        let mut bits = self.0[start.min(end)..end].iter().fold(0, |a, b| a | b);
        if !through {
            bits = envelope(bits);
        }
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let left = bits.trailing_zeros() as usize;
            let right = left + (bits >> left).trailing_ones() as usize;
            bits &= !span(left, right);
            Some(left as f32 / N as f32..right as f32 / N as f32)
        })
    }

    /// Trace exposed cell edges clockwise. Internal holes run the other way.
    /// Word has one path, so join subpaths with retraced, zero-area bridges.
    fn trace(&self, through: bool) -> Option<Vec<(i32, i32)>> {
        let rows = if through {
            self.0
        } else {
            self.0.map(envelope)
        };
        let mut edges = BTreeMap::<_, Vec<_>>::new();
        let mut count = 0;
        for (y, &row) in rows.iter().enumerate() {
            let above = if y == 0 { 0 } else { rows[y - 1] };
            let below = rows.get(y + 1).copied().unwrap_or(0);
            for x in 0..N {
                let bit = 1u128 << x;
                if row & bit == 0 {
                    continue;
                }
                let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
                for (i, neighbour) in [above, row >> 1, below, row << 1].into_iter().enumerate() {
                    if neighbour & bit == 0 {
                        edges
                            .entry(corners[i])
                            .or_default()
                            .push(corners[(i + 1) % 4]);
                        count += 1;
                        if count > 4096 {
                            return None;
                        }
                    }
                }
            }
        }
        let mut path = Vec::new();
        while let Some(&start) = edges.keys().next() {
            let mut at = start;
            let mut last_dir = None;
            path.push(start);
            loop {
                let neighbours = edges.get_mut(&at)?;
                let next = neighbours.pop()?;
                if neighbours.is_empty() {
                    edges.remove(&at);
                }
                let dir = (next.0.cmp(&at.0), next.1.cmp(&at.1));
                if last_dir == Some(dir) {
                    path.pop();
                }
                path.push(next);
                last_dir = Some(dir);
                if next == start {
                    break;
                }
                at = next;
            }
            if start != path[0] {
                path.push(path[0]);
            }
            if path.len() > 1024 {
                return None;
            }
        }
        let coord = |v: usize| ((v * 21600 + N / 2) / N) as i32;
        (path.len() >= 4).then(|| {
            path.into_iter()
                .map(|(x, y)| (coord(x), coord(y)))
                .collect()
        })
    }
}

/// A closed drawing path in Word's 21600-unit coordinate system. Use a
/// simpler outline for unusually noisy masks, bounding memory and file size.
pub fn polygon(bytes: Option<&Arc<[u8]>>, through: bool) -> Vec<(i32, i32)> {
    bytes
        .and_then(Contour::of)
        .and_then(|shape| shape.trace(through).or_else(|| shape.trace(false)))
        .unwrap_or_else(|| vec![(0, 0), (21600, 0), (21600, 21600), (0, 21600), (0, 0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tight_bridges_a_hole_and_through_uses_it() {
        let mut rows = [0; N];
        rows[16..112].fill(span(8, 120));
        rows[32..96].fill(span(8, 24) | span(104, 120));
        let c = Contour(rows);
        assert_eq!(c.spans(0.3..0.7, true).count(), 2);
        assert_eq!(c.spans(0.3..0.7, false).count(), 1);
        assert_eq!(c.spans(0.1..0.6, true).count(), 1);
        assert_eq!(c.spans(0.0..0.1, true).count(), 0);
        let outer = c.trace(false).unwrap();
        let hole = c.trace(true).unwrap();
        assert_eq!(outer.len(), 5);
        assert!(hole.len() > outer.len());
        assert_eq!(hole.first(), hole.last());
    }
}
