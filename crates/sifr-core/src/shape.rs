//! Vector shapes: the geometry behind lines, arrows, circles, rectangles,
//! polygons and graph regions, and the morph between any two of them.
//!
//! A [`Shape`] is a list of subpaths made of cubic Bézier curves, plus one
//! style (fill and stroke). Node types build shapes in scene units with the
//! helpers here, then map them to frame pixels; drawing, drawing on
//! (create) and morphing all work on that one representation.
//!
//! Conventions so morphs look natural: closed shapes start at their
//! rightmost point (angle 0) and run counter-clockwise in scene space.

use crate::display::{DisplayItem, LineCap, LineJoin, Paint, Path, PathCmd};
use crate::document::Id;

pub type Point = [f64; 2];

/// A run of cubic curves from `start`. Each curve is `[control1,
/// control2, end]`.
#[derive(Debug, Clone, PartialEq)]
pub struct SubPath {
    pub start: Point,
    pub curves: Vec<[Point; 3]>,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub paint: Paint,
    /// Width in the shape's units (pixels once mapped).
    pub width: f64,
    pub cap: LineCap,
    pub join: LineJoin,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Style {
    pub fill: Option<Paint>,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape {
    pub paths: Vec<SubPath>,
    pub style: Style,
}

fn lerp_point(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// A straight segment as a cubic.
fn line_curve(a: Point, b: Point) -> [Point; 3] {
    [lerp_point(a, b, 1.0 / 3.0), lerp_point(a, b, 2.0 / 3.0), b]
}

impl SubPath {
    /// Straight segments through `points`.
    pub fn polyline(points: &[Point], closed: bool) -> SubPath {
        let start = points.first().copied().unwrap_or([0.0, 0.0]);
        let mut curves: Vec<[Point; 3]> =
            points.windows(2).map(|w| line_curve(w[0], w[1])).collect();
        if closed && points.len() > 1 {
            let last = *points.last().expect("non-empty");
            if last != start {
                curves.push(line_curve(last, start));
            }
        }
        SubPath {
            start,
            curves,
            closed,
        }
    }

    /// A straight segment on from the end to `p`, as
    /// [`SubPath::polyline`] makes them.
    pub fn line_to(&mut self, p: Point) {
        let e = self.end();
        self.curves.push(line_curve(e, p));
    }

    /// `next`'s curves on from the end, joined by a straight segment to its
    /// start if they do not meet.
    pub fn append(&mut self, next: &SubPath) {
        if next.start != self.end() {
            self.line_to(next.start);
        }
        self.curves.extend_from_slice(&next.curves);
    }

    /// Closed with a straight segment back to the start, if the end is
    /// elsewhere, as [`SubPath::polyline`] closes.
    pub fn closed(mut self) -> SubPath {
        if self.end() != self.start && !self.curves.is_empty() {
            self.line_to(self.start);
        }
        self.closed = true;
        self
    }

    /// An elliptical arc around `center` with radii `r`, from angle `from`
    /// sweeping `sweep` radians (positive is counter-clockwise).
    pub fn arc(center: Point, r: [f64; 2], from: f64, sweep: f64) -> SubPath {
        let pieces = ((sweep.abs() / (std::f64::consts::FRAC_PI_2)).ceil() as usize).max(1);
        let step = sweep / pieces as f64;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        let at = |a: f64| [center[0] + r[0] * a.cos(), center[1] + r[1] * a.sin()];
        let tangent = |a: f64| [-r[0] * a.sin(), r[1] * a.cos()];
        let start = at(from);
        let curves = (0..pieces)
            .map(|i| {
                let a0 = from + step * i as f64;
                let a1 = a0 + step;
                let (p0, p1) = (at(a0), at(a1));
                let (t0, t1) = (tangent(a0), tangent(a1));
                [
                    [p0[0] + k * t0[0], p0[1] + k * t0[1]],
                    [p1[0] - k * t1[0], p1[1] - k * t1[1]],
                    p1,
                ]
            })
            .collect();
        SubPath {
            start,
            curves,
            closed: false,
        }
    }

    /// A full ellipse, starting at angle 0, counter-clockwise.
    pub fn ellipse(center: Point, r: [f64; 2]) -> SubPath {
        let mut path = SubPath::arc(center, r, 0.0, std::f64::consts::TAU);
        path.closed = true;
        path
    }

    /// A rectangle centred on `center`, optionally with rounded corners,
    /// starting at the middle of its right edge, counter-clockwise.
    pub fn rect(center: Point, size: [f64; 2], radius: f64) -> SubPath {
        let [cx, cy] = center;
        let (hw, hh) = (size[0].abs() / 2.0, size[1].abs() / 2.0);
        let r = radius.max(0.0).min(hw).min(hh);
        if r <= 0.0 {
            return SubPath::polyline(
                &[
                    [cx + hw, cy],
                    [cx + hw, cy + hh],
                    [cx - hw, cy + hh],
                    [cx - hw, cy - hh],
                    [cx + hw, cy - hh],
                ],
                true,
            );
        }
        let q = std::f64::consts::FRAC_PI_2;
        let mut path = SubPath::polyline(&[[cx + hw, cy], [cx + hw, cy + hh - r]], false);
        let corners = [
            ([cx + hw - r, cy + hh - r], 0.0, [cx - hw + r, cy + hh]),
            ([cx - hw + r, cy + hh - r], q, [cx - hw, cy - hh + r]),
            ([cx - hw + r, cy - hh + r], 2.0 * q, [cx + hw - r, cy - hh]),
            ([cx + hw - r, cy - hh + r], 3.0 * q, [cx + hw, cy]),
        ];
        for (centre, from, next) in corners {
            let arc = SubPath::arc(centre, [r, r], from, q);
            path.curves.extend(arc.curves);
            let end = path.end();
            path.curves.push(line_curve(end, next));
        }
        path.closed = true;
        path
    }

    /// A regular polygon with `sides` corners on a circle of `radius`, the
    /// first corner at angle 0.
    pub fn regular(center: Point, radius: f64, sides: usize) -> SubPath {
        let n = sides.max(3);
        let points: Vec<Point> = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
            })
            .collect();
        SubPath::polyline(&points, true)
    }

    /// A star of `points` tips, `outer` from `center` with its notches
    /// `inner` from it, the first tip straight up.
    pub fn star(center: Point, outer: f64, inner: f64, points: usize) -> SubPath {
        let n = points.max(2);
        let corners: Vec<Point> = (0..2 * n)
            .map(|i| {
                let a = std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * i as f64 / n as f64;
                let r = if i % 2 == 0 { outer } else { inner };
                [center[0] + r * a.cos(), center[1] + r * a.sin()]
            })
            .collect();
        SubPath::polyline(&corners, true)
    }

    /// A slice of a disc (`inner` 0) or of a ring, between angle `from`
    /// and `from + sweep` (radians, counter-clockwise), closed.
    pub fn sector(center: Point, inner: f64, outer: f64, from: f64, sweep: f64) -> SubPath {
        let outer_arc = SubPath::arc(center, [outer, outer], from, sweep);
        let mut curves = outer_arc.curves.clone();
        let end = outer_arc.end();
        if inner > 0.0 {
            let inner_arc = SubPath::arc(center, [inner, inner], from + sweep, -sweep);
            curves.push(line_curve(end, inner_arc.start));
            curves.extend(inner_arc.curves);
        } else {
            curves.push(line_curve(end, center));
        }
        let last = curves.last().map_or(outer_arc.start, |c| c[2]);
        curves.push(line_curve(last, outer_arc.start));
        SubPath {
            start: outer_arc.start,
            curves,
            closed: true,
        }
    }

    pub fn end(&self) -> Point {
        self.curves.last().map_or(self.start, |c| c[2])
    }

    /// Apply a point mapping to every point (exact for affine maps).
    pub fn map(&self, f: &impl Fn(Point) -> Point) -> SubPath {
        SubPath {
            start: f(self.start),
            curves: self
                .curves
                .iter()
                .map(|c| [f(c[0]), f(c[1]), f(c[2])])
                .collect(),
            closed: self.closed,
        }
    }

    fn curve_start(&self, i: usize) -> Point {
        if i == 0 {
            self.start
        } else {
            self.curves[i - 1][2]
        }
    }
}

impl Shape {
    pub fn map(&self, f: impl Fn(Point) -> Point) -> Shape {
        Shape {
            paths: self.paths.iter().map(|p| p.map(&f)).collect(),
            style: self.style,
        }
    }

    pub fn with_style(paths: Vec<SubPath>, style: Style) -> Shape {
        Shape { paths, style }
    }

    /// Display items: a fill, then a stroke.
    pub fn items(&self, node: &Id) -> Vec<DisplayItem> {
        let mut out = Vec::new();
        let path = to_path(&self.paths);
        if path.is_empty() {
            return out;
        }
        if let Some(fill) = self.style.fill.filter(|p| p.alpha() > 0.0) {
            out.push(DisplayItem::Fill {
                node: node.clone(),
                path: path.clone(),
                paint: fill,
                rule: crate::display::FillRule::Nonzero,
            });
        }
        if let Some(s) = self
            .style
            .stroke
            .filter(|s| s.paint.alpha() > 0.0 && s.width > 0.0)
        {
            out.push(DisplayItem::Stroke {
                node: node.clone(),
                path,
                paint: s.paint,
                width: s.width,
                cap: s.cap,
                join: s.join,
            });
        }
        out
    }

    /// The first `t` of the shape's outline by length, for drawing on.
    pub fn partial(&self, t: f64) -> Vec<SubPath> {
        let t = t.clamp(0.0, 1.0);
        if t >= 1.0 {
            return self.paths.clone();
        }
        let lengths: Vec<Vec<f64>> = self
            .paths
            .iter()
            .map(|p| {
                (0..p.curves.len())
                    .map(|i| curve_length(p.curve_start(i), &p.curves[i]))
                    .collect()
            })
            .collect();
        let total: f64 = lengths.iter().flatten().sum();
        let mut budget = total * t;
        let mut out = Vec::new();
        for (p, lens) in self.paths.iter().zip(&lengths) {
            if budget <= 0.0 {
                break;
            }
            let mut sub = SubPath {
                start: p.start,
                curves: Vec::new(),
                closed: false,
            };
            for (i, (curve, len)) in p.curves.iter().zip(lens).enumerate() {
                if budget >= *len {
                    sub.curves.push(*curve);
                    budget -= len;
                } else {
                    let u = if *len > 0.0 { budget / len } else { 0.0 };
                    let (left, _) = split(p.curve_start(i), curve, u);
                    sub.curves.push(left);
                    budget = 0.0;
                    break;
                }
            }
            if !sub.curves.is_empty() {
                out.push(sub);
            }
        }
        out
    }
}

impl Shape {
    /// The stretch of the outline from `t0` to `t1` of its length (for a
    /// highlight running along it, or an outline drawing itself away).
    pub fn between(&self, t0: f64, t1: f64) -> Vec<SubPath> {
        let (t0, t1) = (t0.clamp(0.0, 1.0), t1.clamp(0.0, 1.0));
        if t1 <= t0 {
            return Vec::new();
        }
        let lengths: Vec<Vec<f64>> = self
            .paths
            .iter()
            .map(|p| {
                (0..p.curves.len())
                    .map(|i| curve_length(p.curve_start(i), &p.curves[i]))
                    .collect()
            })
            .collect();
        let total: f64 = lengths.iter().flatten().sum();
        let (a, b) = (total * t0, total * t1);
        let mut at = 0.0;
        let mut out = Vec::new();
        for (p, lens) in self.paths.iter().zip(&lengths) {
            let mut sub: Option<SubPath> = None;
            for (i, (curve, len)) in p.curves.iter().zip(lens).enumerate() {
                let (s, e) = (at, at + len);
                at = e;
                if e <= a || s >= b || *len <= 0.0 {
                    continue;
                }
                // The part of this curve inside [a, b].
                let u0 = ((a - s) / len).clamp(0.0, 1.0);
                let u1 = ((b - s) / len).clamp(0.0, 1.0);
                let start = p.curve_start(i);
                let (_, right) = split(start, curve, u0);
                let right_start = if u0 > 0.0 {
                    split(start, curve, u0).0[2]
                } else {
                    start
                };
                let rest = if u0 < 1.0 {
                    (u1 - u0) / (1.0 - u0)
                } else {
                    0.0
                };
                let (piece, _) = split(right_start, &right, rest);
                match &mut sub {
                    Some(sp) => sp.curves.push(piece),
                    None => {
                        sub = Some(SubPath {
                            start: right_start,
                            curves: vec![piece],
                            closed: false,
                        })
                    }
                }
            }
            out.extend(sub);
        }
        out
    }
}

/// How a stroke is broken up, lengths in the shape's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dash {
    Solid,
    /// Dashes `on` long with `off` between them.
    Dashed {
        on: f64,
        off: f64,
    },
    /// Round dots `gap` apart.
    Dotted {
        gap: f64,
    },
}

/// A stretch of one subpath: its index and arc-length interval.
type Stretch = (usize, f64, f64);

impl Shape {
    fn lengths(&self) -> Vec<Vec<f64>> {
        self.paths
            .iter()
            .map(|p| {
                (0..p.curves.len())
                    .map(|i| curve_length(p.curve_start(i), &p.curves[i]))
                    .collect()
            })
            .collect()
    }

    /// Where the dashes go: each subpath starts with a dash, and a closed
    /// subpath fits a whole number of dash periods. With `upto` (a fraction
    /// of the whole outline, as in [`Shape::partial`]) only the dashes of
    /// that prefix, the last one cut short, so a dashed outline draws on
    /// without its dashes sliding.
    fn dash_stretches(&self, on: f64, off: f64, upto: f64) -> Vec<Stretch> {
        let lengths = self.lengths();
        let total: f64 = lengths.iter().flatten().sum();
        let mut budget = total * upto.clamp(0.0, 1.0);
        let mut out = Vec::new();
        for (k, (p, lens)) in self.paths.iter().zip(&lengths).enumerate() {
            let len: f64 = lens.iter().sum();
            if budget <= 0.0 {
                break;
            }
            let period = on + off;
            if len <= 0.0 || period <= 0.0 {
                budget -= len;
                continue;
            }
            // A closed subpath fits a whole number of periods, counted (not
            // summed), so no extra dash lands on the first.
            let periods = if p.closed {
                (len / period).round().max(1.0)
            } else {
                f64::INFINITY
            };
            let scale = if p.closed {
                len / (periods * period)
            } else {
                1.0
            };
            let (on, period) = (on * scale, period * scale);
            let limit = len.min(budget);
            let mut step = 0.0;
            while step < periods {
                let s = step * period;
                if s >= limit {
                    break;
                }
                out.push((k, s, (s + on).min(limit)));
                step += 1.0;
            }
            budget -= len;
        }
        out
    }

    /// The outline cut into dashes `on` long with `off` between them (see
    /// [`Shape::dash_stretches`]), up to `upto` of its length.
    pub fn dashes(&self, on: f64, off: f64, upto: f64) -> Vec<SubPath> {
        let lengths = self.lengths();
        self.dash_stretches(on, off, upto)
            .into_iter()
            .filter_map(|(k, s, e)| window(&self.paths[k], &lengths[k], s, e))
            .collect()
    }

    /// Points `gap` apart along the outline, each subpath from its start
    /// (a closed one fitting whole gaps), up to `upto` of its length.
    pub fn dots(&self, gap: f64, upto: f64) -> Vec<Point> {
        let lengths = self.lengths();
        self.dash_stretches(0.0, gap, upto)
            .into_iter()
            .filter_map(|(k, s, _)| point_at(&self.paths[k], &lengths[k], s))
            .collect()
    }
}

/// The part of a subpath from arc length `s` to `e` (`lens`: its curves'
/// lengths).
fn window(p: &SubPath, lens: &[f64], s: f64, e: f64) -> Option<SubPath> {
    let mut at = 0.0;
    let mut out: Option<SubPath> = None;
    for (i, (curve, len)) in p.curves.iter().zip(lens).enumerate() {
        let (c0, c1) = (at, at + len);
        at = c1;
        if c1 <= s || c0 >= e || *len <= 0.0 {
            continue;
        }
        let u0 = ((s - c0) / len).clamp(0.0, 1.0);
        let u1 = ((e - c0) / len).clamp(0.0, 1.0);
        let start = p.curve_start(i);
        let (left, right) = split(start, curve, u0);
        let right_start = if u0 > 0.0 { left[2] } else { start };
        let rest = if u0 < 1.0 {
            (u1 - u0) / (1.0 - u0)
        } else {
            0.0
        };
        let (piece, _) = split(right_start, &right, rest);
        match &mut out {
            Some(sp) => sp.curves.push(piece),
            None => {
                out = Some(SubPath {
                    start: right_start,
                    curves: vec![piece],
                    closed: false,
                })
            }
        }
    }
    out
}

/// The point at arc length `s` along a subpath.
fn point_at(p: &SubPath, lens: &[f64], s: f64) -> Option<Point> {
    let mut at = 0.0;
    for (i, (curve, len)) in p.curves.iter().zip(lens).enumerate() {
        if s <= at + len || i + 1 == p.curves.len() {
            let u = if *len > 0.0 {
                ((s - at) / len).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (left, _) = split(p.curve_start(i), curve, u);
            return Some(if u > 0.0 { left[2] } else { p.curve_start(i) });
        }
        at += len;
    }
    None
}

/// Display-list commands to subpaths of cubic curves (lines and quadratic
/// curves raised to cubics), e.g. a glyph's outline.
pub fn from_path(path: &Path) -> Vec<SubPath> {
    let mut out: Vec<SubPath> = Vec::new();
    let mut at = [0.0, 0.0];
    for cmd in &path.0 {
        match *cmd {
            PathCmd::MoveTo(p) => {
                out.push(SubPath {
                    start: p,
                    curves: Vec::new(),
                    closed: false,
                });
                at = p;
            }
            PathCmd::LineTo(p) => {
                if let Some(sp) = out.last_mut() {
                    sp.curves.push(line_curve(at, p));
                }
                at = p;
            }
            PathCmd::QuadTo(c, p) => {
                if let Some(sp) = out.last_mut() {
                    sp.curves
                        .push([lerp_point(at, c, 2.0 / 3.0), lerp_point(p, c, 2.0 / 3.0), p]);
                }
                at = p;
            }
            PathCmd::CubicTo(c1, c2, p) => {
                if let Some(sp) = out.last_mut() {
                    sp.curves.push([c1, c2, p]);
                }
                at = p;
            }
            PathCmd::Close => {
                if let Some(sp) = out.last_mut() {
                    if at != sp.start {
                        sp.curves.push(line_curve(at, sp.start));
                    }
                    sp.closed = true;
                    at = sp.start;
                }
            }
        }
    }
    out.retain(|sp| !sp.curves.is_empty());
    out
}

/// Paths to display-list commands.
pub fn to_path(paths: &[SubPath]) -> Path {
    let mut out = Path::default();
    for p in paths {
        out.0.push(PathCmd::MoveTo(p.start));
        for c in &p.curves {
            out.0.push(PathCmd::CubicTo(c[0], c[1], c[2]));
        }
        if p.closed {
            out.0.push(PathCmd::Close);
        }
    }
    out
}

/// Split a cubic at parameter `u` (de Casteljau).
fn split(p0: Point, c: &[Point; 3], u: f64) -> ([Point; 3], [Point; 3]) {
    let [p1, p2, p3] = *c;
    let a = lerp_point(p0, p1, u);
    let b = lerp_point(p1, p2, u);
    let cc = lerp_point(p2, p3, u);
    let d = lerp_point(a, b, u);
    let e = lerp_point(b, cc, u);
    let f = lerp_point(d, e, u);
    ([a, d, f], [e, cc, p3])
}

fn curve_length(p0: Point, c: &[Point; 3]) -> f64 {
    let mut prev = p0;
    let mut len = 0.0;
    for i in 1..=16 {
        let t = f64::from(i) / 16.0;
        let u = 1.0 - t;
        let p = [
            u * u * u * p0[0]
                + 3.0 * u * u * t * c[0][0]
                + 3.0 * u * t * t * c[1][0]
                + t * t * t * c[2][0],
            u * u * u * p0[1]
                + 3.0 * u * u * t * c[0][1]
                + 3.0 * u * t * t * c[1][1]
                + t * t * t * c[2][1],
        ];
        len += ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2)).sqrt();
        prev = p;
    }
    len
}

// ------------------------------------------------------------- morphing

/// A degenerate subpath sitting at one point (for padding).
fn point_path(p: Point) -> SubPath {
    SubPath {
        start: p,
        curves: vec![[p, p, p]],
        closed: false,
    }
}

fn centroid(paths: &[SubPath]) -> Point {
    let mut n = 0.0;
    let mut sum = [0.0, 0.0];
    for p in paths {
        for q in std::iter::once(p.start).chain(p.curves.iter().map(|c| c[2])) {
            sum[0] += q[0];
            sum[1] += q[1];
            n += 1.0;
        }
    }
    if n == 0.0 {
        [0.0, 0.0]
    } else {
        [sum[0] / n, sum[1] / n]
    }
}

/// Open a closed subpath at the curve joint nearest `toward`, so that a
/// closed shape morphing to or from an open one unrolls from the open
/// one's start instead of twisting around.
fn opened_near(mut p: SubPath, toward: Point) -> SubPath {
    if !p.closed {
        return p;
    }
    let end = p.end();
    if end != p.start {
        p.curves.push(line_curve(end, p.start));
    }
    let dist = |q: Point| (q[0] - toward[0]).hypot(q[1] - toward[1]);
    let best = (0..p.curves.len())
        .map(|i| (i, dist(p.curve_start(i))))
        .fold((0, f64::INFINITY), |b, c| if c.1 < b.1 { c } else { b })
        .0;
    if best > 0 {
        p.start = p.curve_start(best);
        p.curves.rotate_left(best);
    }
    p.closed = false;
    p
}

/// Split the longest curves of `p` until it has `n` curves.
fn grow(mut p: SubPath, n: usize) -> SubPath {
    if p.curves.is_empty() {
        p.curves.push([p.start, p.start, p.start]);
    }
    while p.curves.len() < n {
        let (i, _) = p
            .curves
            .iter()
            .enumerate()
            .map(|(i, c)| (i, curve_length(p.curve_start(i), c)))
            .fold(
                (0, -1.0),
                |best, cur| if cur.1 > best.1 { cur } else { best },
            );
        let (left, right) = split(p.curve_start(i), &p.curves[i], 0.5);
        p.curves[i] = left;
        p.curves.insert(i + 1, right);
    }
    p
}

/// Make two path lists the same structure: as many subpaths (padding with
/// points at the shorter side's centre) and, pairwise, as many curves
/// (splitting the longest curves). A closed subpath paired with an open one
/// is opened with an explicit closing segment.
pub fn align(a: &[SubPath], b: &[SubPath]) -> (Vec<SubPath>, Vec<SubPath>) {
    let n = a.len().max(b.len());
    let pad = |paths: &[SubPath], other: &[SubPath]| -> Vec<SubPath> {
        let anchor = if paths.is_empty() {
            centroid(other)
        } else {
            centroid(paths)
        };
        let mut out = paths.to_vec();
        while out.len() < n {
            out.push(point_path(anchor));
        }
        out
    };
    let (pa, pb) = (pad(a, b), pad(b, a));
    pa.into_iter()
        .zip(pb)
        .map(|(x, y)| {
            let (x, y) = match (x.closed, y.closed) {
                (true, false) => (opened_near(x, y.start), y),
                (false, true) => {
                    let start = x.start;
                    (x, opened_near(y, start))
                }
                _ => (x, y),
            };
            let m = x.curves.len().max(y.curves.len()).max(1);
            (grow(x, m), grow(y, m))
        })
        .unzip()
}

fn lerp_paint(a: Paint, b: Paint, t: f64) -> Paint {
    let mut rgba = [0.0f32; 4];
    for (i, v) in rgba.iter_mut().enumerate() {
        *v = a.rgba[i] + (b.rgba[i] - a.rgba[i]) * t as f32;
    }
    Paint { rgba }
}

fn lerp_opt_paint(a: Option<Paint>, b: Option<Paint>, t: f64) -> Option<Paint> {
    match (a, b) {
        (None, None) => None,
        (Some(a), None) => Some(a.fade(1.0 - t)),
        (None, Some(b)) => Some(b.fade(t)),
        (Some(a), Some(b)) => Some(lerp_paint(a, b, t)),
    }
}

fn lerp_stroke(a: Option<Stroke>, b: Option<Stroke>, t: f64) -> Option<Stroke> {
    match (a, b) {
        (None, None) => None,
        (Some(a), None) => Some(Stroke {
            paint: a.paint.fade(1.0 - t),
            ..a
        }),
        (None, Some(b)) => Some(Stroke {
            paint: b.paint.fade(t),
            ..b
        }),
        (Some(a), Some(b)) => Some(Stroke {
            paint: lerp_paint(a.paint, b.paint, t),
            width: a.width + (b.width - a.width) * t,
            cap: if t < 0.5 { a.cap } else { b.cap },
            join: if t < 0.5 { a.join } else { b.join },
        }),
    }
}

/// The shape `t` of the way from `a` to `b` (0 is `a` exactly, 1 is `b`).
pub fn morph(a: &Shape, b: &Shape, t: f64) -> Shape {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    let (pa, pb) = align(&a.paths, &b.paths);
    let paths = pa
        .iter()
        .zip(&pb)
        .map(|(x, y)| SubPath {
            start: lerp_point(x.start, y.start, t),
            curves: x
                .curves
                .iter()
                .zip(&y.curves)
                .map(|(c, d)| {
                    [
                        lerp_point(c[0], d[0], t),
                        lerp_point(c[1], d[1], t),
                        lerp_point(c[2], d[2], t),
                    ]
                })
                .collect(),
            closed: x.closed && y.closed,
        })
        .collect();
    Shape {
        paths,
        style: Style {
            fill: lerp_opt_paint(a.style.fill, b.style.fill, t),
            stroke: lerp_stroke(a.style.stroke, b.style.stroke, t),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn rects_start_on_the_right_and_run_counter_clockwise() {
        let r = SubPath::rect([0.0, 0.0], [4.0, 2.0], 0.0);
        assert!(r.closed);
        assert!(close(r.start, [2.0, 0.0]));
        let corners: Vec<Point> = r.curves.iter().map(|c| c[2]).collect();
        assert!(close(corners[0], [2.0, 1.0]) && close(corners[1], [-2.0, 1.0]));
        assert!(close(corners[2], [-2.0, -1.0]) && close(corners[3], [2.0, -1.0]));
    }

    #[test]
    fn ellipses_pass_through_their_axes() {
        let e = SubPath::ellipse([1.0, 1.0], [2.0, 1.0]);
        assert_eq!(e.curves.len(), 4);
        assert!(close(e.start, [3.0, 1.0]));
        assert!(close(e.curves[0][2], [1.0, 2.0]));
        assert!(close(e.curves[1][2], [-1.0, 1.0]));
    }

    #[test]
    fn alignment_equalises_structure_and_morph_hits_both_ends() {
        let circle = Shape::with_style(
            vec![SubPath::ellipse([0.0, 0.0], [1.0, 1.0])],
            Style::default(),
        );
        let square = Shape::with_style(
            vec![
                SubPath::rect([0.0, 0.0], [2.0, 2.0], 0.0),
                SubPath::regular([3.0, 0.0], 0.5, 3),
            ],
            Style::default(),
        );
        let (a, b) = align(&circle.paths, &square.paths);
        assert_eq!(a.len(), 2);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.curves.len(), y.curves.len());
        }
        assert_eq!(morph(&circle, &square, 0.0), circle);
        assert_eq!(morph(&circle, &square, 1.0), square);
    }

    #[test]
    fn partial_draws_the_first_part_by_length() {
        let line = Shape::with_style(
            vec![SubPath::polyline(&[[0.0, 0.0], [10.0, 0.0]], false)],
            Style::default(),
        );
        let half = line.partial(0.5);
        assert!((half[0].end()[0] - 5.0).abs() < 1e-6);
        assert!(line.partial(0.0).is_empty());
    }
}
