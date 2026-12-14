//! Vector fields: arrows on a grid (`vectorField`) and curves that follow
//! the field from seeds on a grid (`streamLines`), which flow when their
//! `phase` is tweened.

use crate::display::{Paint, Path};
use crate::document::Value;
use crate::draw::{DrawContext, Painter};
use crate::scene::{FunctionState, NodeState};

/// The most grid points (arrows, or stream line seeds) a field draws.
pub const MAX_POINTS: usize = 4000;

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn vec2(node: &NodeState, name: &str) -> Option<[f64; 2]> {
    match node.prop(name)?.as_vector()? {
        [a, b] => Some([*a, *b]),
        _ => None,
    }
}

fn paint(node: &NodeState, name: &str) -> Option<Paint> {
    match node.prop(name)? {
        Value::Text(s) => Paint::parse(s),
        _ => None,
    }
}

fn mix(a: Paint, b: Paint, t: f64) -> Paint {
    // Exact at the ends.
    if t >= 1.0 {
        return b;
    }
    if t <= 0.0 {
        return a;
    }
    let mut rgba = [0.0f32; 4];
    for (i, v) in rgba.iter_mut().enumerate() {
        *v = a.rgba[i] + (b.rgba[i] - a.rgba[i]) * t as f32;
    }
    Paint { rgba }
}

/// The field's grid: its ranges (the axes' by default, else most of the
/// frame) and step, in its own coordinates; the grid points, row by row.
struct Grid {
    x: [f64; 2],
    y: [f64; 2],
    step: [f64; 2],
}

impl Grid {
    fn of(ctx: &DrawContext<'_>, node: &NodeState, step: [f64; 2]) -> Grid {
        let axes = ctx.axes_of(node);
        let range = |name, from_axes: Option<[f64; 2]>, fallback: [f64; 2]| {
            let [a, b] = vec2(node, name).or(from_axes).unwrap_or(fallback);
            [a.min(b), a.max(b)]
        };
        let mut step = vec2(node, "step").unwrap_or(step);
        for s in &mut step {
            if !(s.is_finite() && *s > 0.0) {
                *s = 1.0;
            }
        }
        let grid = Grid {
            x: range("xRange", axes.map(|a| a.x), [-7.0, 7.0]),
            y: range("yRange", axes.map(|a| a.y), [-4.0, 4.0]),
            step,
        };
        // At most MAX_POINTS points: widen the step if needed.
        let count = grid.columns() * grid.rows();
        if count > MAX_POINTS {
            let k = (count as f64 / MAX_POINTS as f64).sqrt().ceil();
            return Grid {
                step: [step[0] * k, step[1] * k],
                ..grid
            };
        }
        grid
    }

    fn columns(&self) -> usize {
        ((self.x[1] - self.x[0]) / self.step[0]).floor() as usize + 1
    }

    fn rows(&self) -> usize {
        ((self.y[1] - self.y[0]) / self.step[1]).floor() as usize + 1
    }

    /// Centred in the ranges.
    fn points(&self) -> Vec<[f64; 2]> {
        let (nx, ny) = (self.columns(), self.rows());
        let ox = self.x[0] + (self.x[1] - self.x[0] - (nx - 1) as f64 * self.step[0]) / 2.0;
        let oy = self.y[0] + (self.y[1] - self.y[0] - (ny - 1) as f64 * self.step[1]) / 2.0;
        (0..ny)
            .flat_map(|j| {
                (0..nx).map(move |i| [ox + i as f64 * self.step[0], oy + j as f64 * self.step[1]])
            })
            .collect()
    }

    fn contains(&self, p: [f64; 2]) -> bool {
        p[0] >= self.x[0] && p[0] <= self.x[1] && p[1] >= self.y[0] && p[1] <= self.y[1]
    }
}

fn sample(f: &FunctionState, p: [f64; 2]) -> Option<[f64; 2]> {
    match f.call_vec(&p).ok()?.as_slice() {
        [x, y] if x.is_finite() && y.is_finite() => Some([*x, *y]),
        _ => None,
    }
}

/// A point of the node's own coordinates (axes coordinates if it has axes)
/// in scene units.
fn scene(ctx: &DrawContext<'_>, node: &NodeState, p: [f64; 2]) -> [f64; 2] {
    match ctx.axes_of(node) {
        Some(axes) => axes.to_scene(p),
        None => p,
    }
}

/// Arrows of `fn(x, y)` on a grid, each from its grid point. They are
/// scaled so the longest is `length` of a step (or by `scale` if set), and
/// coloured from `color` (short) to `colorHigh` (long) if that is set.
/// They grow as the field is created.
pub fn draw_vector_field(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let Some(f) = node.functions.get("fn") else {
        return;
    };
    let grid = Grid::of(ctx, node, [0.5, 0.5]);
    let arrows: Vec<([f64; 2], [f64; 2])> = grid
        .points()
        .into_iter()
        .filter_map(|q| Some((q, sample(f, q)?)))
        .collect();
    let longest = arrows
        .iter()
        .map(|(_, v)| v[0].hypot(v[1]))
        .fold(0.0, f64::max);
    if longest <= 0.0 {
        return;
    }
    let k = match node.prop("scale").and_then(Value::as_number) {
        Some(s) if s.is_finite() => s,
        _ => number(node, "length", 0.85) * grid.step[0].min(grid.step[1]) / longest,
    };
    let grow = node.created.clamp(0.0, 1.0);
    let low = paint(node, "color").unwrap_or(Paint::WHITE);
    let high = paint(node, "colorHigh");
    let half = number(node, "width", 0.03) / 2.0;
    for (q, v) in arrows {
        let a = scene(ctx, node, q);
        let b = scene(ctx, node, [q[0] + v[0] * k * grow, q[1] + v[1] * k * grow]);
        let paint = match high {
            Some(high) => mix(low, high, v[0].hypot(v[1]) / longest),
            None => low,
        };
        if let Some(outline) = arrow(a, b, half) {
            let mut path = Path::polyline(&outline.map(|s| ctx.view.to_px(s)));
            path.0.push(crate::display::PathCmd::Close);
            p.fill(path, paint);
        }
    }
}

/// An arrow from `a` to `b` (scene units) with shaft half-width `half`.
fn arrow(a: [f64; 2], b: [f64; 2], half: f64) -> Option<[[f64; 2]; 7]> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0].hypot(d[1]);
    if len < 1e-6 {
        return None;
    }
    let u = [d[0] / len, d[1] / len];
    let v = [-u[1], u[0]];
    let tip = (0.35 * len).min(0.2);
    let head = (tip * 0.55).max(half * 1.8);
    let half = half.min(head * 0.5);
    let s = [b[0] - u[0] * tip, b[1] - u[1] * tip];
    let at = |p: [f64; 2], k: f64| [p[0] + v[0] * k, p[1] + v[1] * k];
    Some([
        at(a, half),
        at(s, half),
        at(s, head),
        b,
        at(s, -head),
        at(s, -half),
        at(a, -half),
    ])
}

/// A number in [0, 1) from two integers, the same every time: how far
/// along its flow each stream line starts, so they do not move in step.
fn spread(i: usize, j: usize) -> f64 {
    let mut h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 29;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Curves that follow the field from seeds on a grid (shifted a little
/// from cell to cell so they do not line up), each for `length` time units
/// or until it leaves the ranges.
///
/// With `window` below 1, each line shows only that fraction of itself, a
/// piece that slides along it as `phase` goes from 0 to 1 (each line
/// starting at its own point), so tweening `phase` makes the field flow.
/// Lines fade towards their tails (`fade`) and draw on as they are
/// created.
pub fn draw_stream_lines(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let Some(f) = node.functions.get("fn") else {
        return;
    };
    let grid = Grid::of(ctx, node, [1.0, 1.0]);
    let length = number(node, "length", 4.0).clamp(0.0, 1000.0);
    let dt = {
        let dt = number(node, "dt", 0.1);
        if dt > 0.0 { dt } else { 0.1 }
    };
    let steps = ((length / dt).ceil() as usize).clamp(1, 2000);
    let window = number(node, "window", 1.0).clamp(0.0, 1.0);
    let phase = number(node, "phase", 0.0);
    let fade = !matches!(node.prop("fade"), Some(Value::Bool(false)));
    let shown = node.created.clamp(0.0, 1.0);
    let low = paint(node, "color").unwrap_or(Paint::WHITE);
    let high = paint(node, "colorHigh");
    let width = ctx.view.px(number(node, "width", 0.03));
    let (nx, _) = (grid.columns(), grid.rows());

    // The lines, with the speed at each point.
    let mut lines: Vec<(Vec<[f64; 2]>, Vec<f64>, f64)> = Vec::new();
    let mut fastest = 0.0f64;
    for (k, seed) in grid.points().into_iter().enumerate() {
        let (i, j) = (k % nx, k / nx);
        let jitter = [
            (spread(i, j) - 0.5) * 0.5 * grid.step[0],
            (spread(j + 7919, i) - 0.5) * 0.5 * grid.step[1],
        ];
        let start = [seed[0] + jitter[0], seed[1] + jitter[1]];
        let solution = crate::ode::Solution::new(f.clone(), start.to_vec(), 0.0, dt);
        let mut points = Vec::new();
        let mut speeds = Vec::new();
        for state in solution.until(steps as f64 * dt) {
            let q = [state[0], state[1]];
            if !grid.contains(q) {
                break;
            }
            let Some(v) = sample(f, q) else {
                break;
            };
            let speed = v[0].hypot(v[1]);
            fastest = fastest.max(speed);
            points.push(q);
            speeds.push(speed);
        }
        if points.len() > 1 {
            lines.push((points, speeds, spread(j, i + 104_729)));
        }
    }

    for (points, speeds, offset) in lines {
        let n = points.len() - 1;
        // The part showing, as a range of the line's length (0 to 1).
        let (from, to) = if window >= 1.0 {
            (0.0, shown)
        } else {
            let s = (phase + offset).rem_euclid(1.0) * (1.0 + window) - window;
            (s.max(0.0), (s + window).min(shown))
        };
        if to <= from {
            continue;
        }
        let pieces = if fade { 6 } else { 1 };
        for piece in 0..pieces {
            let a = from + (to - from) * piece as f64 / pieces as f64;
            let b = from + (to - from) * (piece + 1) as f64 / pieces as f64;
            let (ia, ib) = (a * n as f64, b * n as f64);
            let mut path = Path::default();
            let at = |s: f64| {
                let k = (s.floor() as usize).min(n - 1);
                let t = s - k as f64;
                let (p, q) = (points[k], points[k + 1]);
                [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
            };
            path.move_to(ctx.view.to_px(scene(ctx, node, at(ia))));
            let (first, last) = (ia.floor() as usize + 1, (ib.ceil() as usize).min(n));
            for (k, &point) in points.iter().enumerate().take(last + 1).skip(first) {
                let q = if (k as f64) < ib { point } else { at(ib) };
                path.line_to(ctx.view.to_px(scene(ctx, node, q)));
            }
            let mid = ((ia + ib) / 2.0).round() as usize;
            let mut colour = match high {
                Some(high) if fastest > 0.0 => mix(low, high, speeds[mid.min(n)] / fastest),
                _ => low,
            };
            if fade {
                // Flat ends, so neighbouring pieces do not overlap in
                // brighter dots.
                colour = colour.fade((piece + 1) as f64 / pieces as f64);
                p.stroke_with(
                    path,
                    colour,
                    width,
                    crate::display::LineCap::Butt,
                    crate::display::LineJoin::Round,
                );
            } else {
                p.stroke(path, colour, width);
            }
        }
    }
}
