//! What two sequences have in common, in order: the letters of a text as a
//! file has it and as it is now, its paragraphs, the rows of a table.
//!
//! A change is found by its result, not followed while it is made, so
//! undoing, moving and typing again all come out right.

/// A stretch both sequences have: `length` items from `a` in the first and
/// from `b` in the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Same {
    pub a: usize,
    pub b: usize,
    pub length: usize,
}

/// The most edits the search for the shortest way from one sequence to the
/// other goes through; what it has not matched by then counts as replaced.
const MAX_EDITS: usize = 1500;

/// The stretches two sequences have in common, by a shortest way from one
/// to the other.
pub fn common<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Same> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (rest_a, rest_b) = (&a[start..], &b[start..]);
    let end = rest_a
        .iter()
        .rev()
        .zip(rest_b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (middle_a, middle_b) = (&rest_a[..rest_a.len() - end], &rest_b[..rest_b.len() - end]);
    let mut found = Vec::new();
    push(&mut found, 0, 0, start);
    for same in middle(middle_a, middle_b) {
        push(&mut found, start + same.a, start + same.b, same.length);
    }
    push(&mut found, a.len() - end, b.len() - end, end);
    found
}

/// Adds a stretch, joining it to the last one if it goes on from there.
fn push(found: &mut Vec<Same>, a: usize, b: usize, length: usize) {
    if length == 0 {
        return;
    }
    if let Some(last) = found.last_mut()
        && last.a + last.length == a
        && last.b + last.length == b
    {
        last.length += length;
        return;
    }
    found.push(Same { a, b, length });
}

/// Myers' algorithm: how far each diagonal gets with one edit more.
fn middle<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Same> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let (n, m) = (a.len() as isize, b.len() as isize);
    let limit = (a.len() + b.len()).min(MAX_EDITS);
    let width = 2 * limit + 3;
    let middle = limit as isize + 1;
    let at = |k: isize| (k + middle) as usize;
    // The furthest place in `a` on each diagonal.
    let mut far = vec![0isize; width];
    // What `far` was before each edit, only its part in use.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut end = None;
    'search: for d in 0..=limit as isize {
        trace.push(far[at(-d - 1)..=at(d + 1)].to_vec());
        let mut k = -d;
        while k <= d {
            let down = k == -d || (k != d && far[at(k - 1)] < far[at(k + 1)]);
            let mut x = if down {
                far[at(k + 1)]
            } else {
                far[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && x >= 0 && y >= 0 && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            far[at(k)] = x;
            if x >= n && y >= m {
                end = Some((d, k));
                break 'search;
            }
            k += 2;
        }
    }
    // Too different: go back from the place that got furthest.
    let (d, k) = end.unwrap_or_else(|| {
        let d = limit as isize;
        let best = (-d..=d)
            .step_by(2)
            .filter(|k| {
                let x = far[at(*k)];
                x <= n && x - k <= m && x - k >= 0
            })
            .max_by_key(|k| 2 * far[at(*k)] - k)
            .unwrap_or(0);
        (d, best)
    });
    let mut found = Vec::new();
    let (mut x, mut k) = (far[at(k)], k);
    for d in (0..=d).rev() {
        let before = &trace[d as usize];
        let old = |k: isize| before[(k + d + 1) as usize];
        let down = k == -d || (k != d && old(k - 1) < old(k + 1));
        let from = if down { k + 1 } else { k - 1 };
        let start = if down { old(from) } else { old(from) + 1 };
        let start = if d == 0 { 0 } else { start };
        if x > start {
            found.push(Same {
                a: start as usize,
                b: (start - k) as usize,
                length: (x - start) as usize,
            });
        }
        if d == 0 {
            break;
        }
        x = old(from);
        k = from;
    }
    found.reverse();
    let mut joined = Vec::new();
    for same in found {
        push(&mut joined, same.a, same.b, same.length);
    }
    joined
}

/// Drops the stretches that are the same by chance: shorter than what
/// changes on both sides of them. In a sentence written anew they would tie
/// single letters to where they stood in the old one.
pub fn meant(mut same: Vec<Same>, a: usize, b: usize) -> Vec<Same> {
    loop {
        let gap = |i: usize| -> usize {
            // What changes before stretch `i`, or after the last one.
            let (from_a, from_b) = i.checked_sub(1).map_or((0, 0), |i| {
                (same[i].a + same[i].length, same[i].b + same[i].length)
            });
            let (to_a, to_b) = same.get(i).map_or((a, b), |s| (s.a, s.b));
            (to_a - from_a).max(to_b - from_b)
        };
        let Some(i) = (0..same.len())
            .filter(|&i| same[i].length <= gap(i).min(gap(i + 1)))
            .min_by_key(|&i| same[i].length)
        else {
            return same;
        };
        same.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(a: &str, b: &str) -> Vec<String> {
        let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        common(&x, &y)
            .iter()
            .map(|s| x[s.a..s.a + s.length].iter().collect())
            .collect()
    }

    /// The length of the longest common subsequence, the slow way.
    fn longest(a: &[u8], b: &[u8]) -> usize {
        let mut row = vec![0; b.len() + 1];
        for x in a {
            let mut corner = 0;
            for (j, y) in b.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = if x == y {
                    corner + 1
                } else {
                    above.max(row[j])
                };
                corner = above;
            }
        }
        row[b.len()]
    }

    #[test]
    fn finds_what_stayed() {
        assert_eq!(
            letters("今天天气好", "今天的天气很好"),
            ["今天", "天气", "好"]
        );
        assert_eq!(letters("", "abc"), [""; 0]);
        assert_eq!(letters("abc", "abc"), ["abc"]);
        assert_eq!(letters("abc", "xyz"), [""; 0]);
        assert_eq!(letters("aab", "ab"), ["a", "b"]);
    }

    #[test]
    fn finds_as_much_as_there_is() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..3000 {
            let mut text = |n: u32| -> Vec<u8> { (0..next(n)).map(|_| next(4) as u8).collect() };
            let (a, b) = (text(24), text(24));
            let same = common(&a, &b);
            let mut last = (0, 0);
            for s in &same {
                assert!(s.a >= last.0 && s.b >= last.1 && s.length > 0);
                assert_eq!(a[s.a..s.a + s.length], b[s.b..s.b + s.length]);
                last = (s.a + s.length, s.b + s.length);
            }
            let total: usize = same.iter().map(|s| s.length).sum();
            assert_eq!(total, longest(&a, &b), "{a:?} {b:?}");
        }
    }

    #[test]
    fn long_texts_with_nothing_in_common_end_soon() {
        let a: Vec<u32> = (0..200_000).collect();
        let b: Vec<u32> = (0..200_000).map(|n| n + 1_000_000).collect();
        assert!(common(&a, &b).is_empty());
        let mut b: Vec<u32> = a.clone();
        b.splice(500..500, 5_000_000..5_002_000);
        b[150_000] = 9;
        let same = common(&a, &b);
        assert_eq!(same[0].length, 500);
        assert!(same.iter().map(|s| s.length).sum::<usize>() > 50_000);
    }

    #[test]
    fn letters_that_are_the_same_by_chance_do_not_count() {
        let tidy = |a: &str, b: &str| {
            let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            let same = meant(common(&x, &y), x.len(), y.len());
            same.iter()
                .map(|s| x[s.a..s.a + s.length].iter().collect::<String>())
                .collect::<Vec<_>>()
        };
        assert_eq!(tidy("我们的产品", "全新的方案"), [""; 0]);
        assert_eq!(tidy("第一季度销售", "第二季度销售"), ["第", "季度销售"]);
    }
}
