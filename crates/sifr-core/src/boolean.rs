//! Boolean operations on closed outlines (union, intersection, difference
//! and exclusive or), on flattened polygons.
//!
//! The method: split every edge of both outlines where it meets the other
//! outline, keep each piece that separates the result from what is not
//! (judged by sampling just either side of its middle with the nonzero
//! rule), turn it so the result lies on its left, and chain the pieces
//! into closed loops. Coincident edges are kept once, open chains are
//! dropped, and nothing here can loop forever or panic.

use crate::shape::{Point, SubPath};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Inside either.
    Union,
    /// Inside both.
    Intersection,
    /// Inside the first but not the second.
    Difference,
    /// Inside exactly one.
    Xor,
}

impl Op {
    pub fn parse(name: &str) -> Option<Op> {
        Some(match name {
            "union" => Op::Union,
            "intersection" => Op::Intersection,
            "difference" => Op::Difference,
            "xor" => Op::Xor,
            _ => return None,
        })
    }

    fn keeps(self, a: bool, b: bool) -> bool {
        match self {
            Op::Union => a || b,
            Op::Intersection => a && b,
            Op::Difference => a && !b,
            Op::Xor => a != b,
        }
    }
}

/// Segments per curved cubic when flattening. A fixed count keeps the
/// result the same at every frame size.
const CURVE_STEPS: usize = 16;

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dist(a: Point, b: Point) -> f64 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [
        a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
        a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
    ]
}

/// Whether `c` lies on the line through `a` and `b` (relative to its
/// length).
fn on_chord(a: Point, c: Point, b: Point) -> bool {
    let len = dist(a, b);
    if len == 0.0 {
        return dist(a, c) == 0.0;
    }
    (cross(sub(b, a), sub(c, a)) / len).abs() <= 1e-9 * len
}

/// Each subpath as a closed polygon (an open one is closed straight back
/// to its start): straight curves as one segment, curved ones in
/// [`CURVE_STEPS`]. Repeated points are dropped; polygons with fewer than
/// three points are left out.
pub fn flatten(paths: &[SubPath]) -> Vec<Vec<Point>> {
    paths
        .iter()
        .filter_map(|path| {
            let mut points = vec![path.start];
            let mut last = path.start;
            for &[c1, c2, end] in &path.curves {
                let steps = if on_chord(last, c1, end) && on_chord(last, c2, end) {
                    1
                } else {
                    CURVE_STEPS
                };
                for k in 1..=steps {
                    points.push(cubic(last, c1, c2, end, k as f64 / steps as f64));
                }
                last = end;
            }
            points.dedup();
            while points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            (points.len() >= 3 && points.iter().flatten().all(|v| v.is_finite())).then_some(points)
        })
        .collect()
}

/// The winding number of `loops` around `p`.
fn winding(loops: &[Vec<Point>], p: Point) -> i32 {
    let mut w = 0;
    for l in loops {
        for (i, &a) in l.iter().enumerate() {
            let b = l[(i + 1) % l.len()];
            if a[1] <= p[1] {
                if b[1] > p[1] && cross(sub(b, a), sub(p, a)) > 0.0 {
                    w += 1;
                }
            } else if b[1] <= p[1] && cross(sub(b, a), sub(p, a)) < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

fn edges(loops: &[Vec<Point>]) -> Vec<(Point, Point)> {
    loops
        .iter()
        .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
        .collect()
}

/// Where `p` lies along segment `a`→`b` (strictly inside it), if it is
/// within `eps` of it.
fn along(a: Point, b: Point, p: Point, eps: f64) -> Option<f64> {
    let d = sub(b, a);
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 == 0.0 {
        return None;
    }
    let t = (sub(p, a)[0] * d[0] + sub(p, a)[1] * d[1]) / len2;
    let off = cross(d, sub(p, a)).abs() / len2.sqrt();
    let margin = eps / len2.sqrt();
    (off <= eps && t > margin && t < 1.0 - margin).then_some(t)
}

/// `a` combined with `b` by `op`, as closed loops with the result on their
/// left (in the coordinates given; their fill is nonzero). Each loop
/// starts at its lowest-then-leftmost point, and loops are sorted by that
/// point, so the outline is stable from frame to frame.
pub fn combine(a: &[Vec<Point>], b: &[Vec<Point>], op: Op) -> Vec<Vec<Point>> {
    combine_rules(a, false, b, op)
}

/// [`combine`], with `a` filled by the even-odd rule when `a_even_odd`
/// (an SVG file's `evenodd` fill) rather than nonzero.
pub fn combine_rules(
    a: &[Vec<Point>],
    a_even_odd: bool,
    b: &[Vec<Point>],
    op: Op,
) -> Vec<Vec<Point>> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in a.iter().chain(b).flatten() {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let extent = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    if !(extent.is_finite() && extent > 0.0) {
        return Vec::new();
    }
    // Tolerances relative to the outlines' size, so the result does not
    // depend on the frame size.
    let eps = extent * 1e-9;
    let side = extent * 1e-6;

    let (ea, eb) = (edges(a), edges(b));
    let mut splits_a: Vec<Vec<(f64, Point)>> = vec![Vec::new(); ea.len()];
    let mut splits_b: Vec<Vec<(f64, Point)>> = vec![Vec::new(); eb.len()];
    for (i, &(p, q)) in ea.iter().enumerate() {
        let (alo, ahi) = (
            [p[0].min(q[0]) - eps, p[1].min(q[1]) - eps],
            [p[0].max(q[0]) + eps, p[1].max(q[1]) + eps],
        );
        for (j, &(r, s)) in eb.iter().enumerate() {
            if r[0].max(s[0]) < alo[0]
                || r[0].min(s[0]) > ahi[0]
                || r[1].max(s[1]) < alo[1]
                || r[1].min(s[1]) > ahi[1]
            {
                continue;
            }
            let (d1, d2) = (sub(q, p), sub(s, r));
            let (len1, len2) = (dist(p, q), dist(r, s));
            if len1 <= eps || len2 <= eps {
                continue;
            }
            let den = cross(d1, d2);
            if den.abs() <= 1e-12 * len1 * len2 {
                // Parallel: each is split where the other ends on it.
                for end in [r, s] {
                    if let Some(t) = along(p, q, end, eps) {
                        splits_a[i].push((t, end));
                    }
                }
                for end in [p, q] {
                    if let Some(u) = along(r, s, end, eps) {
                        splits_b[j].push((u, end));
                    }
                }
                continue;
            }
            let w = sub(r, p);
            let t = cross(w, d2) / den;
            let u = cross(w, d1) / den;
            let (mt, mu) = (eps / len1, eps / len2);
            if t < -mt || t > 1.0 + mt || u < -mu || u > 1.0 + mu {
                continue;
            }
            // Snapped to an end when it is one, so both sides share it.
            let point = if t <= mt {
                p
            } else if t >= 1.0 - mt {
                q
            } else if u <= mu {
                r
            } else if u >= 1.0 - mu {
                s
            } else {
                lerp(p, q, t)
            };
            splits_a[i].push((t.clamp(0.0, 1.0), point));
            splits_b[j].push((u.clamp(0.0, 1.0), point));
        }
    }

    // Each edge cut into pieces at its splits.
    let pieces = |edges: &[(Point, Point)], splits: &mut [Vec<(f64, Point)>]| {
        let mut out = Vec::new();
        for (&(p, q), cuts) in edges.iter().zip(splits.iter_mut()) {
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut from = p;
            for &(_, at) in cuts.iter().chain(std::iter::once(&(1.0, q))) {
                if dist(from, at) > eps {
                    out.push((from, at));
                    from = at;
                }
            }
        }
        out
    };
    let pa = pieces(&ea, &mut splits_a);
    let pb = pieces(&eb, &mut splits_b);

    // Keep the pieces between the result and the rest, the result on the
    // left; a piece the other outline also has is kept once.
    let mut kept: Vec<(Point, Point)> = Vec::new();
    for (from_b, &(p, q)) in pa
        .iter()
        .map(|e| (false, e))
        .chain(pb.iter().map(|e| (true, e)))
    {
        let m = lerp(p, q, 0.5);
        let len = dist(p, q);
        let n = [-(q[1] - p[1]) / len, (q[0] - p[0]) / len];
        let left = [m[0] + n[0] * side, m[1] + n[1] * side];
        let right = [m[0] - n[0] * side, m[1] - n[1] * side];
        let in_a = |at: Point| {
            let w = winding(a, at);
            if a_even_odd { w % 2 != 0 } else { w != 0 }
        };
        let in_b = |at: Point| winding(b, at) != 0;
        let keep_left = op.keeps(in_a(left), in_b(left));
        let keep_right = op.keeps(in_a(right), in_b(right));
        let piece = match (keep_left, keep_right) {
            (true, false) => (p, q),
            (false, true) => (q, p),
            _ => continue,
        };
        if from_b
            && kept
                .iter()
                .any(|k| dist(k.0, piece.0) <= eps && dist(k.1, piece.1) <= eps)
        {
            continue;
        }
        kept.push(piece);
    }

    // Chain the pieces into closed loops.
    let join = eps * 10.0;
    let mut used = vec![false; kept.len()];
    let mut loops = Vec::new();
    for first in 0..kept.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let start = kept[first].0;
        let mut points = vec![start];
        let mut end = kept[first].1;
        let mut closed = false;
        for _ in 0..kept.len() {
            if dist(end, start) <= join {
                closed = true;
                break;
            }
            let next = (0..kept.len())
                .filter(|&k| !used[k])
                .map(|k| (k, dist(kept[k].0, end)))
                .filter(|&(_, d)| d <= join)
                .min_by(|x, y| x.1.total_cmp(&y.1));
            let Some((k, _)) = next else {
                break;
            };
            used[k] = true;
            points.push(end);
            end = kept[k].1;
        }
        if closed && let Some(l) = tidy(points, eps) {
            loops.push(l);
        }
    }
    loops.sort_by(|x, y| {
        x[0][1]
            .total_cmp(&y[0][1])
            .then(x[0][0].total_cmp(&y[0][0]))
    });
    loops
}

/// A loop without repeated points or points in the middle of a straight
/// run, starting at its lowest-then-leftmost point; `None` if fewer than
/// three points are left.
fn tidy(points: Vec<Point>, eps: f64) -> Option<Vec<Point>> {
    let mut l: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if l.last().is_none_or(|&q| dist(p, q) > eps) {
            l.push(p);
        }
    }
    while l.len() > 1 && dist(l[0], l[l.len() - 1]) <= eps {
        l.pop();
    }
    // Drop points where the outline runs straight on.
    let mut changed = true;
    while changed && l.len() >= 3 {
        changed = false;
        for i in 0..l.len() {
            let (prev, here, next) = (l[(i + l.len() - 1) % l.len()], l[i], l[(i + 1) % l.len()]);
            let (d1, d2) = (sub(here, prev), sub(next, here));
            let straight = cross(d1, d2).abs() <= 1e-12 * dist(here, prev) * dist(next, here)
                && d1[0] * d2[0] + d1[1] * d2[1] > 0.0;
            if straight {
                l.remove(i);
                changed = true;
                break;
            }
        }
    }
    if l.len() < 3 {
        return None;
    }
    let first = (0..l.len())
        .min_by(|&i, &j| {
            l[i][1]
                .total_cmp(&l[j][1])
                .then(l[i][0].total_cmp(&l[j][0]))
        })
        .unwrap_or(0);
    l.rotate_left(first);
    Some(l)
}

/// The signed area of a loop (positive when it turns counter-clockwise
/// with y up).
pub fn area(l: &[Point]) -> f64 {
    (0..l.len())
        .map(|i| cross(l[i], l[(i + 1) % l.len()]))
        .sum::<f64>()
        / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, s: f64) -> Vec<Point> {
        vec![[x, y], [x + s, y], [x + s, y + s], [x, y + s]]
    }

    fn total(loops: &[Vec<Point>]) -> f64 {
        loops.iter().map(|l| area(l)).sum()
    }

    #[test]
    fn overlapping_squares() {
        let (a, b) = (vec![square(0.0, 0.0, 2.0)], vec![square(1.0, 1.0, 2.0)]);
        assert!((total(&combine(&a, &b, Op::Union)) - 7.0).abs() < 1e-9);
        assert!((total(&combine(&a, &b, Op::Intersection)) - 1.0).abs() < 1e-9);
        assert!((total(&combine(&a, &b, Op::Difference)) - 3.0).abs() < 1e-9);
        assert!((total(&combine(&a, &b, Op::Xor)) - 6.0).abs() < 1e-9);
        // The overlap is one square with four corners.
        let both = combine(&a, &b, Op::Intersection);
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].len(), 4);
    }

    #[test]
    fn degenerate_cases() {
        let a = vec![square(0.0, 0.0, 2.0)];
        // Identical: the union and intersection are the square, the rest empty.
        assert!((total(&combine(&a, &a, Op::Union)) - 4.0).abs() < 1e-9);
        assert!((total(&combine(&a, &a, Op::Intersection)) - 4.0).abs() < 1e-9);
        assert!(combine(&a, &a, Op::Difference).is_empty());
        assert!(combine(&a, &a, Op::Xor).is_empty());
        // Sharing an edge: the union is one rectangle, the overlap empty.
        let b = vec![square(2.0, 0.0, 2.0)];
        let u = combine(&a, &b, Op::Union);
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].len(), 4);
        assert!((total(&u) - 8.0).abs() < 1e-9);
        assert!(combine(&a, &b, Op::Intersection).is_empty());
        // Sharing part of an edge.
        let c = vec![square(2.0, 1.0, 2.0)];
        assert!((total(&combine(&a, &c, Op::Union)) - 8.0).abs() < 1e-9);
        // Nested: the difference has a hole wound the other way.
        let inner = vec![square(0.5, 0.5, 1.0)];
        let ring = combine(&a, &inner, Op::Difference);
        assert_eq!(ring.len(), 2);
        assert!((total(&ring) - 3.0).abs() < 1e-9);
        assert!(area(&ring[0]) * area(&ring[1]) < 0.0);
        // Disjoint.
        let far = vec![square(5.0, 5.0, 1.0)];
        assert!(combine(&a, &far, Op::Intersection).is_empty());
        assert_eq!(combine(&a, &far, Op::Union).len(), 2);
        // Either way round, the same result.
        let mut cw = square(1.0, 1.0, 2.0);
        cw.reverse();
        assert!((total(&combine(&a, &[cw], Op::Intersection)) - 1.0).abs() < 1e-9);
        // Nothing at all.
        assert!(combine(&[], &[], Op::Union).is_empty());
    }
}

#[cfg(test)]
mod even_odd_tests {
    use super::*;

    #[test]
    fn an_even_odd_hole_stays_a_hole() {
        // An outer square and an inner one wound the same way: nonzero
        // fills both, even-odd leaves the inner as a hole.
        let outer = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let inner = vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]];
        let region = vec![vec![[-1.0, -1.0], [5.0, -1.0], [5.0, 5.0], [-1.0, 5.0]]];
        let a = vec![outer, inner];
        let total = |l: &[Vec<Point>]| l.iter().map(|x| area(x)).sum::<f64>();
        assert!((total(&combine_rules(&a, false, &region, Op::Intersection)) - 16.0).abs() < 1e-9);
        assert!((total(&combine_rules(&a, true, &region, Op::Intersection)) - 12.0).abs() < 1e-9);
    }
}
