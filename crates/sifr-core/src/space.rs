//! 3D: a `view3d` node is a viewport placed in the 2D scene, with a camera
//! that orbits a target. Nodes with a `view` prop are its members: their
//! geometry functions return 3D primitives, which the view projects, sorts
//! back to front (painter's algorithm) and draws as ordinary 2D paths, each
//! under its member's id. Renderers never see 3D.
//!
//! Coordinates are right-handed with z up. The camera:
//! - `d = (cos p cos y, cos p sin y, sin p)` points from the target to the
//!   camera (yaw `y`, pitch `p`);
//! - right `r = (-sin y, cos y, 0)` depends on yaw alone, so looking
//!   straight down or up is not degenerate;
//! - up `u = r × f` with forward `f = -d`.
//!
//! A point `q` from the target lands at `(q·r, q·u)` (times `scale` and,
//! with a `distance`, perspective `D / (D - q·d)`), and `q·d` is how near it
//! is to the camera.

use crate::display::{Paint, Path};
use crate::document::Value;
use crate::draw::{self, DrawContext, Painter};
use crate::scene::NodeState;
use crate::typeset::{self, Formula};

pub type V3 = [f64; 3];

/// What a member's geometry function returns.
pub type Geometry3dFn = fn(&DrawContext<'_>, &NodeState) -> Vec<Prim3>;

/// A 3D primitive, before projection.
#[derive(Debug, Clone, PartialEq)]
pub enum Prim3 {
    /// A flat polygon. `shade` darkens it by how much it faces away from
    /// the light. `stroke` is (paint, width in scene units).
    Polygon {
        points: Vec<V3>,
        fill: Option<Paint>,
        stroke: Option<(Paint, f64)>,
        shade: bool,
        /// Part of an opaque solid, wound counter-clockwise from outside:
        /// left out when it faces away from the camera.
        cull: bool,
    },
    /// A line segment; width in scene units.
    Segment {
        a: V3,
        b: V3,
        paint: Paint,
        width: f64,
    },
    /// A convex solid, sorted as one by its centre and drawn whole: its
    /// faces (counter-clockwise from outside) facing away first if it can
    /// be seen through (else left out), then those facing the camera, then
    /// its edges that border a face the camera sees.
    Solid {
        centre: V3,
        /// Its own x, y and z axes as placed (turned and grown), for
        /// morphs.
        axes: [V3; 3],
        /// A ball: its radius (its faces only approximate it), for morphs.
        ball: Option<f64>,
        faces: Vec<Vec<V3>>,
        fill: Paint,
        shade: bool,
        /// Opaque: faces turned away are never seen.
        opaque: bool,
        /// Each edge with the normals of the faces it borders, its paint
        /// and width (scene units).
        edges: Vec<Edge3>,
    },
    /// A round dot facing the camera; radius in scene units.
    Dot { p: V3, radius: f64, paint: Paint },
    /// A formula drawn flat on top of everything (tick numbers, axis
    /// names), centred at the point plus `shift` (scene units, 2D).
    Label {
        at: V3,
        shift: [f64; 2],
        formula: Formula,
        size: f64,
        paint: Paint,
    },
}

/// A solid's edge: its ends, the normals of the faces it borders (it is
/// seen when one of them faces the camera), its paint and width.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge3 {
    pub a: V3,
    pub b: V3,
    pub normals: Vec<V3>,
    pub paint: Paint,
    pub width: f64,
}

pub(crate) fn v3(v: &Value) -> Option<V3> {
    match v.as_vector()? {
        [x, y, z] => Some([*x, *y, *z]),
        _ => None,
    }
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn times(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(crate) fn normalize(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// A polygon's normal from all its corners (Newell's sum), pointing at
/// whoever sees it wound counter-clockwise; not of unit length. A quad
/// that is not quite flat (a sphere's) gets the normal of its middle,
/// where its first three corners alone would tilt it.
pub(crate) fn normal_of(points: &[V3]) -> V3 {
    let mut n = [0.0; 3];
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

/// How bright the view's light leaves a face with this normal: both sides
/// are lit alike, and a face turned from the light keeps a third.
fn lit_by(light: V3, points: &[V3]) -> f64 {
    0.35 + 0.65 * dot(normalize(normal_of(points)), light).abs()
}

/// A camera's axes for `yaw`, `pitch` and `roll` (degrees): `right` and
/// `up` across the picture, and `toward`, from the target to the camera.
pub(crate) fn basis(yaw: f64, pitch: f64, roll: f64) -> (V3, V3, V3) {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    let toward = [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()];
    let mut right = [-y.sin(), y.cos(), 0.0];
    let forward = [-toward[0], -toward[1], -toward[2]];
    let mut up = cross(right, forward);
    // Rolled about the line of sight: the picture turns counter-clockwise.
    let roll = roll.to_radians();
    if roll != 0.0 && roll.is_finite() {
        let (s, c) = roll.sin_cos();
        (right, up) = (
            sub(times(right, c), times(up, s)),
            add(times(right, s), times(up, c)),
        );
    }
    (right, up, toward)
}

/// A view3d's camera, mapping 3D points to 2D scene units in the view's
/// frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3 {
    pub pos: [f64; 2],
    pub scale: f64,
    pub target: V3,
    pub right: V3,
    pub up: V3,
    /// From the target towards the camera.
    pub toward: V3,
    /// 0: orthographic.
    pub distance: f64,
    pub light: V3,
}

impl Camera3 {
    pub fn of(view: &NodeState) -> Option<Camera3> {
        let num = |name, fallback| {
            view.prop(name)
                .and_then(Value::as_number)
                .unwrap_or(fallback)
        };
        let pos = match view.prop("pos")?.as_vector()? {
            [x, y] => [*x, *y],
            _ => return None,
        };
        let (right, up, toward) = basis(num("yaw", 30.0), num("pitch", 25.0), num("roll", 0.0));
        Some(Camera3 {
            pos,
            scale: num("scale", 1.0),
            target: view.prop("target").and_then(v3).unwrap_or([0.0; 3]),
            right,
            up,
            toward,
            distance: num("distance", 0.0).max(0.0),
            light: normalize(view.prop("light").and_then(v3).unwrap_or([1.0, 0.5, 2.0])),
        })
    }

    /// The 2D scene point and nearness (larger is nearer the camera), or
    /// `None` for a point at or behind a perspective camera.
    pub fn project(&self, p: V3) -> Option<([f64; 2], f64)> {
        if !p.iter().all(|c| c.is_finite()) {
            return None;
        }
        let q = sub(p, self.target);
        let near = dot(q, self.toward);
        let k = if self.distance > 0.0 {
            let ahead = self.distance - near;
            if ahead <= self.distance * 0.02 {
                return None;
            }
            self.distance / ahead
        } else {
            1.0
        };
        let s = self.scale * k;
        Some((
            [
                self.pos[0] + s * dot(q, self.right),
                self.pos[1] + s * dot(q, self.up),
            ],
            near,
        ))
    }
}

/// What a drag of a 3D point keeps: see [`Camera3::unproject`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lock {
    /// Move parallel to the screen, at the point's own depth.
    #[default]
    View,
    /// Move along the x, y or z axis (0, 1, 2) only.
    Axis(usize),
    /// Move in the plane through the point without this axis: `Plane(2)`
    /// keeps z, so the point slides parallel to the floor.
    Plane(usize),
}

impl Lock {
    /// The names [`Lock::parse`] accepts.
    pub const NAMES: [&'static str; 7] = ["view", "x", "y", "z", "yz", "xz", "xy"];

    pub fn parse(name: &str) -> Option<Lock> {
        Some(match name {
            "view" => Lock::View,
            "x" => Lock::Axis(0),
            "y" => Lock::Axis(1),
            "z" => Lock::Axis(2),
            "yz" => Lock::Plane(0),
            "xz" => Lock::Plane(1),
            "xy" => Lock::Plane(2),
            _ => return None,
        })
    }

    /// [`Lock::parse`], as a problem naming the choices.
    pub fn named(name: &str) -> Result<Lock, crate::error::Problem> {
        Lock::parse(name).ok_or_else(|| {
            crate::error::Problem::new("invalid", format!("unknown lock `{name}`")).with_hint(
                format!(
                    "locks are: {} (view keeps the depth, x/y/z an axis, yz/xz/xy a plane)",
                    Lock::NAMES.join(", ")
                ),
            )
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Lock::View => "view",
            Lock::Axis(i) => ["x", "y", "z"][i.min(2)],
            Lock::Plane(i) => ["yz", "xz", "xy"][i.min(2)],
        }
    }
}

impl Camera3 {
    /// The 3D points that project to the view-local 2D point `s`, as a ray
    /// (origin, direction): from the camera through `s` with perspective,
    /// else straight into the screen.
    pub fn ray(&self, s: [f64; 2]) -> (V3, V3) {
        let a = (s[0] - self.pos[0]) / self.scale;
        let b = (s[1] - self.pos[1]) / self.scale;
        // The point at the target's depth, where perspective scales by 1.
        let at = add(self.target, add(times(self.right, a), times(self.up, b)));
        if self.distance > 0.0 {
            let eye = add(self.target, times(self.toward, self.distance));
            (eye, sub(at, eye))
        } else {
            (at, times(self.toward, -1.0))
        }
    }

    /// Where dragging the 3D point `p` to the view-local 2D point `s` puts
    /// it, keeping what `lock` keeps. `None` when the lock cannot follow the
    /// pointer: an axis pointing at the camera, a plane seen edge-on, or a
    /// point that would land behind the camera.
    pub fn unproject(&self, p: V3, s: [f64; 2], lock: Lock) -> Option<V3> {
        let (o, w) = self.ray(s);
        let ahead = |t: f64| self.distance <= 0.0 || t > 0.0;
        let ww = dot(w, w);
        // The ray meets the plane through p with normal n.
        let meet = |n: V3| {
            let along = dot(w, n);
            if along.abs() < 1e-6 * ww.sqrt() {
                return None;
            }
            let t = dot(sub(p, o), n) / along;
            ahead(t).then(|| add(o, times(w, t)))
        };
        let axis = |i: usize| {
            let mut e = [0.0; 3];
            e[i.min(2)] = 1.0;
            e
        };
        let q = match lock {
            Lock::View => meet(self.toward)?,
            Lock::Plane(i) => {
                let mut q = meet(axis(i))?;
                q[i.min(2)] = p[i.min(2)];
                q
            }
            Lock::Axis(i) => {
                // The point of the line p + k e nearest the ray.
                let i = i.min(2);
                let r = sub(p, o);
                let ew = w[i];
                let across = ww - ew * ew;
                if across < 1e-6 * ww {
                    return None;
                }
                let k = (ew * dot(w, r) - r[i] * ww) / across;
                if !ahead((dot(w, r) + k * ew) / ww) {
                    return None;
                }
                let mut q = p;
                q[i] = p[i] + k;
                q
            }
        };
        (q.iter().all(|c| c.is_finite()) && self.project(q).is_some()).then_some(q)
    }

    /// [`Camera3::unproject`] for a point inside `frame` (the `group3d`s
    /// it is in): `p` and the result are in the frame's own coordinates,
    /// and an axis or plane lock means the frame's own axis or plane.
    /// `None` too when the frame flattens space.
    pub fn unproject_in(&self, frame: &Frame3, p: V3, s: [f64; 2], lock: Lock) -> Option<V3> {
        if frame.is_identity() {
            return self.unproject(p, s, lock);
        }
        let undo = frame.inverse()?;
        let at = frame.apply(p);
        let (o, w) = self.ray(s);
        let ahead = |t: f64| self.distance <= 0.0 || t > 0.0;
        let ww = dot(w, w);
        // The ray meets the plane through the point with unit normal n.
        let meet = |n: V3| {
            let along = dot(w, n);
            if along.abs() < 1e-6 * ww.sqrt() {
                return None;
            }
            let t = dot(sub(at, o), n) / along;
            ahead(t).then(|| add(o, times(w, t)))
        };
        let axis = |i: usize| {
            let mut e = [0.0; 3];
            e[i.min(2)] = 1.0;
            frame.turn(e)
        };
        let seen = match lock {
            Lock::View => meet(self.toward)?,
            // The plane of the frame's other two axes.
            Lock::Plane(i) => {
                let i = i.min(2);
                meet(normalize(cross(axis((i + 1) % 3), axis((i + 2) % 3))))?
            }
            // The point of the line along the frame's axis nearest the ray.
            Lock::Axis(i) => {
                let d = axis(i);
                let (dd, wd) = (dot(d, d), dot(w, d));
                let r = sub(at, o);
                let across = ww * dd - wd * wd;
                if across < 1e-6 * ww * dd {
                    return None;
                }
                let k = (wd * dot(w, r) - dot(r, d) * ww) / across;
                if !ahead((dot(w, r) + k * wd) / ww) {
                    return None;
                }
                add(at, times(d, k))
            }
        };
        // Back in the frame, what the lock keeps is kept exactly.
        let mut q = undo.apply(seen);
        match lock {
            Lock::View => {}
            Lock::Plane(i) => q[i.min(2)] = p[i.min(2)],
            Lock::Axis(i) => {
                for j in (0..3).filter(|j| *j != i.min(2)) {
                    q[j] = p[j];
                }
            }
        }
        (q.iter().all(|c| c.is_finite()) && self.project(frame.apply(q)).is_some()).then_some(q)
    }
}

/// Move a member's primitives by its `pos`: surfaces, curves and axes are
/// drawn about their origin, and `pos` says where that origin goes.
fn shifted(node: &NodeState, mut prims: Vec<Prim3>) -> Vec<Prim3> {
    let Some(d) = node.prop("pos").and_then(v3) else {
        return prims;
    };
    if d == [0.0; 3] {
        return prims;
    }
    for prim in &mut prims {
        match prim {
            Prim3::Polygon { points, .. } => {
                for q in points {
                    *q = add(*q, d);
                }
            }
            Prim3::Segment { a, b, .. } => {
                *a = add(*a, d);
                *b = add(*b, d);
            }
            Prim3::Dot { p, .. } => *p = add(*p, d),
            Prim3::Label { at, .. } => *at = add(*at, d),
            Prim3::Solid {
                centre,
                faces,
                edges,
                ..
            } => {
                *centre = add(*centre, d);
                for q in faces.iter_mut().flatten() {
                    *q = add(*q, d);
                }
                for e in edges {
                    e.a = add(e.a, d);
                    e.b = add(e.b, d);
                }
            }
        }
    }
    prims
}

/// The view a member belongs to, and its camera.
pub fn camera_of<'a>(
    ctx: &'a DrawContext<'_>,
    member: &NodeState,
) -> Option<(&'a NodeState, Camera3)> {
    let Some(Value::Text(id)) = member.prop("view") else {
        return None;
    };
    let view = ctx.node(id)?;
    Some((view, Camera3::of(view)?))
}

/// A turn, stretch and move of 3D space, `p -> m p + t` (`m` by rows): how
/// a `group3d` carries its members' coordinates into its view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame3 {
    pub m: [V3; 3],
    pub t: V3,
}

impl Frame3 {
    pub const IDENTITY: Frame3 = Frame3 {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    pub fn is_identity(&self) -> bool {
        *self == Frame3::IDENTITY
    }

    /// Where a point goes.
    pub fn apply(&self, p: V3) -> V3 {
        add(self.turn(p), self.t)
    }

    /// Where a direction or a step goes (turned and stretched, not moved).
    pub fn turn(&self, v: V3) -> V3 {
        [dot(self.m[0], v), dot(self.m[1], v), dot(self.m[2], v)]
    }

    fn column(&self, k: usize) -> V3 {
        [self.m[0][k], self.m[1][k], self.m[2][k]]
    }

    fn from_columns(c: [V3; 3], t: V3) -> Frame3 {
        Frame3 {
            m: [
                [c[0][0], c[1][0], c[2][0]],
                [c[0][1], c[1][1], c[2][1]],
                [c[0][2], c[1][2], c[2][2]],
            ],
            t,
        }
    }

    /// `inner` first, then this frame.
    pub fn then(&self, inner: &Frame3) -> Frame3 {
        Frame3::from_columns(
            [0, 1, 2].map(|k| self.turn(inner.column(k))),
            self.apply(inner.t),
        )
    }

    /// Negative when the frame mirrors space.
    pub fn det(&self) -> f64 {
        dot(self.m[0], cross(self.m[1], self.m[2]))
    }

    /// The frame that undoes this one, or `None` when it flattens space
    /// (a matrix without an inverse, a scale of 0).
    pub fn inverse(&self) -> Option<Frame3> {
        let d = self.det();
        let size = self.m.iter().flatten().fold(0.0f64, |a, c| a.max(c.abs()));
        if !d.is_finite() || d.abs() <= 1e-12 * size.powi(3) {
            return None;
        }
        let rows = [
            cross(self.m[1], self.m[2]),
            cross(self.m[2], self.m[0]),
            cross(self.m[0], self.m[1]),
        ]
        .map(|c| times(c, 1.0 / d));
        // The rows above are the inverse's columns.
        let undo = Frame3::from_columns(rows, [0.0; 3]);
        Some(Frame3 {
            m: undo.m,
            t: times(undo.turn(self.t), -1.0),
        })
    }

    /// A `group3d`'s own frame: its `matrix`, then its `scale`, `rotate`
    /// (degrees about x, then y, then z) and `pos`.
    pub fn of_group(g: &NodeState) -> Frame3 {
        let vector = |name: &str| g.prop(name).and_then(v3).unwrap_or([0.0; 3]);
        let scale = g
            .prop("scale")
            .and_then(Value::as_number)
            .filter(|s| s.is_finite())
            .unwrap_or(1.0);
        let matrix = match g.prop("matrix").and_then(Value::as_vector) {
            Some(m) if m.len() == 9 && m.iter().all(|c| c.is_finite()) => Frame3 {
                m: [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]],
                t: [0.0; 3],
            },
            _ => Frame3::IDENTITY,
        };
        let rotate = vector("rotate");
        Frame3::from_columns(
            [0, 1, 2].map(|k| crate::solids::turn(times(matrix.column(k), scale), rotate)),
            vector("pos"),
        )
    }
}

/// The frame the coordinates of a view's member (or of a `group3d`) are
/// in: the `group3d`s it is in, the innermost applied first. The identity
/// outside any.
pub fn frame_of(ctx: &DrawContext<'_>, node: &NodeState) -> Frame3 {
    let mut frame = Frame3::IDENTITY;
    let mut parent = node.parent.as_ref();
    let mut depth = 0;
    while let Some(id) = parent {
        let Some(g) = ctx.node(id.as_str()) else {
            break;
        };
        // Only a group of a 3D view (it names its `view`) carries a frame.
        if !matches!(g.prop("view"), Some(Value::Text(_))) || depth > ctx.scene.nodes.len() {
            break; // validation rejects group cycles; stay safe anyway
        }
        depth += 1;
        let own = Frame3::of_group(g);
        frame = if frame.is_identity() {
            own
        } else {
            own.then(&frame)
        };
        parent = g.parent.as_ref();
    }
    frame
}

/// The plane of a 3D view a 2D node stands on: the xy plane of the
/// `group3d` it is in, as that group is placed.
pub struct Plane3<'a> {
    pub view: &'a NodeState,
    pub camera: Camera3,
    /// From the plane's own (x, y, 0) to the view's 3D space.
    pub frame: Frame3,
}

impl Plane3<'_> {
    /// The 3D point of a point of the plane.
    pub fn lift(&self, q: [f64; 2]) -> V3 {
        self.frame.apply([q[0], q[1], 0.0])
    }

    /// Where the view draws a point of the plane, in the view's own 2D
    /// frame; `None` behind a camera with perspective.
    pub fn project(&self, q: [f64; 2]) -> Option<[f64; 2]> {
        self.camera.project(self.lift(q)).map(|(s, _)| s)
    }

    /// The point of the plane drawn at `s`: where the ray through it meets
    /// the plane. `None` for a plane seen edge-on (or flattened by its
    /// group), or met behind the camera.
    pub fn unproject(&self, s: [f64; 2]) -> Option<[f64; 2]> {
        let (o, w) = self.camera.ray(s);
        let (u, v) = (self.frame.column(0), self.frame.column(1));
        let n = cross(u, v);
        let along = dot(w, n);
        if along.abs() <= 1e-9 * (dot(w, w) * dot(n, n)).sqrt() {
            return None;
        }
        let t = dot(sub(self.frame.t, o), n) / along;
        if self.camera.distance > 0.0 && t <= 0.0 {
            return None;
        }
        // The hit as a combination of the plane's two axes.
        let hit = sub(add(o, times(w, t)), self.frame.t);
        let (uu, uv, vv) = (dot(u, u), dot(u, v), dot(v, v));
        let det = uu * vv - uv * uv;
        let (hu, hv) = (dot(hit, u), dot(hit, v));
        let q = [(hu * vv - hv * uv) / det, (hv * uu - hu * uv) / det];
        q.iter().all(|c| c.is_finite()).then_some(q)
    }

    /// Without perspective, evenly spaced points of the plane are drawn
    /// evenly spaced.
    pub fn is_even(&self) -> bool {
        self.camera.distance <= 0.0
    }
}

/// The plane a 2D node stands on: of the nearest `group3d` around it,
/// through any 2D groups in between. `None` for a node in the frame, and
/// for what lives in a 3D view itself (a member, a `group3d`).
pub fn plane_of<'a>(ctx: &'a DrawContext<'_>, node: &NodeState) -> Option<Plane3<'a>> {
    if matches!(node.prop("view"), Some(Value::Text(_))) {
        return None;
    }
    let mut parent = node.parent.as_ref();
    for _ in 0..=ctx.scene.nodes.len() {
        let g = ctx.node(parent?.as_str())?;
        if let Some((view, camera)) = camera_of(ctx, g) {
            let (own, outer) = (Frame3::of_group(g), frame_of(ctx, g));
            let mut frame = if outer.is_identity() {
                own
            } else {
                outer.then(&own)
            };
            // Upright towards the camera, about the group's origin.
            if matches!(g.prop("face"), Some(Value::Text(face)) if face == "camera") {
                let size = |k: usize| dot(frame.column(k), frame.column(k)).sqrt();
                frame = Frame3::from_columns(
                    [
                        times(camera.right, size(0)),
                        times(camera.up, size(1)),
                        times(camera.toward, size(2)),
                    ],
                    frame.t,
                );
            }
            return Some(Plane3 {
                view,
                camera,
                frame,
            });
        }
        parent = g.parent.as_ref();
    }
    None
}

/// Carry a member's primitives through the frame of its groups. A solid
/// stays a convex solid: its faces keep facing out (turned over under a
/// mirror), and it is a ball only while the frame keeps it round.
fn framed(prims: &mut [Prim3], f: &Frame3) {
    let undo = f.inverse();
    let mirrored = f.det() < 0.0;
    let columns = [f.column(0), f.column(1), f.column(2)];
    let stretch = dot(columns[0], columns[0]).sqrt();
    let round = columns
        .iter()
        .all(|c| (dot(*c, *c).sqrt() - stretch).abs() <= 1e-9 * stretch)
        && [(0, 1), (1, 2), (0, 2)]
            .iter()
            .all(|&(i, j)| dot(columns[i], columns[j]).abs() <= 1e-9 * stretch * stretch);
    // A normal goes by the inverse's transpose, so it stays a normal.
    let normal = |n: V3| match &undo {
        Some(u) => normalize([
            dot(u.column(0), n),
            dot(u.column(1), n),
            dot(u.column(2), n),
        ]),
        None => n,
    };
    for prim in prims {
        match prim {
            Prim3::Polygon { points, .. } => {
                for q in points.iter_mut() {
                    *q = f.apply(*q);
                }
                if mirrored {
                    points.reverse();
                }
            }
            Prim3::Segment { a, b, .. } => {
                *a = f.apply(*a);
                *b = f.apply(*b);
            }
            Prim3::Dot { p, .. } => *p = f.apply(*p),
            Prim3::Label { at, .. } => *at = f.apply(*at),
            Prim3::Solid {
                centre,
                axes,
                ball,
                faces,
                edges,
                ..
            } => {
                *centre = f.apply(*centre);
                // Its axes turned, and squared up again (morphs turn from
                // one solid's axes to the other's): each keeps its length.
                let sizes = axes.map(|a| dot(a, a).sqrt());
                let x = normalize(f.turn(axes[0]));
                let y = f.turn(axes[1]);
                let y = normalize(sub(y, times(x, dot(x, y))));
                let z = cross(x, y);
                *axes = [times(x, sizes[0]), times(y, sizes[1]), times(z, sizes[2])];
                *ball = ball.filter(|_| round).map(|r| r * stretch);
                for face in faces.iter_mut() {
                    for q in face.iter_mut() {
                        *q = f.apply(*q);
                    }
                    if mirrored {
                        face.reverse();
                    }
                }
                for e in edges.iter_mut() {
                    e.a = f.apply(e.a);
                    e.b = f.apply(e.b);
                    for n in e.normals.iter_mut() {
                        *n = normal(*n);
                    }
                }
            }
        }
    }
}

/// A member's primitives as its view draws them: its own geometry, carried
/// through the frame of the `group3d`s it is in.
fn member_prims(ctx: &DrawContext<'_>, member: &NodeState, geometry: Geometry3dFn) -> Vec<Prim3> {
    let mut drawn = geometry(ctx, member);
    let frame = frame_of(ctx, member);
    if !frame.is_identity() {
        framed(&mut drawn, &frame);
    }
    drawn
}

/// Draw a view3d: every visible member's primitives, projected and sorted
/// back to front, each under the member's id; labels last, on top.
pub fn draw_view(ctx: &DrawContext<'_>, view: &NodeState, p: &mut Painter<'_>) {
    let Some(camera) = Camera3::of(view) else {
        return;
    };
    // (nearness, order, member id, primitive, member opacity, mid-morph)
    let mut prims: Vec<Entry> = Vec::new();
    let mut labels = Vec::new();
    let parts = ctx
        .scene
        .nodes
        .iter()
        .flat_map(|n| std::iter::once(n).chain(&n.copies).enumerate());
    for (copy, member) in parts.filter(|(_, n)| n.visible) {
        if !matches!(member.prop("view"), Some(Value::Text(id)) if *id == view.id.as_str()) {
            continue;
        }
        let Some(geometry) = ctx.registry.get(&member.ty).and_then(|t| t.geometry3d) else {
            continue;
        };
        let opacity = (member
            .prop("opacity")
            .and_then(Value::as_number)
            .unwrap_or(1.0)
            * member.alpha)
            .clamp(0.0, 1.0);
        if opacity <= 0.0 || member.created <= 0.0 {
            continue;
        }
        let mut drawn = member_prims(ctx, member, geometry);
        // Pulsed by an indicate clip: swollen about its centre, tinted.
        for e in ctx.scene.emphasis.iter().filter(|e| {
            e.node == member.id
                && e.copy as usize == copy
                && e.style == crate::document::IndicateStyle::Pulse
        }) {
            pulse(&mut drawn, e);
        }
        for prim in drawn {
            if let Prim3::Label { .. } = prim {
                labels.push((member.id.clone(), prim, opacity));
                continue;
            }
            let order = prims.len();
            if let Some(near) = nearness(&camera, &prim) {
                prims.push((near, order, member.id.clone(), prim, opacity, false));
            }
        }
    }
    // Morphs between this view's members (both are hidden while it runs).
    for m in &ctx.scene.morphs {
        let (Some(a), Some(b)) = (
            ctx.scene.node(m.from.as_str()),
            ctx.scene.node(m.to.as_str()),
        ) else {
            continue;
        };
        if !matches!(a.prop("view"), Some(Value::Text(id)) if *id == view.id.as_str()) {
            continue;
        }
        let shape = |n: &NodeState| {
            ctx.registry
                .get(&n.ty)
                .and_then(|t| t.geometry3d)
                .map(|g| member_prims(ctx, n, g))
                .unwrap_or_default()
        };
        let alpha = |n: &NodeState| {
            (n.prop("opacity").and_then(Value::as_number).unwrap_or(1.0) * n.alpha).clamp(0.0, 1.0)
        };
        let t = m.progress.clamp(0.0, 1.0);
        let (sa, sb) = (shape(a), shape(b));
        let paired = if m.match_rule == crate::document::MatchRule::Auto {
            crate::morph3d::morph(&sa, &sb, t)
        } else {
            None
        };
        let mut add_prims = |list: Vec<Prim3>, id: &crate::document::Id, opacity: f64| {
            for prim in list {
                if matches!(prim, Prim3::Label { .. }) {
                    labels.push((id.clone(), prim, opacity));
                    continue;
                }
                let order = prims.len();
                if let Some(near) = nearness(&camera, &prim) {
                    prims.push((near, order, id.clone(), prim, opacity, true));
                }
            }
        };
        match paired {
            Some(list) => add_prims(list, &a.id, alpha(a) + (alpha(b) - alpha(a)) * t),
            None => {
                add_prims(sa, &a.id, alpha(a) * (1.0 - t));
                add_prims(sb, &b.id, alpha(b) * t);
            }
        }
    }
    // Opaque solids hide what is behind and inside them; what is left is
    // drawn far to near, the solids' own faces first (see `hide`).
    let px = |q: [f64; 2]| ctx.view.to_px(q);
    // 2D nodes on the view's planes: those made of lines join its lines.
    let mut flats = draw::flats_of(ctx, view);
    for flat in &mut flats {
        for (a, b, paint, width) in std::mem::take(&mut flat.lines) {
            let piece = Prim3::Segment { a, b, paint, width };
            let order = prims.len();
            if let Some(near) = nearness(&camera, &piece) {
                prims.push((near, order, flat.id.clone(), piece, 1.0, false));
            }
        }
    }
    for (id, shown, opacity) in hide(&camera, prims, flats) {
        let mut q = p.for_node(id);
        let prim = match shown {
            Shown::Whole(prim) => prim,
            Shown::Flat(items, regions) => {
                q.append(items, regions);
                continue;
            }
            Shown::Patch(patch) => {
                let flat = |v: &V3| camera.project(*v).map(|(s, _)| px(s));
                let mut path = Path::default();
                let mut lines = Path::default();
                let mut whole = true;
                for piece in &patch.pieces {
                    let Some(points) = piece
                        .iter()
                        .map(|(v, _)| flat(v))
                        .collect::<Option<Vec<_>>>()
                    else {
                        whole = false;
                        break;
                    };
                    for (k, point) in points.iter().enumerate() {
                        if k == 0 {
                            path.move_to(*point);
                        } else {
                            path.line_to(*point);
                        }
                        // Only the sides it had before it was cut are
                        // outlined.
                        if piece[k].1 {
                            lines.move_to(*point);
                            lines.line_to(points[(k + 1) % points.len()]);
                        }
                    }
                    path.0.push(crate::display::PathCmd::Close);
                }
                if !whole {
                    continue;
                }
                if let Some(mut f) = patch.fill {
                    if patch.shade && patch.like.len() >= 3 {
                        let lit = lit_by(camera.light, &patch.like);
                        for c in &mut f.rgba[..3] {
                            *c *= lit as f32;
                        }
                    }
                    let f = f.fade(opacity);
                    q.fill(path.clone(), f);
                    if patch.stroke.is_none() && f.alpha() >= 0.999 {
                        q.stroke(path, f, 1.0);
                    }
                }
                if let Some((paint, width)) = patch.stroke
                    && !lines.0.is_empty()
                {
                    q.stroke(lines, paint.fade(opacity), ctx.view.px(width));
                }
                continue;
            }
        };
        match prim {
            Prim3::Polygon {
                points,
                fill,
                stroke,
                shade,
                cull,
            } => {
                if cull && points.len() >= 3 && !faces(&camera, &points) {
                    continue;
                }
                let Some(flat) = points
                    .iter()
                    .map(|&v| camera.project(v).map(|(s, _)| px(s)))
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                let mut path = Path::polyline(&flat);
                path.0.push(crate::display::PathCmd::Close);
                if let Some(mut f) = fill {
                    if shade && points.len() >= 3 {
                        let lit = lit_by(camera.light, &points);
                        for c in &mut f.rgba[..3] {
                            *c *= lit as f32;
                        }
                    }
                    let f = f.fade(opacity);
                    q.fill(path.clone(), f);
                    // Without a visible outline, close the hairline seams
                    // between neighbouring opaque fills.
                    if stroke.is_none() && f.alpha() >= 0.999 {
                        q.stroke(path.clone(), f, 1.0);
                    }
                }
                if let Some((paint, width)) = stroke {
                    q.stroke(path, paint.fade(opacity), ctx.view.px(width));
                }
            }
            Prim3::Solid {
                faces: list,
                fill,
                shade,
                opaque,
                edges,
                ..
            } => {
                let lit = |points: &[V3]| {
                    let mut f = fill;
                    if shade && points.len() >= 3 {
                        let k = lit_by(camera.light, points);
                        for c in &mut f.rgba[..3] {
                            *c *= k as f32;
                        }
                    }
                    f.fade(opacity)
                };
                let flat = |points: &[V3]| -> Option<Path> {
                    let pts = points
                        .iter()
                        .map(|&v| camera.project(v).map(|(s, _)| px(s)))
                        .collect::<Option<Vec<_>>>()?;
                    let mut path = Path::polyline(&pts);
                    path.0.push(crate::display::PathCmd::Close);
                    Some(path)
                };
                let (front, back): (Vec<&Vec<V3>>, Vec<&Vec<V3>>) = list
                    .iter()
                    .filter(|f| f.len() >= 3)
                    .partition(|f| faces(&camera, f));
                let seen = |normals: &[V3], at: V3| {
                    normals.iter().any(|n| {
                        let toward = if camera.distance > 0.0 {
                            sub(
                                add(camera.target, times(camera.toward, camera.distance)),
                                at,
                            )
                        } else {
                            camera.toward
                        };
                        dot(*n, toward) > 0.0
                    })
                };
                let edge_line = |e: &Edge3| -> Option<(Path, Paint, f64)> {
                    let (pa, _) = camera.project(e.a)?;
                    let (pb, _) = camera.project(e.b)?;
                    Some((
                        Path::polyline(&[px(pa), px(pb)]),
                        e.paint.fade(opacity),
                        ctx.view.px(e.width),
                    ))
                };
                let depth = |f: &Vec<V3>| {
                    let c = times(
                        f.iter().fold([0.0; 3], |a, p| add(a, *p)),
                        1.0 / f.len() as f64,
                    );
                    camera.project(c).map_or(0.0, |(_, n)| n)
                };
                if !opaque {
                    // Seen through: the far side first.
                    let mut far: Vec<&Vec<V3>> = back;
                    far.sort_by(|a, b| {
                        let near = |f: &Vec<V3>| {
                            nearness(
                                &camera,
                                &Prim3::Polygon {
                                    points: f.to_vec(),
                                    fill: None,
                                    stroke: None,
                                    shade: false,
                                    cull: false,
                                },
                            )
                        };
                        near(a).unwrap_or(0.0).total_cmp(&near(b).unwrap_or(0.0))
                    });
                    for face in far {
                        if let Some(path) = flat(face) {
                            q.fill(path, lit(face));
                        }
                    }
                    for e in &edges {
                        if !seen(&e.normals, times(add(e.a, e.b), 0.5))
                            && let Some((path, paint, width)) = edge_line(e)
                        {
                            q.stroke(path, paint, width);
                        }
                    }
                }
                // Far first (a morph's in-between shape need not be convex).
                let mut front = front;
                front.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
                for face in front {
                    if let Some(path) = flat(face) {
                        let f = lit(face);
                        q.fill(path.clone(), f);
                        // Close the hairline seams between neighbouring faces.
                        if f.alpha() >= 0.999 {
                            q.stroke(path, f, 1.0);
                        }
                    }
                }
                for e in &edges {
                    if seen(&e.normals, times(add(e.a, e.b), 0.5))
                        && let Some((path, paint, width)) = edge_line(e)
                    {
                        q.stroke(path, paint, width);
                    }
                }
            }
            Prim3::Segment { a, b, paint, width } => {
                if let (Some((a, _)), Some((b, _))) = (camera.project(a), camera.project(b)) {
                    q.stroke(
                        Path::polyline(&[px(a), px(b)]),
                        paint.fade(opacity),
                        ctx.view.px(width),
                    );
                }
            }
            Prim3::Dot {
                p: at,
                radius,
                paint,
            } => {
                if let Some((c, _)) = camera.project(at) {
                    q.fill(
                        Path::circle(px(c), ctx.view.px(radius)),
                        paint.fade(opacity),
                    );
                }
            }
            Prim3::Label { .. } => {}
        }
    }
    for (id, prim, opacity) in labels {
        let Prim3::Label {
            at,
            shift,
            formula,
            size,
            paint,
        } = prim
        else {
            continue;
        };
        let Some((c, _)) = camera.project(at) else {
            continue;
        };
        let em = ctx.view.px(size);
        let [cx, cy] = px([c[0] + shift[0], c[1] + shift[1]]);
        let axis = crate::font::font().constants.axis_height;
        let origin = [cx - formula.width * em / 2.0, cy + axis * em];
        p.for_node(id)
            .formula(&formula, origin, em, paint.fade(opacity));
    }
}

/// Every 3D point of these primitives, for their centre.
fn points_of(prims: &[Prim3]) -> Vec<V3> {
    let mut out = Vec::new();
    for prim in prims {
        match prim {
            Prim3::Polygon { points, .. } => out.extend(points),
            Prim3::Solid { centre, .. } => out.push(*centre),
            Prim3::Segment { a, b, .. } => out.extend([*a, *b]),
            Prim3::Dot { p, .. } => out.push(*p),
            Prim3::Label { at, .. } => out.push(*at),
        }
    }
    out
}

/// An indicate clip's pulse on a member: its primitives swollen about
/// their centre (the middle of their 3D box) by up to `scale`, their
/// colours tinted towards `color`.
fn pulse(prims: &mut [Prim3], e: &crate::scene::EmphasisState) {
    let points = points_of(prims);
    if points.is_empty() {
        return;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let c = times(add(lo, hi), 0.5);
    let amount = e.amount.clamp(0.0, 1.0);
    let s = 1.0 + (e.scale - 1.0) * amount;
    let grow = |p: &mut V3| *p = add(c, times(sub(*p, c), s));
    let tint = Paint::parse(&e.color);
    let tinted = |paint: &mut Paint| {
        if let Some(t) = tint {
            for k in 0..3 {
                paint.rgba[k] += (t.rgba[k] - paint.rgba[k]) * amount as f32;
            }
        }
    };
    for prim in prims.iter_mut() {
        match prim {
            Prim3::Polygon {
                points,
                fill,
                stroke,
                ..
            } => {
                points.iter_mut().for_each(grow);
                if let Some(f) = fill {
                    tinted(f);
                }
                if let Some((p, _)) = stroke {
                    tinted(p);
                }
            }
            Prim3::Solid {
                centre,
                faces,
                fill,
                edges,
                ..
            } => {
                grow(centre);
                faces.iter_mut().flatten().for_each(grow);
                for e in edges.iter_mut() {
                    grow(&mut e.a);
                    grow(&mut e.b);
                    tinted(&mut e.paint);
                }
                tinted(fill);
            }
            Prim3::Segment { a, b, paint, .. } => {
                grow(a);
                grow(b);
                tinted(paint);
            }
            Prim3::Dot { p, radius, paint } => {
                grow(p);
                *radius *= s;
                tinted(paint);
            }
            Prim3::Label { at, paint, .. } => {
                grow(at);
                tinted(paint);
            }
        }
    }
}

/// Whether a polygon wound counter-clockwise from outside faces the camera.
fn faces(camera: &Camera3, points: &[V3]) -> bool {
    let normal = normal_of(points);
    let centre = times(
        points.iter().fold([0.0; 3], |a, p| add(a, *p)),
        1.0 / points.len() as f64,
    );
    let toward = if camera.distance > 0.0 {
        sub(
            add(camera.target, times(camera.toward, camera.distance)),
            centre,
        )
    } else {
        camera.toward
    };
    dot(normal, toward) > 0.0
}

/// How near a primitive is to the camera (its centre's nearness), or
/// `None` if part of it cannot be projected.
fn nearness(camera: &Camera3, prim: &Prim3) -> Option<f64> {
    let points: Vec<V3> = match prim {
        Prim3::Polygon { points, .. } => points.clone(),
        Prim3::Solid { centre, .. } => vec![*centre],
        Prim3::Segment { a, b, .. } => vec![*a, *b],
        Prim3::Dot { p, .. } => vec![*p],
        Prim3::Label { at, .. } => vec![*at],
    };
    let mut sum = 0.0;
    for v in &points {
        sum += camera.project(*v)?.1;
    }
    Some(sum / points.len().max(1) as f64)
}

// ------------------------------------------------------------ hiding

/// A primitive on its way to the sort: (nearness, order, member id,
/// primitive, member opacity, part of a morph).
type Entry = (f64, usize, crate::document::Id, Prim3, f64, bool);

/// What the view draws for an entry: the primitive, or what an opaque
/// solid in front of it left of a polygon.
enum Shown {
    Whole(Prim3),
    Patch(Patch),
    /// A 2D node on a plane of the view, as already drawn.
    Flat(Vec<crate::display::DisplayItem>, Vec<crate::hit::HitRegion>),
}

/// A polygon cut by solids' shadows: its convex pieces (each corner with
/// whether the side from it to the next was a side of the polygon, not a
/// cut), drawn as one outline so no seams show between them.
struct Patch {
    pieces: Vec<Vec<(V3, bool)>>,
    /// The polygon before it was cut, for its shading.
    like: Vec<V3>,
    fill: Option<Paint>,
    stroke: Option<(Paint, f64)>,
    shade: bool,
}

/// How far inside a plane a point must be to count as hidden by it: what
/// rests on a face (an edge, a label's anchor, a point) is seen.
const HIDES: f64 = 1e-7;

/// Where a primitive lies for the camera: its box on the view's 2D plane
/// and its range of nearness.
#[derive(Debug, Clone, Copy)]
struct Extent {
    lo: [f64; 2],
    hi: [f64; 2],
    near: [f64; 2],
}

impl Extent {
    fn of(camera: &Camera3, points: impl Iterator<Item = V3>, margin: f64) -> Option<Extent> {
        let mut e = Extent {
            lo: [f64::INFINITY; 2],
            hi: [f64::NEG_INFINITY; 2],
            near: [f64::INFINITY, f64::NEG_INFINITY],
        };
        for p in points {
            let (s, near) = camera.project(p)?;
            for k in 0..2 {
                e.lo[k] = e.lo[k].min(s[k] - margin);
                e.hi[k] = e.hi[k].max(s[k] + margin);
            }
            e.near = [e.near[0].min(near), e.near[1].max(near)];
        }
        e.lo[0].is_finite().then_some(e)
    }

    fn of_prim(camera: &Camera3, prim: &Prim3) -> Option<Extent> {
        match prim {
            Prim3::Polygon { points, .. } => Extent::of(camera, points.iter().copied(), 0.0),
            Prim3::Solid { faces, .. } => Extent::of(camera, faces.iter().flatten().copied(), 0.0),
            Prim3::Segment { a, b, width, .. } => Extent::of(camera, [*a, *b].into_iter(), *width),
            Prim3::Dot { p, radius, .. } => Extent::of(camera, [*p].into_iter(), *radius),
            Prim3::Label { at, .. } => Extent::of(camera, [*at].into_iter(), 0.0),
        }
    }

    /// Whether something with this extent can be hidden by a solid with
    /// extent `solid`: they overlap on screen, and it is not wholly nearer.
    fn behind(&self, solid: &Extent) -> bool {
        (0..2).all(|k| self.lo[k] <= solid.hi[k] && solid.lo[k] <= self.hi[k])
            && self.near[0] <= solid.near[1]
    }
}

/// The region a convex opaque solid hides from the camera, the solid
/// itself and everything behind it: inside the planes of the faces turned
/// to the camera, and inside one plane through the camera along each side
/// of its outline on screen. It is convex, so a segment or a convex
/// polygon is cut by it plane by plane.
struct Shadow {
    planes: Vec<(V3, f64)>,
    extent: Extent,
}

impl Shadow {
    fn of(camera: &Camera3, centre: V3, faces_list: &[Vec<V3>]) -> Option<Shadow> {
        let extent = Extent::of(camera, faces_list.iter().flatten().copied(), 0.0)?;
        let mut planes: Vec<(V3, f64)> = faces_list
            .iter()
            .filter(|f| f.len() >= 3 && faces(camera, f))
            .map(|f| {
                let n = normalize(normal_of(f));
                let middle = times(
                    f.iter().fold([0.0; 3], |a, p| add(a, *p)),
                    1.0 / f.len() as f64,
                );
                (n, dot(n, middle))
            })
            .collect();
        if planes.is_empty() {
            return None;
        }
        // Its outline on screen: the convex hull of its corners as seen.
        let mut seen: Vec<([f64; 2], V3)> = faces_list
            .iter()
            .flatten()
            .filter_map(|v| camera.project(*v).map(|(s, _)| (s, *v)))
            .collect();
        seen.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.0[1].total_cmp(&b.0[1])));
        seen.dedup_by(|a, b| a.0 == b.0);
        let turn = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
            (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
        };
        let mut outline: Vec<([f64; 2], V3)> = Vec::new();
        for pass in 0..2 {
            let start = outline.len();
            let order: Vec<&([f64; 2], V3)> = if pass == 0 {
                seen.iter().collect()
            } else {
                seen.iter().rev().collect()
            };
            for point in order {
                while outline.len() >= start + 2
                    && turn(
                        outline[outline.len() - 2].0,
                        outline[outline.len() - 1].0,
                        point.0,
                    ) <= 0.0
                {
                    outline.pop();
                }
                outline.push(*point);
            }
            outline.pop();
        }
        let eye = (camera.distance > 0.0)
            .then(|| add(camera.target, times(camera.toward, camera.distance)));
        // The planes of the outline come first: most of what a solid does
        // not hide is beside it on screen, and leaves at the first of them.
        let fronts = std::mem::take(&mut planes);
        for k in 0..outline.len() {
            let (a, b) = (outline[k].1, outline[(k + 1) % outline.len()].1);
            // The plane through this side of the outline and the camera.
            let along = match eye {
                Some(eye) => sub(a, eye),
                None => camera.toward,
            };
            let n = cross(sub(b, a), along);
            if dot(n, n) <= 1e-24 {
                continue;
            }
            let mut n = normalize(n);
            if dot(n, sub(centre, a)) > 0.0 {
                n = times(n, -1.0);
            }
            planes.push((n, dot(n, a)));
        }
        planes.extend(fronts);
        Some(Shadow { planes, extent })
    }

    /// Whether the point is hidden.
    fn holds(&self, p: V3) -> bool {
        self.planes.iter().all(|(n, d)| dot(*n, p) < d - HIDES)
    }
}

/// The part of the segment a -> b inside these planes, as (from, to)
/// along it; `None` if none of it is. A segment lying along a plane counts
/// as inside it only when it is `margin` or more within (so one resting on
/// a face is seen).
fn span_inside(planes: &[(V3, f64)], a: V3, b: V3, margin: f64) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = sub(b, a);
    for (n, e) in planes {
        let (num, den) = (e - dot(*n, a), dot(*n, d));
        if den.abs() < 1e-12 {
            if num - margin < 0.0 {
                return None;
            }
        } else if den > 0.0 {
            t1 = t1.min(num / den);
        } else {
            t0 = t0.max(num / den);
        }
    }
    (t1 - t0 > 1e-9).then_some((t0, t1))
}

/// What is left of the spans of a segment once (from, to) is hidden.
fn without(spans: Vec<(f64, f64)>, (t0, t1): (f64, f64)) -> Vec<(f64, f64)> {
    spans
        .into_iter()
        .flat_map(|(s0, s1)| {
            let mut out = Vec::new();
            if t0 > s0 {
                out.push((s0, t0.min(s1)));
            }
            if t1 < s1 {
                out.push((t1.max(s0), s1));
            }
            out.into_iter().filter(|(x, y)| y - x > 1e-9)
        })
        .collect()
}

/// A convex polygon split by a plane: the part inside it (hidden by it),
/// and the part outside. Each corner carries whether the side from it to
/// the next was a side of the polygon before any cut.
#[allow(clippy::type_complexity)]
fn split(polygon: &[(V3, bool)], (n, d): (V3, f64)) -> (Vec<(V3, bool)>, Vec<(V3, bool)>) {
    let side = |p: V3| dot(n, p) - (d - HIDES);
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    for k in 0..polygon.len() {
        let (p, own) = polygon[k];
        let q = polygon[(k + 1) % polygon.len()].0;
        let (sp, sq) = (side(p), side(q));
        if sp < 0.0 {
            inside.push((p, own));
        } else {
            outside.push((p, own));
        }
        if (sp < 0.0) != (sq < 0.0) {
            let x = add(p, times(sub(q, p), sp / (sp - sq)));
            // Leaving: the inside part goes on along the cut, the outside
            // part along what is left of this side. Entering: the reverse.
            if sp < 0.0 {
                inside.push((x, false));
                outside.push((x, own));
            } else {
                outside.push((x, false));
                inside.push((x, own));
            }
        }
    }
    (inside, outside)
}

/// What a shadow leaves of the pieces of a polygon.
fn cut_pieces(pieces: Vec<Vec<(V3, bool)>>, shadow: &Shadow) -> Vec<Vec<(V3, bool)>> {
    let mut out = Vec::new();
    for piece in pieces {
        // Wholly outside one plane: untouched.
        if shadow
            .planes
            .iter()
            .any(|(n, d)| piece.iter().all(|(p, _)| dot(*n, *p) >= d - HIDES))
        {
            out.push(piece);
            continue;
        }
        let mut left = piece.clone();
        let mut seen = Vec::new();
        for plane in &shadow.planes {
            // Most planes do not cut it: wholly inside this one it stays
            // as it is, wholly outside it is seen whole.
            let (n, d) = *plane;
            let (mut within, mut beyond) = (false, false);
            for (p, _) in &left {
                if dot(n, *p) < d - HIDES {
                    within = true;
                } else {
                    beyond = true;
                }
            }
            if !beyond {
                continue;
            }
            if !within {
                left.clear();
                break;
            }
            let (inside, outside) = split(&left, *plane);
            if outside.len() >= 3 {
                seen.push(outside);
            }
            left = inside;
            if left.len() < 3 {
                break;
            }
        }
        if left.len() < 3 {
            // Nothing of it is hidden after all: leave it in one piece.
            out.push(piece);
        } else {
            out.extend(seen);
        }
    }
    out
}

/// Order the view's primitives for drawing, far to near, with what opaque
/// solids hide taken out.
///
/// A finished opaque solid is convex, so what it hides is exact: every
/// other primitive it could cover is cut by its [`Shadow`]. Nothing left
/// is then behind such a solid, so their faces are drawn first (in any
/// order), and everything else after them, far to near. A solid in the
/// middle of a morph need not be convex: it hides only what is inside it
/// (lines and points), and is sorted by its centre with the rest.
///
/// A 2D node on a plane (`flats`) is not cut: it is one piece, placed by
/// its middle. With its middle in a solid's shadow it is drawn before the
/// solids, which then cover it; otherwise with the rest, by depth.
fn hide(
    camera: &Camera3,
    mut prims: Vec<Entry>,
    flats: Vec<draw::Flat>,
) -> Vec<(crate::document::Id, Shown, f64)> {
    let far_first = |list: &mut Vec<(f64, usize, crate::document::Id, Shown, f64)>| {
        // Equal depths keep their order, so every renderer agrees.
        list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    };
    // Inside a solid that is morphing: its faces' planes alone.
    let morphing: Vec<Vec<(V3, f64)>> = prims
        .iter()
        .filter_map(|(_, _, _, prim, _, mid)| match prim {
            Prim3::Solid {
                faces,
                opaque: true,
                ..
            } if *mid => Some(
                faces
                    .iter()
                    .filter(|f| f.len() >= 3)
                    .map(|f| {
                        let n = normalize(cross(sub(f[1], f[0]), sub(f[2], f[0])));
                        (n, dot(n, f[0]))
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    if !morphing.is_empty() {
        let mut kept = Vec::with_capacity(prims.len());
        for entry in prims {
            match &entry.3 {
                Prim3::Dot { p, .. }
                    if morphing
                        .iter()
                        .any(|s| s.iter().all(|(n, d)| dot(*n, *p) < d - 1e-9)) => {}
                Prim3::Segment { a, b, paint, width } => {
                    let mut spans = vec![(0.0, 1.0)];
                    for planes in &morphing {
                        if let Some(inside) = span_inside(planes, *a, *b, 0.0) {
                            spans = without(spans, inside);
                        }
                    }
                    if spans.len() == 1 && spans[0] == (0.0, 1.0) {
                        kept.push(entry);
                        continue;
                    }
                    let (_, order, id, _, opacity, mid) = entry.clone();
                    for (s0, s1) in spans {
                        let at = |t: f64| add(*a, times(sub(*b, *a), t));
                        let piece = Prim3::Segment {
                            a: at(s0),
                            b: at(s1),
                            paint: *paint,
                            width: *width,
                        };
                        if let Some(near) = nearness(camera, &piece) {
                            kept.push((near, order, id.clone(), piece, opacity, mid));
                        }
                    }
                }
                _ => kept.push(entry),
            }
        }
        prims = kept;
    }
    // The shadows of the finished opaque solids.
    let shadows: Vec<Option<Shadow>> = prims
        .iter()
        .map(|(_, _, _, prim, _, mid)| match prim {
            Prim3::Solid {
                centre,
                faces,
                opaque: true,
                ..
            } if !*mid => Shadow::of(camera, *centre, faces),
            _ => None,
        })
        .collect();
    let mut first = Vec::new();
    let mut rest = Vec::new();
    let mut under = Vec::new();
    for (k, flat) in flats.into_iter().enumerate() {
        let Some((_, near)) = camera.project(flat.at) else {
            continue;
        };
        if flat.items.is_empty() && flat.regions.is_empty() {
            continue;
        }
        let covered = shadows.iter().flatten().any(|s| s.holds(flat.at));
        let list = if covered { &mut under } else { &mut rest };
        list.push((
            near,
            prims.len() + k,
            flat.id,
            Shown::Flat(flat.items, flat.regions),
            1.0,
        ));
    }
    if shadows.iter().all(Option::is_none) {
        rest.extend(
            prims
                .into_iter()
                .map(|(near, order, id, prim, opacity, _)| {
                    (near, order, id, Shown::Whole(prim), opacity)
                }),
        );
        far_first(&mut rest);
        return rest
            .into_iter()
            .map(|(_, _, id, shown, opacity)| (id, shown, opacity))
            .collect();
    }
    for (i, (near, order, id, prim, opacity, _)) in prims.into_iter().enumerate() {
        let hides = shadows[i].is_some();
        // The shadows this could be in: of the other solids it overlaps
        // on screen without being wholly nearer.
        let over: Vec<&Shadow> = match Extent::of_prim(camera, &prim) {
            Some(extent) => shadows
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .filter_map(|(_, s)| s.as_ref())
                .filter(|s| extent.behind(&s.extent))
                .collect(),
            None => Vec::new(),
        };
        if over.is_empty() {
            let list = if hides { &mut first } else { &mut rest };
            list.push((near, order, id, Shown::Whole(prim), opacity));
            continue;
        }
        // What is left of a line.
        let cut_line = |a: V3, b: V3, paint: Paint, width: f64| -> Vec<Prim3> {
            let mut spans = vec![(0.0, 1.0)];
            for shadow in &over {
                if let Some(inside) = span_inside(&shadow.planes, a, b, HIDES) {
                    spans = without(spans, inside);
                }
            }
            let at = |t: f64| add(a, times(sub(b, a), t));
            spans
                .into_iter()
                .map(|(s0, s1)| Prim3::Segment {
                    a: at(s0),
                    b: at(s1),
                    paint,
                    width,
                })
                .collect()
        };
        // What is left of a flat convex face.
        let cut_face = |points: Vec<V3>,
                        fill: Option<Paint>,
                        stroke: Option<(Paint, f64)>,
                        shade: bool|
         -> Option<Shown> {
            let mut pieces = vec![points.iter().map(|p| (*p, true)).collect::<Vec<_>>()];
            let mut cut = false;
            for shadow in &over {
                let before = pieces.len();
                let after = cut_pieces(pieces, shadow);
                cut |= after.len() != before
                    || after.iter().any(|piece| piece.iter().any(|(_, own)| !own));
                pieces = after;
                if pieces.is_empty() {
                    return None;
                }
            }
            Some(if cut {
                Shown::Patch(Patch {
                    pieces,
                    like: points,
                    fill,
                    stroke,
                    shade,
                })
            } else {
                Shown::Whole(Prim3::Polygon {
                    points,
                    fill,
                    stroke,
                    shade,
                    cull: false,
                })
            })
        };
        let near_of = |shown: &Shown| match shown {
            Shown::Whole(prim) => nearness(camera, prim),
            Shown::Patch(patch) => {
                let mut sum = 0.0;
                let mut count = 0;
                for (v, _) in patch.pieces.iter().flatten() {
                    sum += camera.project(*v)?.1;
                    count += 1;
                }
                (count > 0).then(|| sum / f64::from(count))
            }
            // Placed by its middle, before it comes here.
            Shown::Flat(..) => None,
        };
        match prim {
            Prim3::Segment { a, b, paint, width } => {
                for piece in cut_line(a, b, paint, width) {
                    if let Some(near) = nearness(camera, &piece) {
                        rest.push((near, order, id.clone(), Shown::Whole(piece), opacity));
                    }
                }
            }
            Prim3::Dot { p, .. } => {
                if !over.iter().any(|s| s.holds(p)) {
                    rest.push((near, order, id, Shown::Whole(prim), opacity));
                }
            }
            Prim3::Polygon {
                points,
                fill,
                stroke,
                shade,
                cull,
            } => {
                if cull && points.len() >= 3 && !faces(camera, &points) {
                    continue;
                }
                if let Some(shown) = cut_face(points, fill, stroke, shade)
                    && let Some(near) = near_of(&shown)
                {
                    rest.push((near, order, id, shown, opacity));
                }
            }
            // A solid another solid may cover: face by face and edge by
            // edge, each cut on its own.
            Prim3::Solid {
                faces: list,
                fill,
                shade,
                opaque,
                edges,
                ..
            } => {
                let toward = |at: V3| {
                    if camera.distance > 0.0 {
                        sub(
                            add(camera.target, times(camera.toward, camera.distance)),
                            at,
                        )
                    } else {
                        camera.toward
                    }
                };
                for face in list.into_iter().filter(|f| f.len() >= 3) {
                    // Opaque, the faces turned away are never seen.
                    if opaque && !faces(camera, &face) {
                        continue;
                    }
                    if let Some(shown) = cut_face(face, Some(fill), None, shade)
                        && let Some(near) = near_of(&shown)
                    {
                        let list = if hides { &mut first } else { &mut rest };
                        list.push((near, order, id.clone(), shown, opacity));
                    }
                }
                for e in edges {
                    let middle = times(add(e.a, e.b), 0.5);
                    let seen = e.normals.iter().any(|n| dot(*n, toward(middle)) > 0.0);
                    if opaque && !seen {
                        continue;
                    }
                    for piece in cut_line(e.a, e.b, e.paint, e.width) {
                        if let Some(near) = nearness(camera, &piece) {
                            rest.push((near, order, id.clone(), Shown::Whole(piece), opacity));
                        }
                    }
                }
            }
            Prim3::Label { .. } => rest.push((near, order, id, Shown::Whole(prim), opacity)),
        }
    }
    far_first(&mut under);
    far_first(&mut first);
    far_first(&mut rest);
    under
        .into_iter()
        .chain(first)
        .chain(rest)
        .map(|(_, _, id, shown, opacity)| (id, shown, opacity))
        .collect()
}

// ------------------------------------------------------------ helpers

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .unwrap_or(fallback)
}

fn range(node: &NodeState, name: &str, fallback: [f64; 2]) -> [f64; 2] {
    match node.prop(name).and_then(Value::as_vector) {
        Some([a, b]) => [*a, *b],
        _ => fallback,
    }
}

fn paint(node: &NodeState, name: &str) -> Option<Paint> {
    match node.prop(name) {
        Some(Value::Text(s)) => Paint::parse(s),
        _ => None,
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_paint(a: Paint, b: Paint, t: f64) -> Paint {
    let mut rgba = a.rgba;
    for (k, c) in rgba.iter_mut().enumerate() {
        *c += (b.rgba[k] - a.rgba[k]) * t as f32;
    }
    Paint { rgba }
}

// ------------------------------------------------------------ axes3d

/// A long line as short pieces, so each is depth-sorted on its own and a
/// surface can hide part of it.
fn pieces(out: &mut Vec<Prim3>, a: V3, b: V3, paint: Paint, width: f64, n: usize) {
    for k in 0..n {
        let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
        let at = |t: f64| {
            [
                lerp(a[0], b[0], t),
                lerp(a[1], b[1], t),
                lerp(a[2], b[2], t),
            ]
        };
        out.push(Prim3::Segment {
            a: at(t0),
            b: at(t1),
            paint,
            width,
        });
    }
}

/// Three axes through the origin (clamped into their ranges), ticks, tick
/// numbers and axis names; optionally a grid on the floor (z = 0).
pub fn axes3d(ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    shifted(node, axes3d_at_origin(ctx, node))
}

fn axes3d_at_origin(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let [x0, x1] = range(node, "xRange", [-3.0, 3.0]);
    let [y0, y1] = range(node, "yRange", [-3.0, 3.0]);
    let [z0, z1] = range(node, "zRange", [-2.0, 2.0]);
    let paint = paint(node, "color").unwrap_or(Paint::WHITE);
    let width = number(node, "width", 0.03);
    let step = number(node, "ticks", 1.0);
    let t = node.created.clamp(0.0, 1.0);
    let detail = paint.fade(((t - 0.5) * 2.0).clamp(0.0, 1.0));
    let o = [
        0.0f64.clamp(x0.min(x1), x0.max(x1)),
        0.0f64.clamp(y0.min(y1), y0.max(y1)),
        0.0f64.clamp(z0.min(z1), z0.max(z1)),
    ];
    let mut out = Vec::new();
    // Each axis grows out from where it starts during a create.
    let grow = |a: V3, b: V3| {
        [
            lerp(a[0], b[0], t),
            lerp(a[1], b[1], t),
            lerp(a[2], b[2], t),
        ]
    };
    let axes = [
        ([x0, o[1], o[2]], [x1, o[1], o[2]]),
        ([o[0], y0, o[2]], [o[0], y1, o[2]]),
        ([o[0], o[1], z0], [o[0], o[1], z1]),
    ];
    for (a, b) in axes {
        pieces(&mut out, a, grow(a, b), paint, width, 24);
    }
    if matches!(node.prop("grid"), Some(Value::Bool(true))) {
        let faint = paint.fade(0.25 * ((t - 0.5) * 2.0).clamp(0.0, 1.0));
        for x in draw::ticks(x0.min(x1), x0.max(x1), step) {
            pieces(
                &mut out,
                [x, y0, o[2]],
                [x, y1, o[2]],
                faint,
                width * 0.6,
                12,
            );
        }
        for y in draw::ticks(y0.min(y1), y0.max(y1), step) {
            pieces(
                &mut out,
                [x0, y, o[2]],
                [x1, y, o[2]],
                faint,
                width * 0.6,
                12,
            );
        }
    }
    let tick = 0.08;
    let show = !matches!(node.prop("labels"), Some(Value::Bool(false)));
    let size = number(node, "labelSize", 0.3);
    let numbers = |v: f64| typeset::plain(&draw::label(v));
    for x in draw::ticks(x0.min(x1), x0.max(x1), step)
        .into_iter()
        .filter(|&x| x != o[0])
    {
        out.push(Prim3::Segment {
            a: [x, o[1], o[2] - tick],
            b: [x, o[1], o[2] + tick],
            paint: detail,
            width,
        });
        if show {
            out.push(Prim3::Label {
                at: [x, o[1], o[2]],
                shift: [0.0, -0.3],
                formula: numbers(x),
                size,
                paint: detail,
            });
        }
    }
    for y in draw::ticks(y0.min(y1), y0.max(y1), step)
        .into_iter()
        .filter(|&y| y != o[1])
    {
        out.push(Prim3::Segment {
            a: [o[0], y, o[2] - tick],
            b: [o[0], y, o[2] + tick],
            paint: detail,
            width,
        });
        if show {
            out.push(Prim3::Label {
                at: [o[0], y, o[2]],
                shift: [0.0, -0.3],
                formula: numbers(y),
                size,
                paint: detail,
            });
        }
    }
    for z in draw::ticks(z0.min(z1), z0.max(z1), step)
        .into_iter()
        .filter(|&z| z != o[2])
    {
        out.push(Prim3::Segment {
            a: [o[0] - tick, o[1], z],
            b: [o[0] + tick, o[1], z],
            paint: detail,
            width,
        });
        if show {
            out.push(Prim3::Label {
                at: [o[0], o[1], z],
                shift: [-0.3, 0.0],
                formula: numbers(z),
                size,
                paint: detail,
            });
        }
    }
    let name_size = number(node, "labelSize", 0.3) * 1.4;
    for (name, at) in [
        ("xLabel", [x1, o[1], o[2]]),
        ("yLabel", [o[0], y1, o[2]]),
        ("zLabel", [o[0], o[1], z1]),
    ] {
        if let Some(Value::Text(src)) = node.prop(name)
            && let Ok(formula) = typeset::typeset(src)
        {
            out.push(Prim3::Label {
                at,
                shift: [0.0, 0.35],
                formula,
                size: name_size,
                paint: detail,
            });
        }
    }
    out
}

// ------------------------------------------------------------ surface

/// The largest mesh resolution per side.
pub const MAX_RESOLUTION: f64 = 120.0;

/// The resolution prop, clamped to `1..=MAX_RESOLUTION` per side.
fn resolution(node: &NodeState, fallback: [f64; 2]) -> [usize; 2] {
    match node.prop("resolution").and_then(Value::as_vector) {
        Some([a, b]) => [*a, *b],
        _ => fallback,
    }
    .map(|n| {
        if n.is_finite() {
            n.round().clamp(1.0, MAX_RESOLUTION) as usize
        } else {
            24
        }
    })
}

/// The colours of a surface's `colors` prop, low to high (those that read).
fn color_stops(node: &NodeState) -> Vec<Paint> {
    match node.prop("colors") {
        Some(Value::Text(s)) => s
            .split(',')
            .filter_map(|c| Paint::parse(c.trim()))
            .collect(),
        _ => Vec::new(),
    }
}

/// The colour `t` of the way (0 to 1) along evenly spaced stops.
fn along_stops(stops: &[Paint], t: f64) -> Paint {
    let at = t.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let k = (at.floor() as usize).min(stops.len() - 2);
    lerp_paint(stops[k], stops[k + 1], at - k as f64)
}

/// `over` painted on top of `under` (a see-through one tints it).
fn painted_over(under: Paint, over: Paint) -> Paint {
    let (a, b) = (over.rgba[3], under.rgba[3]);
    let alpha = a + b * (1.0 - a);
    if alpha <= 0.0 {
        return under;
    }
    let mut rgba = [0.0, 0.0, 0.0, alpha];
    for (k, c) in rgba.iter_mut().take(3).enumerate() {
        *c = (over.rgba[k] * a + under.rgba[k] * b * (1.0 - a)) / alpha;
    }
    Paint { rgba }
}

/// Validate a surface: every entry of `colors` is a colour.
pub fn check_surface(node: &crate::document::Node) -> Result<(), String> {
    use crate::document::Prop;
    if let Some(Prop::Const(Value::Text(colors))) = node.props.get("colors") {
        for c in colors.split(',').map(str::trim) {
            if Paint::parse(c).is_none() {
                return Err(format!(
                    "colors: `{c}` is not a colour (use #rgb, #rrggbb, #rrggbbaa or a name, commas between them)"
                ));
            }
        }
    }
    Ok(())
}

/// A grid of shaded quads from `at(i, j)` (the point at grid corner i, j,
/// or `None` for a hole), styled by the node's color, colorHigh or colors
/// (a gradient by height), checker, mesh and shade props. While the node is
/// being created, rows appear from j = 0.
fn grid(
    node: &NodeState,
    [nx, ny]: [usize; 2],
    at: impl Fn(usize, usize) -> Option<V3>,
) -> Vec<Prim3> {
    let stops = color_stops(node);
    let base = stops
        .first()
        .copied()
        .or_else(|| paint(node, "color"))
        .unwrap_or(Paint::WHITE);
    let high = paint(node, "colorHigh");
    let checker = paint(node, "checker");
    let shade = !matches!(node.prop("shade"), Some(Value::Bool(false)));
    let mesh = !matches!(node.prop("mesh"), Some(Value::Bool(false)));
    let mesh_paint = Paint {
        rgba: [
            base.rgba[0] * 0.5,
            base.rgba[1] * 0.5,
            base.rgba[2] * 0.5,
            0.4,
        ],
    };
    let points: Vec<Vec<Option<V3>>> = (0..=ny)
        .map(|j| {
            (0..=nx)
                .map(|i| at(i, j).filter(|p| p.iter().all(|c| c.is_finite())))
                .collect()
        })
        .collect();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in points.iter().flatten().flatten() {
        lo = lo.min(p[2]);
        hi = hi.max(p[2]);
    }
    let rows = ((node.created.clamp(0.0, 1.0) * ny as f64).ceil() as usize).min(ny);
    let mut out = Vec::new();
    for j in 0..rows {
        for i in 0..nx {
            let Some(quad) = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
                .iter()
                .map(|&(a, b)| points[b][a])
                .collect::<Option<Vec<V3>>>()
            else {
                continue;
            };
            let height = || {
                let mid = quad.iter().map(|p| p[2]).sum::<f64>() / 4.0;
                (mid - lo) / (hi - lo)
            };
            let fill = match high {
                _ if stops.len() >= 2 && hi > lo => along_stops(&stops, height()),
                _ if !stops.is_empty() => base,
                Some(h) if hi > lo => lerp_paint(base, h, height()),
                _ => base,
            };
            let fill = match checker {
                Some(c) if (i + j) % 2 == 1 => painted_over(fill, c),
                _ => fill,
            };
            out.push(Prim3::Polygon {
                points: quad,
                fill: Some(fill),
                stroke: mesh.then_some((mesh_paint, 0.012)),
                shade,
                cull: false,
            });
        }
    }
    out
}

/// z = fn(x, y) over the x and y ranges, as a grid of shaded quads.
/// Samples that fail or are not finite leave a hole.
pub fn surface(ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    shifted(node, surface_at_origin(ctx, node))
}

fn surface_at_origin(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let Some(f) = node.functions.get("fn") else {
        return Vec::new();
    };
    let [x0, x1] = range(node, "xRange", [-2.0, 2.0]);
    let [y0, y1] = range(node, "yRange", [-2.0, 2.0]);
    let [nx, ny] = resolution(node, [24.0, 24.0]);
    grid(node, [nx, ny], |i, j| {
        let (x, y) = (
            lerp(x0, x1, i as f64 / nx as f64),
            lerp(y0, y1, j as f64 / ny as f64),
        );
        f.call(&[x, y]).ok().map(|z| [x, y, z])
    })
}

/// A surface given point by point: fn(u, v) -> [x, y, z] over the u and v
/// ranges (spheres, tori, cylinders, ...).
pub fn parametric_surface(ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    shifted(node, parametric_surface_at_origin(ctx, node))
}

fn parametric_surface_at_origin(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let Some(f) = node.functions.get("fn") else {
        return Vec::new();
    };
    let tau = std::f64::consts::TAU;
    let [u0, u1] = range(node, "uRange", [0.0, tau]);
    let [v0, v1] = range(node, "vRange", [0.0, tau / 2.0]);
    let [nu, nv] = resolution(node, [32.0, 16.0]);
    grid(node, [nu, nv], |i, j| {
        let (u, v) = (
            lerp(u0, u1, i as f64 / nu as f64),
            lerp(v0, v1, j as f64 / nv as f64),
        );
        match f.call_vec(&[u, v]).ok()?.as_slice() {
            [x, y, z] => Some([*x, *y, *z]),
            _ => None,
        }
    })
}

/// The most samples along a curve.
pub const MAX_SAMPLES: f64 = 4000.0;

/// fn(t) -> [x, y, z] over the domain, as short depth-sorted segments.
/// While being created, it draws on from the start of the domain.
pub fn curve3d(ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    shifted(node, curve3d_at_origin(ctx, node))
}

fn curve3d_at_origin(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let Some(f) = node.functions.get("fn") else {
        return Vec::new();
    };
    let [t0, t1] = range(node, "domain", [0.0, std::f64::consts::TAU]);
    let n = number(node, "samples", 200.0);
    let n = if n.is_finite() {
        n.round().clamp(2.0, MAX_SAMPLES) as usize
    } else {
        200
    };
    let paint = paint(node, "color").unwrap_or(Paint::WHITE);
    let width = number(node, "width", 0.05);
    let shown = node.created.clamp(0.0, 1.0);
    let point = |t: f64| match f.call_vec(&[t]).ok()?.as_slice() {
        [x, y, z] => Some([*x, *y, *z]),
        _ => None,
    };
    let end = shown * n as f64;
    let mut out = Vec::new();
    let mut prev = point(t0);
    for k in 1..=n {
        if (k - 1) as f64 >= end {
            break;
        }
        // The last piece drawn may stop part-way.
        let s = (k as f64).min(end) / n as f64;
        let next = point(lerp(t0, t1, s));
        if let (Some(a), Some(b)) = (prev, next) {
            out.push(Prim3::Segment { a, b, paint, width });
        }
        prev = next;
    }
    out
}

/// The solution of an `ode3d` node over its domain, as segments along its
/// time steps; it draws on from the start while being created.
pub fn ode3d(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let points: Vec<V3> = crate::ode::drawn_states(node)
        .iter()
        .filter_map(|s| match s.as_slice() {
            [x, y, z] => Some([*x, *y, *z]),
            _ => None,
        })
        .collect();
    let paint = paint(node, "color").unwrap_or(Paint::WHITE);
    let width = number(node, "width", 0.04);
    let end = node.created.clamp(0.0, 1.0) * points.len().saturating_sub(1) as f64;
    let mut out = Vec::new();
    for k in 1..points.len() {
        if (k - 1) as f64 >= end {
            break;
        }
        let (a, b) = (points[k - 1], points[k]);
        // The last piece drawn may stop part-way.
        let s = (end - (k - 1) as f64).min(1.0);
        let b = [
            lerp(a[0], b[0], s),
            lerp(a[1], b[1], s),
            lerp(a[2], b[2], s),
        ];
        out.push(Prim3::Segment { a, b, paint, width });
    }
    out
}

/// A dot at `pos`; it grows while being created.
pub fn point3d(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let Some(p) = node.prop("pos").and_then(v3) else {
        return Vec::new();
    };
    vec![Prim3::Dot {
        p,
        radius: number(node, "radius", 0.08) * node.created.clamp(0.0, 1.0),
        paint: paint(node, "color").unwrap_or(Paint::WHITE),
    }]
}

/// A straight line from `from` to `to` (in pieces, so surfaces can hide
/// part of it); it draws on while being created.
pub fn line3d(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let (Some(a), Some(b)) = (node.prop("from").and_then(v3), node.prop("to").and_then(v3)) else {
        return Vec::new();
    };
    let t = node.created.clamp(0.0, 1.0);
    let end = [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ];
    let mut out = Vec::new();
    pieces(
        &mut out,
        a,
        end,
        paint(node, "color").unwrap_or(Paint::WHITE),
        number(node, "width", 0.04),
        12,
    );
    out
}

/// An arrow from `from` to `to`: a shaft and a shaded cone for the head.
pub fn arrow3d(_ctx: &DrawContext<'_>, node: &NodeState) -> Vec<Prim3> {
    let (Some(a), Some(b)) = (node.prop("from").and_then(v3), node.prop("to").and_then(v3)) else {
        return Vec::new();
    };
    let t = node.created.clamp(0.0, 1.0);
    let b = [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ];
    let d = sub(b, a);
    let len = dot(d, d).sqrt();
    if len < 1e-9 {
        return Vec::new();
    }
    let paint = paint(node, "color").unwrap_or(Paint::WHITE);
    let width = number(node, "width", 0.04);
    let tip = number(node, "tip", 0.25).min(len * 0.5);
    let dir = [d[0] / len, d[1] / len, d[2] / len];
    let base = [
        b[0] - dir[0] * tip,
        b[1] - dir[1] * tip,
        b[2] - dir[2] * tip,
    ];
    let mut out = Vec::new();
    pieces(&mut out, a, base, paint, width, 12);
    // A cone of eight faces around the shaft's direction.
    let helper = if dir[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let e1 = normalize(cross(dir, helper));
    let e2 = cross(dir, e1);
    let r = tip * 0.4;
    let ring: Vec<V3> = (0..8)
        .map(|k| {
            let th = k as f64 / 8.0 * std::f64::consts::TAU;
            let (s, c) = th.sin_cos();
            [
                base[0] + r * (c * e1[0] + s * e2[0]),
                base[1] + r * (c * e1[1] + s * e2[1]),
                base[2] + r * (c * e1[2] + s * e2[2]),
            ]
        })
        .collect();
    for k in 0..8 {
        out.push(Prim3::Polygon {
            points: vec![ring[k], ring[(k + 1) % 8], b],
            fill: Some(paint),
            stroke: None,
            cull: false,
            shade: true,
        });
    }
    out.push(Prim3::Polygon {
        points: ring,
        fill: Some(paint),
        stroke: None,
        cull: false,
        shade: true,
    });
    out
}
