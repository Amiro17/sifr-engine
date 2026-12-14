//! Morphs between members of a 3D view, worked out from what each draws at
//! rest (its primitives), so no node type is named here:
//!
//! - two convex solids: every point moves along its direction from the
//!   centre, from one surface to the other (a cube swells into a sphere).
//!   The directions are a cube's faces in the first solid's own frame, so
//!   a cube at rest and the first frame of its morph are the same shape;
//!   spheres use that grid too. Each solid's edges ride the same way, the
//!   first fading out as the second fades in.
//! - two meshes of as many pieces (surfaces at one resolution): point by
//!   point;
//! - two chains of segments (curves, lines): resampled to as many pieces;
//! - two dots: position, size and colour.
//!
//! Anything else crossfades.

use crate::display::Paint;
use crate::solids::cube_grid;
use crate::space::{Prim3, V3};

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

fn normalize(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { times(a, 1.0 / l) } else { a }
}

fn lerp3(a: V3, b: V3, t: f64) -> V3 {
    add(a, times(sub(b, a), t))
}

fn lerp_paint(a: Paint, b: Paint, t: f64) -> Paint {
    let mut rgba = a.rgba;
    for (k, c) in rgba.iter_mut().enumerate() {
        *c += (b.rgba[k] - a.rgba[k]) * t as f32;
    }
    Paint { rgba }
}

/// Pieces of the direction grid per cube face (a sphere's default).
const GRID: usize = 8;

/// The primitives halfway (`t`) from `a` to `b`, or `None` if they cannot
/// be paired (they crossfade).
pub fn morph(a: &[Prim3], b: &[Prim3], t: f64) -> Option<Vec<Prim3>> {
    match (a, b) {
        ([sa @ Prim3::Solid { .. }], [sb @ Prim3::Solid { .. }]) => Some(radial(sa, sb, t)),
        (
            [
                Prim3::Dot {
                    p: pa,
                    radius: ra,
                    paint: ca,
                },
            ],
            [
                Prim3::Dot {
                    p: pb,
                    radius: rb,
                    paint: cb,
                },
            ],
        ) => Some(vec![Prim3::Dot {
            p: lerp3(*pa, *pb, t),
            radius: ra + (rb - ra) * t,
            paint: lerp_paint(*ca, *cb, t),
        }]),
        _ if !a.is_empty()
            && a.len() == b.len()
            && a.iter()
                .chain(b)
                .all(|p| matches!(p, Prim3::Polygon { .. })) =>
        {
            Some(
                a.iter()
                    .zip(b)
                    .filter_map(|pair| match pair {
                        (
                            Prim3::Polygon {
                                points: pa,
                                fill: fa,
                                stroke: sa,
                                shade,
                                cull,
                            },
                            Prim3::Polygon {
                                points: pb,
                                fill: fb,
                                stroke: sb,
                                cull: cb,
                                ..
                            },
                        ) if pa.len() == pb.len() => Some(Prim3::Polygon {
                            points: pa.iter().zip(pb).map(|(p, q)| lerp3(*p, *q, t)).collect(),
                            fill: match (fa, fb) {
                                (Some(x), Some(y)) => Some(lerp_paint(*x, *y, t)),
                                (x, y) => {
                                    if t < 0.5 {
                                        *x
                                    } else {
                                        *y
                                    }
                                }
                            },
                            stroke: match (sa, sb) {
                                (Some((x, w)), Some((y, v))) => {
                                    Some((lerp_paint(*x, *y, t), w + (v - w) * t))
                                }
                                (x, y) => {
                                    if t < 0.5 {
                                        *x
                                    } else {
                                        *y
                                    }
                                }
                            },
                            shade: *shade,
                            cull: *cull && *cb,
                        }),
                        _ => None,
                    })
                    .collect(),
            )
        }
        _ if a
            .iter()
            .chain(b)
            .all(|p| matches!(p, Prim3::Segment { .. }))
            && !a.is_empty()
            && !b.is_empty() =>
        {
            Some(chains(a, b, t))
        }
        _ => None,
    }
}

/// The frame `t` of the way along the turn from frame `a` to frame `b`
/// (both orthonormal, as columns x, y, z): about the axis of the turn
/// between them.
fn turning(a: [V3; 3], b: [V3; 3], t: f64) -> [V3; 3] {
    // r = b a^T, as a map: r(v) = sum_k b_k (a_k . v).
    let r = |v: V3| (0..3).fold([0.0; 3], |acc, k| add(acc, times(b[k], dot(a[k], v))));
    let m = [r([1.0, 0.0, 0.0]), r([0.0, 1.0, 0.0]), r([0.0, 0.0, 1.0])];
    let trace = m[0][0] + m[1][1] + m[2][2];
    let angle = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos();
    if angle < 1e-9 {
        return a;
    }
    let axis = [m[1][2] - m[2][1], m[2][0] - m[0][2], m[0][1] - m[1][0]];
    if dot(axis, axis).sqrt() < 1e-9 {
        // A half turn: no stable axis; switch halfway.
        return if t < 0.5 { a } else { b };
    }
    let k = normalize(axis);
    let (s, c) = (angle * t).sin_cos();
    // Rodrigues' rotation of each axis.
    a.map(|v| {
        add(
            add(times(v, c), times(cross(k, v), s)),
            times(k, dot(k, v) * (1.0 - c)),
        )
    })
}

/// A convex solid's face planes (outward normal, offset) and centre.
fn planes(faces: &[Vec<V3>]) -> Vec<(V3, f64)> {
    faces
        .iter()
        .filter(|f| f.len() >= 3)
        .map(|f| {
            let n = normalize(cross(sub(f[1], f[0]), sub(f[2], f[0])));
            (n, dot(n, f[0]))
        })
        .collect()
}

/// How far from `centre` along `d` the surface of the convex body with
/// these planes is.
fn reach(planes: &[(V3, f64)], centre: V3, d: V3) -> f64 {
    planes
        .iter()
        .filter_map(|(n, e)| {
            let along = dot(*n, d);
            (along > 1e-12).then(|| (e - dot(*n, centre)) / along)
        })
        .fold(f64::INFINITY, f64::min)
        .max(0.0)
}

fn radial(a: &Prim3, b: &Prim3, t: f64) -> Vec<Prim3> {
    let (
        Prim3::Solid {
            centre: ca,
            axes,
            ball: ball_a,
            faces: fa,
            fill: pa,
            shade,
            opaque: oa,
            edges: ea,
        },
        Prim3::Solid {
            centre: cb,
            axes: axes_b,
            ball: ball_b,
            faces: fb,
            fill: pb,
            opaque: ob,
            edges: eb,
            ..
        },
    ) = (a, b)
    else {
        return Vec::new();
    };
    let (qa, qb) = (planes(fa), planes(fb));
    let centre = lerp3(*ca, *cb, t);
    // Where the surface is along direction d, at t.
    let at = |d: V3| {
        // A ball's reach is its radius (its faces only approximate it).
        let (ra, rb) = (
            ball_a.unwrap_or_else(|| reach(&qa, *ca, d)),
            ball_b.unwrap_or_else(|| reach(&qb, *cb, d)),
        );
        add(centre, times(d, ra + (rb - ra) * t))
    };
    // The direction grid: a cube's faces in a frame turning from the first
    // solid's own to the second's, as fine as a sphere's own grid, so each
    // end is drawn on the grid it is drawn on at rest.
    let frame = turning(axes.map(normalize), axes_b.map(normalize), t);
    let n = [fa.len(), fb.len()]
        .into_iter()
        .filter_map(|count| {
            let n = ((count / 6) as f64).sqrt().round() as usize;
            (n >= 2 && 6 * n * n == count).then_some(n)
        })
        .max()
        .unwrap_or(GRID);
    let direction = |q: V3| {
        normalize(add(
            add(times(frame[0], q[0]), times(frame[1], q[1])),
            times(frame[2], q[2]),
        ))
    };
    let faces: Vec<Vec<V3>> = cube_grid(n)
        .into_iter()
        .map(|quad| quad.into_iter().map(|q| at(direction(q))).collect())
        .collect();
    // Edges ride the surface: the first solid's fade out as the second's
    // fade in, each keeping its own faces' normals to decide when it shows.
    let mut edges = Vec::new();
    for (list, from, k) in [(ea, *ca, 1.0 - t), (eb, *cb, t)] {
        if k <= 0.0 {
            continue;
        }
        for e in list {
            let n = 8;
            let point = |s: f64| at(normalize(sub(lerp3(e.a, e.b, s), from)));
            let mut paint = e.paint;
            paint.rgba[3] *= k as f32;
            for i in 0..n {
                edges.push(crate::space::Edge3 {
                    a: point(i as f64 / n as f64),
                    b: point((i + 1) as f64 / n as f64),
                    normals: e.normals.clone(),
                    paint,
                    width: e.width,
                });
            }
        }
    }
    vec![Prim3::Solid {
        centre,
        axes: frame,
        ball: None,
        faces,
        fill: lerp_paint(*pa, *pb, t),
        shade: *shade,
        opaque: *oa && *ob,
        edges,
    }]
}

/// Two chains of segments (a curve's pieces), resampled to as many pieces
/// and blended point by point.
fn chains(a: &[Prim3], b: &[Prim3], t: f64) -> Vec<Prim3> {
    let points = |prims: &[Prim3]| -> (Vec<V3>, Paint, f64) {
        let mut out = Vec::new();
        let (mut paint, mut width) = (Paint::WHITE, 0.0);
        for p in prims {
            if let Prim3::Segment {
                a,
                b,
                paint: c,
                width: w,
            } = p
            {
                if out.is_empty() {
                    out.push(*a);
                }
                out.push(*b);
                paint = *c;
                width = *w;
            }
        }
        (out, paint, width)
    };
    let (pa, ca, wa) = points(a);
    let (pb, cb, wb) = points(b);
    let n = (pa.len().max(pb.len()) - 1).max(1);
    let sample = |pts: &[V3], s: f64| {
        let x = s * (pts.len() - 1) as f64;
        let i = (x.floor() as usize).min(pts.len().saturating_sub(2));
        lerp3(pts[i], pts[(i + 1).min(pts.len() - 1)], x - i as f64)
    };
    let paint = lerp_paint(ca, cb, t);
    let width = wa + (wb - wa) * t;
    let at = |s: f64| lerp3(sample(&pa, s), sample(&pb, s), t);
    (0..n)
        .map(|i| Prim3::Segment {
            a: at(i as f64 / n as f64),
            b: at((i + 1) as f64 / n as f64),
            paint,
            width,
        })
        .collect()
}
