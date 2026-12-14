//! `mesh`: a body in a 3D view from the scene's own points, joined into
//! the faces it lists, or wrapped in their convex hull.
//!
//! A body that closes up convex goes to the view as a solid (it hides
//! what is inside it, loses the faces turned away, and morphs like the
//! built-in solids). Anything else (open, dented or flat) is drawn face by
//! face, seen from both sides.

use crate::display::Paint;
use crate::document::{Node, Prop, Value};
use crate::draw::DrawContext;
use crate::scene::NodeState;
use crate::solids::{self, Body};
use crate::space::{Prim3, V3, normal_of};

/// The most corners a mesh takes.
pub const MAX_VERTICES: usize = 1000;
/// The most faces it lists.
pub const MAX_FACES: usize = 2000;
/// The most points it wraps in a hull (which tries every three of them).
pub const MAX_HULL: usize = 64;

/// A tetrahedron about the origin: what a mesh is until it is given points.
pub const DEFAULT_VERTICES: [f64; 12] = [
    1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0, -1.0, 1.0,
];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn mean(points: &[V3]) -> V3 {
    times(
        points.iter().fold([0.0; 3], |a, p| add(a, *p)),
        1.0 / points.len().max(1) as f64,
    )
}

/// The faces of `faces`: each its corners' numbers, spaces between them,
/// commas between faces.
fn parse_faces(text: &str) -> Result<Vec<Vec<usize>>, String> {
    let mut out = Vec::new();
    for face in text.split(',') {
        let face = face.trim();
        if face.is_empty() {
            continue;
        }
        let mut corners = Vec::new();
        for word in face.split_whitespace() {
            let i: usize = word.parse().map_err(|_| {
                format!(
                    "faces: `{word}` is not the number of a corner (they count from 0, with spaces between them and commas between faces)"
                )
            })?;
            if corners.contains(&i) {
                return Err(format!("faces: face `{face}` names corner {i} twice"));
            }
            corners.push(i);
        }
        if corners.len() < 3 {
            return Err(format!(
                "faces: face `{face}` has {} corners; a face needs at least 3",
                corners.len()
            ));
        }
        out.push(corners);
    }
    if out.len() > MAX_FACES {
        return Err(format!("faces: {} faces; at most {MAX_FACES}", out.len()));
    }
    Ok(out)
}

/// Validate a `mesh` node: its points come in threes, its faces name
/// corners it has, and a hull is not asked of too many points.
pub fn check(node: &Node) -> Result<(), String> {
    let count = match node.props.get("vertices") {
        Some(Prop::Const(Value::Vector(v))) => {
            if v.len() % 3 != 0 {
                return Err(format!(
                    "vertices: {} numbers; they come in threes, [x, y, z] for each corner",
                    v.len()
                ));
            }
            if v.len() < 9 {
                return Err(format!(
                    "vertices: {} corners; a mesh needs at least 3",
                    v.len() / 3
                ));
            }
            if v.len() / 3 > MAX_VERTICES {
                return Err(format!(
                    "vertices: {} corners; at most {MAX_VERTICES}",
                    v.len() / 3
                ));
            }
            Some(v.len() / 3)
        }
        // Left unset: the default tetrahedron.
        None => Some(DEFAULT_VERTICES.len() / 3),
        // An expression: counted when it is drawn.
        _ => None,
    };
    match node.props.get("faces") {
        Some(Prop::Const(Value::Text(text))) => {
            let faces = parse_faces(text)?;
            if faces.is_empty() {
                return Err("faces: no faces; leave `faces` out for the convex hull".into());
            }
            if let Some(count) = count
                && let Some(i) = faces.iter().flatten().find(|i| **i >= count)
            {
                return Err(format!(
                    "faces: corner {i} does not exist (the {count} corners are 0 to {})",
                    count - 1
                ));
            }
        }
        _ => {
            if let Some(count) = count
                && count > MAX_HULL
            {
                return Err(format!(
                    "{count} corners without `faces`: the convex hull takes at most {MAX_HULL}; list the faces"
                ));
            }
        }
    }
    Ok(())
}

/// The corners of the flat convex outline around `points` (all in the
/// plane through `at` with unit normal `n`), counter-clockwise seen from
/// the side `n` points to. Points inside it, along its sides or repeated
/// are left out.
fn outline(points: &[V3], at: V3, n: V3, eps: f64) -> Vec<V3> {
    // Any direction in the plane, then the one a quarter turn on.
    let seed = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = cross(seed, n);
    let x = times(x, 1.0 / length(x));
    let y = cross(n, x);
    let mut flat: Vec<([f64; 2], V3)> = points
        .iter()
        .map(|p| {
            let q = sub(*p, at);
            ([dot(q, x), dot(q, y)], *p)
        })
        .collect();
    flat.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.0[1].total_cmp(&b.0[1])));
    flat.dedup_by(|a, b| (a.0[0] - b.0[0]).abs() <= eps && (a.0[1] - b.0[1]).abs() <= eps);
    if flat.len() < 3 {
        return Vec::new();
    }
    // Andrew's monotone chain; only a real left turn keeps a corner.
    let turn = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut ring: Vec<([f64; 2], V3)> = Vec::new();
    for pass in 0..2 {
        let start = ring.len();
        let order: Vec<&([f64; 2], V3)> = if pass == 0 {
            flat.iter().collect()
        } else {
            flat.iter().rev().collect()
        };
        for p in order {
            while ring.len() >= start + 2
                && turn(ring[ring.len() - 2].0, ring[ring.len() - 1].0, p.0) <= eps * eps
            {
                ring.pop();
            }
            ring.push(*p);
        }
        ring.pop();
    }
    if ring.len() < 3 {
        return Vec::new();
    }
    ring.into_iter().map(|(_, p)| p).collect()
}

/// The convex hull of `points`: its faces, each counter-clockwise from
/// outside, or `None` when the points do not span a body (they lie in a
/// plane, or fewer than four are apart).
///
/// Every plane through three of them with all the others behind it is a
/// face. Points inside the body, in the middle of a face, along an edge or
/// given twice take no part.
pub fn hull(points: &[V3]) -> Option<Vec<Vec<V3>>> {
    if points.len() < 4 || points.len() > MAX_HULL {
        return None;
    }
    // About their middle, which is inside any body they span: so "behind"
    // is the side the middle is on, wherever the origin is.
    let middle = mean(points);
    let q: Vec<V3> = points.iter().map(|p| sub(*p, middle)).collect();
    let size = q.iter().map(|p| length(*p)).fold(0.0, f64::max);
    if !(size > 0.0 && size.is_finite()) {
        return None;
    }
    let mut planes: Vec<(V3, f64)> = Vec::new();
    for i in 0..q.len() {
        for j in i + 1..q.len() {
            for k in j + 1..q.len() {
                let normal = cross(sub(q[j], q[i]), sub(q[k], q[i]));
                let l = length(normal);
                if l <= 1e-9 * size * size {
                    continue;
                }
                let mut normal = times(normal, 1.0 / l);
                let mut d = dot(normal, q[i]);
                if d < 0.0 {
                    normal = times(normal, -1.0);
                    d = -d;
                }
                // Through the middle: a face only of a flat set.
                if d <= 1e-7 * size {
                    continue;
                }
                if q.iter().all(|p| dot(normal, *p) <= d + 1e-7 * size)
                    && !planes
                        .iter()
                        .any(|(m, e)| length(sub(*m, normal)) < 1e-6 && (e - d).abs() < 1e-6 * size)
                {
                    planes.push((normal, d));
                }
            }
        }
    }
    if planes.len() < 4 {
        return None;
    }
    let faces: Vec<Vec<V3>> = planes
        .into_iter()
        .map(|(normal, d)| {
            let on: Vec<V3> = q
                .iter()
                .copied()
                .filter(|p| (dot(normal, *p) - d).abs() <= 1e-6 * size)
                .collect();
            outline(&on, times(normal, d), normal, 1e-7 * size)
                .into_iter()
                .map(|p| add(p, middle))
                .collect::<Vec<V3>>()
        })
        .filter(|f| f.len() >= 3)
        .collect();
    (faces.len() >= 4).then_some(faces)
}

/// The edges of these faces, each once.
fn edges_of(faces: &[Vec<V3>]) -> Vec<(V3, V3)> {
    let same = |a: V3, b: V3| length(sub(a, b)) < 1e-9;
    let mut edges: Vec<(V3, V3)> = Vec::new();
    for face in faces {
        for i in 0..face.len() {
            let (a, b) = (face[i], face[(i + 1) % face.len()]);
            if !edges
                .iter()
                .any(|&(p, q)| (same(p, a) && same(q, b)) || (same(p, b) && same(q, a)))
            {
                edges.push((a, b));
            }
        }
    }
    edges
}

/// Listed faces as a convex body, each turned to run counter-clockwise
/// from outside: `None` unless they close up (every edge between exactly
/// two faces), are flat, and leave every corner behind every face.
fn closed_convex(faces: &[Vec<V3>]) -> Option<Vec<Vec<V3>>> {
    if faces.len() < 4 {
        return None;
    }
    let corners: Vec<V3> = faces.iter().flatten().copied().collect();
    let middle = mean(&corners);
    let size = corners
        .iter()
        .map(|p| length(sub(*p, middle)))
        .fold(0.0, f64::max);
    if !(size > 0.0 && size.is_finite()) {
        return None;
    }
    let tol = 1e-7 * size;
    let same = |a: V3, b: V3| length(sub(a, b)) < 1e-9 * size.max(1.0);
    // Every edge borders two faces.
    for (fi, face) in faces.iter().enumerate() {
        for i in 0..face.len() {
            let (a, b) = (face[i], face[(i + 1) % face.len()]);
            let shared = faces
                .iter()
                .enumerate()
                .filter(|(gi, _)| *gi != fi)
                .filter(|(_, g)| {
                    (0..g.len()).any(|k| {
                        let (c, d) = (g[k], g[(k + 1) % g.len()]);
                        (same(a, c) && same(b, d)) || (same(a, d) && same(b, c))
                    })
                })
                .count();
            if shared != 1 {
                return None;
            }
        }
    }
    let mut out = Vec::with_capacity(faces.len());
    for face in faces {
        let n = normal_of(face);
        let l = length(n);
        if l <= tol * tol {
            return None;
        }
        let mut n = times(n, 1.0 / l);
        let mut ring = face.clone();
        let at = mean(face);
        if dot(n, sub(at, middle)) < 0.0 {
            n = times(n, -1.0);
            ring.reverse();
        }
        let d = dot(n, at);
        // Flat, with the whole body behind it.
        if face.iter().any(|p| (dot(n, *p) - d).abs() > tol)
            || corners.iter().any(|p| dot(n, *p) > d + tol)
            || dot(n, middle) > d - tol
        {
            return None;
        }
        out.push(ring);
    }
    Some(out)
}

fn paint(node: &NodeState, name: &str) -> Option<Paint> {
    match node.prop(name) {
        Some(Value::Text(s)) => Paint::parse(s),
        _ => None,
    }
}

/// The one flat outline around points that lie in a plane (no faces were
/// listed and they span no body), or nothing if they lie along a line.
fn flat_outline(points: &[V3]) -> Vec<Vec<V3>> {
    let middle = mean(points);
    let size = points
        .iter()
        .map(|p| length(sub(*p, middle)))
        .fold(0.0, f64::max);
    // The plane of the widest triangle among them.
    let n = points.len().min(MAX_HULL);
    let mut best = ([0.0; 3], 0.0);
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let c = cross(sub(points[j], points[i]), sub(points[k], points[i]));
                if length(c) > best.1 {
                    best = (c, length(c));
                }
            }
        }
    }
    if size <= 0.0 || best.1 <= 1e-12 * size * size {
        return Vec::new();
    }
    let normal = times(best.0, 1.0 / best.1);
    vec![outline(&points[..n], middle, normal, 1e-7 * size)]
}

/// A mesh's primitives: see the module's introduction.
pub fn prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let Some(flat) = node.prop("vertices").and_then(Value::as_vector) else {
        return Vec::new();
    };
    if flat.len() % 3 != 0
        || flat.len() < 9
        || flat.len() / 3 > MAX_VERTICES
        || flat.iter().any(|c| !c.is_finite())
    {
        return Vec::new();
    }
    let points: Vec<V3> = flat.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    let listed = match node.prop("faces") {
        Some(Value::Text(text)) => {
            let Ok(faces) = parse_faces(text) else {
                return Vec::new();
            };
            if faces.iter().flatten().any(|i| *i >= points.len()) {
                return Vec::new();
            }
            Some(
                faces
                    .iter()
                    .map(|f| f.iter().map(|&i| points[i]).collect::<Vec<V3>>())
                    .collect::<Vec<_>>(),
            )
        }
        _ => None,
    };
    // A convex body, if that is what the points or the faces make.
    let body = match &listed {
        Some(faces) => closed_convex(faces),
        None => hull(&points),
    };
    if let Some(faces) = body {
        // About its middle, so it is sorted, grown and morphed about it.
        let corners: Vec<V3> = faces.iter().flatten().copied().collect();
        let middle = mean(&corners);
        let faces: Vec<Vec<V3>> = faces
            .iter()
            .map(|f| f.iter().map(|p| sub(*p, middle)).collect())
            .collect();
        let edges = edges_of(&faces);
        let place = solids::placer_about(node, middle);
        return solids::draw_placed(node, &Body { faces, edges }, None, &place);
    }
    // Face by face, seen from both sides.
    let faces = listed.unwrap_or_else(|| flat_outline(&points));
    let corners: Vec<V3> = faces.iter().flatten().copied().collect();
    if corners.is_empty() {
        return Vec::new();
    }
    let middle = mean(&corners);
    let place = solids::placer_about(node, middle);
    let fill = paint(node, "color").unwrap_or(Paint::WHITE);
    let shade = !matches!(node.prop("shade"), Some(Value::Bool(false)));
    let mut out: Vec<Prim3> = faces
        .iter()
        .filter(|f| f.len() >= 3)
        .map(|f| Prim3::Polygon {
            points: f.iter().map(|p| place(sub(*p, middle))).collect(),
            fill: Some(fill),
            stroke: None,
            shade,
            cull: false,
        })
        .collect();
    if let Some(edge) = paint(node, "edges").filter(|p| p.rgba[3] > 0.0) {
        let width = node
            .prop("edgeWidth")
            .and_then(Value::as_number)
            .filter(|w| w.is_finite())
            .unwrap_or(0.02);
        for (a, b) in edges_of(&faces) {
            out.push(Prim3::Segment {
                a: place(sub(a, middle)),
                b: place(sub(b, middle)),
                paint: edge,
                width,
            });
        }
    }
    out
}
