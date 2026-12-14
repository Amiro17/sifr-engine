//! Editing at a frame: where an edit lands, setting values, and dragging
//! handles (including through expressions, by solving for a param).
//!
//! The rule for "set this value at frame f", for a param or a constant node
//! property:
//!
//! - **Before any tween** on it has started (including a tween's own first
//!   frame, which still shows the incoming value), the edit changes the
//!   document value.
//! - **After a tween** on it has finished, the edit changes that tween's
//!   `to`, so the value shown at f becomes exactly the new value.
//! - **While a tween is moving it**, the edit is refused: it would be
//!   ambiguous. The problem names the frames where it can be edited.
//!
//! Every function here builds a [`Transaction`] and applies nothing, so
//! callers decide how edits group into undo steps (a whole drag gesture is
//! one step).

use std::collections::BTreeSet;

use serde::Serialize;

use crate::compile::Compiled;
use crate::document::{Anchor, ClipKind, Document, Id, Node, Prop, PropPath, Value};
use crate::draw::{AxesMap, DrawContext, View};
use crate::error::Problem;
use crate::expr::{Expr, Name};
use crate::ops::{Op, Transaction};
use crate::registry::{Registry, ValueType};
use crate::scene::{NodeState, SceneState};
use crate::space::{Camera3, Lock, V3};
use crate::timeline::Timeline;

/// Where an edit at a frame lands; see the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EditTarget {
    /// The document value (no tween has changed it yet).
    Base,
    /// The `to` of a tween that has finished by this frame.
    TweenEnd { clip: Id },
    /// A tween is moving the value. It can be edited at frame `before`
    /// (the tween's first frame) or at `after` (its end, if that frame is on
    /// the timeline), or through the clip's `to`.
    Animating {
        clip: Id,
        before: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        after: Option<u32>,
    },
}

/// Where an edit of `path` at `frame` (clamped) would land.
pub fn edit_target(c: &Compiled<'_>, path: &PropPath, frame: u32) -> EditTarget {
    let timeline = c.timeline();
    let frame = timeline.clamp(frame);
    let mut target = EditTarget::Base;
    for span in timeline.tweens(path) {
        if frame <= span.start {
            break;
        }
        let found = &c.doc.beats[span.beat].clips[span.clip];
        let clip = found.id.clone();
        if frame >= span.end {
            // A tween that ends where it began shows the value from before
            // it, so the edit lands where that value comes from.
            if !found.kind.returns() {
                target = EditTarget::TweenEnd { clip };
            }
            continue;
        }
        return EditTarget::Animating {
            clip,
            before: span.start,
            after: (span.end < timeline.total_frames()).then_some(span.end),
        };
    }
    target
}

fn animating_problem(path: &PropPath, frame: u32, target: &EditTarget) -> Option<Problem> {
    let EditTarget::Animating {
        clip,
        before,
        after,
    } = target
    else {
        return None;
    };
    let mut hint = format!("edit it at frame {before} (before the tween)");
    match after {
        Some(after) => hint.push_str(&format!(" or {after} (after it)")),
        None => hint.push_str(" or change clip `"),
    }
    if after.is_none() {
        hint.push_str(&format!(
            "{clip}`'s `to`, since the tween runs to the end of the timeline"
        ));
    } else {
        hint.push_str(&format!(", or change clip `{clip}`'s `to`"));
    }
    Some(Problem {
        code: "animating".into(),
        at: Some(path.to_string()),
        message: format!("`{path}` is being animated by clip `{clip}` at frame {frame}"),
        hint: Some(hint),
    })
}

pub fn parse_path(path: &str) -> Result<PropPath, Problem> {
    path.parse().map_err(|e: String| {
        Problem::new("usage", e).with_hint("use a param id like `a` or node.prop like `dot.pos`")
    })
}

/// A value with every `-0` made `0`, so edits (a drag snapped to the grid,
/// say) never write `-0.0` into a file.
fn without_negative_zero(value: Value) -> Value {
    match value {
        Value::Number(n) => Value::Number(n + 0.0),
        Value::Vector(v) => Value::Vector(v.into_iter().map(|n| n + 0.0).collect()),
        other => other,
    }
}

/// A transaction that makes `path` show `value` at `frame`.
pub fn set_value(
    c: &Compiled<'_>,
    path: &PropPath,
    frame: u32,
    value: Value,
) -> Result<Transaction, Problem> {
    let value = without_negative_zero(value);
    let doc = c.doc;
    match path {
        PropPath::Param(id) => {
            if doc.param(id.as_str()).is_none() {
                return Err(Problem::new("not-found", format!("no param `{id}`")));
            }
        }
        PropPath::NodeProp { node, prop } => {
            let n = doc
                .node(node.as_str())
                .ok_or_else(|| Problem::new("not-found", format!("no node `{node}`")))?;
            if let Some(Prop::Expr(src)) = n.props.get(prop) {
                return Err(Problem {
                    code: "is-expression".into(),
                    at: Some(path.to_string()),
                    message: format!("`{path}` is the expression `{}`", src.expr),
                    hint: Some(
                        "edit the expression, or replace it with a constant using setProp".into(),
                    ),
                });
            }
        }
    }
    let target = edit_target(c, path, frame);
    if let Some(problem) = animating_problem(path, frame, &target) {
        return Err(problem);
    }
    let op = match (&target, path) {
        (EditTarget::Base, PropPath::Param(id)) => Op::SetParam {
            id: id.clone(),
            value,
        },
        (EditTarget::Base, PropPath::NodeProp { node, prop }) => Op::SetProp {
            node: node.clone(),
            prop: prop.clone(),
            value: Some(Prop::Const(value)),
        },
        (EditTarget::TweenEnd { clip }, _) => {
            let mut clip = doc
                .clip(clip.as_str())
                .expect("timeline clip exists")
                .clone();
            if let ClipKind::Tween { to, .. } = &mut clip.kind {
                *to = value;
            }
            Op::SetClip { clip }
        }
        (EditTarget::Animating { .. }, _) => unreachable!("refused above"),
    };
    Ok(Transaction::labelled(format!("set {path}"), vec![op]))
}

/// Params that an expression property depends on, directly or through
/// other expression properties.
fn params_behind(c: &Compiled<'_>, node: usize, prop: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![(node, prop.to_owned())];
    while let Some((ni, prop)) = stack.pop() {
        if !seen.insert((ni, prop.clone())) {
            continue;
        }
        let Some(expr) = c.exprs[ni].get(prop.as_str()) else {
            continue;
        };
        collect(c, expr, &mut found, &mut stack);
    }
    found.into_iter().collect()
}

fn collect(
    c: &Compiled<'_>,
    expr: &Expr,
    found: &mut BTreeSet<String>,
    stack: &mut Vec<(usize, String)>,
) {
    for name in expr.names() {
        match name {
            Name::Var(v) => {
                if c.params.contains_key(v) {
                    found.insert(v.to_owned());
                }
            }
            Name::Prop { node, prop } => {
                if let Some(&ni) = c.nodes.get(node) {
                    stack.push((ni, prop.to_owned()));
                }
            }
            // A called function's own params shape its curve; dragging solves
            // for the params in the arguments (`[a, parabola.fn(a)]` slides
            // along the parabola by `a`).
            Name::Call { .. } => {}
        }
    }
}

/// Whether a node's position-like props are in axes coordinates.
fn axes_space(scene: &SceneState, node: &str) -> Option<AxesMap> {
    let state = scene.node(node)?;
    let Some(Value::Text(axes)) = state.prop("axes") else {
        return None;
    };
    AxesMap::of(scene.node(axes)?)
}

/// How a drag moves a handle of a 3D view's member; 2D handles ignore it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drag3 {
    /// What the move keeps: the point's depth (`View`), an axis or a plane.
    pub lock: Lock,
    /// Round each moved coordinate to the quarter-unit grid when that
    /// shifts the handle by at most this many pixels; 0 never rounds.
    pub snap: f64,
    /// Where the handle was when the gesture began, so the lock's line or
    /// plane goes through it and every update of one gesture lands the same
    /// way. `None`: its value at the frame.
    pub from: Option<V3>,
}

/// A transaction that moves handle `prop` of `node` to pixel `px` in a
/// `width` x `height` frame at `frame`.
///
/// A handle of a 3D view's member is a 3D point: a constant one moves to
/// where `how` puts it under the pointer (see [`Camera3::unproject`]); one
/// given by an expression solves for its param so that its projection
/// follows the pointer.
///
/// A constant position is set directly (through [`set_value`]). A position
/// given by an expression that depends on exactly one number param is moved
/// by solving for that param, starting from its current value, so repeated
/// calls during one drag follow the curve continuously. A node attached to
/// another has an `offset` handle instead of `pos`: dragging it sets the
/// offset from the anchor.
#[allow(clippy::too_many_arguments)]
pub fn drag(
    c: &Compiled<'_>,
    registry: &Registry,
    node: &str,
    prop: &str,
    frame: u32,
    size: (u32, u32),
    px: [f64; 2],
    how: &Drag3,
) -> Result<Transaction, Problem> {
    let doc = c.doc;
    let n = doc
        .node(node)
        .ok_or_else(|| Problem::new("not-found", format!("no node `{node}`")))?;
    let ty = registry.get(&n.ty).expect("validated type");
    let attached = matches!(n.props.get("attach"), Some(Prop::Const(Value::Text(_))));
    let offset_handle = attached && prop == "offset";
    if !offset_handle && !ty.handles.iter().any(|h| h == prop) {
        return Err(
            Problem::new("no-handle", format!("`{node}.{prop}` cannot be dragged")).with_hint(
                format!(
                    "`{}` nodes have handles: {}",
                    ty.name,
                    if ty.handles.is_empty() {
                        "(none)".into()
                    } else {
                        ty.handles.join(", ")
                    }
                ),
            ),
        );
    }
    let scene = c.seen(frame).map_err(|e| Problem::from(&e))?;
    let view = View::of(&scene, size.0, size.1);
    let ctx = DrawContext {
        scene: &scene,
        view,
        registry,
    };
    // The pointer in the scene, and in the node's own frame (its groups').
    let world_point = view.from_px(px);
    let state = scene
        .node(node)
        .ok_or_else(|| Problem::new("not-found", format!("no node `{node}`")))?;
    let scene_point = ctx.unplace(state, world_point).ok_or_else(|| {
        Problem::new(
            "not-draggable",
            format!("`{node}` is bent by its group or stands on a plane seen edge-on, and no point of it lands under the pointer"),
        )
        .with_hint("drag it where its group's matrix or warp reaches, or set the group's `bend` to 0 to place it")
    })?;
    if let Some((_, camera)) = crate::space::camera_of(&ctx, state) {
        let group = crate::space::frame_of(&ctx, state);
        if let Some(Prop::Expr(_)) = n.props.get(prop) {
            let project = |v: &Value| {
                camera
                    .project(group.apply(crate::space::v3(v)?))
                    .map(|(s, _)| s)
            };
            return drag_expression(c, n, prop, frame, project, scene_point);
        }
        let (_, to) = point3_drag(&ctx, state, camera, &group, prop, scene_point, how)?;
        let path = PropPath::node(node, prop);
        return set_value(c, &path, frame, Value::Vector(to.to_vec()));
    }
    if offset_handle {
        let anchor = scene
            .node(node)
            .and_then(|s| s.prop("attach"))
            .and_then(|v| match v {
                Value::Text(id) => scene.node(id),
                _ => None,
            })
            .and_then(|target| ctx.place(target, ctx.anchor(target)?))
            .ok_or_else(|| {
                Problem::new(
                    "not-draggable",
                    format!("`{node}` is attached to a node with no position"),
                )
            })?;
        // Attachment offsets are in the scene, like the anchor.
        let offset = vec![world_point[0] - anchor[0], world_point[1] - anchor[1]];
        return set_value(
            c,
            &PropPath::node(node, "offset"),
            frame,
            Value::Vector(offset),
        );
    }
    let point = match axes_space(&scene, node) {
        Some(axes) => axes.from_scene(scene_point),
        None => scene_point,
    };
    let path = PropPath::node(node, prop);

    let Some(Prop::Expr(_)) = n.props.get(prop) else {
        return set_value(c, &path, frame, Value::Vector(point.to_vec()));
    };
    let plain = |v: &Value| match v.as_vector()? {
        [x, y] if x.is_finite() && y.is_finite() => Some([*x, *y]),
        _ => None,
    };
    drag_expression(c, n, prop, frame, plain, point)
}

/// Where dragging constant 3D handle `prop` of `state` to `local` (2D, in
/// its view's frame) puts it: (where it started, where it goes), both in
/// the node's own coordinates, inside `group` (the group3ds it is in).
fn point3_drag(
    ctx: &DrawContext<'_>,
    state: &NodeState,
    camera: Camera3,
    group: &crate::space::Frame3,
    prop: &str,
    local: [f64; 2],
    how: &Drag3,
) -> Result<(V3, V3), Problem> {
    let path = PropPath::node(state.id.as_str(), prop);
    let from = match how.from {
        Some(p) => p,
        None => state
            .prop(prop)
            .and_then(crate::space::v3)
            .ok_or_else(|| Problem::new("not-draggable", format!("`{path}` is not a 3D point")))?,
    };
    if group.inverse().is_none() {
        return Err(Problem::new(
            "not-draggable",
            format!(
                "the group of `{path}` flattens space, so no point of it lands under the pointer"
            ),
        )
        .with_hint("give the group3d a matrix and scale that keep three dimensions"));
    }
    let mut to = camera.unproject_in(group, from, local, how.lock).ok_or_else(|| {
        let lock = how.lock.name();
        let (message, hint) = match how.lock {
            Lock::View => (
                format!("`{path}` would go behind the camera"),
                "drag it less far, or raise the view's `distance`",
            ),
            Lock::Axis(_) => (
                format!("the {lock} axis points at the camera, so `{path}` cannot follow the pointer along it"),
                "turn the view, or move along another axis",
            ),
            Lock::Plane(_) => (
                format!("the {lock} plane is seen edge-on, so `{path}` cannot follow the pointer in it"),
                "turn the view, or move in another plane",
            ),
        };
        Problem::new("not-draggable", message).with_hint(hint)
    })?;
    if how.snap > 0.0 {
        let px = |q: V3| {
            camera
                .project(group.apply(q))
                .and_then(|(s, _)| Some(ctx.view.to_px(ctx.place(state, s)?)))
        };
        if let Some(raw) = px(to) {
            for i in 0..3 {
                if to[i] == from[i] {
                    continue;
                }
                let mut round = to;
                round[i] = (to[i] * 4.0).round() / 4.0;
                if px(round).is_some_and(|q| (q[0] - raw[0]).hypot(q[1] - raw[1]) <= how.snap) {
                    to = round;
                }
            }
        }
    }
    Ok((from, to))
}

/// Constant 3D handle `prop` of `node`, dragged to pixel `px`: its view,
/// (where it started, where it goes) and the frame of the group3ds it is
/// in. `None` for a 2D handle or one given by an expression.
#[allow(clippy::too_many_arguments)]
pub fn drag_point3(
    c: &Compiled<'_>,
    registry: &Registry,
    node: &str,
    prop: &str,
    frame: u32,
    size: (u32, u32),
    px: [f64; 2],
    how: &Drag3,
) -> Result<Option<(Id, V3, V3, crate::space::Frame3)>, Problem> {
    let Some(n) = c.doc.node(node) else {
        return Ok(None);
    };
    let is_handle = registry
        .get(&n.ty)
        .is_some_and(|t| t.in_space() && t.handles.iter().any(|h| h == prop));
    if !is_handle || matches!(n.props.get(prop), Some(Prop::Expr(_))) {
        return Ok(None);
    }
    let scene = c.seen(frame).map_err(|e| Problem::from(&e))?;
    let view = View::of(&scene, size.0, size.1);
    let ctx = DrawContext {
        scene: &scene,
        view,
        registry,
    };
    let Some(state) = scene.node(node) else {
        return Ok(None);
    };
    let Some((view_node, camera)) = crate::space::camera_of(&ctx, state) else {
        return Ok(None);
    };
    let local = ctx.unplace(state, view.from_px(px)).ok_or_else(|| {
        Problem::new(
            "not-draggable",
            format!("`{node}` is bent by its group or stands on a plane seen edge-on, and no point of it lands under the pointer"),
        )
    })?;
    let group = crate::space::frame_of(&ctx, state);
    let (from, to) = point3_drag(&ctx, state, camera, &group, prop, local, how)?;
    Ok(Some((view_node.id.clone(), from, to, group)))
}

/// Drag a handle given by an expression: solve for the one number param it
/// depends on, so that `place` (where a value of the prop is drawn, in the
/// node's frame) lands nearest `goal`, starting from the param's current
/// value.
fn drag_expression(
    c: &Compiled<'_>,
    n: &Node,
    prop: &str,
    frame: u32,
    place: impl Fn(&Value) -> Option<[f64; 2]>,
    goal: [f64; 2],
) -> Result<Transaction, Problem> {
    let node = n.id.as_str();
    let path = PropPath::node(node, prop);
    let Some(Prop::Expr(src)) = n.props.get(prop) else {
        return Err(Problem::new(
            "not-draggable",
            format!("`{path}` is not an expression"),
        ));
    };
    let ni = c.nodes[node];
    let params = params_behind(c, ni, prop);
    let [param] = params.as_slice() else {
        let reads = if params.is_empty() {
            "no params".to_owned()
        } else {
            format!("params {}", params.join(", "))
        };
        return Err(Problem {
            code: "not-draggable".into(),
            at: Some(path.to_string()),
            message: format!("`{path}` is the expression `{}`, which reads {reads}", src.expr),
            hint: Some("dragging solves for exactly one number param; edit the expression in the inspector instead".into()),
        });
    };
    let param_path = PropPath::param(param);
    let target = edit_target(c, &param_path, frame);
    if let Some(problem) = animating_problem(&param_path, frame, &target) {
        return Err(problem);
    }
    let start = c
        .value_at(&param_path, frame)
        .ok()
        .and_then(|v| v.as_number())
        .ok_or_else(|| Problem::new("not-draggable", format!("param `{param}` is not a number")))?;
    let f = |v: f64| -> Option<[f64; 2]> {
        let value = c
            .value_with_param(&path, frame, param, Value::Number(v))
            .ok()?;
        place(&value)
    };
    let solved = solve_1d(f, start, goal);
    set_value(c, &param_path, frame, Value::Number(solved))
}

/// Find `v` near `start` minimising |f(v) - target|² with damped
/// Gauss-Newton steps. Returns `start` if no step improves on it.
fn solve_1d(f: impl Fn(f64) -> Option<[f64; 2]>, start: f64, target: [f64; 2]) -> f64 {
    let err = |v: f64| {
        f(v).map(|[x, y]| (x - target[0]).powi(2) + (y - target[1]).powi(2))
            .unwrap_or(f64::INFINITY)
    };
    let mut v = start;
    let mut e = err(v);
    if !e.is_finite() {
        return start;
    }
    for _ in 0..40 {
        let h = 1e-6 * v.abs().max(1.0);
        let (Some(fv), Some(lo), Some(hi)) = (f(v), f(v - h), f(v + h)) else {
            break;
        };
        let j = [(hi[0] - lo[0]) / (2.0 * h), (hi[1] - lo[1]) / (2.0 * h)];
        let jj = j[0] * j[0] + j[1] * j[1];
        if jj < 1e-18 {
            break;
        }
        let r = [target[0] - fv[0], target[1] - fv[1]];
        let mut step = (j[0] * r[0] + j[1] * r[1]) / jj;
        let mut improved = false;
        for _ in 0..30 {
            let candidate = v + step;
            let ce = err(candidate);
            if ce < e {
                v = candidate;
                e = ce;
                improved = true;
                break;
            }
            step *= 0.5;
        }
        if !improved || step.abs() < 1e-12 * v.abs().max(1.0) {
            break;
        }
    }
    v
}

/// A transaction moving clip `id` to start `offset` frames into its beat
/// and last `frames` frames (`None`: keep its length), both clamped so the
/// clip stays inside its beat. A clip that runs to the end of its beat and
/// still does keeps following the beat.
///
/// `offset` is always frames into the beat. A clip placed by another
/// (`after` or `with`) keeps its anchor: its `offset` becomes the distance
/// from that point.
pub fn retime_clip(
    doc: &Document,
    id: &str,
    offset: i64,
    frames: Option<i64>,
) -> Result<Transaction, Problem> {
    let (beat, clip) = doc
        .beats
        .iter()
        .find_map(|b| b.clips.iter().find(|c| c.id == id).map(|c| (b, c)))
        .ok_or_else(|| Problem::new("not-found", format!("no clip `{id}`")))?;
    let beat_len = i64::from(beat.frames);
    let timeline = Timeline::new(doc).map_err(|e| Problem::from(&e))?;
    // Where a clip of this beat sits now, in frames into the beat.
    let placed = |id: &str| {
        let bi = doc.beats.iter().position(|b| b.id == beat.id)?;
        let start = timeline.beat_starts()[bi];
        timeline
            .spans()
            .iter()
            .find(|s| s.beat == bi && doc.beats[bi].clips[s.clip].id == id)
            .map(|s| (i64::from(s.start - start), i64::from(s.end - start)))
    };
    // A cued clip starts on its word: its length can change, its start not.
    if let Some(cue) = &clip.cue {
        let Some(frames) = frames else {
            return Err(Problem::new(
                "cued",
                format!("clip `{id}` starts on the word `{cue}`; it moves with the narration"),
            )
            .with_hint("remove its cue to place it by hand, or move the word in the caption"));
        };
        let mut longer = clip.clone();
        longer.frames = Some(frames.clamp(1, beat_len) as u32);
        return Ok(Transaction::labelled(
            format!("retime {id}"),
            vec![Op::SetClip { clip: longer }],
        ));
    }
    let (start, end) = placed(id).expect("a valid clip is placed");
    let frames = frames.unwrap_or(end - start).clamp(1, beat_len);
    let offset = offset.clamp(0, beat_len - frames);
    let mut moved = clip.clone();
    moved.offset = match clip.anchor() {
        Some((anchor, side)) => {
            let (a_start, a_end) = placed(anchor.as_str()).expect("a valid anchor is placed");
            let point = match side {
                Anchor::End => a_end,
                Anchor::Start => a_start,
            };
            (offset - point) as i32
        }
        None => offset as i32,
    };
    moved.frames = if clip.frames.is_none() && offset + frames == beat_len {
        None
    } else {
        Some(frames as u32)
    };
    Ok(Transaction::labelled(
        format!("retime {id}"),
        vec![Op::SetClip { clip: moved }],
    ))
}

/// [`retime_clip`] for several clips as one transaction (a camera move's
/// clips, together): each starts `offset` frames into its beat and lasts
/// `frames` (`None`: keeps its length). A clip placed by another of them is
/// retimed after that one, so it keeps its anchor.
pub fn retime_clips(
    doc: &Document,
    ids: &[&str],
    offset: i64,
    frames: Option<i64>,
) -> Result<Transaction, Problem> {
    let mut left: Vec<&str> = Vec::new();
    for id in ids {
        if !left.contains(id) {
            left.push(id);
        }
    }
    let label = format!("retime {}", left.join(", "));
    let mut next = doc.clone();
    let mut ops = Vec::new();
    while !left.is_empty() {
        // One whose anchor is not still waiting to be retimed.
        let waits = |id: &str| {
            next.clip(id)
                .and_then(|c| c.anchor())
                .is_some_and(|(a, _)| a != id && left.contains(&a.as_str()))
        };
        let i = left.iter().position(|id| !waits(id)).unwrap_or(0);
        let id = left.remove(i);
        let tx = retime_clip(&next, id, offset, frames)?;
        for op in &tx.ops {
            let Op::SetClip { clip } = op else { continue };
            let held = next.beats.iter_mut().flat_map(|b| &mut b.clips);
            if let Some(c) = held.into_iter().find(|c| c.id == clip.id) {
                *c = clip.clone();
            }
        }
        ops.extend(tx.ops);
    }
    Ok(Transaction::labelled(label, ops))
}

/// A camera move: in one beat, the tweens of one camera's props (its type's
/// [`camera`](crate::registry::NodeType::camera) props) that start and end
/// on the same frames, play once and share an ease, two or more of them.
/// Editors show each as one move, and retime and remove its clips together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CameraMove {
    /// The first of its clips in the beat, which stands for the move.
    pub id: Id,
    /// The node whose camera moves (a 3D view, a camera).
    pub camera: Id,
    /// Its clips in the beat's order, `id` first.
    pub clips: Vec<Id>,
    /// The props they tween, in the same order.
    pub props: Vec<String>,
    pub start: u32,
    pub end: u32,
}

/// The camera moves of beat `beat` (an index into `doc.beats`), in the
/// order their first clips come; see [`CameraMove`].
pub fn camera_moves(
    registry: &Registry,
    doc: &Document,
    timeline: &Timeline,
    beat: usize,
) -> Vec<CameraMove> {
    let mut moves: Vec<(CameraMove, crate::document::Ease)> = Vec::new();
    for span in timeline.spans().iter().filter(|s| s.beat == beat) {
        let clip = &doc.beats[beat].clips[span.clip];
        let ClipKind::Tween {
            target: PropPath::NodeProp { node, prop },
            ease,
            repeat: 1,
            alternate: false,
            ..
        } = &clip.kind
        else {
            continue;
        };
        let camera = doc
            .node(node.as_str())
            .and_then(|n| registry.get(&n.ty))
            .is_some_and(|t| t.camera.contains(&prop.as_str()));
        if !camera {
            continue;
        }
        let same = moves.iter_mut().find(|(m, e)| {
            m.camera == *node && m.start == span.start && m.end == span.end && e == ease
        });
        match same {
            Some((m, _)) => {
                m.clips.push(clip.id.clone());
                m.props.push(prop.clone());
            }
            None => moves.push((
                CameraMove {
                    id: clip.id.clone(),
                    camera: node.clone(),
                    clips: vec![clip.id.clone()],
                    props: vec![prop.clone()],
                    start: span.start,
                    end: span.end,
                },
                *ease,
            )),
        }
    }
    moves
        .into_iter()
        .map(|(m, _)| m)
        .filter(|m| m.clips.len() > 1)
        .collect()
}

/// The camera move clip `id` belongs to, if it belongs to one.
pub fn camera_move_of(
    registry: &Registry,
    doc: &Document,
    timeline: &Timeline,
    id: &str,
) -> Option<CameraMove> {
    let beat = doc
        .beats
        .iter()
        .position(|b| b.clips.iter().any(|c| c.id == id))?;
    camera_moves(registry, doc, timeline, beat)
        .into_iter()
        .find(|m| m.clips.iter().any(|c| c == id))
}

/// Ops that give each clip placed by a clip in `removed` (`after` or `with`
/// it), and not removed itself, a place of its own: the frame it starts at
/// now, as its offset into the beat. Its length is kept.
fn repin(doc: &Document, removed: &BTreeSet<&str>) -> Vec<Op> {
    if removed.is_empty() {
        return Vec::new();
    }
    let Ok(timeline) = Timeline::new(doc) else {
        return Vec::new();
    };
    let mut ops = Vec::new();
    for span in timeline.spans() {
        let clip = &doc.beats[span.beat].clips[span.clip];
        let Some((anchor, _)) = clip.anchor() else {
            continue;
        };
        if removed.contains(clip.id.as_str()) || !removed.contains(anchor.as_str()) {
            continue;
        }
        let mut pinned = clip.clone();
        pinned.after = None;
        pinned.with = None;
        pinned.offset = (span.start - timeline.beat_starts()[span.beat]) as i32;
        ops.push(Op::SetClip { clip: pinned });
    }
    ops
}

/// A transaction removing clip `id`. Clips placed by it (`after` or `with`
/// it) keep their place on the timeline, as offsets into their beat.
pub fn remove_clip(doc: &Document, id: &str) -> Result<Transaction, Problem> {
    remove_clips(doc, &[id])
}

/// A transaction removing the clips `ids` (a camera move's, together).
/// Clips placed by one of them, and not removed, keep their place on the
/// timeline, as offsets into their beat.
pub fn remove_clips(doc: &Document, ids: &[&str]) -> Result<Transaction, Problem> {
    let mut removed: Vec<&str> = Vec::new();
    for id in ids {
        if doc.clip(id).is_none() {
            return Err(Problem::new("not-found", format!("no clip `{id}`")));
        }
        if !removed.contains(id) {
            removed.push(id);
        }
    }
    let mut ops = repin(doc, &removed.iter().copied().collect());
    ops.extend(
        removed
            .iter()
            .map(|id| Op::RemoveClip { id: Id::from(*id) }),
    );
    Ok(Transaction::labelled(
        format!("remove {}", removed.join(", ")),
        ops,
    ))
}

/// A transaction removing a node together with the clips that refer to it
/// (its create clip, tweens of its props, morphs from or to it). Expressions
/// that read the node are not changed, so the transaction fails validation
/// (naming them) if any exist.
pub fn remove_node(doc: &Document, id: &str) -> Result<Transaction, Problem> {
    if doc.node(id).is_none() {
        return Err(Problem::new("not-found", format!("no node `{id}`")));
    }
    let ops: Vec<Op> = doc
        .beats
        .iter()
        .flat_map(|b| &b.clips)
        .filter(|clip| match &clip.kind {
            ClipKind::Create { node, .. } => node == id,
            ClipKind::Tween { target, .. } => {
                matches!(target, PropPath::NodeProp { node, .. } if node == id)
            }
            ClipKind::Morph { from, to, .. } => from == id || to == id,
            ClipKind::Indicate { node, .. } | ClipKind::Exit { node, .. } => node == id,
        })
        .map(|clip| Op::RemoveClip {
            id: clip.id.clone(),
        })
        .collect();
    // Clips placed by a removed clip stay where they are.
    let removed: BTreeSet<&str> = ops
        .iter()
        .filter_map(|op| match op {
            Op::RemoveClip { id } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let mut ops = [repin(doc, &removed), ops].concat();
    // Members of a removed group leave it; nodes attached to a removed node
    // stay where they are drawn by their own `pos`.
    for n in &doc.nodes {
        for prop in ["group", "attach"] {
            if matches!(n.props.get(prop), Some(Prop::Const(Value::Text(t))) if t == id) {
                ops.push(Op::SetProp {
                    node: n.id.clone(),
                    prop: prop.into(),
                    value: None,
                });
            }
        }
    }
    ops.push(Op::RemoveNode { id: Id::from(id) });
    Ok(Transaction::labelled(format!("remove {id}"), ops))
}

/// A transaction adding a new node of type `ty` with a fresh id, as its
/// starter in the catalogue shows it (see [`crate::catalogue`]): the
/// figure a picker draws for it is what lands in the scene.
///
/// - **References:** a node it names (a plot's `axes`, a member's `view`)
///   is one of the scene's that fits, or, when none does, the starter's
///   own, added before it (an empty scene gets axes with its plot).
/// - **Where:** with `at` (scene units), what is added is moved as one so
///   the new node's position (or the middle of its `from` and `to`) lands
///   there; nodes on axes or in a 3D view keep their own coordinates.
/// - **Order:** the new node's `addNode` is the transaction's last op.
pub fn add_node(
    registry: &Registry,
    doc: &Document,
    ty: &str,
    at: Option<[f64; 2]>,
) -> Result<Transaction, Problem> {
    match crate::catalogue::catalogue().entry(ty) {
        Some(entry) if registry.get(ty).is_some() => add_starter(registry, doc, entry, at),
        _ => add_bare_node(registry, doc, ty, at),
    }
}

/// Whether `node` (of a type in the registry) fits a reference to `want`
/// (`axes`, `circle|ellipse`, or any type).
fn fits(want: Option<&str>, node: &Node) -> bool {
    want.is_none_or(|w| w.split('|').any(|w| w == node.ty))
}

/// [`add_node`] from a starter.
fn add_starter(
    registry: &Registry,
    doc: &Document,
    entry: &crate::catalogue::Entry,
    at: Option<[f64; 2]>,
) -> Result<Transaction, Problem> {
    use crate::catalogue::MAIN;
    let starter: Vec<&Node> = entry.nodes.iter().collect();
    let find = |id: &str| starter.iter().copied().find(|n| n.id == id);
    // Which starter nodes come along, and what each reference names now.
    let mut included: BTreeSet<String> = BTreeSet::new();
    let mut names: std::collections::BTreeMap<String, String> = Default::default();
    let mut used: Vec<String> = Vec::new();
    // A starter node's references, as (what it may name, whom it names).
    let refs = |node: &Node| -> Vec<(Option<String>, String)> {
        let Some(node_type) = registry.get(&node.ty) else {
            return Vec::new();
        };
        node_type
            .props
            .iter()
            .filter_map(|spec| match (&spec.ty, node.props.get(&spec.name)) {
                (ValueType::NodeRef(want), Some(Prop::Const(Value::Text(target)))) => {
                    Some((want.clone(), target.clone()))
                }
                _ => None,
            })
            .collect()
    };
    let mut stack = vec![MAIN.to_owned()];
    included.insert(MAIN.to_owned());
    loop {
        while let Some(id) = stack.pop() {
            let Some(node) = find(&id) else { continue };
            for (want, target) in refs(node) {
                if names.contains_key(&target) || included.contains(&target) {
                    continue;
                }
                // The scene's own first (a different one for each reference
                // where there are enough), else the starter's.
                let ours = doc
                    .nodes
                    .iter()
                    .filter(|n| fits(want.as_deref(), n))
                    .find(|n| !used.iter().any(|u| u == n.id.as_str()))
                    .or_else(|| doc.nodes.iter().find(|n| fits(want.as_deref(), n)));
                if let Some(ours) = ours {
                    used.push(ours.id.to_string());
                    names.insert(target.clone(), ours.id.to_string());
                } else if find(&target).is_some() {
                    included.insert(target.clone());
                    stack.push(target);
                }
            }
        }
        // What names something new comes along too (a view's members, a
        // group's), so a new view or group is not empty.
        for node in &starter {
            let id = node.id.to_string();
            if !included.contains(&id) && refs(node).iter().any(|(_, t)| included.contains(t)) {
                included.insert(id.clone());
                stack.push(id);
            }
        }
        if stack.is_empty() {
            break;
        }
    }
    // Fresh ids: the type and a number, as a person would name them.
    let mut taken: BTreeSet<String> = doc.ids().map(|i| i.to_string()).collect();
    let order: Vec<&Node> = starter
        .iter()
        .copied()
        .filter(|n| included.contains(n.id.as_str()) && n.id != MAIN)
        .chain(find(MAIN))
        .collect();
    for node in &order {
        let id = (1..)
            .map(|n| format!("{}{n}", node.ty))
            .find(|candidate| !taken.contains(candidate))
            .expect("an unused id exists");
        taken.insert(id.clone());
        names.insert(node.id.to_string(), id);
    }
    let mut nodes: Vec<Node> = Vec::new();
    for node in &order {
        let node_type = registry.get(&node.ty).ok_or_else(|| {
            Problem::new(
                "unknown-node-type",
                format!("unknown node type `{}`", node.ty),
            )
        })?;
        let mut props = node.props.clone();
        for spec in &node_type.props {
            if !matches!(spec.ty, ValueType::NodeRef(_)) {
                continue;
            }
            if let Some(Prop::Const(Value::Text(target))) = props.get(&spec.name)
                && let Some(name) = names.get(target)
            {
                props.insert(spec.name.clone(), Prop::from(name.as_str()));
            }
        }
        nodes.push(Node {
            id: Id::from(names[node.id.as_str()].as_str()),
            ty: node.ty.clone(),
            props,
        });
    }
    // Required props a starter leaves out are filled as a bare node's are.
    let main = nodes.last_mut().expect("the main node");
    let bare = add_bare_node(registry, doc, &main.ty, None);
    if let Ok(tx) = &bare
        && let Some(Op::AddNode { node, .. }) = tx.ops.first()
    {
        for (name, value) in &node.props {
            main.props
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
    } else if let Err(problem) = bare
        && registry.get(&main.ty).is_some_and(|t| {
            t.props
                .iter()
                .any(|p| p.required && !main.props.contains_key(&p.name))
        })
    {
        return Err(problem);
    }
    if let Some(at) = at {
        place(registry, &mut nodes, at);
    }
    let label = format!("add {}", nodes.last().map(|n| n.id.as_str()).unwrap_or(""));
    Ok(Transaction::labelled(
        label,
        nodes
            .into_iter()
            .map(|node| Op::AddNode { node, index: None })
            .collect(),
    ))
}

/// Move new nodes as one so the main node (the last) lands at `at`: by its
/// position, or the middle of its `from` and `to`; else by the first helper
/// placed so (the axes a plot is on). Nodes on axes or in a 3D view keep
/// their coordinates, which are not the scene's.
fn place(registry: &Registry, nodes: &mut [Node], at: [f64; 2]) {
    let vec2 = |node: &Node, name: &str| -> Option<[f64; 2]> {
        let spec = registry.get(&node.ty)?.prop_spec(name)?;
        if spec.ty != ValueType::Vector(2) {
            return None;
        }
        let value = match node.props.get(name) {
            Some(Prop::Const(Value::Vector(v))) => v.clone(),
            Some(_) => return None,
            None => match &spec.default {
                Some(Value::Vector(v)) => v.clone(),
                _ => return None,
            },
        };
        (value.len() == 2).then(|| [value[0], value[1]])
    };
    let free = |node: &Node| !["axes", "view"].iter().any(|r| node.props.contains_key(*r));
    let anchor = |node: &Node| -> Option<[f64; 2]> {
        if !free(node) {
            return None;
        }
        vec2(node, "pos").or_else(|| {
            let (a, b) = (vec2(node, "from")?, vec2(node, "to")?);
            Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
        })
    };
    let Some(from) = nodes.iter().rev().find_map(anchor) else {
        return;
    };
    let shift = [at[0] - from[0], at[1] - from[1]];
    for node in nodes.iter_mut() {
        if !free(node) {
            continue;
        }
        for name in ["pos", "from", "to", "source"] {
            if let Some([x, y]) = vec2(node, name) {
                node.props.insert(
                    name.into(),
                    Prop::Const(Value::Vector(vec![x + shift[0], y + shift[1]])),
                );
            }
        }
    }
}

/// A transaction adding a new node of type `ty` with a fresh id, its
/// required props filled with plain values (no starter), and `pos` set to
/// `at` (in scene units) when the type has one. Grouping uses it: a new
/// group must not turn or shear what it holds.
pub fn add_bare_node(
    registry: &Registry,
    doc: &Document,
    ty: &str,
    at: Option<[f64; 2]>,
) -> Result<Transaction, Problem> {
    let node_type = registry.get(ty).ok_or_else(|| {
        Problem::new("unknown-node-type", format!("unknown node type `{ty}`")).with_hint(format!(
            "node types are: {}",
            registry
                .types()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    let taken: BTreeSet<&str> = doc.ids().map(Id::as_str).collect();
    let id = (1..)
        .map(|n| format!("{ty}{n}"))
        .find(|candidate| !taken.contains(candidate.as_str()))
        .expect("an unused id exists");
    let mut node = Node {
        id: Id::from(id.as_str()),
        ty: ty.to_owned(),
        props: Default::default(),
    };
    // References go to different nodes where there are enough (a
    // boolean's two shapes).
    let mut taken: Vec<String> = Vec::new();
    for spec in node_type.props.iter().filter(|p| p.required) {
        let value = match &spec.ty {
            ValueType::NodeRef(want) => {
                let fits = |n: &&Node| {
                    want.as_ref()
                        .is_none_or(|w| w.split('|').any(|w| w == n.ty))
                };
                let found = doc
                    .nodes
                    .iter()
                    .filter(fits)
                    .find(|n| !taken.iter().any(|t| t == n.id.as_str()))
                    .or_else(|| doc.nodes.iter().find(fits));
                if let Some(n) = found {
                    taken.push(n.id.to_string());
                }
                let Some(found) = found else {
                    // `a `plot` node`, or `a node of one of these types:
                    // `circle`, `ellipse`, ...`.
                    let what = match want.as_deref() {
                        None => "another node".to_owned(),
                        Some(w) if !w.contains('|') => format!("a `{w}` node"),
                        Some(w) => format!(
                            "a node of one of these types: {}",
                            w.split('|')
                                .map(|t| format!("`{t}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    };
                    return Err(Problem::new(
                        "missing-prop",
                        format!("a `{ty}` node needs {what} for `{}`", spec.name),
                    )
                    .with_hint(format!("add {what} first")));
                };
                Prop::Const(Value::Text(found.id.to_string()))
            }
            ValueType::VecFunction(vars, n) => {
                // The first variable, then zeros: [t, 0, 0].
                let first = vars.first().cloned().unwrap_or_else(|| "0".into());
                let parts: Vec<String> = std::iter::once(first)
                    .chain(std::iter::repeat_n("0".to_owned(), n.saturating_sub(1)))
                    .collect();
                Prop::expr(format!("[{}]", parts.join(", ")))
            }
            ValueType::Function(vars) => {
                Prop::expr(vars.first().cloned().unwrap_or_else(|| "0".into()))
            }
            ValueType::Number => Prop::from(0.0),
            ValueType::Vector(n) => Prop::Const(Value::Vector(vec![0.0; *n])),
            ValueType::Text => Prop::from("x"),
            ValueType::Bool => Prop::Const(Value::Bool(false)),
            ValueType::Color => Prop::from("#ffffff"),
            ValueType::Tex => Prop::from("x"),
            ValueType::TexTable => Prop::from(r"x & y"),
            ValueType::Code => Prop::from("code"),
            ValueType::Label => Prop::from("text"),
            ValueType::Choice(options) => {
                Prop::from(options.first().map(String::as_str).unwrap_or(""))
            }
            ValueType::Points => {
                Prop::Const(Value::Vector(vec![0.0, 1.0, -0.866, -0.5, 0.866, -0.5]))
            }
            ValueType::Numbers => Prop::Const(Value::Vector(vec![1.0, 2.0, 3.0])),
        };
        node.props.insert(spec.name.clone(), value);
    }
    let on_axes = node_type
        .props
        .iter()
        .any(|p| p.name == "axes" && p.required);
    let is_vec2 = |name: &str| {
        node_type
            .prop_spec(name)
            .is_some_and(|s| s.ty == ValueType::Vector(2))
    };
    if let Some(at) = at
        && !on_axes
    {
        if is_vec2("pos") {
            node.props
                .insert("pos".into(), Prop::Const(Value::Vector(at.to_vec())));
            // A vertex with two arms (an angle mark): one unit right and
            // one unit up of the point.
            if is_vec2("from") && is_vec2("to") {
                let [x, y] = at;
                node.props
                    .insert("from".into(), Prop::Const(Value::Vector(vec![x + 1.0, y])));
                node.props
                    .insert("to".into(), Prop::Const(Value::Vector(vec![x, y + 1.0])));
            }
        } else if is_vec2("from") && is_vec2("to") {
            // Line-like nodes: a two-unit segment centred on the point.
            let [x, y] = at;
            node.props
                .insert("from".into(), Prop::Const(Value::Vector(vec![x - 1.0, y])));
            node.props
                .insert("to".into(), Prop::Const(Value::Vector(vec![x + 1.0, y])));
        }
    }
    Ok(Transaction::labelled(
        format!("add {id}"),
        vec![Op::AddNode { node, index: None }],
    ))
}
