//! Solids in 3D views: cubes (boxes), prisms, cylinders, cones, spheres
//! and the five regular polyhedra, as shaded faces with optional edges.
//!
//! Faces are wound counter-clockwise seen from outside (their normal points
//! out). A solid goes to its view as one primitive (`Prim3::Solid`): the
//! view leaves out an opaque solid's faces turned away from the camera, and
//! draws each edge when a face it borders is seen.

use std::sync::OnceLock;

use crate::display::Paint;
use crate::document::Value;
use crate::draw::DrawContext;
use crate::scene::NodeState;
use crate::space::{Prim3, V3, v3};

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

fn normalize(a: V3) -> V3 {
    let l = length(a);
    if l > 0.0 { times(a, 1.0 / l) } else { a }
}

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn paint(node: &NodeState, name: &str) -> Option<Paint> {
    match node.prop(name) {
        Some(Value::Text(s)) => Paint::parse(s),
        _ => None,
    }
}

/// A solid's surface in its own coordinates (centred on the origin):
/// convex faces, counter-clockwise from outside, and its edges.
pub struct Body {
    pub faces: Vec<Vec<V3>>,
    pub edges: Vec<(V3, V3)>,
}

/// Turn `p` by `rotate` (degrees): about x, then y, then z (axes fixed in
/// the view).
pub fn turn(p: V3, rotate: V3) -> V3 {
    let [ax, ay, az] = rotate.map(f64::to_radians);
    let (s, c) = ax.sin_cos();
    let p = [p[0], c * p[1] - s * p[2], s * p[1] + c * p[2]];
    let (s, c) = ay.sin_cos();
    let p = [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]];
    let (s, c) = az.sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
}

/// Where a point of a solid's own coordinates sits in its view: grown by
/// `created` (it grows from its centre while being created), turned by
/// `rotate`, moved to `pos`.
pub fn placer(node: &NodeState) -> impl Fn(V3) -> V3 {
    let pos = node.prop("pos").and_then(v3).unwrap_or([0.0; 3]);
    let rotate = node.prop("rotate").and_then(v3).unwrap_or([0.0; 3]);
    let grow = node.created.clamp(0.0, 1.0);
    move |p| add(pos, turn(times(p, grow), rotate))
}

/// [`placer`] for a body whose middle sits at `origin` of the node's own
/// coordinates (a mesh's points need not surround its `pos`): it grows
/// from that middle, and `rotate` still turns it about `pos`.
pub fn placer_about(node: &NodeState, origin: V3) -> impl Fn(V3) -> V3 {
    let pos = node.prop("pos").and_then(v3).unwrap_or([0.0; 3]);
    let rotate = node.prop("rotate").and_then(v3).unwrap_or([0.0; 3]);
    let grow = node.created.clamp(0.0, 1.0);
    move |p| add(pos, turn(add(origin, times(p, grow)), rotate))
}

/// The node's solid as one view primitive; `ball` is a sphere's radius.
pub fn draw(node: &NodeState, body: &Body, ball: Option<f64>) -> Vec<Prim3> {
    draw_placed(node, body, ball, &placer(node))
}

/// [`draw`] with the body's points placed by `place` (which takes the
/// body's middle, its origin, to the solid's centre).
pub fn draw_placed(
    node: &NodeState,
    body: &Body,
    ball: Option<f64>,
    place: &dyn Fn(V3) -> V3,
) -> Vec<Prim3> {
    let fill = paint(node, "color").unwrap_or(Paint::WHITE);
    let shade = !matches!(node.prop("shade"), Some(Value::Bool(false)));
    let opaque =
        fill.rgba[3] >= 0.999 && number(node, "opacity", 1.0) >= 0.999 && node.alpha >= 0.999;
    let faces: Vec<Vec<V3>> = body
        .faces
        .iter()
        .map(|f| f.iter().map(|p| place(*p)).collect())
        .collect();
    let normal = |f: &Vec<V3>| normalize(cross(sub(f[1], f[0]), sub(f[2], f[0])));
    let near = |a: V3, b: V3| length(sub(a, b)) < 1e-9;
    let edge = paint(node, "edges")
        .filter(|p| p.rgba[3] > 0.0)
        .map(|p| (p, number(node, "edgeWidth", 0.02)));
    // Each edge with the normals of the faces it borders.
    let edges = match edge {
        Some((paint, width)) => body
            .edges
            .iter()
            .map(|&(a, b)| {
                let (a, b) = (place(a), place(b));
                let normals = faces
                    .iter()
                    .filter(|f| f.iter().any(|p| near(*p, a)) && f.iter().any(|p| near(*p, b)))
                    .map(normal)
                    .collect();
                crate::space::Edge3 {
                    a,
                    b,
                    normals,
                    paint,
                    width,
                }
            })
            .collect(),
        None => Vec::new(),
    };
    let centre = place([0.0; 3]);
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|a| sub(place(a), centre));
    vec![Prim3::Solid {
        centre,
        axes,
        ball: ball.map(|r| r * node.created.clamp(0.0, 1.0)),
        faces,
        fill,
        shade,
        opaque,
        edges,
    }]
}

/// A box `size` across.
pub fn cuboid(size: V3) -> Body {
    let [x, y, z] = size.map(|s| s / 2.0);
    let p = |i: u8| {
        [
            if i & 1 == 0 { -x } else { x },
            if i & 2 == 0 { -y } else { y },
            if i & 4 == 0 { -z } else { z },
        ]
    };
    // Counter-clockwise from outside.
    let faces: Vec<Vec<V3>> = [
        [0, 2, 3, 1], // bottom (-z)
        [4, 5, 7, 6], // top (+z)
        [0, 1, 5, 4], // -y
        [2, 6, 7, 3], // +y
        [0, 4, 6, 2], // -x
        [1, 3, 7, 5], // +x
    ]
    .iter()
    .map(|f| f.iter().map(|&i| p(i)).collect())
    .collect();
    let edges = (0..8u8)
        .flat_map(|i| [1u8, 2, 4].map(move |bit| (i, i | bit)))
        .filter(|(i, j)| i != j)
        .map(|(i, j)| (p(i), p(j)))
        .collect();
    Body { faces, edges }
}

/// A prism or a cone (`top` 0): an `n`-sided base of `radius` around the
/// z axis at -height/2 and its copy scaled by `top` at +height/2.
pub fn ring_solid(n: usize, radius: f64, height: f64, top: f64, round: bool) -> Body {
    let n = n.max(3);
    let (z0, z1) = (-height / 2.0, height / 2.0);
    let at = |k: usize, r: f64, z: f64| {
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        [r * a.cos(), r * a.sin(), z]
    };
    let mut faces = Vec::new();
    let mut edges = Vec::new();
    for k in 0..n {
        let (a, b) = (at(k, radius, z0), at(k + 1, radius, z0));
        if top > 0.0 {
            let (c, d) = (at(k + 1, radius * top, z1), at(k, radius * top, z1));
            faces.push(vec![a, b, c, d]);
            edges.push((d, c));
            if !round {
                edges.push((a, d));
            }
        } else {
            faces.push(vec![a, b, [0.0, 0.0, z1]]);
        }
        edges.push((a, b));
    }
    // Caps: the base seen from below runs clockwise around +z.
    faces.push((0..n).rev().map(|k| at(k, radius, z0)).collect());
    if top > 0.0 {
        faces.push((0..n).map(|k| at(k, radius * top, z1)).collect());
    }
    Body { faces, edges }
}

/// The six faces of a cube as `n` x `n` grids of points on the cube
/// [-1, 1]^3, each quad counter-clockwise from outside: the directions a
/// sphere and 3D morphs sample.
pub fn cube_grid(n: usize) -> Vec<Vec<V3>> {
    let n = n.max(1);
    // (normal axis, sign, u axis, v axis) with u x v along the normal.
    let faces = [
        (0, 1.0, 1, 2),
        (0, -1.0, 2, 1),
        (1, 1.0, 2, 0),
        (1, -1.0, 0, 2),
        (2, 1.0, 0, 1),
        (2, -1.0, 1, 0),
    ];
    let mut out = Vec::new();
    for (axis, sign, u, v) in faces {
        let at = |i: usize, j: usize| {
            let mut p = [0.0; 3];
            p[axis] = sign;
            p[u] = -1.0 + 2.0 * i as f64 / n as f64;
            p[v] = -1.0 + 2.0 * j as f64 / n as f64;
            p
        };
        for j in 0..n {
            for i in 0..n {
                out.push(vec![at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
    }
    out
}

/// A sphere of `radius`: a cube's faces, `n` x `n` each, pushed out onto
/// it (no poles).
pub fn sphere(radius: f64, n: usize) -> Body {
    let faces = cube_grid(n)
        .into_iter()
        .map(|q| q.into_iter().map(|p| times(normalize(p), radius)).collect())
        .collect();
    Body {
        faces,
        edges: Vec::new(),
    }
}

/// The regular polyhedra by name.
pub const POLYHEDRA: &[&str] = &[
    "tetrahedron",
    "cube",
    "octahedron",
    "dodecahedron",
    "icosahedron",
];

/// A regular polyhedron's vertices on the unit sphere.
fn polyhedron_vertices(kind: &str) -> Vec<V3> {
    let phi = (1.0 + 5f64.sqrt()) / 2.0;
    let signs = [1.0, -1.0];
    let mut v: Vec<V3> = Vec::new();
    match kind {
        "tetrahedron" => {
            v = vec![
                [1.0, 1.0, 1.0],
                [1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [-1.0, -1.0, 1.0],
            ];
        }
        "cube" => {
            for a in signs {
                for b in signs {
                    for c in signs {
                        v.push([a, b, c]);
                    }
                }
            }
        }
        "octahedron" => {
            for s in signs {
                v.extend([[s, 0.0, 0.0], [0.0, s, 0.0], [0.0, 0.0, s]]);
            }
        }
        "icosahedron" => {
            for a in signs {
                for b in signs {
                    v.extend([[0.0, a, b * phi], [a, b * phi, 0.0], [b * phi, 0.0, a]]);
                }
            }
        }
        _ => {
            // Dodecahedron.
            for a in signs {
                for b in signs {
                    for c in signs {
                        v.push([a, b, c]);
                    }
                    v.extend([
                        [0.0, a / phi, b * phi],
                        [a / phi, b * phi, 0.0],
                        [a * phi, 0.0, b / phi],
                    ]);
                }
            }
        }
    }
    v.into_iter().map(normalize).collect()
}

/// The faces of the convex hull of `points` (all on its surface): every
/// plane through three of them with all the others behind it, its points
/// ordered counter-clockwise from outside.
pub fn hull(points: &[V3]) -> Vec<Vec<V3>> {
    let n = points.len();
    let mut planes: Vec<(V3, f64)> = Vec::new();
    let eps = 1e-9;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let normal = cross(sub(points[j], points[i]), sub(points[k], points[i]));
                if length(normal) < 1e-12 {
                    continue;
                }
                let mut normal = normalize(normal);
                let mut d = dot(normal, points[i]);
                if d < 0.0 {
                    normal = times(normal, -1.0);
                    d = -d;
                }
                if points.iter().all(|p| dot(normal, *p) <= d + eps)
                    && !planes
                        .iter()
                        .any(|(m, e)| length(sub(*m, normal)) < 1e-6 && (e - d).abs() < 1e-6)
                {
                    planes.push((normal, d));
                }
            }
        }
    }
    planes
        .into_iter()
        .map(|(normal, d)| {
            let mut face: Vec<V3> = points
                .iter()
                .copied()
                .filter(|p| (dot(normal, *p) - d).abs() < 1e-6)
                .collect();
            let centre = times(
                face.iter().fold([0.0; 3], |a, p| add(a, *p)),
                1.0 / face.len() as f64,
            );
            let x = normalize(sub(face[0], centre));
            let y = cross(normal, x);
            face.sort_by(|a, b| {
                let angle = |p: &V3| {
                    let q = sub(*p, centre);
                    dot(q, y).atan2(dot(q, x))
                };
                angle(a).total_cmp(&angle(b))
            });
            face
        })
        .collect()
}

/// A regular polyhedron of circumradius 1: its faces and edges, worked out
/// once from its vertices.
pub fn polyhedron(kind: &str) -> &'static Body {
    static BODIES: OnceLock<Vec<Body>> = OnceLock::new();
    let bodies = BODIES.get_or_init(|| {
        POLYHEDRA
            .iter()
            .map(|kind| {
                let faces = hull(&polyhedron_vertices(kind));
                let mut edges: Vec<(V3, V3)> = Vec::new();
                for face in &faces {
                    for i in 0..face.len() {
                        let (a, b) = (face[i], face[(i + 1) % face.len()]);
                        if !edges.iter().any(|&(p, q)| {
                            (length(sub(p, a)) < 1e-9 && length(sub(q, b)) < 1e-9)
                                || (length(sub(p, b)) < 1e-9 && length(sub(q, a)) < 1e-9)
                        }) {
                            edges.push((a, b));
                        }
                    }
                }
                Body { faces, edges }
            })
            .collect()
    });
    let i = POLYHEDRA.iter().position(|k| *k == kind).unwrap_or(1);
    &bodies[i]
}

fn scaled(body: &Body, k: V3) -> Body {
    let s = |p: V3| [p[0] * k[0], p[1] * k[1], p[2] * k[2]];
    Body {
        faces: body
            .faces
            .iter()
            .map(|f| f.iter().map(|p| s(*p)).collect())
            .collect(),
        edges: body.edges.iter().map(|&(a, b)| (s(a), s(b))).collect(),
    }
}

fn segments(node: &NodeState, fallback: f64) -> usize {
    number(node, "resolution", fallback)
        .round()
        .clamp(3.0, 120.0) as usize
}

pub fn cube_prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let size = node.prop("size").and_then(v3).unwrap_or([1.0; 3]);
    draw(node, &cuboid(size), None)
}

pub fn prism_prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let n = number(node, "sides", 6.0).round().clamp(3.0, 64.0) as usize;
    let body = ring_solid(
        n,
        number(node, "radius", 1.0),
        number(node, "height", 1.0),
        1.0,
        false,
    );
    draw(node, &body, None)
}

pub fn cylinder_prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let body = ring_solid(
        segments(node, 32.0),
        number(node, "radius", 1.0),
        number(node, "height", 1.0),
        1.0,
        true,
    );
    draw(node, &body, None)
}

pub fn cone_prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let body = ring_solid(
        segments(node, 32.0),
        number(node, "radius", 1.0),
        number(node, "height", 1.0),
        0.0,
        true,
    );
    draw(node, &body, None)
}

pub fn sphere_prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let n = segments(node, 64.0);
    let r = number(node, "radius", 1.0);
    draw(node, &sphere(r, (n / 4).max(2)), Some(r))
}

pub fn polyhedron_prims(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let kind = match node.prop("kind") {
        Some(Value::Text(k)) => k.as_str(),
        _ => "cube",
    };
    let r = number(node, "radius", 1.0);
    draw(node, &scaled(polyhedron(kind), [r; 3]), None)
}
