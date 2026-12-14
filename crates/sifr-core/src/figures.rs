//! Geometry and glyph layout for the built-in node types.
//!
//! Each geometry function builds a [`Shape`] in scene units, maps it to
//! frame pixels and attaches its style. The generic drawing (including
//! drawing on during a create clip) and the shape morph in [`crate::draw`]
//! work from that, so a new shape type only needs a geometry function.

use crate::display::{LineCap, LineJoin, Paint};
use crate::document::Value;
use crate::draw::{AxesMap, DrawContext};
use crate::scene::NodeState;
use crate::shape::{Point, Shape, Stroke, Style, SubPath};
use crate::typeset::{self, Formula};

/// A node's outline in frame pixels, with its style.
pub type GeometryFn = fn(&DrawContext<'_>, &NodeState) -> Option<Shape>;

/// A glyph node's laid-out text (em units, baseline at y = 0).
/// A glyph-family type's layout, from its props and the files the host
/// handed over (font files).
pub type LayoutFn = fn(&NodeState, &crate::assets::Assets) -> Option<Formula>;

fn vec2(v: &Value) -> Option<Point> {
    match v.as_vector()? {
        [x, y] => Some([*x, *y]),
        _ => None,
    }
}

fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Text(s) => Some(s),
        _ => None,
    }
}

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .unwrap_or(fallback)
}

/// A colour prop, or `None` if unset, invalid or fully transparent.
fn paint(node: &NodeState, name: &str) -> Option<Paint> {
    node.prop(name)
        .and_then(text)
        .and_then(Paint::parse)
        .filter(|p| p.alpha() > 0.0)
}

fn stroke(ctx: &DrawContext<'_>, node: &NodeState, cap: LineCap, join: LineJoin) -> Option<Stroke> {
    Some(Stroke {
        paint: paint(node, "color")?,
        width: ctx.view.px(number(node, "width", 0.04)),
        cap,
        join,
    })
}

/// Scene-unit subpaths to a frame-pixel shape.
fn finish(ctx: &DrawContext<'_>, paths: Vec<SubPath>, style: Style) -> Option<Shape> {
    if paths.is_empty() {
        return None;
    }
    Some(Shape::with_style(paths, style).map(|p| ctx.view.to_px(p)))
}

/// A point prop in scene units (through the node's axes, if it has some).
fn point(ctx: &DrawContext<'_>, node: &NodeState, name: &str) -> Option<Point> {
    let p = node.prop(name).and_then(vec2)?;
    Some(match ctx.axes_of(node) {
        Some(axes) => axes.to_scene(p),
        None => p,
    })
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn mul(a: Point, k: f64) -> Point {
    [a[0] * k, a[1] * k]
}

// ------------------------------------------------------------ glyph types

pub fn math_layout(node: &NodeState) -> Option<Formula> {
    typeset::typeset(node.prop("src").and_then(text)?).ok()
}

/// A table: `rows` of TeX cells (`&` between cells, `\\` between rows).
pub fn table_layout(node: &NodeState) -> Option<Formula> {
    typeset::table(
        node.prop("rows").and_then(text)?,
        node.prop("align").and_then(text).unwrap_or("c"),
        node.prop("lines").and_then(text).unwrap_or("header"),
    )
    .ok()
}

pub fn text_layout(node: &NodeState, assets: &crate::assets::Assets) -> Option<Formula> {
    let get = |n: &str| node.prop(n).cloned();
    crate::text::layout(
        node.prop("src").and_then(text)?,
        &crate::text::options(&get, false, Some(assets)),
    )
    .ok()
}

/// A list: `items`, one per line, marked by `bullet`.
pub fn list_layout(node: &NodeState, assets: &crate::assets::Assets) -> Option<Formula> {
    let get = |n: &str| node.prop(n).cloned();
    crate::text::list(
        node.prop("items").and_then(text)?,
        &crate::text::options(&get, true, Some(assets)),
        node.prop("bullet")
            .and_then(text)
            .and_then(crate::text::Bullet::parse)
            .unwrap_or(crate::text::Bullet::Dot),
        number(node, "indent", 1.5),
        number(node, "gap", 0.3),
    )
    .ok()
}

/// A readout: `prefix`, the value with `decimals` digits, `suffix`.
pub fn readout_layout(node: &NodeState) -> Option<Formula> {
    let decimals = number(node, "decimals", 2.0).round().clamp(0.0, 10.0) as usize;
    let mut value = format!("{:.*}", decimals, number(node, "value", 0.0));
    // No "-0.00".
    if value.starts_with('-') && value[1..].chars().all(|c| c == '0' || c == '.') {
        value.remove(0);
    }
    let prefix = node.prop("prefix").and_then(text).unwrap_or("");
    let suffix = node.prop("suffix").and_then(text).unwrap_or("");
    typeset::typeset(&format!("{prefix}{{{value}}}{suffix}")).ok()
}

/// A number line: the line, a tick at every multiple of `step`, and open
/// arrowheads at the ends when `tips` says so. Numbers are drawn by
/// [`crate::draw::draw_number_line`].
pub fn number_line(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let axes = AxesMap::of(node)?;
    let [lo, hi] = node.prop("range").and_then(vec2)?;
    let (a, b) = (axes.to_scene([lo, 0.0]), axes.to_scene([hi, 0.0]));
    let mut paths = vec![SubPath::polyline(&[a, b], false)];
    let tick = number(node, "tickSize", 0.2) / 2.0;
    for x in crate::draw::ticks(lo.min(hi), lo.max(hi), number(node, "step", 1.0)) {
        let c = axes.to_scene([x, 0.0]);
        paths.push(SubPath::polyline(
            &[[c[0], c[1] - tick], [c[0], c[1] + tick]],
            false,
        ));
    }
    let tips = node.prop("tips").and_then(text).unwrap_or("none");
    let (len, half) = (0.22, 0.12);
    let mut head = |tip: Point, dir: f64| {
        paths.push(SubPath::polyline(
            &[
                [tip[0] - dir * len, tip[1] + half],
                tip,
                [tip[0] - dir * len, tip[1] - half],
            ],
            false,
        ));
    };
    if tips == "end" || tips == "both" {
        head(if hi >= lo { b } else { a }, 1.0);
    }
    if tips == "both" {
        head(if hi >= lo { a } else { b }, -1.0);
    }
    finish(
        ctx,
        paths,
        Style {
            fill: None,
            stroke: stroke(ctx, node, LineCap::Round, LineJoin::Round),
        },
    )
}

// ------------------------------------------------------------ plot & dot

pub fn plot(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let axes = ctx.axes_of(node)?;
    let f = node.functions.get("fn")?;
    let [d0, d1] = node.prop("domain").and_then(vec2).unwrap_or(axes.x);
    let samples = number(node, "samples", 240.0).clamp(2.0, 10_000.0) as usize;
    // Samples that fail, or land far outside the y range (poles of 1/x),
    // break the line instead of failing the frame.
    let [ylo, yhi] = [axes.y[0].min(axes.y[1]), axes.y[0].max(axes.y[1])];
    let margin = (yhi - ylo).max(1e-9);
    let mut runs: Vec<Vec<Point>> = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    // On a log x axis the samples are spread evenly in log x.
    let log_x = axes.log[0] && d0 > 0.0 && d1 > 0.0;
    let in_range = |y: f64| {
        if axes.log[1] {
            // Within a span of decades either side, as on a linear axis.
            y > 0.0
                && (y.log10() - ylo.log10())
                    .abs()
                    .min((y.log10() - yhi.log10()).abs())
                    <= (yhi / ylo).log10().max(1.0)
                || (y >= ylo && y <= yhi)
        } else {
            y >= ylo - margin && y <= yhi + margin
        }
    };
    for i in 0..=samples {
        let x = if log_x {
            10f64.powf(d0.log10() + (d1.log10() - d0.log10()) * i as f64 / samples as f64)
        } else {
            d0 + (d1 - d0) * i as f64 / samples as f64
        };
        let point = f
            .call(&[x])
            .ok()
            .filter(|y| in_range(*y))
            .map(|y| axes.to_scene([x, y]))
            .filter(|p| p.iter().all(|c| c.is_finite()));
        match point {
            Some(p) => current.push(p),
            _ => {
                if current.len() > 1 {
                    runs.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        runs.push(current);
    }
    let paths = runs.iter().map(|r| SubPath::polyline(r, false)).collect();
    finish(
        ctx,
        paths,
        Style {
            fill: None,
            stroke: Some(Stroke {
                paint: paint(node, "color")?,
                width: ctx.view.px(number(node, "width", 0.06)),
                cap: LineCap::Round,
                join: LineJoin::Round,
            }),
        },
    )
}

/// A line through points that breaks where a sample failed (`None`).
fn runs(points: impl IntoIterator<Item = Option<Point>>) -> Vec<SubPath> {
    let mut out = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    for p in points {
        match p {
            Some(p) => current.push(p),
            None => {
                if current.len() > 1 {
                    out.push(SubPath::polyline(&current, false));
                }
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        out.push(SubPath::polyline(&current, false));
    }
    out
}

/// A plain line style: the node's colour and width, round ends.
fn line_style(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Style> {
    Some(Style {
        fill: None,
        stroke: Some(Stroke {
            paint: paint(node, "color")?,
            width: ctx.view.px(number(node, "width", 0.06)),
            cap: LineCap::Round,
            join: LineJoin::Round,
        }),
    })
}

/// Samples along a domain: `n` segments from `d[0]` to `d[1]`.
fn samples(node: &NodeState, fallback: f64) -> usize {
    let n = number(node, "samples", fallback);
    if n.is_finite() {
        n.round().clamp(2.0, 10_000.0) as usize
    } else {
        fallback as usize
    }
}

/// A point in the node's own coordinates (its axes', if any) to the scene,
/// after `pos`; `None` if it is not finite.
fn placed(ctx: &DrawContext<'_>, node: &NodeState, p: Point) -> Option<Point> {
    let [ox, oy] = node.prop("pos").and_then(vec2).unwrap_or([0.0, 0.0]);
    let q = [p[0] + ox, p[1] + oy];
    if !q.iter().all(|c| c.is_finite()) {
        return None;
    }
    Some(match ctx.axes_of(node) {
        Some(axes) => axes.to_scene(q),
        None => q,
    })
}

/// fn(t) -> [x, y] over the domain, breaking where a sample fails.
pub fn curve(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let f = node.functions.get("fn")?;
    let [t0, t1] = node
        .prop("domain")
        .and_then(vec2)
        .unwrap_or([0.0, std::f64::consts::TAU]);
    let n = samples(node, 240.0);
    let points = (0..=n).map(|i| {
        let t = t0 + (t1 - t0) * i as f64 / n as f64;
        match f.call_vec(&[t]).ok()?.as_slice() {
            [x, y] => placed(ctx, node, [*x, *y]),
            _ => None,
        }
    });
    finish(ctx, runs(points), line_style(ctx, node)?)
}

/// The solution of an `ode` node over its domain, on its time steps; it
/// ends where the solution stops.
pub fn ode(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let points = crate::ode::drawn_states(node)
        .into_iter()
        .map(|s| match s.as_slice() {
            [x, y] => placed(ctx, node, [*x, *y]),
            _ => None,
        });
    finish(ctx, runs(points), line_style(ctx, node)?)
}

/// r = fn(theta) around pos, breaking where a sample fails.
pub fn polar(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let f = node.functions.get("fn")?;
    let [t0, t1] = node
        .prop("domain")
        .and_then(vec2)
        .unwrap_or([0.0, std::f64::consts::TAU]);
    let n = samples(node, 360.0);
    let points = (0..=n).map(|i| {
        let theta = t0 + (t1 - t0) * i as f64 / n as f64;
        let r = f.call(&[theta]).ok()?;
        placed(ctx, node, [r * theta.cos(), r * theta.sin()])
    });
    finish(ctx, runs(points), line_style(ctx, node)?)
}

/// The most grid cells along each axis of an implicit curve.
pub const MAX_IMPLICIT: f64 = 120.0;

/// Where fn(x, y) = 0, by marching squares on a grid over the ranges.
///
/// Deterministic: grid values are signed with zero counted as positive,
/// crossings sit on cell edges named by integers, and segments are chained
/// in grid order (open chains first, from their ends, then loops), never by
/// comparing floats.
pub fn implicit(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let axes = ctx.axes_of(node)?;
    let f = node.functions.get("fn")?;
    let [x0, x1] = node.prop("xRange").and_then(vec2).unwrap_or(axes.x);
    let [y0, y1] = node.prop("yRange").and_then(vec2).unwrap_or(axes.y);
    let n = {
        let r = number(node, "resolution", 60.0);
        if r.is_finite() {
            r.round().clamp(2.0, MAX_IMPLICIT) as usize
        } else {
            60
        }
    };
    let xs: Vec<f64> = (0..=n)
        .map(|i| x0 + (x1 - x0) * i as f64 / n as f64)
        .collect();
    let ys: Vec<f64> = (0..=n)
        .map(|j| y0 + (y1 - y0) * j as f64 / n as f64)
        .collect();
    // Values at the grid points, row by row; None where fn fails.
    let at = |i: usize, j: usize| j * (n + 1) + i;
    let values: Vec<Option<f64>> = (0..=n)
        .flat_map(|j| (0..=n).map(move |i| (i, j)))
        .map(|(i, j)| f.call(&[xs[i], ys[j]]).ok().filter(|v| v.is_finite()))
        .collect();
    // Edges: horizontal (i, j)-(i+1, j) is 2 * at(i, j), vertical
    // (i, j)-(i, j+1) is 2 * at(i, j) + 1.
    let h = |i: usize, j: usize| 2 * at(i, j);
    let v = |i: usize, j: usize| 2 * at(i, j) + 1;
    let crossing = |a: (usize, usize), b: (usize, usize)| -> Option<Point> {
        let (va, vb) = (values[at(a.0, a.1)]?, values[at(b.0, b.1)]?);
        let t = if va == vb {
            0.5
        } else {
            (va / (va - vb)).clamp(0.0, 1.0)
        };
        let p = [
            xs[a.0] + (xs[b.0] - xs[a.0]) * t,
            ys[a.1] + (ys[b.1] - ys[a.1]) * t,
        ];
        Some(axes.to_scene(p))
    };
    let mut segments: Vec<[usize; 2]> = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let Some(vals) = corners
                .iter()
                .map(|&(a, b)| values[at(a, b)])
                .collect::<Option<Vec<f64>>>()
            else {
                continue;
            };
            let case = vals
                .iter()
                .enumerate()
                .fold(0u8, |c, (k, val)| c | (u8::from(*val >= 0.0) << k));
            // Edges: bottom, right, top, left.
            let (bottom, right, top, left) = (h(i, j), v(i + 1, j), h(i, j + 1), v(i, j));
            let centre = vals.iter().sum::<f64>() / 4.0 >= 0.0;
            let pairs: &[[usize; 2]] = match case {
                0 | 15 => &[],
                1 | 14 => &[[left, bottom]],
                2 | 13 => &[[bottom, right]],
                3 | 12 => &[[left, right]],
                4 | 11 => &[[right, top]],
                6 | 9 => &[[bottom, top]],
                7 | 8 => &[[left, top]],
                // Saddles: the centre's sign picks how they connect.
                5 => {
                    if centre {
                        &[[left, top], [bottom, right]]
                    } else {
                        &[[left, bottom], [right, top]]
                    }
                }
                10 => {
                    if centre {
                        &[[left, bottom], [right, top]]
                    } else {
                        &[[left, top], [bottom, right]]
                    }
                }
                _ => &[],
            };
            segments.extend_from_slice(pairs);
        }
    }
    if segments.is_empty() {
        return None;
    }
    // Where each edge's crossing is.
    let point_of = |edge: usize| -> Option<Point> {
        let cell = edge / 2;
        let (i, j) = (cell % (n + 1), cell / (n + 1));
        if edge.is_multiple_of(2) {
            crossing((i, j), (i + 1, j))
        } else {
            crossing((i, j), (i, j + 1))
        }
    };
    // Each edge joins at most two segments.
    let mut by_edge: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (k, s) in segments.iter().enumerate() {
        for &e in s {
            by_edge.entry(e).or_default().push(k);
        }
    }
    let mut used = vec![false; segments.len()];
    let walk = |start: usize, from_edge: usize, used: &mut Vec<bool>| -> Vec<usize> {
        let mut chain = vec![from_edge];
        let mut seg = start;
        let mut edge = from_edge;
        loop {
            used[seg] = true;
            let [a, b] = segments[seg];
            edge = if a == edge { b } else { a };
            chain.push(edge);
            let next = by_edge[&edge].iter().copied().find(|&k| !used[k]);
            match next {
                Some(k) => seg = k,
                None => break,
            }
        }
        chain
    };
    let mut chains = Vec::new();
    // Open chains from their loose ends, then the closed loops.
    for (&edge, segs) in &by_edge {
        if segs.len() == 1 && !used[segs[0]] {
            chains.push(walk(segs[0], edge, &mut used));
        }
    }
    for k in 0..segments.len() {
        if !used[k] {
            chains.push(walk(k, segments[k][0], &mut used));
        }
    }
    let paths: Vec<SubPath> = chains
        .into_iter()
        .filter_map(|chain| {
            let closed = chain.len() > 2 && chain.first() == chain.last();
            let mut pts: Vec<Point> = chain.iter().filter_map(|&e| point_of(e)).collect();
            if closed {
                pts.pop();
            }
            (pts.len() > 1).then(|| SubPath::polyline(&pts, closed))
        })
        .collect();
    finish(ctx, paths, line_style(ctx, node)?)
}

pub fn dot(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 0.1);
    finish(
        ctx,
        vec![SubPath::ellipse(c, [r, r])],
        Style {
            fill: paint(node, "color"),
            stroke: None,
        },
    )
}

// ------------------------------------------------------- lines & arrows

/// The most a line or arrow can bow, in degrees either way: near a full
/// turn the circle through its ends grows without bound.
pub const MAX_ARC: f64 = 340.0;

/// The circular arc a line or arrow with an `arc` of `degrees` runs along
/// from `a` to `b`: it turns that much on the way, counter-clockwise when
/// positive (so a left-to-right line bows downwards, to its right, as the
/// `arc` type's positive sweep runs). `None` when straight.
#[derive(Debug, Clone, Copy)]
struct Bow {
    centre: Point,
    radius: f64,
    /// The angle of `a` about the centre, radians.
    from: f64,
    /// Radians, counter-clockwise positive.
    sweep: f64,
}

impl Bow {
    fn new(a: Point, b: Point, degrees: f64) -> Option<Bow> {
        let sweep = degrees.clamp(-MAX_ARC, MAX_ARC).to_radians();
        let d = sub(b, a);
        let chord = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if !sweep.is_finite() || sweep.abs() < 1e-6 || chord < 1e-9 {
            return None;
        }
        let left = [-d[1] / chord, d[0] / chord];
        let mid = mul(add(a, b), 0.5);
        // The centre is on the chord's left for a counter-clockwise turn of
        // less than half a circle, and crosses over past it.
        let centre = add(mid, mul(left, chord / 2.0 / (sweep / 2.0).tan()));
        Some(Bow {
            centre,
            radius: chord / 2.0 / (sweep / 2.0).sin().abs(),
            from: (a[1] - centre[1]).atan2(a[0] - centre[0]),
            sweep,
        })
    }

    fn length(&self) -> f64 {
        self.radius * self.sweep.abs()
    }

    /// The angle about the centre `s` scene units along from `a`.
    fn angle(&self, s: f64) -> f64 {
        self.from + self.sweep * s / self.length()
    }

    /// The point `s` along, and the unit normal on the left of travel.
    fn at(&self, s: f64) -> (Point, Point) {
        let t = self.angle(s);
        let radial = [t.cos(), t.sin()];
        // Turning left (counter-clockwise), the left is towards the centre.
        let left = mul(radial, -self.sweep.signum());
        (add(self.centre, mul(radial, self.radius)), left)
    }

    /// The arc `off` to the left of the middle line, from `s0` to `s1`
    /// along it (backwards when `s1 < s0`).
    fn side(&self, off: f64, s0: f64, s1: f64) -> SubPath {
        let r = self.radius - self.sweep.signum() * off;
        let (t0, t1) = (self.angle(s0), self.angle(s1));
        SubPath::arc(self.centre, [r, r], t0, t1 - t0)
    }
}

/// The middle of a line-like node bowed by `degrees` (its `arc`): where
/// labels attached to it sit. The chord's middle when straight.
pub fn arc_middle(a: Point, b: Point, degrees: f64) -> Point {
    match Bow::new(a, b, degrees) {
        Some(bow) => bow.at(bow.length() / 2.0).0,
        None => mul(add(a, b), 0.5),
    }
}

pub fn line(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let (a, b) = (point(ctx, node, "from")?, point(ctx, node, "to")?);
    let path = match Bow::new(a, b, number(node, "arc", 0.0)) {
        Some(bow) => SubPath::arc(bow.centre, [bow.radius; 2], bow.from, bow.sweep),
        None => SubPath::polyline(&[a, b], false),
    };
    finish(
        ctx,
        vec![path],
        Style {
            fill: None,
            stroke: stroke(ctx, node, LineCap::Round, LineJoin::Round),
        },
    )
}

/// The shape of an arrowhead (`head`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Head {
    /// A filled triangle.
    Triangle,
    /// A triangle swept back into a notch where the shaft enters.
    Stealth,
    /// A chevron of two strokes as wide as the shaft.
    Open,
    /// A disc whose front touches the end.
    Circle,
    /// A square whose front edge is at the end.
    Square,
    /// A bar across the end, as thick as the shaft.
    Bar,
}

/// A point of a head in its own frame: `[back, side]`, `back` scene units
/// behind the tip along the head's axis and `side` to the left of it.
type Local = [f64; 2];

impl Head {
    fn of(node: &NodeState) -> Head {
        match node.prop("head").and_then(text).unwrap_or("triangle") {
            "stealth" => Head::Stealth,
            "open" => Head::Open,
            "circle" => Head::Circle,
            "square" => Head::Square,
            "bar" => Head::Bar,
            _ => Head::Triangle,
        }
    }

    /// The open head's corners for a head `tip` long and `head` wide on
    /// each side, its strokes `half` either side of their middle line:
    /// `(inner apex, inner wing end, outer wing end, where the shaft's left
    /// edge meets the inner side)`. Shifted so the outer apex is at the tip.
    fn chevron(tip: f64, head: f64, half: f64) -> (Local, Local, Local, Local) {
        let len = (tip * tip + head * head).sqrt();
        // The outer apex sits `shift` in front of the middle lines' apex.
        let shift = half * len / head;
        let (nx, ny) = (head * half / len, tip * half / len);
        (
            [2.0 * shift, 0.0],
            [tip + nx + shift, head - ny],
            [tip - nx + shift, head + ny],
            [half * (len + tip) / head + shift, half],
        )
    }

    /// How far behind the tip the shaft's middle line ends.
    fn inset(self, tip: f64, head: f64, half: f64) -> f64 {
        match self {
            Head::Triangle => tip,
            Head::Stealth => 0.65 * tip,
            Head::Open => Head::chevron(tip, head, half).3[0],
            Head::Circle => head + (head * head - half * half).max(0.0).sqrt(),
            Head::Square => 2.0 * head,
            Head::Bar => 2.0 * half,
        }
    }

    /// The head as part of the arrow's outline: from where the shaft's left
    /// edge meets it, round the front, to its right edge. `None` for the
    /// circle, which is an arc (see [`Head::disc`]).
    fn outline(self, tip: f64, head: f64, half: f64) -> Option<Vec<Local>> {
        let inset = self.inset(tip, head, half);
        let mirror = |p: Local| [p[0], -p[1]];
        Some(match self {
            Head::Triangle | Head::Stealth => vec![
                [inset, half],
                [tip, head],
                [0.0, 0.0],
                [tip, -head],
                [inset, -half],
            ],
            Head::Open => {
                let (_, inner, outer, meet) = Head::chevron(tip, head, half);
                vec![
                    meet,
                    inner,
                    outer,
                    [0.0, 0.0],
                    mirror(outer),
                    mirror(inner),
                    mirror(meet),
                ]
            }
            Head::Square | Head::Bar => vec![
                [inset, half],
                [inset, head],
                [0.0, head],
                [0.0, -head],
                [inset, -head],
                [inset, -half],
            ],
            Head::Circle => return None,
        })
    }

    /// The head alone, closed, beside a dashed shaft.
    fn alone(self, tip: f64, head: f64, half: f64) -> Option<Vec<Local>> {
        Some(match self {
            Head::Triangle => vec![[tip, head], [0.0, 0.0], [tip, -head]],
            Head::Stealth => vec![
                [tip, head],
                [0.0, 0.0],
                [tip, -head],
                [self.inset(tip, head, half), 0.0],
            ],
            Head::Open => {
                let (apex, inner, outer, _) = Head::chevron(tip, head, half);
                vec![
                    apex,
                    inner,
                    outer,
                    [0.0, 0.0],
                    [outer[0], -outer[1]],
                    [inner[0], -inner[1]],
                ]
            }
            Head::Square => vec![
                [2.0 * head, head],
                [0.0, head],
                [0.0, -head],
                [2.0 * head, -head],
            ],
            Head::Bar => vec![
                [2.0 * half, head],
                [0.0, head],
                [0.0, -head],
                [2.0 * half, -head],
            ],
            Head::Circle => return None,
        })
    }
}

/// Where an arrowhead sits: its tip, its axis (pointing out of the arrow)
/// and how its own lengths map onto the arrow.
#[derive(Debug, Clone, Copy)]
struct HeadFrame {
    tip: Point,
    /// Unit, from the shaft towards the tip.
    out: Point,
    /// Unit, to the left of `out`.
    left: Point,
    /// Lengths along the axis are scaled by this (1 when straight), so the
    /// shaft meets the head on a bowed arrow's curve.
    along: f64,
}

impl HeadFrame {
    fn place(&self, p: Local) -> Point {
        add(
            sub(self.tip, mul(self.out, p[0] * self.along)),
            mul(self.left, p[1]),
        )
    }
}

/// A head's frame at one end of an arrow whose tip there is `tip`, the
/// shaft meeting it `inset` behind the tip, `s` along the middle line.
/// Straight (no `bow`), the head points along `dir`. `outward` is 1 at the
/// arrow's end and -1 at its start, where the head points back.
fn head_frame(
    tip: Point,
    dir: Point,
    bow: Option<&Bow>,
    s: f64,
    inset: f64,
    outward: f64,
) -> HeadFrame {
    let left_of = |o: Point| [-o[1], o[0]];
    let straight = HeadFrame {
        tip,
        out: dir,
        left: left_of(dir),
        along: 1.0,
    };
    let Some(bow) = bow else {
        return straight;
    };
    let (base, normal) = bow.at(s);
    let to_tip = sub(tip, base);
    let chord = (to_tip[0] * to_tip[0] + to_tip[1] * to_tip[1]).sqrt();
    if inset < 1e-9 || chord < 1e-12 {
        // No length to aim along: the curve's own direction there, pointing
        // out of the arrow.
        let travel = [normal[1], -normal[0]];
        let out = mul(travel, outward);
        return HeadFrame {
            tip,
            out,
            left: left_of(out),
            along: 1.0,
        };
    }
    let out = mul(to_tip, 1.0 / chord);
    HeadFrame {
        tip,
        out,
        left: left_of(out),
        along: chord / inset,
    }
}

/// An arrowhead as part of the arrow's outline, from the shaft's left edge
/// round to its right (left and right as seen looking out of the arrow).
fn head_path(head: Head, frame: &HeadFrame, tip: f64, width: f64, half: f64) -> SubPath {
    match head.outline(tip, width, half) {
        Some(points) => {
            let pts: Vec<Point> = points.into_iter().map(|p| frame.place(p)).collect();
            SubPath::polyline(&pts, false)
        }
        None => {
            // A disc whose front touches the tip, open where the shaft
            // enters. The head's own frame is a mirror image, so its turn
            // round the front is clockwise on the page.
            let inset = head.inset(tip, width, half);
            let centre = frame.place([width, 0.0]);
            let start = frame.place([inset, half]);
            let from = (start[1] - centre[1]).atan2(start[0] - centre[0]);
            let gap = 2.0 * (half / width).clamp(-1.0, 1.0).asin();
            SubPath::arc(centre, [width, width], from, -(std::f64::consts::TAU - gap))
        }
    }
}

/// Unit vector from `a` to `b` and the distance.
fn direction(a: Point, b: Point) -> Option<(Point, f64)> {
    let d = sub(b, a);
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    (len >= 1e-9).then(|| (mul(d, 1.0 / len), len))
}

/// One filled outline: shaft and heads together, so arrows morph cleanly.
/// With an `arc` the shaft bows along a circle and each head points along
/// the curve where it meets the shaft.
pub fn arrow(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let (a, b) = (point(ctx, node, "from")?, point(ctx, node, "to")?);
    let (u, chord) = direction(a, b)?;
    let v = [-u[1], u[0]];
    let bow = Bow::new(a, b, number(node, "arc", 0.0));
    let len = bow.map_or(chord, |w| w.length());
    let tips = node.prop("tips").and_then(text).unwrap_or("end");
    let (at_start, at_end) = (
        tips == "start" || tips == "both",
        tips == "end" || tips == "both",
    );
    let heads = f64::from(u8::from(at_start) + u8::from(at_end)).max(1.0);
    let tip = node
        .prop("tip")
        .and_then(Value::as_number)
        .unwrap_or_else(|| (0.25 * len).min(0.35))
        .min(0.9 * len / heads);
    let half = number(node, "width", 0.05) / 2.0;
    let shape = Head::of(node);
    let head = (tip * 0.5).max(half * 1.6);
    // A chevron's strokes need room inside it for the shaft.
    let head = if shape == Head::Open {
        head.max(2.0 * half.abs())
    } else {
        head
    };
    let inset = shape.inset(tip, head, half);
    let (in0, in1) = (
        if at_start { inset } else { 0.0 },
        if at_end { inset } else { 0.0 },
    );
    // Where the shaft's middle line starts and ends, along it.
    let (sa, sb) = if in0 + in1 <= len {
        (in0, len - in1)
    } else {
        let m = len * in0 / (in0 + in1);
        (m, m)
    };
    let start = head_frame(a, mul(u, -1.0), bow.as_ref(), sa, in0, -1.0);
    let end = head_frame(b, u, bow.as_ref(), sb, in1, 1.0);
    let style = Style {
        fill: paint(node, "color"),
        stroke: None,
    };
    let dash = node.prop("dash").and_then(text).unwrap_or("solid");
    // Each end: the head from the shaft's left edge (looking out) to its
    // right, or just the shaft's end.
    let end_of = |frame: &HeadFrame, has_head: bool| {
        if has_head {
            head_path(shape, frame, tip, head, half)
        } else {
            SubPath::polyline(
                &[frame.place([0.0, half]), frame.place([0.0, -half])],
                false,
            )
        }
    };
    if dash == "solid" {
        // Round from the end's head, back along the shaft's right side, the
        // start's head, and forward along its left side.
        let mut outline = end_of(&end, at_end);
        if let Some(bow) = &bow {
            outline.append(&bow.side(-half, sb, sa));
        }
        outline.append(&end_of(&start, at_start));
        if let Some(bow) = &bow {
            outline.append(&bow.side(half, sa, sb));
        }
        return finish(ctx, vec![outline.closed()], style);
    }
    // Dashed or dotted: solid heads, and the shaft as filled dashes or dots
    // (an arrow is a filled outline, not a stroke).
    let mut paths = Vec::new();
    for (frame, has) in [(&end, at_end), (&start, at_start)] {
        if !has {
            continue;
        }
        match shape.alone(tip, head, half) {
            Some(points) => {
                let pts: Vec<Point> = points.into_iter().map(|p| frame.place(p)).collect();
                paths.push(SubPath::polyline(&pts, true));
            }
            None => paths.push(SubPath::ellipse(frame.place([head, 0.0]), [head, head])),
        }
    }
    let w = 2.0 * half;
    let length = sb - sa;
    // Where the shaft's middle line starts (straight, `s` along it is
    // `s0 + s u`).
    let s0 = start.place([in0, 0.0]);
    if dash == "dotted" {
        let gap = (2.5 * w).max(0.08);
        let mut s = half;
        while s <= length - half + 1e-9 {
            let c = match &bow {
                Some(bow) => bow.at(sa + s).0,
                None => add(s0, mul(u, s)),
            };
            paths.push(SubPath::ellipse(c, [half, half]));
            s += gap;
        }
    } else {
        let on = (3.0 * w).max(0.15);
        let mut s = 0.0;
        while s < length {
            let e = (s + on).min(length);
            match &bow {
                Some(bow) => {
                    let mut dash = bow.side(half, sa + s, sa + e);
                    dash.append(&bow.side(-half, sa + e, sa + s));
                    paths.push(dash.closed());
                }
                None => {
                    let (p, q) = (add(s0, mul(u, s)), add(s0, mul(u, e)));
                    paths.push(SubPath::polyline(
                        &[
                            add(p, mul(v, half)),
                            add(q, mul(v, half)),
                            sub(q, mul(v, half)),
                            sub(p, mul(v, half)),
                        ],
                        true,
                    ));
                }
            }
            s += on * 1.6;
        }
    }
    finish(ctx, paths, style)
}

/// A curly brace from `from` to `to`, bulging to the right of that
/// direction (below a left-to-right segment).
/// The ends of a brace with a `target`: along the chosen `side` of where the
/// target (or a part of it) is drawn, `gap` away, ordered so the brace bulges
/// away from it. `None` for a node without a target.
pub(crate) fn sided_ends(ctx: &DrawContext<'_>, node: &NodeState) -> Option<(Point, Point)> {
    let target = node.prop("target").and_then(text)?;
    let part = node.prop("part").and_then(text);
    let [x0, y0, x1, y1] = crate::draw::drawn_bounds(ctx, target, part)?;
    let back = ctx.frame(node).inverse();
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| back.apply(ctx.view.from_px(p)));
    let lo = corners
        .iter()
        .fold([f64::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = corners.iter().fold([f64::NEG_INFINITY; 2], |a, p| {
        [a[0].max(p[0]), a[1].max(p[1])]
    });
    let g = number(node, "gap", 0.1).max(0.0);
    // A brace bulges to the right of its direction.
    Some(match node.prop("side").and_then(text) {
        Some("above") => ([hi[0], hi[1] + g], [lo[0], hi[1] + g]),
        Some("left") => ([lo[0] - g, hi[1]], [lo[0] - g, lo[1]]),
        Some("right") => ([hi[0] + g, lo[1]], [hi[0] + g, hi[1]]),
        _ => ([lo[0], lo[1] - g], [hi[0], lo[1] - g]),
    })
}

pub fn brace(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let (a, b) = match sided_ends(ctx, node) {
        Some(ends) => ends,
        None => (point(ctx, node, "from")?, point(ctx, node, "to")?),
    };
    let dv = sub(b, a);
    let len = (dv[0] * dv[0] + dv[1] * dv[1]).sqrt();
    if len < 1e-9 {
        return None;
    }
    let d = number(node, "depth", 0.25).min(len / 4.0).max(0.0);
    let u = mul(dv, 1.0 / len);
    let v = [u[1], -u[0]]; // the bulge side
    let at = |x: f64, y: f64| add(a, add(mul(u, x), mul(v, y)));
    let h = len / 2.0;
    let path = SubPath {
        start: at(0.0, 0.0),
        curves: vec![
            [at(0.0, d * 0.5), at(d * 0.2, d * 0.5), at(d, d * 0.5)],
            [
                at(d + (h - 2.0 * d) / 3.0, d * 0.5),
                at(h - d - (h - 2.0 * d) / 3.0, d * 0.5),
                at(h - d, d * 0.5),
            ],
            [at(h - d * 0.3, d * 0.5), at(h, d * 0.6), at(h, d)],
            [at(h, d * 0.6), at(h + d * 0.3, d * 0.5), at(h + d, d * 0.5)],
            [
                at(h + d + (h - 2.0 * d) / 3.0, d * 0.5),
                at(len - d - (h - 2.0 * d) / 3.0, d * 0.5),
                at(len - d, d * 0.5),
            ],
            [at(len - d * 0.2, d * 0.5), at(len, d * 0.5), at(len, 0.0)],
        ],
        closed: false,
    };
    finish(
        ctx,
        vec![path],
        Style {
            fill: None,
            stroke: stroke(ctx, node, LineCap::Round, LineJoin::Round),
        },
    )
}

// ----------------------------------------------------------- closed shapes

fn closed_style(ctx: &DrawContext<'_>, node: &NodeState, join: LineJoin) -> Style {
    Style {
        fill: paint(node, "fill"),
        stroke: stroke(ctx, node, LineCap::Butt, join),
    }
}

/// A `box` node: a rectangle (or the ellipse through its corners) around
/// where its target, or a part of the target formula, is drawn.
pub fn surround(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let target = node.prop("target").and_then(text)?;
    let part = node.prop("part").and_then(text);
    let [x0, y0, x1, y1] = crate::draw::drawn_bounds(ctx, target, part)?;
    // From frame pixels to scene units in this node's own frame.
    let back = ctx.frame(node).inverse();
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| back.apply(ctx.view.from_px(p)));
    let lo = corners
        .iter()
        .fold([f64::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = corners.iter().fold([f64::NEG_INFINITY; 2], |a, p| {
        [a[0].max(p[0]), a[1].max(p[1])]
    });
    let pad = number(node, "padding", 0.1).max(0.0);
    let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let size = [hi[0] - lo[0] + 2.0 * pad, hi[1] - lo[1] + 2.0 * pad];
    let (path, join) = if node.prop("shape").and_then(text) == Some("ellipse") {
        let k = std::f64::consts::FRAC_1_SQRT_2;
        (
            SubPath::ellipse(center, [size[0] * k, size[1] * k]),
            LineJoin::Round,
        )
    } else {
        let r = number(node, "radius", 0.0);
        let join = if r > 0.0 {
            LineJoin::Round
        } else {
            LineJoin::Miter
        };
        (SubPath::rect(center, size, r), join)
    };
    finish(ctx, vec![path], closed_style(ctx, node, join))
}

pub fn circle(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 1.0).abs();
    finish(
        ctx,
        vec![SubPath::ellipse(c, [r, r])],
        closed_style(ctx, node, LineJoin::Round),
    )
}

pub fn ellipse(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let [w, h] = node.prop("size").and_then(vec2).unwrap_or([2.0, 1.0]);
    finish(
        ctx,
        vec![SubPath::ellipse(c, [w.abs() / 2.0, h.abs() / 2.0])],
        closed_style(ctx, node, LineJoin::Round),
    )
}

pub fn rect(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let size = node.prop("size").and_then(vec2).unwrap_or([4.0, 2.0]);
    let r = number(node, "radius", 0.0);
    let join = if r > 0.0 {
        LineJoin::Round
    } else {
        LineJoin::Miter
    };
    finish(
        ctx,
        vec![SubPath::rect(c, size, r)],
        closed_style(ctx, node, join),
    )
}

pub fn polygon(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let flat = node.prop("points")?.as_vector()?;
    let pts: Vec<Point> = flat
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| [c[0] + p[0], c[1] + p[1]])
        .collect();
    let closed = pts.len() > 2;
    finish(
        ctx,
        vec![SubPath::polyline(&pts, closed)],
        closed_style(ctx, node, LineJoin::Miter),
    )
}

pub fn regular_polygon(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 1.0).abs();
    let sides = number(node, "sides", 6.0).round().clamp(3.0, 64.0) as usize;
    finish(
        ctx,
        vec![SubPath::regular(c, r, sides)],
        closed_style(ctx, node, LineJoin::Miter),
    )
}

/// A star: `points` tips `radius` from its centre, notches `inner` of
/// that.
pub fn star(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 1.0).abs();
    let inner = number(node, "inner", 0.45).clamp(0.0, 1.0) * r;
    let n = number(node, "points", 5.0).round().clamp(2.0, 64.0) as usize;
    finish(
        ctx,
        vec![SubPath::star(c, r, inner, n)],
        closed_style(ctx, node, LineJoin::Miter),
    )
}

/// Two closed shapes (`a` and `b`) combined by `op`: each operand as it
/// is drawn (its own rotate and scale, its group's frame), in this node's
/// frame. Bends are not followed.
pub fn boolean(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let back = ctx.frame(node).inverse();
    let operand = |name: &str| -> Vec<Vec<Point>> {
        let Some(other) = node.prop(name).and_then(text).and_then(|id| ctx.node(id)) else {
            return Vec::new();
        };
        let Some(shape) = ctx
            .registry
            .get(&other.ty)
            .and_then(|t| t.geometry)
            .and_then(|g| g(ctx, other))
        else {
            return Vec::new();
        };
        let turn = crate::draw::own_turn(ctx, other);
        let frame = ctx.frame(other);
        crate::boolean::flatten(&shape.paths)
            .into_iter()
            .map(|l| {
                l.into_iter()
                    .map(|p| {
                        ctx.view
                            .to_px(back.apply(frame.apply(ctx.view.from_px(turn(p)))))
                    })
                    .collect()
            })
            .collect()
    };
    let op = node
        .prop("op")
        .and_then(text)
        .and_then(crate::boolean::Op::parse)
        .unwrap_or(crate::boolean::Op::Intersection);
    let loops = crate::boolean::combine(&operand("a"), &operand("b"), op);
    if loops.is_empty() {
        return None;
    }
    let paths = loops.iter().map(|l| SubPath::polyline(l, true)).collect();
    Some(Shape::with_style(
        paths,
        closed_style(ctx, node, LineJoin::Round),
    ))
}

/// A ring: two circles, the inner wound the other way so it is a hole.
pub fn ring(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 1.0).abs();
    let inner = number(node, "inner", 0.6).clamp(0.0, 1.0) * r;
    let outer = SubPath::ellipse(c, [r, r]);
    let mut paths = vec![outer];
    if inner > 0.0 {
        let mut hole = SubPath::arc(c, [inner, inner], 0.0, -std::f64::consts::TAU);
        hole.closed = true;
        paths.push(hole);
    }
    finish(ctx, paths, closed_style(ctx, node, LineJoin::Round))
}

/// A slice of a disc (a pie slice) or of a ring (`inner` above 0).
pub fn sector(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 1.0).abs();
    let inner = number(node, "inner", 0.0).clamp(0.0, 1.0) * r;
    let start = number(node, "start", 0.0).to_radians();
    let sweep = number(node, "sweep", 60.0)
        .clamp(-360.0, 360.0)
        .to_radians();
    if sweep == 0.0 {
        return None;
    }
    finish(
        ctx,
        vec![SubPath::sector(c, inner, r, start, sweep)],
        closed_style(ctx, node, LineJoin::Miter),
    )
}

pub fn arc(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let c = ctx.position(node)?;
    let r = number(node, "radius", 1.0).abs();
    let start = number(node, "start", 0.0).to_radians();
    let sweep = number(node, "sweep", 90.0).to_radians();
    if sweep == 0.0 {
        return None;
    }
    finish(
        ctx,
        vec![SubPath::arc(c, [r, r], start, sweep)],
        Style {
            fill: None,
            stroke: stroke(ctx, node, LineCap::Round, LineJoin::Round),
        },
    )
}

// ------------------------------------------------------------ graph extras

/// The plot a node refers to, with its axes and function.
fn plot_of<'s>(ctx: &'s DrawContext<'_>, node: &NodeState) -> Option<(&'s NodeState, AxesMap)> {
    let plot = ctx.node(node.prop("plot").and_then(text)?)?;
    let axes = ctx.axes_of(plot)?;
    Some((plot, axes))
}

fn sample(plot: &NodeState, x: f64) -> Option<f64> {
    plot.functions.get("fn")?.call(&[x]).ok()
}

pub fn tangent(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let (plot, axes) = plot_of(ctx, node)?;
    let x = number(node, "x", 0.0);
    let y = sample(plot, x)?;
    let h = 1e-4 * x.abs().max(1.0);
    let slope = (sample(plot, x + h)? - sample(plot, x - h)?) / (2.0 * h);
    let p = axes.to_scene([x, y]);
    let q = axes.to_scene([x + 1.0, y + slope]);
    let d = sub(q, p);
    let n = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if !n.is_finite() || n == 0.0 {
        return None;
    }
    let half = mul(d, number(node, "length", 3.0) / 2.0 / n);
    finish(
        ctx,
        vec![SubPath::polyline(&[sub(p, half), add(p, half)], false)],
        Style {
            fill: None,
            stroke: stroke(ctx, node, LineCap::Round, LineJoin::Round),
        },
    )
}

fn fill_style(node: &NodeState) -> Style {
    Style {
        fill: paint(node, "color").map(|p| p.fade(number(node, "fillOpacity", 0.35))),
        stroke: None,
    }
}

/// The x axis level inside the axes' y range.
fn baseline(axes: &AxesMap) -> f64 {
    0.0f64.clamp(axes.y[0].min(axes.y[1]), axes.y[0].max(axes.y[1]))
}

pub fn area(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let (plot, axes) = plot_of(ctx, node)?;
    let [a, b] = node.prop("domain").and_then(vec2)?;
    let (a, b) = (a.min(b), a.max(b));
    let n = 96;
    // Along the plot from a to b, each point through its plot's own axes.
    let along = |plot: &NodeState, axes: &AxesMap| -> Vec<Point> {
        (0..=n)
            .filter_map(|i| {
                let x = a + (b - a) * f64::from(i) / f64::from(n);
                sample(plot, x)
                    .filter(|y| y.is_finite())
                    .map(|y| axes.to_scene([x, y]))
            })
            .collect()
    };
    let mut pts = match node.prop("bound").and_then(text) {
        // Between two plots: back along the other one.
        Some(other) => {
            let other = ctx.node(other)?;
            let other_axes = ctx.axes_of(other)?;
            let mut back = along(other, &other_axes);
            back.reverse();
            back
        }
        None => {
            let base = baseline(&axes);
            vec![axes.to_scene([b, base]), axes.to_scene([a, base])]
        }
    };
    if node.prop("bound").is_some() {
        let mut top = along(plot, &axes);
        top.extend(pts);
        pts = top;
    } else {
        pts.extend(along(plot, &axes));
    }
    if pts.len() < 3 {
        return None;
    }
    finish(ctx, vec![SubPath::polyline(&pts, true)], fill_style(node))
}

/// An angle mark at the vertex between the arms towards `from` and `to`:
/// the arc of the smaller angle (a wedge when filled) or, with `mark`
/// `square`, the square of a right angle. Measured in the scene, so axes
/// with unequal scales still mark the angle as drawn.
pub fn angle(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let v = point(ctx, node, "pos")?;
    let (a, b) = (point(ctx, node, "from")?, point(ctx, node, "to")?);
    let (da, db) = (sub(a, v), sub(b, v));
    let (la, lb) = (da[0].hypot(da[1]), db[0].hypot(db[1]));
    if la < 1e-9 || lb < 1e-9 {
        return None;
    }
    let (ua, ub) = (mul(da, 1.0 / la), mul(db, 1.0 / lb));
    let r = number(node, "radius", 0.4).abs();
    let filled = paint(node, "fill").is_some_and(|p| p.alpha() > 0.0);
    let path = if node.prop("mark").and_then(text) == Some("square") {
        let s = r * 0.75;
        let corner = add(v, add(mul(ua, s), mul(ub, s)));
        let mut pts = vec![add(v, mul(ua, s)), corner, add(v, mul(ub, s))];
        if filled {
            pts.push(v);
        }
        SubPath::polyline(&pts, filled)
    } else {
        let start = ua[1].atan2(ua[0]);
        let mut sweep = ub[1].atan2(ub[0]) - start;
        // The smaller of the two angles between the arms.
        let tau = std::f64::consts::TAU;
        sweep = (sweep + tau).rem_euclid(tau);
        if sweep > std::f64::consts::PI {
            sweep -= tau;
        }
        let arc = SubPath::arc(v, [r, r], start, sweep);
        if filled {
            let mut pts = vec![v];
            pts.push(arc.start);
            let mut wedge = SubPath::polyline(&pts, false);
            wedge.curves.extend(arc.curves);
            wedge.curves.push([
                lerp2(wedge_end(&wedge), v, 1.0 / 3.0),
                lerp2(wedge_end(&wedge), v, 2.0 / 3.0),
                v,
            ]);
            wedge.closed = true;
            wedge
        } else {
            arc
        }
    };
    finish(
        ctx,
        vec![path],
        Style {
            fill: paint(node, "fill").filter(|p| p.alpha() > 0.0),
            stroke: stroke(ctx, node, LineCap::Round, LineJoin::Round),
        },
    )
}

fn lerp2(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn wedge_end(p: &SubPath) -> Point {
    p.curves.last().map_or(p.start, |c| c[2])
}

pub fn riemann(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let (plot, axes) = plot_of(ctx, node)?;
    let [a, b] = node.prop("domain").and_then(vec2)?;
    let count = number(node, "count", 8.0).round().clamp(1.0, 500.0) as usize;
    let dx = (b - a) / count as f64;
    let at = match node.prop("sample").and_then(text) {
        Some("mid") => 0.5,
        Some("right") => 1.0,
        _ => 0.0,
    };
    let base = baseline(&axes);
    let paths: Vec<SubPath> = (0..count)
        .filter_map(|i| {
            let x0 = a + dx * i as f64;
            let y = sample(plot, x0 + dx * at).filter(|y| y.is_finite())?;
            let (p, q) = (axes.to_scene([x0, base]), axes.to_scene([x0 + dx, y]));
            let center = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
            Some(SubPath::rect(center, [q[0] - p[0], q[1] - p[1]], 0.0))
        })
        .collect();
    let mut style = fill_style(node);
    style.stroke = Some(Stroke {
        paint: Paint {
            rgba: [0.0, 0.0, 0.0, 0.55],
        },
        width: (ctx.view.px(0.015)).max(1.0),
        cap: LineCap::Butt,
        join: LineJoin::Miter,
    });
    finish(ctx, paths, style)
}
