//! The world view: a 3D view seen from the editor's own viewpoint, with the
//! video's camera standing in it as an object, as in Blender.
//!
//! - **The viewpoint** ([`World`]) is the editor's: it is never in the
//!   document, and never saved, undone, exported or presented. A session
//!   that has one ([`crate::Session::set_world`]) answers the canvas's
//!   questions (its drawing, handles, picking and drags) through it; lint,
//!   SVG, export and the preview ([`crate::Session::preview`]) still see
//!   the video's camera.
//! - **What shows** ([`look`]): the view's own things only: its members,
//!   the 2D nodes standing on its planes and labels attached to them.
//!   Titles, captions and other views belong to the frame, and show in
//!   the preview.
//! - **The video's camera** ([`rig`], drawn by [`draw_rig`]): its body
//!   where it stands, a line to its aim point, and the outline of the
//!   frame at the aim point's depth (without perspective, a box: the
//!   frame again at the camera's depth). It is the view's own props (`yaw`,
//!   `pitch`, `target`, `distance`, `scale`); nothing new is stored.
//! - **Its handles** `eye` and `target` move it and point it
//!   ([`drag_camera`]). Moving it nearer keeps `scale` times `distance`
//!   (its lens), so things grow as it comes closer, as through a real
//!   lens. A camera without perspective (`distance` 0) is drawn as far
//!   back as its frame is wide; moving it gives it perspective.
//! - **Camera to view** ([`to_view`]) puts the video's camera where the
//!   world looks from: at a frame, or as a move of its own.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::compile::Compiled;
use crate::display::{DisplayItem, FillRule, LineCap, LineJoin, Paint, Path, PathCmd};
use crate::document::{Clip, Document, Id, PropPath, Value};
use crate::draw::{DrawContext, View};
use crate::edit::{Drag3, set_value};
use crate::error::Problem;
use crate::ops::{Op, Transaction};
use crate::registry::Registry;
use crate::scene::{NodeState, SceneState};
use crate::space::{Camera3, Lock, V3, add, dot, sub, times};

/// The editor's own viewpoint into a 3D view; see the module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct World {
    /// The `view3d` looked into.
    pub view: Id,
    /// Degrees around the vertical (z) axis, as a view's `yaw`.
    pub yaw: f64,
    /// Degrees up, as a view's `pitch` (within ±90).
    pub pitch: f64,
    /// The 3D point looked at.
    pub target: [f64; 3],
    /// Distance from the target, for perspective; 0 is orthographic.
    #[serde(default)]
    pub distance: f64,
    /// Scene units per 3D unit at the target's depth.
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

/// The names of the 3D views in `doc`, for hints.
fn views(doc: &Document) -> String {
    let names: Vec<&str> = doc
        .nodes
        .iter()
        .filter(|n| n.ty == "view3d")
        .map(|n| n.id.as_str())
        .collect();
    if names.is_empty() {
        "the scene has no 3D view: add a `view3d` first".into()
    } else {
        format!("3D views: {}", names.join(", "))
    }
}

impl World {
    /// Whether it fits `doc`: its view is a `view3d`, its numbers are
    /// finite, its scale positive and its distance not negative.
    pub fn check(&self, doc: &Document) -> Result<(), Problem> {
        match doc.node(self.view.as_str()) {
            Some(n) if n.ty == "view3d" => {}
            Some(n) => {
                return Err(Problem::new(
                    "invalid",
                    format!("`{}` is a `{}`, not a 3D view", self.view, n.ty),
                )
                .with_hint(views(doc)));
            }
            None => {
                return Err(
                    Problem::new("not-found", format!("no node `{}`", self.view))
                        .with_hint(views(doc)),
                );
            }
        }
        let numbers = [self.yaw, self.pitch, self.distance, self.scale];
        if !numbers.iter().chain(&self.target).all(|x| x.is_finite()) {
            return Err(Problem::new(
                "non-finite",
                "a viewpoint's numbers must be finite",
            ));
        }
        if self.scale <= 0.0 {
            return Err(Problem::new(
                "invalid",
                "a viewpoint's scale must be above 0",
            ));
        }
        if self.distance < 0.0 {
            return Err(
                Problem::new("invalid", "a viewpoint's distance must not be negative")
                    .with_hint("0 looks without perspective"),
            );
        }
        Ok(())
    }

    /// Turned to `yaw` and `pitch` (degrees; pitch kept within ±90).
    pub fn orbit(&self, yaw: f64, pitch: f64) -> World {
        World {
            yaw,
            pitch: pitch.clamp(-90.0, 90.0),
            ..self.clone()
        }
    }

    /// Zoomed by `factor`, its scale kept between 0.01 and 1000.
    pub fn zoom(&self, factor: f64) -> World {
        World {
            scale: (self.scale * factor).clamp(0.01, 1000.0),
            ..self.clone()
        }
    }

    /// Slid by `delta` scene units across the picture: what was at the
    /// target's depth under the pointer follows it.
    pub fn pan(&self, delta: [f64; 2]) -> World {
        let (right, up, _) = crate::space::basis(self.yaw, self.pitch, 0.0);
        let step = add(times(right, delta[0]), times(up, delta[1]));
        World {
            target: sub(self.target, times(step, 1.0 / self.scale)),
            ..self.clone()
        }
    }

    /// The view's camera props as this viewpoint sets them (with no roll).
    fn camera(&self) -> [(&'static str, Value); 6] {
        [
            ("yaw", Value::Number(self.yaw)),
            ("pitch", Value::Number(self.pitch)),
            ("roll", Value::Number(0.0)),
            ("target", Value::Vector(self.target.to_vec())),
            ("distance", Value::Number(self.distance)),
            ("scale", Value::Number(self.scale)),
        ]
    }
}

/// The ids of what the world view of `view` shows: the view, its members
/// (group3ds included), the nodes in their groups (2D nodes on its planes)
/// and the nodes attached to any of these.
fn inside<'s>(scene: &'s SceneState, view: &str) -> BTreeSet<&'s str> {
    fn text<'a>(n: &'a NodeState, key: &str) -> Option<&'a str> {
        match n.prop(key) {
            Some(Value::Text(t)) => Some(t.as_str()),
            _ => None,
        }
    }
    let mut set: BTreeSet<&str> = scene
        .node(view)
        .map(|n| n.id.as_str())
        .into_iter()
        .collect();
    loop {
        let before = set.len();
        for n in &scene.nodes {
            let id = n.id.as_str();
            if set.contains(id) {
                continue;
            }
            let joins = text(n, "view") == Some(view)
                || n.parent
                    .as_ref()
                    .is_some_and(|g| g.as_str() != view && set.contains(g.as_str()))
                || text(n, "attach").is_some_and(|a| a != view && set.contains(a));
            if joins {
                set.insert(id);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

/// The scene as the world view shows it: the view's camera set by the
/// viewpoint, and everything that is not the view's own hidden (see the
/// module). The scene as it is when it has no such view.
pub fn look(scene: &SceneState, world: &World) -> SceneState {
    let mut seen = scene.clone();
    let Some(view) = seen
        .nodes
        .iter_mut()
        .find(|n| n.id == world.view && n.ty == "view3d")
    else {
        return seen;
    };
    for (name, value) in world.camera() {
        view.props.insert(name.into(), value);
    }
    let inside = inside(scene, world.view.as_str());
    // The groups the view stands in place it, so they stay; their other
    // members are the frame's.
    let mut around = BTreeSet::new();
    let mut at = scene
        .node(world.view.as_str())
        .and_then(|n| n.parent.clone());
    while let Some(g) = at {
        if !around.insert(g.clone()) {
            break;
        }
        at = scene.node(g.as_str()).and_then(|n| n.parent.clone());
    }
    for n in &mut seen.nodes {
        if !inside.contains(n.id.as_str()) && !around.contains(&n.id) {
            n.visible = false;
            for copy in &mut n.copies {
                copy.visible = false;
            }
        }
    }
    seen.morphs
        .retain(|m| inside.contains(m.from.as_str()) && inside.contains(m.to.as_str()));
    seen.emphasis.retain(|e| inside.contains(e.node.as_str()));
    seen
}

/// The video's camera of a 3D view, in the view's 3D units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rig {
    /// Where the camera stands: `distance` from the target, or as far back
    /// as the frame is wide for a camera without perspective.
    pub eye: V3,
    /// Where it looks (the view's `target`).
    pub target: V3,
    /// The frame's corners at the target's depth: top left, top right,
    /// bottom right, bottom left.
    pub corners: [V3; 4],
    /// Up in the picture.
    pub up: V3,
    /// It has perspective (`distance` above 0).
    pub perspective: bool,
    /// How far the eye is drawn from the target.
    pub reach: f64,
    /// The view's `yaw` and `scale` now.
    pub yaw: f64,
    pub scale: f64,
}

/// The video's camera of `view` in `scene` (as the video shows it), for a
/// frame of `width` x `height` pixels. `None` for a node that is not a 3D
/// view, or a camera that maps nothing (a scale of 0).
pub fn rig(
    registry: &Registry,
    scene: &SceneState,
    view: &str,
    width: u32,
    height: u32,
) -> Option<Rig> {
    let state = scene.node(view).filter(|n| n.ty == "view3d")?;
    let camera = Camera3::of(state).filter(|c| c.scale > 0.0 && c.scale.is_finite())?;
    let px = View::of(scene, width, height);
    let ctx = DrawContext {
        scene,
        view: px,
        registry,
    };
    // A corner of the frame at the target's depth, where perspective
    // scales by 1.
    let corner = |x: f64, y: f64| -> Option<V3> {
        let local = ctx.unplace(state, px.from_px([x, y]))?;
        let a = (local[0] - camera.pos[0]) / camera.scale;
        let b = (local[1] - camera.pos[1]) / camera.scale;
        Some(add(
            camera.target,
            add(times(camera.right, a), times(camera.up, b)),
        ))
    };
    let (w, h) = (f64::from(width), f64::from(height));
    let corners = [
        corner(0.0, 0.0)?,
        corner(w, 0.0)?,
        corner(w, h)?,
        corner(0.0, h)?,
    ];
    let wide = corners
        .iter()
        .map(|c| length(sub(*c, camera.target)))
        .fold(0.0, f64::max);
    let perspective = camera.distance > 0.0;
    let reach = if perspective {
        camera.distance
    } else {
        (2.0 * wide).max(1e-6)
    };
    let num = |name: &str, fallback| {
        state
            .prop(name)
            .and_then(Value::as_number)
            .unwrap_or(fallback)
    };
    Some(Rig {
        eye: add(camera.target, times(camera.toward, reach)),
        target: camera.target,
        corners,
        up: camera.up,
        perspective,
        reach,
        yaw: num("yaw", 30.0),
        scale: camera.scale,
    })
}

fn length(v: V3) -> f64 {
    dot(v, v).sqrt()
}

/// A viewpoint to start from: the video's camera of `view` at this frame
/// seen from a little to the side and above, framed so the camera, its
/// aim and the frame it sees all fit, with a margin.
pub fn start(
    registry: &Registry,
    scene: &SceneState,
    view: &str,
    width: u32,
    height: u32,
) -> Option<World> {
    let rig = rig(registry, scene, view, width, height)?;
    let state = scene.node(view)?;
    let pitch = state
        .prop("pitch")
        .and_then(Value::as_number)
        .unwrap_or(25.0);
    let yaw = rig.yaw + START_TURN[0];
    let pitch = (pitch + START_TURN[1]).clamp(-75.0, 75.0);
    // What the view can show of the frame, in its own coordinates (where
    // its `pos` and its projections live).
    let px = View::of(scene, width, height);
    let ctx = DrawContext {
        scene,
        view: px,
        registry,
    };
    let (w, h) = (f64::from(width), f64::from(height));
    let seen = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
        .iter()
        .map(|c| ctx.unplace(state, px.from_px(*c)))
        .collect::<Option<Vec<_>>>()?;
    let span = |i: usize| {
        let (lo, hi) = seen
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[i]), hi.max(p[i]))
            });
        (0.5 * (lo + hi), hi - lo)
    };
    let ((cx, bw), (cy, bh)) = (span(0), span(1));
    let pos = Camera3::of(state)?.pos;
    // The camera, its aim and the frame at the aim's depth (and, without
    // perspective, the frame at the camera's depth that closes its box).
    let back = rig.corners.map(|c| add(c, sub(rig.eye, rig.target)));
    let points: Vec<V3> = rig
        .corners
        .iter()
        .copied()
        .chain(back.iter().copied().filter(|_| !rig.perspective))
        .chain([rig.eye, rig.target])
        .collect();
    let mut target = times(
        points.iter().fold([0.0; 3], |a, p| add(a, *p)),
        1.0 / points.len() as f64,
    );
    let room = points
        .iter()
        .map(|p| length(sub(*p, target)))
        .fold(0.0, f64::max)
        .max(1e-6);
    // Mild perspective: as far again as the whole rig is wide, and more.
    let distance = 3.0 * room;
    let (right, up, toward) = crate::space::basis(yaw, pitch, 0.0);
    let mut scale = 1.0;
    // Fit, then centre: twice, as perspective moves things a little when
    // the aim moves.
    for _ in 0..3 {
        let (mut u0, mut u1, mut v0, mut v1) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for p in &points {
            let q = sub(*p, target);
            let k = distance / (distance - dot(q, toward));
            let (u, v) = (k * dot(q, right), k * dot(q, up));
            (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
        }
        scale = (START_FILL * (bw / (u1 - u0).max(1e-9)).min(bh / (v1 - v0).max(1e-9)))
            .clamp(0.01, 1000.0);
        // Where the rig's middle should be, in 3D units off the aim.
        let su = 0.5 * (u0 + u1) - (cx - pos[0]) / scale;
        let sv = 0.5 * (v0 + v1) - (cy - pos[1]) / scale;
        target = add(target, add(times(right, su), times(up, sv)));
    }
    Some(World {
        view: Id::from(view),
        yaw,
        pitch,
        target,
        distance,
        scale,
    })
}

/// How [`start`] turns from the video's camera: degrees of yaw and pitch.
const START_TURN: [f64; 2] = [55.0, 20.0];

/// How much of the frame [`start`] gives the rig.
const START_FILL: f64 = 0.8;

/// Where the x, y and z axes point on screen for a camera turned to `yaw`,
/// `pitch` and `roll` (degrees): for each, how far right, how far up and
/// how far towards the viewer one unit along it goes. An orientation
/// gizmo draws them.
pub fn axes_on_screen(yaw: f64, pitch: f64, roll: f64) -> [[f64; 3]; 3] {
    let (right, up, toward) = crate::space::basis(yaw, pitch, roll);
    let axis = |i: usize| [right[i], up[i], toward[i]];
    [axis(0), axis(1), axis(2)]
}

/// Saffron, the studio's accent: the camera stands out from any scene.
const SAFFRON: [f32; 3] = [0.886, 0.682, 0.290];

/// The video's camera of the world's view drawn into the world view, in
/// frame pixels, over everything: `seen` is the scene through the world's
/// viewpoint ([`look`]) and `rig` the camera ([`rig`], from the scene as
/// the video shows it). Every item belongs to the view, so picking the
/// camera picks the view.
pub fn draw_rig(
    registry: &Registry,
    seen: &SceneState,
    world: &World,
    rig: &Rig,
    width: u32,
    height: u32,
) -> Vec<DisplayItem> {
    let Some(project) = Projector::new(registry, seen, world, width, height) else {
        return Vec::new();
    };
    let node = world.view.clone();
    let lw = (project.px.scale * 0.025).max(1.0);
    let paint = |alpha: f32| Paint {
        rgba: [SAFFRON[0], SAFFRON[1], SAFFRON[2], alpha],
    };
    let mut items = Vec::new();
    let mut stroke = |points: &[V3], closed: bool, width: f64, alpha: f32, dashed: bool| {
        let Some(pts) = points
            .iter()
            .map(|p| project.px(*p))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let mut cmds = Vec::new();
        let mut pts = pts;
        if closed {
            pts.push(pts[0]);
        }
        if dashed {
            dashes(&pts, 4.0 * lw, 3.0 * lw, &mut cmds);
        } else {
            cmds.push(PathCmd::MoveTo(pts[0]));
            cmds.extend(pts[1..].iter().map(|p| PathCmd::LineTo(*p)));
        }
        if cmds.len() > 1 {
            items.push(DisplayItem::Stroke {
                node: node.clone(),
                path: Path(cmds),
                paint: paint(alpha),
                width,
                cap: LineCap::Round,
                join: LineJoin::Round,
            });
        }
    };
    let [c0, c1, c2, c3] = rig.corners;
    let corners = [c0, c1, c2, c3];
    // The body: a pyramid from the eye towards the frame (a box's end for
    // a camera without perspective).
    let body: Vec<V3> = corners
        .iter()
        .map(|c| {
            if rig.perspective {
                add(rig.eye, times(sub(*c, rig.eye), 0.18))
            } else {
                add(rig.eye, times(sub(*c, rig.target), 0.18))
            }
        })
        .collect();
    // What it sees: from the body out to the frame at the aim's depth.
    // Without perspective it sees a box as wide as the frame all the way,
    // so its edges run back to a frame at the camera's own depth, drawn
    // too: otherwise they would end in the air around the body.
    let back: Vec<V3> = corners
        .iter()
        .map(|c| add(*c, sub(rig.eye, rig.target)))
        .collect();
    for ((b, k), c) in body.iter().zip(&back).zip(&corners) {
        let from = if rig.perspective { *b } else { *k };
        stroke(&[from, *c], false, 0.7 * lw, 0.45, true);
    }
    if !rig.perspective {
        stroke(&back, true, 0.7 * lw, 0.45, true);
    }
    stroke(&corners, true, 0.8 * lw, 0.8, false);
    stroke(&[rig.eye, rig.target], false, 0.7 * lw, 0.55, true);
    for b in &body {
        stroke(&[rig.eye, *b], false, lw, 1.0, false);
    }
    stroke(&body, true, lw, 1.0, false);
    // Up: a triangle over the body's top edge, as Blender draws it.
    let edge = sub(body[1], body[0]);
    let size = length(edge);
    if size > 0.0 {
        let mid = times(add(body[0], body[1]), 0.5);
        let lift = |k: f64| times(rig.up, k * size);
        let tri = [
            add(add(mid, times(edge, -0.3)), lift(0.08)),
            add(add(mid, times(edge, 0.3)), lift(0.08)),
            add(mid, lift(0.4)),
        ];
        if let Some(pts) = tri
            .iter()
            .map(|p| project.px(*p))
            .collect::<Option<Vec<_>>>()
        {
            items.push(DisplayItem::Fill {
                node: node.clone(),
                path: Path(vec![
                    PathCmd::MoveTo(pts[0]),
                    PathCmd::LineTo(pts[1]),
                    PathCmd::LineTo(pts[2]),
                    PathCmd::Close,
                ]),
                paint: paint(1.0),
                rule: FillRule::Nonzero,
            });
        }
    }
    // The aim point: a ring.
    if let Some(at) = project.px(rig.target) {
        let r = 3.0 * lw;
        let ring: Vec<PathCmd> = (0..=24)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 24.0;
                let p = [at[0] + r * a.cos(), at[1] + r * a.sin()];
                if i == 0 {
                    PathCmd::MoveTo(p)
                } else {
                    PathCmd::LineTo(p)
                }
            })
            .collect();
        items.push(DisplayItem::Stroke {
            node,
            path: Path(ring),
            paint: paint(1.0),
            width: lw,
            cap: LineCap::Round,
            join: LineJoin::Round,
        });
    }
    items
}

/// A polyline cut into dashes `on` long with gaps `off` long (pixels).
fn dashes(pts: &[[f64; 2]], on: f64, off: f64, out: &mut Vec<PathCmd>) {
    let mut drawing = true;
    let mut left = on;
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut at = 0.0;
        while at < len {
            let step = left.min(len - at);
            let p = |t: f64| {
                [
                    a[0] + (b[0] - a[0]) * t / len,
                    a[1] + (b[1] - a[1]) * t / len,
                ]
            };
            if drawing {
                out.push(PathCmd::MoveTo(p(at)));
                out.push(PathCmd::LineTo(p(at + step)));
            }
            at += step;
            left -= step;
            if left <= 1e-9 {
                drawing = !drawing;
                left = if drawing { on } else { off };
            }
        }
    }
}

/// Where 3D points of the world's view land in frame pixels, through the
/// world's viewpoint.
struct Projector<'s> {
    ctx: DrawContext<'s>,
    px: View,
    state: &'s NodeState,
    camera: Camera3,
}

impl<'s> Projector<'s> {
    fn new(
        registry: &'s Registry,
        seen: &'s SceneState,
        world: &World,
        width: u32,
        height: u32,
    ) -> Option<Projector<'s>> {
        let state = seen.node(world.view.as_str())?;
        let camera = Camera3::of(state)?;
        let px = View::of(seen, width, height);
        Some(Projector {
            ctx: DrawContext {
                scene: seen,
                view: px,
                registry,
            },
            px,
            state,
            camera,
        })
    }

    fn px(&self, p: V3) -> Option<[f64; 2]> {
        let (s, _) = self.camera.project(p)?;
        Some(self.px.to_px(self.ctx.place(self.state, s)?))
    }
}

/// The camera's two handles in the world view, as `(prop, point, pixel)`:
/// `eye` (where it stands) and `target` (where it looks).
pub fn rig_handles(
    registry: &Registry,
    seen: &SceneState,
    world: &World,
    rig: &Rig,
    width: u32,
    height: u32,
) -> Vec<(&'static str, V3, [f64; 2])> {
    let Some(project) = Projector::new(registry, seen, world, width, height) else {
        return Vec::new();
    };
    [("eye", rig.eye), ("target", rig.target)]
        .into_iter()
        .filter_map(|(prop, p)| Some((prop, p, project.px(p)?)))
        .collect()
}

/// `angle` (degrees) as the turn nearest `near`: the same direction, the
/// short way round from it.
fn nearest(near: f64, angle: f64) -> f64 {
    near + (angle - near + 180.0).rem_euclid(360.0) - 180.0
}

/// The camera props that show what `world` shows, as the document keeps
/// them: the yaw the short way round from `yaw`, and every value rounded
/// (see [`tidy`]).
fn wanted(world: &World, yaw: f64) -> Vec<(&'static str, Value)> {
    let mut want = world.camera().to_vec();
    want[0].1 = Value::Number(nearest(yaw, world.yaw));
    want.into_iter()
        .map(|(prop, value)| (prop, tidy(prop, value)))
        .collect()
}

/// A camera value rounded for the document: angles to a hundredth of a
/// degree, places and distances to a thousandth of a unit, the scale to
/// six significant digits. Far finer than a pixel in an ordinary scene,
/// and it reads well.
fn tidy(prop: &str, value: Value) -> Value {
    // Dividing by a power of ten gives the nearest number to the decimal.
    let round = |x: f64, k: f64| (x * k).round() / k;
    match value {
        Value::Number(x) => Value::Number(match prop {
            "yaw" | "pitch" | "roll" => round(x, 100.0),
            "scale" if x != 0.0 => round(x, 10f64.powf(5.0 - x.abs().log10().floor())),
            _ => round(x, 1000.0),
        }),
        Value::Vector(v) => Value::Vector(v.into_iter().map(|x| round(x, 1000.0)).collect()),
        other => other,
    }
}

/// Whether two values are the same within rounding.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x - y).abs() <= 1e-9 * x.abs().max(1.0),
        (Value::Vector(x), Value::Vector(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(x, y)| (x - y).abs() <= 1e-9 * x.abs().max(1.0))
        }
        _ => a == b,
    }
}

/// The view's camera props that make it stand at `eye` and look at
/// `target`, from `rig` (where it is now). `perspective` gives it
/// perspective; moving the eye keeps `scale` times the eye's distance.
fn aimed(
    rig: &Rig,
    eye: V3,
    target: V3,
    perspective: bool,
) -> Result<Vec<(&'static str, Value)>, Problem> {
    let v = sub(eye, target);
    let d = length(v);
    if !(d > 1e-3 && d.is_finite()) {
        return Err(Problem::new(
            "not-draggable",
            "the camera would stand on the point it looks at",
        )
        .with_hint("keep the camera and its aim point apart"));
    }
    let toward = times(v, 1.0 / d);
    let pitch = toward[2].clamp(-1.0, 1.0).asin().to_degrees();
    let yaw = if toward[0].hypot(toward[1]) > 1e-9 {
        nearest(rig.yaw, toward[1].atan2(toward[0]).to_degrees())
    } else {
        rig.yaw // looking straight up or down: keep the turn it had
    };
    let (distance, scale) = if perspective {
        (d, rig.scale * rig.reach / d)
    } else {
        (0.0, rig.scale)
    };
    Ok(vec![
        ("yaw", Value::Number(yaw)),
        ("pitch", Value::Number(pitch)),
        ("target", Value::Vector(target.to_vec())),
        ("distance", Value::Number(distance)),
        ("scale", Value::Number(scale)),
    ])
}

/// The ops making the camera props of `view` show `want` at `frame`, each
/// as any edit at a frame lands (see [`set_value`]); props already there
/// are left alone.
fn set_camera(
    c: &Compiled<'_>,
    now: &NodeState,
    frame: u32,
    want: &[(&'static str, Value)],
) -> Result<Vec<Op>, Problem> {
    let mut ops = Vec::new();
    for (prop, value) in want {
        if now.prop(prop).is_some_and(|v| same(v, value)) {
            continue;
        }
        let path = PropPath::node(now.id.as_str(), prop);
        ops.extend(set_value(c, &path, frame, value.clone())?.ops);
    }
    Ok(ops)
}

/// The transaction moving (`eye`) or pointing (`target`) the video's
/// camera of the world's view at `frame`: the handle goes where the
/// pointer at `px` (frame pixels) falls through the world's viewpoint,
/// keeping what `how.lock` keeps. The other handle stays where it is.
pub fn drag_camera(
    c: &Compiled<'_>,
    world: &World,
    handle: &str,
    frame: u32,
    size: (u32, u32),
    px: [f64; 2],
    how: &Drag3,
) -> Result<Transaction, Problem> {
    let view = world.view.as_str();
    if handle != "eye" && handle != "target" {
        return Err(Problem::new(
            "no-handle",
            format!("`{view}.{handle}` cannot be dragged in the world view"),
        )
        .with_hint("the camera's handles are eye (where it stands) and target (where it looks)"));
    }
    let moving_eye = handle == "eye";
    let (scene, rig, to) = grab(c, world, moving_eye, frame, size, px, how)?;
    let (eye, target) = if moving_eye {
        (to, rig.target)
    } else {
        (rig.eye, to)
    };
    let want = aimed(&rig, eye, target, rig.perspective || moving_eye)?;
    let now = scene
        .node(view)
        .ok_or_else(|| Problem::new("not-found", format!("no node `{view}`")))?;
    let ops = set_camera(c, now, frame, &want)?;
    let label = if moving_eye {
        "move camera"
    } else {
        "point camera"
    };
    Ok(Transaction::labelled(format!("{label} {view}"), ops))
}

/// The transaction sliding the video's camera of the world's view as a
/// whole, as a drag of its body does: where it stands goes where the
/// pointer at `px` falls (as [`drag_camera`] moves `eye`), and where it
/// looks goes with it, so it keeps its direction and lens. With `step`
/// (3D units, shared with things moved alongside) it slides by that
/// instead. Returns the step taken.
pub fn slide_camera(
    c: &Compiled<'_>,
    world: &World,
    frame: u32,
    size: (u32, u32),
    px: [f64; 2],
    how: &Drag3,
    step: Option<V3>,
) -> Result<(Transaction, V3), Problem> {
    let view = world.view.as_str();
    let (scene, rig, to) = grab(c, world, true, frame, size, px, how)?;
    let from = how.from.unwrap_or(rig.eye);
    let step = step.unwrap_or_else(|| sub(to, from));
    let want = aimed(
        &rig,
        add(rig.eye, step),
        add(rig.target, step),
        rig.perspective,
    )?;
    let now = scene
        .node(view)
        .ok_or_else(|| Problem::new("not-found", format!("no node `{view}`")))?;
    let ops = set_camera(c, now, frame, &want)?;
    Ok((
        Transaction::labelled(format!("move camera {view}"), ops),
        step,
    ))
}

/// The scene at `frame` as the video shows it, the camera of the world's
/// view in it, and where its `eye` (or `target`) would go under the
/// pointer at `px`, seen through the world's viewpoint.
fn grab(
    c: &Compiled<'_>,
    world: &World,
    eye: bool,
    frame: u32,
    size: (u32, u32),
    px: [f64; 2],
    how: &Drag3,
) -> Result<(SceneState, Rig, V3), Problem> {
    let view = world.view.as_str();
    let scene = c.evaluate(frame).map_err(|e| Problem::from(&e))?;
    let rig = rig(c.registry, &scene, view, size.0, size.1)
        .ok_or_else(|| Problem::new("not-draggable", format!("`{view}` has no camera to move")))?;
    let seen = look(&scene, world);
    let state = seen
        .node(view)
        .ok_or_else(|| Problem::new("not-found", format!("no node `{view}`")))?;
    let camera = Camera3::of(state)
        .ok_or_else(|| Problem::new("not-draggable", format!("`{view}` has no camera to move")))?;
    let pxv = View::of(&seen, size.0, size.1);
    let ctx = DrawContext {
        scene: &seen,
        view: pxv,
        registry: c.registry,
    };
    let local = ctx.unplace(state, pxv.from_px(px)).ok_or_else(|| {
        Problem::new(
            "not-draggable",
            format!("`{view}` cannot be placed under the pointer"),
        )
    })?;
    let from = how.from.unwrap_or(if eye { rig.eye } else { rig.target });
    let to = camera.unproject(from, local, how.lock).ok_or_else(|| {
        let message = match how.lock {
            Lock::View => "the camera's handle would go behind the viewpoint".to_owned(),
            Lock::Axis(_) => format!(
                "the {} axis points at the viewpoint, so the camera cannot follow the pointer along it",
                how.lock.name()
            ),
            Lock::Plane(_) => format!(
                "the {} plane is seen edge-on, so the camera cannot follow the pointer in it",
                how.lock.name()
            ),
        };
        Problem::new("not-draggable", message).with_hint("turn the world view, or drag less far")
    })?;
    Ok((scene, rig, to))
}

/// A camera move made by [`to_view`]: in beat `beat`, from `offset` frames
/// into it, `frames` long, with `ease` (the tween's default without one).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Move {
    pub beat: Id,
    #[serde(default)]
    pub offset: u32,
    pub frames: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<String>,
}

/// The transaction putting the video's camera of the world's view where
/// the world looks from (its roll back to 0), so the frame shows what the
/// world view shows.
///
/// - **Without a move:** at `frame`, as any edit at a frame lands (before
///   a tween on a prop its value, after one its end, refused during one).
/// - **With a move:** a tween of each prop that changes, all over the
///   move's frames, starting from what the camera holds when it begins;
///   the yaw goes the short way round. The first is placed at the move's
///   offset and the others `with` it, so moving it moves them all; they
///   make one camera move ([`crate::edit::CameraMove`]). Refused, as any
///   clips, where they would overlap another tween of the same prop or
///   leave their beat.
pub fn to_view(
    c: &Compiled<'_>,
    world: &World,
    frame: u32,
    mv: Option<&Move>,
) -> Result<Transaction, Problem> {
    world.check(c.doc)?;
    let view = world.view.as_str();
    let Some(mv) = mv else {
        let scene = c.evaluate(frame).map_err(|e| Problem::from(&e))?;
        let now = scene
            .node(view)
            .ok_or_else(|| Problem::new("not-found", format!("no node `{view}`")))?;
        let yaw = now.prop("yaw").and_then(Value::as_number).unwrap_or(30.0);
        let want = wanted(world, yaw);
        let ops = set_camera(c, now, frame, &want)?;
        return Ok(Transaction::labelled(format!("camera to view {view}"), ops));
    };
    let start = c.beat_start(mv.beat.as_str()).ok_or_else(|| {
        Problem::new("unknown-beat", format!("no beat `{}`", mv.beat)).with_hint(format!(
            "beats are: {}",
            c.doc
                .beats
                .iter()
                .map(|b| b.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })? + mv.offset;
    if mv.frames == 0 {
        return Err(Problem::new(
            "invalid",
            "a camera move needs at least one frame",
        ));
    }
    let at = |prop: &str| {
        c.value_at(&PropPath::node(view, prop), start)
            .map_err(|e| Problem::from(&e))
    };
    let yaw = at("yaw")?.as_number().unwrap_or(30.0);
    let want = wanted(world, yaw);
    let mut taken: BTreeSet<String> = c.doc.ids().map(|id| id.to_string()).collect();
    let mut ops = Vec::new();
    let mut lead: Option<String> = None;
    for (prop, value) in want {
        if same(&at(prop)?, &value) {
            continue;
        }
        let id = (1..)
            .map(|n| match n {
                1 => format!("{view}_{prop}"),
                n => format!("{view}_{prop}{n}"),
            })
            .find(|id| !taken.contains(id))
            .expect("an unused id exists");
        taken.insert(id.clone());
        let mut clip = serde_json::json!({
            "id": id,
            "type": "tween",
            "target": format!("{view}.{prop}"),
            "to": value,
            "frames": mv.frames,
        });
        match &lead {
            Some(first) => clip["with"] = first.clone().into(),
            None => {
                clip["offset"] = mv.offset.into();
                lead = Some(id.clone());
            }
        }
        if let Some(ease) = &mv.ease {
            clip["ease"] = ease.clone().into();
        }
        let clip: Clip = serde_json::from_value(clip).map_err(|e| {
            Problem::new("invalid", format!("cannot make the camera move: {e}"))
                .with_hint("eases are listed in the guide: smooth, linear, easeInOut, ...")
        })?;
        ops.push(Op::AddClip {
            beat: mv.beat.clone(),
            clip,
            index: None,
        });
    }
    let tx = Transaction::labelled(format!("move camera {view}"), ops);
    crate::ops::apply(c.registry, c.doc, &tx).map_err(|e| Problem::from(&e))?;
    Ok(tx)
}

/// The transaction making the camera move that clip `id` belongs to (see
/// [`crate::edit::CameraMove`]) end where `world` looks from: its clips
/// give way to those [`to_view`] makes over the same frames, with the same
/// ease, from what the camera holds when it begins. Its view must be the
/// world's.
pub fn move_to_view(c: &Compiled<'_>, world: &World, id: &str) -> Result<Transaction, Problem> {
    world.check(c.doc)?;
    let found = crate::edit::camera_move_of(c.registry, c.doc, c.timeline(), id)
        .ok_or_else(|| {
            Problem::new("not-found", format!("clip `{id}` is not part of a camera move"))
                .with_hint("a camera move is two or more tweens of one camera's props that start and end together")
        })?;
    if found.camera != world.view {
        return Err(Problem::new(
            "invalid",
            format!(
                "the move turns the camera of `{}`, and the world looks into `{}`",
                found.camera, world.view
            ),
        )
        .with_hint(format!("look into `{}` first", found.camera)));
    }
    let (beat, ease) = c
        .doc
        .beats
        .iter()
        .find_map(|b| {
            let clip = b.clips.iter().find(|clip| clip.id == found.id)?;
            match &clip.kind {
                crate::document::ClipKind::Tween { ease, .. } => Some((b, *ease)),
                _ => None,
            }
        })
        .expect("a move's clips are tweens of its beat");
    let beat_start = c
        .beat_start(beat.id.as_str())
        .expect("the move's beat is placed");
    // The default ease stays unwritten, as in the clips it replaces.
    let ease = (ease != crate::document::Ease::default())
        .then(|| serde_json::to_value(ease).ok())
        .flatten()
        .and_then(|v| v.as_str().map(str::to_owned));
    let mv = Move {
        beat: beat.id.clone(),
        offset: found.start - beat_start,
        frames: found.end - found.start,
        ease,
    };
    let ids: Vec<&str> = found.clips.iter().map(Id::as_str).collect();
    let removing = crate::edit::remove_clips(c.doc, &ids)?;
    let (without, prepared) =
        crate::ops::apply_prepared(c.registry, c.doc, &removing).map_err(|e| Problem::from(&e))?;
    let rest = Compiled::of(c.registry, &without.doc, std::sync::Arc::new(prepared));
    let adding = to_view(&rest, world, beat_start + mv.offset, Some(&mv))?;
    if adding.ops.is_empty() {
        return Err(Problem::new(
            "invalid",
            "the camera already looks from there when the move begins",
        )
        .with_hint("turn, slide or zoom the world view first, or delete the move"));
    }
    let mut ops = removing.ops;
    ops.extend(adding.ops);
    let tx = Transaction::labelled(format!("camera move {id} to view"), ops);
    crate::ops::apply(c.registry, c.doc, &tx).map_err(|e| Problem::from(&e))?;
    Ok(tx)
}
