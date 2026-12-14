//! The magnifier: an inset showing a region of the scene enlarged.
//!
//! It copies what was drawn before it (nodes earlier in the document)
//! that meets its source region, cut to that region and scaled into the
//! inset. The cut is made on the geometry itself (fills intersected with
//! the region, strokes clipped to it), so the inset is plain paths like
//! everything else: every renderer, layout check and click sees exactly
//! what is drawn. Images are copied when wholly inside the region (a
//! bitmap cannot be cut).

use crate::boolean::{self, Op};
use crate::display::{DisplayItem, FillRule, LineCap, LineJoin, Paint, Path, PathCmd, Transform};
use crate::document::Value;
use crate::draw::{DrawContext, Painter};
use crate::scene::NodeState;

type Point = [f64; 2];

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn vec2(node: &NodeState, name: &str) -> Option<Point> {
    match node.prop(name)?.as_vector()? {
        [x, y] => Some([*x, *y]),
        _ => None,
    }
}

fn paint(node: &NodeState, name: &str) -> Option<Paint> {
    match node.prop(name) {
        Some(Value::Text(s)) => Paint::parse(s),
        _ => None,
    }
}

fn apply(t: &[f64; 6], p: Point) -> Point {
    [
        t[0] * p[0] + t[2] * p[1] + t[4],
        t[1] * p[0] + t[3] * p[1] + t[5],
    ]
}

/// `outer` after `inner`.
fn compose(outer: &[f64; 6], inner: &[f64; 6]) -> [f64; 6] {
    [
        outer[0] * inner[0] + outer[2] * inner[1],
        outer[1] * inner[0] + outer[3] * inner[1],
        outer[0] * inner[2] + outer[2] * inner[3],
        outer[1] * inner[2] + outer[3] * inner[3],
        outer[0] * inner[4] + outer[2] * inner[5] + outer[4],
        outer[1] * inner[4] + outer[3] * inner[5] + outer[5],
    ]
}

/// A path as polylines, curves in 12 straight pieces each, through `t`;
/// each with whether it was closed.
fn flatten(path: &Path, t: &[f64; 6]) -> Vec<(Vec<Point>, bool)> {
    let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
    let (mut at, mut start) = ([0.0, 0.0], [0.0, 0.0]);
    let steps = 12;
    for c in &path.0 {
        match *c {
            PathCmd::MoveTo(p) => {
                out.push((vec![apply(t, p)], false));
                at = p;
                start = p;
            }
            PathCmd::LineTo(p) => {
                if let Some((l, _)) = out.last_mut() {
                    l.push(apply(t, p));
                }
                at = p;
            }
            PathCmd::QuadTo(c1, p) => {
                if let Some((l, _)) = out.last_mut() {
                    for k in 1..=steps {
                        let s = f64::from(k) / f64::from(steps);
                        let u = 1.0 - s;
                        let q = [
                            u * u * at[0] + 2.0 * u * s * c1[0] + s * s * p[0],
                            u * u * at[1] + 2.0 * u * s * c1[1] + s * s * p[1],
                        ];
                        l.push(apply(t, q));
                    }
                }
                at = p;
            }
            PathCmd::CubicTo(c1, c2, p) => {
                if let Some((l, _)) = out.last_mut() {
                    for k in 1..=steps {
                        let s = f64::from(k) / f64::from(steps);
                        let u = 1.0 - s;
                        let (a, b, c, d) = (u * u * u, 3.0 * u * u * s, 3.0 * u * s * s, s * s * s);
                        let q = [
                            a * at[0] + b * c1[0] + c * c2[0] + d * p[0],
                            a * at[1] + b * c1[1] + c * c2[1] + d * p[1],
                        ];
                        l.push(apply(t, q));
                    }
                }
                at = p;
            }
            PathCmd::Close => {
                if let Some((_, closed)) = out.last_mut() {
                    *closed = true;
                }
                at = start;
            }
        }
    }
    out
}

fn bounds(polys: &[(Vec<Point>, bool)]) -> Option<[f64; 4]> {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in polys.iter().flat_map(|(l, _)| l) {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    b[0].is_finite().then_some(b)
}

fn meets(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// Segment `p`-`q` clipped to a convex polygon (counter-clockwise in
/// frame pixels, y down: either way round works), as parameters.
fn clip_segment(p: Point, q: Point, region: &[Point]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let n = region.len();
    // Orientation of the region, so "inside" is the same side of each edge.
    let area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (region[i], region[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    for i in 0..n {
        let (a, b) = (region[i], region[(i + 1) % n]);
        let edge = [b[0] - a[0], b[1] - a[1]];
        // Inside where cross(edge, x - a) * sign >= 0.
        let side = |x: Point| sign * (edge[0] * (x[1] - a[1]) - edge[1] * (x[0] - a[0]));
        let (fp, fq) = (side(p), side(q));
        if fp < 0.0 && fq < 0.0 {
            return None;
        }
        if fp < 0.0 || fq < 0.0 {
            let t = fp / (fp - fq);
            if fp < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 < t1).then_some((t0, t1))
}

/// Polylines clipped to a convex region: the pieces inside it, each with
/// whether it is still closed (a closed outline wholly inside).
fn clip_lines(polys: &[(Vec<Point>, bool)], region: &[Point]) -> Vec<(Vec<Point>, bool)> {
    let lerp = |a: Point, b: Point, t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
    for (line, closed) in polys {
        let mut points = line.clone();
        if *closed && let Some(&first) = line.first() {
            points.push(first);
        }
        let mut pieces: Vec<Vec<Point>> = Vec::new();
        let mut current: Vec<Point> = Vec::new();
        let mut cut = false;
        for w in points.windows(2) {
            match clip_segment(w[0], w[1], region) {
                Some((t0, t1)) => {
                    let (a, b) = (lerp(w[0], w[1], t0), lerp(w[0], w[1], t1));
                    if current.is_empty() || t0 > 0.0 {
                        if t0 > 0.0 {
                            cut = true;
                        }
                        if current.len() > 1 {
                            pieces.push(std::mem::take(&mut current));
                        }
                        current = vec![a];
                    }
                    current.push(b);
                    if t1 < 1.0 {
                        cut = true;
                        pieces.push(std::mem::take(&mut current));
                    }
                }
                None => {
                    cut = true;
                    if current.len() > 1 {
                        pieces.push(std::mem::take(&mut current));
                    }
                    current.clear();
                }
            }
        }
        if current.len() > 1 {
            pieces.push(current);
        }
        if *closed && !cut && pieces.len() == 1 {
            let mut whole = pieces.pop().unwrap_or_default();
            whole.pop();
            out.push((whole, true));
            continue;
        }
        // A cut closed outline: the piece running into its start joins
        // the piece leaving it, so the seam is not an end.
        if *closed
            && pieces.len() > 1
            && let (Some(first), Some(last)) = (pieces.first(), pieces.last())
            && first.first() == points.first()
            && last.last() == points.last()
        {
            let last = pieces.pop().unwrap_or_default();
            let first = pieces.remove(0);
            let mut joined = last;
            joined.extend(first.into_iter().skip(1));
            pieces.insert(0, joined);
        }
        out.extend(pieces.into_iter().map(|p| (p, false)));
    }
    out
}

fn polyline_path(lines: &[Vec<Point>], closed: bool) -> Path {
    pieces_path(lines.iter().map(|l| (l, closed)))
}

/// Polylines as a path, each closed or not.
fn pieces_path<'a>(lines: impl Iterator<Item = (&'a Vec<Point>, bool)>) -> Path {
    let mut path = Path::default();
    for (l, closed) in lines.filter(|(l, _)| l.len() > 1) {
        path.0.push(PathCmd::MoveTo(l[0]));
        for &p in &l[1..] {
            path.0.push(PathCmd::LineTo(p));
        }
        if closed {
            path.0.push(PathCmd::Close);
        }
    }
    path
}

/// A magnifier: `pos` and `size` place the inset (scene units), `source`
/// is the centre of the region it enlarges `zoom` times.
pub fn draw_magnifier(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let (Some(pos), Some(source)) = (vec2(node, "pos"), vec2(node, "source")) else {
        return;
    };
    let size = vec2(node, "size").unwrap_or([3.0, 2.0]);
    let zoom = number(node, "zoom", 3.0).abs().max(1e-3);
    let round = matches!(node.prop("shape"), Some(Value::Text(s)) if s == "circle");
    let frame = ctx.frame(node);
    let to_px = |q: Point| ctx.view.to_px(frame.apply(q));
    let (lc, sc) = (to_px(pos), to_px(source));
    // Half the inset's size, in frame pixels (with the group's scale).
    let unit = ctx.view.scale * frame.scale;
    let half = [size[0].abs() * unit / 2.0, size[1].abs() * unit / 2.0];
    let outline = |c: Point, h: [f64; 2]| -> Vec<Point> {
        if round {
            (0..96)
                .map(|k| {
                    let a = std::f64::consts::TAU * f64::from(k) / 96.0;
                    [c[0] + h[0] * a.cos(), c[1] + h[1] * a.sin()]
                })
                .collect()
        } else {
            vec![
                [c[0] - h[0], c[1] - h[1]],
                [c[0] + h[0], c[1] - h[1]],
                [c[0] + h[0], c[1] + h[1]],
                [c[0] - h[0], c[1] + h[1]],
            ]
        }
    };
    let source_half = [half[0] / zoom, half[1] / zoom];
    let region = outline(sc, source_half);
    let inset = outline(lc, half);
    let region_box = [
        sc[0] - source_half[0],
        sc[1] - source_half[1],
        sc[0] + source_half[0],
        sc[1] + source_half[1],
    ];
    let lens = |q: Point| [lc[0] + (q[0] - sc[0]) * zoom, lc[1] + (q[1] - sc[1]) * zoom];
    let color = paint(node, "color").unwrap_or(Paint::WHITE);
    let width = number(node, "width", 0.04).max(0.0) * unit;
    let closed_path = |points: &[Point]| polyline_path(&[points.to_vec()], true);

    // The source region's outline and the lines joining it to the inset.
    if !matches!(node.prop("showSource"), Some(Value::Bool(false))) {
        p.stroke(closed_path(&region), color.fade(0.8), width * 0.75);
        for (a, b) in connectors(&region, &inset, sc, lc, round, source_half, half) {
            p.stroke(
                polyline_path(&[vec![a, b]], false),
                color.fade(0.5),
                width * 0.6,
            );
        }
    }

    // The inset: its background, the copies, its border.
    let background = match node.prop("background") {
        Some(Value::Text(s)) => Paint::parse(s),
        _ => Some(ctx.view.background),
    };
    if let Some(bg) = background {
        p.fill(closed_path(&inset), bg);
    }
    let before: Vec<DisplayItem> = p.drawn_before().to_vec();
    let region_loops = vec![region.clone()];
    // Layer transforms in force, outermost first; and each layer's
    // opacity, with whether it has been opened in the inset (only once
    // something inside it is copied, so faded nodes elsewhere add nothing).
    let mut transforms: Vec<[f64; 6]> = vec![Transform::IDENTITY.0];
    let mut layers: Vec<(f64, bool)> = Vec::new();
    for item in &before {
        let t = *transforms.last().unwrap_or(&Transform::IDENTITY.0);
        match item {
            DisplayItem::PushLayer {
                opacity, transform, ..
            } => {
                transforms.push(compose(&t, &transform.0));
                layers.push((*opacity, false));
            }
            DisplayItem::PopLayer => {
                if transforms.len() > 1 {
                    transforms.pop();
                    if layers.pop().is_some_and(|l| l.1) {
                        p.push_item(DisplayItem::PopLayer);
                    }
                }
            }
            DisplayItem::Fill {
                path, paint, rule, ..
            } => {
                let polys = flatten(path, &t);
                if !bounds(&polys).is_some_and(|b| meets(b, region_box)) {
                    continue;
                }
                let loops: Vec<Vec<Point>> = polys
                    .into_iter()
                    .map(|(l, _)| l)
                    .filter(|l| l.len() >= 3)
                    .collect();
                let cut = boolean::combine_rules(
                    &loops,
                    *rule == FillRule::EvenOdd,
                    &region_loops,
                    Op::Intersection,
                );
                let moved: Vec<Vec<Point>> = cut
                    .iter()
                    .map(|l| l.iter().map(|&q| lens(q)).collect())
                    .collect();
                if !moved.is_empty() {
                    open_layers(p, &mut layers, &node.id);
                }
                p.fill(polyline_path(&moved, true), *paint);
            }
            DisplayItem::Stroke {
                path,
                paint,
                width: w,
                cap,
                join,
                ..
            } => {
                let polys = flatten(path, &t);
                if !bounds(&polys).is_some_and(|b| meets(b, region_box)) {
                    continue;
                }
                // Cut half the line's width inside the edge, so its ends
                // (round caps) stay inside the inset.
                let k = (t[0] * t[3] - t[1] * t[2]).abs().sqrt();
                let inset_by = w * k / 2.0;
                let narrower = outline(
                    sc,
                    [
                        (source_half[0] - inset_by).max(0.0),
                        (source_half[1] - inset_by).max(0.0),
                    ],
                );
                let pieces: Vec<(Vec<Point>, bool)> = clip_lines(&polys, &narrower)
                    .into_iter()
                    .map(|(l, closed)| (l.into_iter().map(lens).collect(), closed))
                    .collect();
                // The stroke keeps its width as it looked, enlarged.
                if !pieces.is_empty() {
                    open_layers(p, &mut layers, &node.id);
                }
                p.stroke_with(
                    pieces_path(pieces.iter().map(|(l, c)| (l, *c))),
                    *paint,
                    w * k * zoom,
                    *cap,
                    *join,
                );
            }
            DisplayItem::Image {
                src,
                path,
                size,
                opacity,
                ..
            } => {
                let polys = flatten(path, &t);
                let inside = bounds(&polys).is_some_and(|b| {
                    b[0] >= region_box[0]
                        && b[1] >= region_box[1]
                        && b[2] <= region_box[2]
                        && b[3] <= region_box[3]
                });
                if inside && let Some((quad, _)) = polys.first() {
                    open_layers(p, &mut layers, &node.id);
                    let moved: Vec<Point> = quad.iter().map(|&q| lens(q)).collect();
                    p.image(src, polyline_path(&[moved], true), *size, *opacity);
                }
            }
        }
    }
    // Layers left open by a node still being drawn stay balanced.
    for _ in layers.iter().filter(|l| l.1) {
        p.push_item(DisplayItem::PopLayer);
    }
    p.stroke_with(
        closed_path(&inset),
        color,
        width,
        LineCap::Round,
        LineJoin::Round,
    );
}

/// Open, in the inset, the layers a copy is inside that are not open yet.
fn open_layers(p: &mut Painter<'_>, layers: &mut [(f64, bool)], node: &crate::document::Id) {
    for layer in layers.iter_mut().filter(|l| !l.1) {
        layer.1 = true;
        p.push_item(DisplayItem::PushLayer {
            node: node.clone(),
            opacity: layer.0,
            transform: Transform::IDENTITY,
        });
    }
}

/// The two lines joining the source region to the inset: between facing
/// corners for boxes, the outer tangents for ellipses (as circles of
/// their mean radius).
fn connectors(
    region: &[Point],
    inset: &[Point],
    sc: Point,
    lc: Point,
    round: bool,
    sh: [f64; 2],
    lh: [f64; 2],
) -> Vec<(Point, Point)> {
    let d = [lc[0] - sc[0], lc[1] - sc[1]];
    let dist = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if dist < 1e-9 {
        return Vec::new();
    }
    if round {
        let (r1, r2) = ((sh[0] + sh[1]) / 2.0, (lh[0] + lh[1]) / 2.0);
        if dist <= (r2 - r1).abs() {
            return Vec::new();
        }
        // Outer tangents: the normal makes angle acos((r1 - r2) / dist)
        // with the line between the centres.
        let base = d[1].atan2(d[0]);
        let a = ((r1 - r2) / dist).clamp(-1.0, 1.0).acos();
        return [base + a, base - a]
            .iter()
            .map(|&n| {
                let u = [n.cos(), n.sin()];
                (
                    [sc[0] + u[0] * r1, sc[1] + u[1] * r1],
                    [lc[0] + u[0] * r2, lc[1] + u[1] * r2],
                )
            })
            .collect();
    }
    // Boxes: the corners on the sides that face each other.
    let pick = |poly: &[Point], indices: [usize; 2]| [poly[indices[0]], poly[indices[1]]];
    // Corners: 0 top left, 1 top right, 2 bottom right, 3 bottom left
    // (frame pixels, y down).
    let (from, to) = if d[0].abs() * (sh[1] + lh[1]) >= d[1].abs() * (sh[0] + lh[0]) {
        if d[0] > 0.0 {
            (pick(region, [1, 2]), pick(inset, [0, 3]))
        } else {
            (pick(region, [0, 3]), pick(inset, [1, 2]))
        }
    } else if d[1] > 0.0 {
        (pick(region, [3, 2]), pick(inset, [0, 1]))
    } else {
        (pick(region, [0, 1]), pick(inset, [3, 2]))
    };
    vec![(from[0], to[0]), (from[1], to[1])]
}
