//! Evaluation: the resolved state of the scene at one frame.
//!
//! Every frame is a pure function of (document, frame). Nothing is replayed:
//! a tweened value is found by walking only the tweens on that one target,
//! and expressions are resolved on demand with memoisation.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use serde::Serialize;

use crate::compile::Compiled;
use crate::document::{
    Appear, AppearStyle, ClipKind, Id, MatchRule, Prop, PropPath, Value, plays, stagger,
};
use crate::error::EvalError;
use crate::expr::{Bound, Expr, Name, Scope};
use crate::registry::ValueType;

/// The scene at one frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneState {
    /// The frame that was evaluated, after clamping to the timeline.
    pub frame: u32,
    /// Index of the beat that contains `frame`, if the timeline is not empty.
    pub beat: Option<usize>,
    pub params: BTreeMap<Id, Value>,
    /// Every node in document order, including hidden ones.
    pub nodes: Vec<NodeState>,
    /// Morphs in progress at this frame.
    pub morphs: Vec<MorphState>,
    /// Indicate clips in progress at this frame.
    pub emphasis: Vec<EmphasisState>,
    /// The files handed over by the host, for nodes that draw them.
    #[serde(skip)]
    pub assets: std::sync::Arc<crate::assets::Assets>,
    /// The document's `aspect` (see [`crate::document::Document`]).
    #[serde(skip)]
    pub aspect: Option<[u32; 2]>,
}

impl SceneState {
    pub fn node(&self, id: &str) -> Option<&NodeState> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeState {
    pub id: Id,
    #[serde(rename = "type")]
    pub ty: String,
    /// False before the node's create clip starts, and while a morph draws
    /// it instead (see [`MorphState`]).
    pub visible: bool,
    /// Eased progress of the create clip: 0 when it starts, 1 when done.
    /// 1 for nodes without a create clip.
    pub created: f64,
    /// How it is coming or going while `created` is below 1: the style and
    /// shift of the create or exit (its own, or a group's) that sets it.
    #[serde(skip_serializing_if = "Appear::is_plain")]
    pub appear: Appear,
    /// Every property with a value at this frame (set, or defaulted).
    pub props: BTreeMap<String, Value>,
    /// Function-valued properties, such as a plot's `fn`.
    pub functions: BTreeMap<String, FunctionState>,
    /// The group this node belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
    /// Multiplies into the node's opacity: its groups' opacity, and the
    /// fade of a group member that a group morph does not pair.
    pub alpha: f64,
    /// Copies 1, 2, ... of a repeated node (this state is copy 0), each
    /// with its own props and create progress.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<NodeState>,
    /// Parts of a formula with create or exit clips of their own: how much
    /// of each shows. Parts not listed show as the node does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartState>,
    /// For a type that traces another node over time: where its target
    /// was drawn (scene units), oldest first; `None` where it could not be
    /// placed (a gap).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<Option<[f64; 2]>>,
    /// For a type that computes and draws a solution (an ODE): the states
    /// it draws, already solved during evaluation. Empty if not handed
    /// over (the drawing then solves them itself).
    #[serde(skip)]
    pub solved: Vec<Vec<f64>>,
}

/// How much of a formula's part shows: 0 hidden (before its create, after
/// its exit), 1 fully shown, in between while it comes or goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartState {
    pub part: String,
    pub shown: f64,
    /// The style and shift of the clip that sets `shown`.
    #[serde(skip_serializing_if = "Appear::is_plain")]
    pub appear: Appear,
}

impl NodeState {
    pub fn prop(&self, name: &str) -> Option<&Value> {
        self.props.get(name)
    }
}

/// A function property with the values it reads captured at this frame, so
/// it can be sampled (e.g. along a plot) without the document.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionState {
    pub vars: Vec<String>,
    pub source: String,
    pub captured: BTreeMap<String, Value>,
    #[serde(skip)]
    expr: Expr,
}

/// A function's captured values, read in place (no copy per call: a
/// plot or an implicit curve calls its function thousands of times a frame).
struct Captured<'a>(&'a BTreeMap<String, Value>);

impl Scope for Captured<'_> {
    fn get(&mut self, name: Name<'_>) -> Result<Value, EvalError> {
        self.0
            .get(&name.to_string())
            .cloned()
            .ok_or_else(|| EvalError::new(format!("unknown name `{name}`")))
    }
}

impl FunctionState {
    /// Evaluate the function. `args` binds `vars` in order.
    pub fn call(&self, args: &[f64]) -> Result<f64, EvalError> {
        if args.len() != self.vars.len() {
            return Err(EvalError::new(format!(
                "expected {} argument(s), got {}",
                self.vars.len(),
                args.len()
            )));
        }
        let mut captured = Captured(&self.captured);
        let mut scope = Bound {
            vars: &self.vars,
            values: args,
            inner: &mut captured,
        };
        match self.expr.eval(&mut scope)? {
            Value::Number(n) if n.is_finite() => Ok(n),
            Value::Number(_) => Err(EvalError::new("result is not finite")),
            other => Err(EvalError::new(format!(
                "expected number, found {}",
                other.type_name()
            ))),
        }
    }

    /// Evaluate a vector-valued function (a curve's point at `t`).
    pub fn call_vec(&self, args: &[f64]) -> Result<Vec<f64>, EvalError> {
        if args.len() != self.vars.len() {
            return Err(EvalError::new(format!(
                "expected {} argument(s), got {}",
                self.vars.len(),
                args.len()
            )));
        }
        let mut captured = Captured(&self.captured);
        let mut scope = Bound {
            vars: &self.vars,
            values: args,
            inner: &mut captured,
        };
        match self.expr.eval(&mut scope)? {
            Value::Vector(v) if v.iter().all(|c| c.is_finite()) => Ok(v),
            Value::Vector(_) => Err(EvalError::new("result is not finite")),
            other => Err(EvalError::new(format!(
                "expected a vector, found {}",
                other.type_name()
            ))),
        }
    }
}

/// A morph in progress. Both nodes are hidden while it runs; the renderer
/// draws the transition from this entry.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MorphState {
    pub clip: Id,
    pub from: Id,
    pub to: Id,
    #[serde(rename = "match")]
    pub match_rule: MatchRule,
    /// Eased progress in `[0, 1)`.
    pub progress: f64,
}

/// An indicate clip in progress: how strongly one node, or one copy of a
/// repeated node, is emphasised now. An indicate on a group gives one entry
/// per member.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmphasisState {
    pub clip: Id,
    pub node: Id,
    /// Which copy of a repeated node (0 for the node itself).
    #[serde(skip_serializing_if = "is_zero")]
    pub copy: u32,
    /// A part of a formula, instead of the whole node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// 0 at the clip's ends, 1 at its middle (eased on each side).
    pub amount: f64,
    /// Scale at full emphasis.
    pub scale: f64,
    /// Tint at full emphasis.
    pub color: String,
    /// Current rotation in degrees (counter-clockwise), from `wiggle`.
    pub rotate: f64,
    pub style: crate::document::IndicateStyle,
    /// Eased progress through the clip (or the part's turn): 0 to 1.
    pub progress: f64,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The most copies a repeated node draws. Validation rejects constant
/// counts above it; animated and computed counts are clamped to it.
pub const MAX_COPIES: usize = 10_000;

/// A group member that a group morph does not pair: it fades out (from the
/// first group) or in (into the second) with this factor.
type Fades = HashMap<usize, f64>;

impl Compiled<'_> {
    /// The scene at `frame` (clamped to the timeline).
    pub fn evaluate(&self, frame: u32) -> Result<SceneState, EvalError> {
        let frame = self.timeline.clamp(frame);
        let solutions = Solutions::default();
        let mut resolver = Resolver::new(self, frame);
        resolver.solutions = solutions.clone();

        let params = self
            .doc
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), resolver.param(i)))
            .collect();

        // Morphs in progress. A group morph pairs the two groups' members in
        // order; members without a partner fade.
        let mut morphs = Vec::new();
        let mut fades = Fades::new();
        for span in self.timeline.morphs().filter(|span| span.contains(frame)) {
            let clip = &self.doc.beats[span.beat].clips[span.clip];
            let ClipKind::Morph {
                from,
                to,
                match_rule,
                ease,
            } = &clip.kind
            else {
                continue;
            };
            let progress = ease.apply(span.progress(frame));
            let (a, b) = (self.nodes[from.as_str()], self.nodes[to.as_str()]);
            if self.is_group(a) {
                self.pair_members(
                    &clip.id,
                    (a, b),
                    *match_rule,
                    progress,
                    &mut morphs,
                    &mut fades,
                );
            } else {
                morphs.push(MorphState {
                    clip: clip.id.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    match_rule: *match_rule,
                    progress,
                });
            }
        }

        let mut nodes = Vec::with_capacity(self.doc.nodes.len());
        for ni in 0..self.doc.nodes.len() {
            let count = resolver.count(ni)?;
            let mut state = self.node_state(&mut resolver, ni, 0, count, &fades)?;
            for k in 1..count {
                let copy = self.node_state(&mut resolver, ni, k, count, &fades)?;
                state.copies.push(copy);
            }
            if count == 0 {
                state.visible = false;
            }
            nodes.push(state);
        }
        // Tracers follow their target back in time.
        for (ni, state) in nodes.iter_mut().enumerate() {
            if self.node_type(ni).traces && state.visible {
                state.trace = self.trace(ni, state, frame, &solutions);
            }
        }
        // Solutions the drawing needs, from the ones prepared for
        // expressions where they match.
        for (ni, state) in nodes.iter_mut().enumerate() {
            for computed in &self.node_type(ni).computed {
                let Some(drawn) = computed.drawn else {
                    continue;
                };
                if !state.visible {
                    continue;
                }
                let key = format!("{ni}.{} {}", computed.name, (computed.key)(state));
                let cached = solutions.borrow().get(&key).cloned();
                let sampled = match cached {
                    Some(s) => s,
                    None => (computed.build)(state),
                };
                if let Some(s) = sampled {
                    state.solved = s.until(drawn(state));
                }
            }
        }

        let mut emphasis = Vec::new();
        for span in self
            .timeline
            .indicates()
            .filter(|span| span.contains(frame))
        {
            let clip = &self.doc.beats[span.beat].clips[span.clip];
            let ClipKind::Indicate {
                node,
                part: on_part,
                scale,
                color,
                wiggle,
                style,
                ease,
                lag,
                repeat,
            } = &clip.kind
            else {
                continue;
            };
            // The parts that take turns: a group's members (each with
            // everything inside it), or a node's copies.
            let ni = self.nodes[node.as_str()];
            let mut targets = Vec::new(); // (node, copy, part)
            let parts = if self.is_group(ni) {
                for (part, &m) in self.members[ni].iter().enumerate() {
                    for leaf in self.leaves(m) {
                        for copy in 0..resolver.count(leaf)? {
                            targets.push((leaf, copy, part));
                        }
                    }
                }
                self.members[ni].len()
            } else {
                let count = resolver.count(ni)?;
                targets.extend((0..count).map(|k| (ni, k, k)));
                count
            };
            let p = span.progress(frame);
            for (target, copy, part) in targets {
                // There and back: full emphasis at the middle of the part's
                // turn, each half shaped by the ease.
                let q = plays(stagger(p, part, parts, *lag), *repeat, false);
                let amount = ease.apply(1.0 - (2.0 * q - 1.0).abs());
                emphasis.push(EmphasisState {
                    clip: clip.id.clone(),
                    node: self.doc.nodes[target].id.clone(),
                    copy: copy as u32,
                    part: on_part.clone(),
                    amount,
                    scale: *scale,
                    color: color.clone(),
                    rotate: wiggle * (q * 3.0 * std::f64::consts::TAU).sin() * amount,
                    style: *style,
                    progress: ease.apply(q),
                });
            }
        }

        Ok(SceneState {
            frame,
            beat: self.timeline.beat_at(frame),
            params,
            nodes,
            morphs,
            emphasis,
            assets: self.assets.clone(),
            aspect: self.doc.aspect,
        })
    }

    /// One node, or copy `k` of `count` of a repeated node, at the resolver's
    /// frame.
    fn node_state(
        &self,
        resolver: &mut Resolver<'_, '_>,
        ni: usize,
        k: usize,
        count: usize,
        fades: &Fades,
    ) -> Result<NodeState, EvalError> {
        let node = &self.doc.nodes[ni];
        let ty = self.node_type(ni);
        let exprs = &self.exprs[ni];
        // Collected in the type's order and sorted once into the map.
        let mut props = Vec::with_capacity(ty.props.len());
        let mut functions = BTreeMap::new();
        resolver.copy = Some((ni, k));
        let result = (|| {
            for (pi, spec) in ty.props.iter().enumerate() {
                let name = spec.name.as_str();
                if let ValueType::Function(vars) | ValueType::VecFunction(vars, _) = &spec.ty {
                    if let Some(expr) = exprs.get(name) {
                        functions.insert(spec.name.clone(), resolver.function(ni, pi, vars, expr)?);
                    }
                } else if spec.default.is_some() || node.props.contains_key(name) {
                    props.push((spec.name.clone(), resolver.prop_at(ni, pi)?));
                }
            }
            Ok::<(), EvalError>(())
        })();
        resolver.copy = None;
        result?;
        let props: BTreeMap<String, Value> = props.into_iter().collect();
        let (visible, created, appear) = self.visibility(ni, resolver.frame, k, count, fades);
        let mut alpha = fades.get(&ni).copied().unwrap_or(1.0);
        let mut at = ni;
        for _ in 0..self.doc.nodes.len() {
            let Some(g) = self.parents[at] else { break };
            alpha *= resolver
                .prop(g, "opacity")?
                .as_number()
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            at = g;
        }
        Ok(NodeState {
            id: node.id.clone(),
            ty: node.ty.clone(),
            visible,
            created,
            appear,
            props,
            functions,
            parent: self.parents[ni].map(|g| self.doc.nodes[g].id.clone()),
            alpha,
            copies: Vec::new(),
            parts: self.part_states(ni, resolver.frame, k, count),
            trace: Vec::new(),
            solved: Vec::new(),
        })
    }

    /// The scene at `frame` with only the nodes `needed` (indices, in
    /// document order): enough to place one of them. No morphs, emphasis
    /// or traces.
    fn evaluate_some(
        &self,
        frame: u32,
        needed: &[usize],
        solutions: &Solutions,
    ) -> Result<SceneState, EvalError> {
        let frame = self.timeline.clamp(frame);
        let mut resolver = Resolver::new(self, frame);
        resolver.solutions = solutions.clone();
        let mut nodes = Vec::with_capacity(needed.len());
        for &ni in needed {
            let count = resolver.count(ni)?;
            nodes.push(self.node_state(&mut resolver, ni, 0, count, &Fades::new())?);
        }
        Ok(SceneState {
            frame,
            beat: self.timeline.beat_at(frame),
            params: BTreeMap::new(),
            nodes,
            morphs: Vec::new(),
            emphasis: Vec::new(),
            assets: self.assets.clone(),
            aspect: self.doc.aspect,
        })
    }

    /// Node `ni` and every node it refers to (its groups, axes, view,
    /// attach target, ...), in document order: what placing it needs.
    fn referred(&self, ni: usize) -> Vec<usize> {
        let mut seen = vec![false; self.doc.nodes.len()];
        let mut todo = vec![ni];
        while let Some(n) = todo.pop() {
            if std::mem::replace(&mut seen[n], true) {
                continue;
            }
            for spec in &self.node_type(n).props {
                if let ValueType::NodeRef(_) = spec.ty
                    && let Some(Prop::Const(Value::Text(id))) =
                        self.doc.nodes[n].props.get(&spec.name)
                    && let Some(&m) = self.nodes.get(id.as_str())
                {
                    todo.push(m);
                }
            }
        }
        (0..seen.len()).filter(|&n| seen[n]).collect()
    }

    /// Where a tracing node's `target` was drawn over the last `length`
    /// frames up to `frame`, every `step`, since the tracer's create clip
    /// began; scene units, oldest first, `None` where it could not be
    /// placed.
    fn trace(
        &self,
        ni: usize,
        state: &NodeState,
        frame: u32,
        solutions: &Solutions,
    ) -> Vec<Option<[f64; 2]>> {
        let Some(Value::Text(target)) = state.prop("target") else {
            return Vec::new();
        };
        let Some(&ti) = self.nodes.get(target.as_str()) else {
            return Vec::new();
        };
        let number = |name: &str, fallback: f64| {
            let v = state
                .prop(name)
                .and_then(Value::as_number)
                .unwrap_or(fallback);
            if v.is_finite() { v } else { fallback }
        };
        let longest = f64::from(crate::compile::MAX_TRAIL);
        let length = number("length", 120.0).round().clamp(0.0, longest) as u32;
        let mut step = number("step", 1.0).round().max(1.0) as u32;
        let begin = self.clips[ni].create.map_or(0, |i| self.span(i).start);
        let from = frame.saturating_sub(length).max(begin);
        if from > frame {
            return Vec::new();
        }
        // At most 1000 samples.
        step = step.max((frame - from) / 1000 + 1);
        let needed = self.referred(ti);
        let mut frames: Vec<u32> = (from..=frame).step_by(step as usize).collect();
        if frames.last() != Some(&frame) {
            frames.push(frame);
        }
        frames
            .into_iter()
            .map(|f| {
                let scene = self.evaluate_some(f, &needed, solutions).ok()?;
                let ctx = crate::draw::DrawContext {
                    scene: &scene,
                    view: crate::draw::View::of(&scene, 1280, 720),
                    registry: self.registry,
                };
                let node = scene.node(target.as_str())?;
                ctx.place(node, ctx.anchor(node)?)
            })
            .collect()
    }

    /// The parts of node `ni` (copy `k` of `count`) with create or exit
    /// clips of their own, and how much of each shows at `frame`.
    fn part_states(&self, ni: usize, frame: u32, k: usize, count: usize) -> Vec<PartState> {
        let mut out: Vec<PartState> = Vec::new();
        for span in self.clips[ni].parts.iter().map(|&i| self.span(i)) {
            let (part, create, ease, lag, appear) =
                match &self.doc.beats[span.beat].clips[span.clip].kind {
                    ClipKind::Create {
                        part: Some(p),
                        ease,
                        lag,
                        style,
                        shift,
                        origin,
                        ..
                    } => (
                        p,
                        true,
                        ease,
                        *lag,
                        Appear {
                            style: *style,
                            shift: *shift,
                            origin: *origin,
                        },
                    ),
                    ClipKind::Exit {
                        part: Some(p),
                        ease,
                        lag,
                        style,
                        shift,
                        origin,
                        ..
                    } => (
                        p,
                        false,
                        ease,
                        *lag,
                        Appear {
                            style: *style,
                            shift: *shift,
                            origin: *origin,
                        },
                    ),
                    _ => continue,
                };
            let index = match out.iter().position(|s| &s.part == part) {
                Some(i) => i,
                None => {
                    out.push(PartState {
                        part: part.clone(),
                        shown: 1.0,
                        appear: Appear::default(),
                    });
                    out.len() - 1
                }
            };
            let done = ease.apply(stagger(span.progress(frame), k, count, lag));
            let shown = if create {
                if frame < span.start { 0.0 } else { done }
            } else if frame < span.start {
                1.0
            } else {
                1.0 - done
            };
            if shown < out[index].shown {
                out[index].shown = shown;
                out[index].appear = appear;
            }
        }
        out
    }

    pub(crate) fn is_group(&self, ni: usize) -> bool {
        self.node_type(ni).holds
    }

    /// The non-group nodes inside `ni` (itself, if it is not a group), in
    /// document order.
    fn leaves(&self, ni: usize) -> Vec<usize> {
        if !self.is_group(ni) {
            return vec![ni];
        }
        self.members[ni]
            .iter()
            .flat_map(|&m| self.leaves(m))
            .collect()
    }

    /// The group3d whose plane a 2D node stands on (its group, or the
    /// nearest one around its groups), if any.
    fn plane(&self, ni: usize) -> Option<usize> {
        if self.node_type(ni).in_space() {
            return None;
        }
        let mut at = ni;
        for _ in 0..self.doc.nodes.len() {
            let g = self.parents[at]?;
            if self.node_type(g).in_space() {
                return Some(g);
            }
            at = g;
        }
        None
    }

    /// Whether one of two nodes can turn into the other where it is: both
    /// members of a 3D view, or both 2D nodes in the frame or on the same
    /// plane. (A 2D node on one plane and one on another, or a 2D node
    /// and a member of the view, can only fade out and in.)
    fn same_place(&self, x: usize, y: usize) -> bool {
        let (sx, sy) = (self.node_type(x).in_space(), self.node_type(y).in_space());
        sx == sy && (sx || self.plane(x) == self.plane(y))
    }

    /// Pair the members of two groups for a morph, recursing into pairs of
    /// groups. Pairs of one type or morph family morph; other pairs
    /// crossfade; members without a partner fade out or in.
    fn pair_members(
        &self,
        clip: &Id,
        (a, b): (usize, usize),
        rule: MatchRule,
        progress: f64,
        morphs: &mut Vec<MorphState>,
        fades: &mut Fades,
    ) {
        let (ma, mb) = (&self.members[a], &self.members[b]);
        for i in 0..ma.len().max(mb.len()) {
            match (ma.get(i).copied(), mb.get(i).copied()) {
                (Some(x), Some(y)) if self.is_group(x) && self.is_group(y) => {
                    self.pair_members(clip, (x, y), rule, progress, morphs, fades);
                }
                (Some(x), Some(y))
                    if !self.is_group(x) && !self.is_group(y) && self.same_place(x, y) =>
                {
                    let (tx, ty) = (self.node_type(x), self.node_type(y));
                    // In a 3D view any two members morph: the view pairs
                    // what it can and crossfades the rest.
                    let related = tx.name == ty.name
                        || (tx.family.is_some() && tx.family == ty.family)
                        || (tx.in_space() && ty.in_space());
                    morphs.push(MorphState {
                        clip: clip.clone(),
                        from: self.doc.nodes[x].id.clone(),
                        to: self.doc.nodes[y].id.clone(),
                        match_rule: if related { rule } else { MatchRule::Crossfade },
                        progress,
                    });
                }
                (x, y) => {
                    for leaf in x.map(|x| self.leaves(x)).unwrap_or_default() {
                        fades.insert(leaf, 1.0 - progress);
                    }
                    for leaf in y.map(|y| self.leaves(y)).unwrap_or_default() {
                        fades.insert(leaf, progress);
                    }
                }
            }
        }
    }

    /// The value of one param or node property at `frame` (clamped), without
    /// evaluating the rest of the scene. A repeated node's props are read
    /// from copy 0.
    pub fn value_at(&self, path: &PropPath, frame: u32) -> Result<Value, EvalError> {
        let frame = self.timeline.clamp(frame);
        let mut resolver = Resolver::new(self, frame);
        match path {
            PropPath::Param(id) => {
                let &i = self
                    .params
                    .get(id.as_str())
                    .ok_or_else(|| EvalError::new(format!("unknown param `{id}`")))?;
                Ok(resolver.param(i))
            }
            PropPath::NodeProp { node, prop } => {
                let &ni = self
                    .nodes
                    .get(node.as_str())
                    .ok_or_else(|| EvalError::new(format!("unknown node `{node}`")))?;
                resolver.prop(ni, prop)
            }
        }
    }

    /// Like [`Compiled::value_at`], but with param `param` holding `value` at
    /// this frame. Used to solve drags on expression-valued properties.
    pub fn value_with_param(
        &self,
        path: &PropPath,
        frame: u32,
        param: &str,
        value: Value,
    ) -> Result<Value, EvalError> {
        let frame = self.timeline.clamp(frame);
        let mut resolver = Resolver::new(self, frame);
        let &pi = self
            .params
            .get(param)
            .ok_or_else(|| EvalError::new(format!("unknown param `{param}`")))?;
        resolver.param_override = Some((pi, value));
        match path {
            PropPath::Param(id) => {
                let &i = self
                    .params
                    .get(id.as_str())
                    .ok_or_else(|| EvalError::new(format!("unknown param `{id}`")))?;
                Ok(resolver.param(i))
            }
            PropPath::NodeProp { node, prop } => {
                let &ni = self
                    .nodes
                    .get(node.as_str())
                    .ok_or_else(|| EvalError::new(format!("unknown node `{node}`")))?;
                resolver.prop(ni, prop)
            }
        }
    }

    /// A node's own state from its clips: `(not started, created, hidden by
    /// a morph, how it comes or goes)`. `part` of `parts` picks its turn in
    /// a staggered create.
    fn own_state(
        &self,
        ni: usize,
        frame: u32,
        part: usize,
        parts: usize,
    ) -> (bool, f64, bool, Appear) {
        let node = self.doc.nodes[ni].id.as_str();
        let clips = &self.clips[ni];
        let mut created = 1.0;
        let mut appear = Appear::default();
        if let Some(span) = clips.create.map(|i| self.span(i)) {
            if frame < span.start {
                return (true, 0.0, false, appear);
            }
            let clip = &self.doc.beats[span.beat].clips[span.clip];
            if let ClipKind::Create {
                ease,
                lag,
                style,
                shift,
                origin,
                ..
            } = clip.kind
            {
                created = ease.apply(stagger(span.progress(frame), part, parts, lag));
                appear = Appear {
                    style,
                    shift,
                    origin,
                };
            }
        }
        // An exit runs the create backwards, then the node is gone.
        if let Some(span) = clips.exit.map(|i| self.span(i))
            && frame >= span.start
        {
            let clip = &self.doc.beats[span.beat].clips[span.clip];
            if let ClipKind::Exit {
                ease,
                lag,
                style,
                shift,
                origin,
                ..
            } = clip.kind
            {
                let left = 1.0 - ease.apply(stagger(span.progress(frame), part, parts, lag));
                if left <= 0.0 && frame >= span.end {
                    return (true, 0.0, false, appear);
                }
                if left < created {
                    created = left;
                    appear = Appear {
                        style,
                        shift,
                        origin,
                    };
                }
            }
        }
        for span in clips.morphs.iter().map(|&i| self.span(i)) {
            let ClipKind::Morph { from, to, .. } = &self.doc.beats[span.beat].clips[span.clip].kind
            else {
                continue;
            };
            // `from` is drawn by the morph, then gone; `to` waits for the
            // morph to finish.
            if (from == node && frame >= span.start) || (to == node && frame < span.end) {
                return (false, created, true, appear);
            }
        }
        (false, created, false, appear)
    }

    /// `(visible, created)` for copy `k` of `count` of a node: its own clips,
    /// then every group it is in (whose create gives each member its turn).
    /// A member that a group morph fades stays visible through the morph.
    fn visibility(
        &self,
        ni: usize,
        frame: u32,
        k: usize,
        count: usize,
        fades: &Fades,
    ) -> (bool, f64, Appear) {
        let faded = fades.contains_key(&ni);
        let (waiting, mut created, morphing, mut appear) = self.own_state(ni, frame, k, count);
        if waiting || (morphing && !faded) {
            return (false, created, appear);
        }
        let mut at = ni;
        for _ in 0..self.doc.nodes.len() {
            let Some(g) = self.parents[at] else { break };
            let members = &self.members[g];
            let part = members.iter().position(|&m| m == at).unwrap_or(0);
            let (waiting, group_created, morphing, group_appear) =
                self.own_state(g, frame, part, members.len());
            if waiting || (morphing && !faded) {
                return (false, created, appear);
            }
            // The group's create (or exit) brings the member in its way.
            if group_created < created {
                created = group_created;
                appear = group_appear;
            }
            at = g;
        }
        // A 3D view's members show only with their view, and are drawn on
        // while it is created, unless the view comes in whole (faded or
        // grown as one drawing).
        if let Some(v) = self.views[ni] {
            let (visible, view_created, view_appear) = self.visibility(v, frame, 0, 1, fades);
            if !visible {
                return (false, created, appear);
            }
            if matches!(view_appear.style, AppearStyle::Auto | AppearStyle::Write) {
                created = created.min(view_created);
            }
        }
        (true, created, appear)
    }

    /// Apply `tweens` (the tweens on one target, as indices into the
    /// timeline's spans, sorted by start) to its base value at `frame`.
    /// `part` is `(copy, copies)` for a prop of a repeated node, whose
    /// tweens may stagger the copies.
    fn tweened(
        &self,
        tweens: &[usize],
        base: Value,
        frame: u32,
        part: Option<(usize, usize)>,
    ) -> Value {
        let mut value = base;
        for span in tweens.iter().map(|&i| self.span(i)) {
            if frame < span.start {
                break;
            }
            let kind = &self.doc.beats[span.beat].clips[span.clip].kind;
            let ClipKind::Tween {
                to,
                ease,
                lag,
                repeat,
                alternate,
                ..
            } = kind
            else {
                continue;
            };
            if frame >= span.end {
                // A tween that goes there and back an even number of times
                // leaves the value it found.
                if !kind.returns() {
                    value = to.clone();
                }
                continue;
            }
            let mut t = span.progress(frame);
            if let Some((k, parts)) = part {
                t = stagger(t, k, parts, *lag);
            }
            let t = plays(t, *repeat, *alternate);
            value = value.lerp(to, ease.apply(t)).unwrap_or_else(|| to.clone());
            break;
        }
        value
    }
}

/// A property being resolved: a node, the prop's place in its type, the
/// copy, and whether it is the node's `repeat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Visit {
    node: usize,
    prop: usize,
    copy: usize,
    repeat: bool,
}

/// Resolves params and node properties at one frame, memoising results.
///
/// A repeated node is resolved once per copy: while copy `k` of node `ni` is
/// evaluated (`copy`), that node's own props (and its reads of itself) are
/// copy `k`'s, with `i` = k and `n` = the count. Every other reader sees
/// copy 0.
struct Resolver<'c, 'a> {
    c: &'c Compiled<'a>,
    frame: u32,
    /// What has been worked out, by node, the prop's place in its type and
    /// copy: expressions, and props that tweens or copies change. A plain
    /// constant is read from the document each time.
    cache: HashMap<(usize, usize, usize), Value>,
    /// Properties being resolved, to fail cleanly instead of overflowing
    /// the stack if a cycle ever slipped past validation.
    visiting: Vec<Visit>,
    /// A param forced to a value at this frame (for drag solving).
    param_override: Option<(usize, Value)>,
    /// The node and copy being evaluated by [`Compiled::evaluate`].
    copy: Option<(usize, usize)>,
    /// Computed functions prepared so far (ODE solutions), shared by every
    /// resolver of one evaluation, past frames of traces included.
    solutions: Solutions,
    /// The computed functions this resolver has looked up, by node and name.
    prepared: HashMap<(usize, String), Option<Rc<dyn crate::registry::Sampled>>>,
}

/// Prepared computed functions, by node and the values they were prepared
/// from.
type Solutions = Rc<RefCell<HashMap<String, Option<Rc<dyn crate::registry::Sampled>>>>>;

impl<'c, 'a> Resolver<'c, 'a> {
    fn new(c: &'c Compiled<'a>, frame: u32) -> Self {
        Resolver {
            c,
            frame,
            cache: HashMap::new(),
            visiting: Vec::new(),
            param_override: None,
            copy: None,
            solutions: Solutions::default(),
            prepared: HashMap::new(),
        }
    }

    /// Call a prepared computed function.
    fn sample(
        &self,
        node: &str,
        prop: &str,
        sampled: Option<Rc<dyn crate::registry::Sampled>>,
        args: &[f64],
    ) -> Result<Value, EvalError> {
        let sampled = sampled.ok_or_else(|| {
            EvalError::new(format!("`{node}.{prop}` cannot be computed from its props"))
        })?;
        sampled.at(args).map(Value::Vector).ok_or_else(|| {
            EvalError::new(format!(
                "`{node}.{prop}` has no value at {args:?}: the solution stops before it (it left the numbers, or ran {} steps)",
                crate::ode::MAX_STEPS
            ))
        })
    }

    /// Node `ni`'s props and functions at this frame (copy 0, or the copy
    /// reading itself), as a bare state: for computed functions.
    fn values(&mut self, ni: usize) -> Result<NodeState, EvalError> {
        let c = self.c;
        let node = &c.doc.nodes[ni];
        let mut props = BTreeMap::new();
        let mut functions = BTreeMap::new();
        for (pi, spec) in c.node_type(ni).props.iter().enumerate() {
            let name = spec.name.as_str();
            if let ValueType::Function(vars) | ValueType::VecFunction(vars, _) = &spec.ty {
                if let Some(expr) = c.exprs[ni].get(name) {
                    functions.insert(spec.name.clone(), self.function(ni, pi, vars, expr)?);
                }
            } else if node.props.contains_key(name) || spec.default.is_some() {
                props.insert(spec.name.clone(), self.prop_at(ni, pi)?);
            }
        }
        Ok(NodeState {
            id: node.id.clone(),
            ty: node.ty.clone(),
            visible: true,
            created: 1.0,
            appear: Appear::default(),
            props,
            functions,
            parent: None,
            alpha: 1.0,
            copies: Vec::new(),
            parts: Vec::new(),
            trace: Vec::new(),
            solved: Vec::new(),
        })
    }

    fn param(&self, index: usize) -> Value {
        if let Some((i, value)) = &self.param_override
            && *i == index
        {
            return value.clone();
        }
        let param = &self.c.doc.params[index];
        self.c.tweened(
            &self.c.param_tweens[index],
            param.value.clone(),
            self.frame,
            None,
        )
    }

    fn repeating(&self, ni: usize) -> bool {
        self.c.repeating[ni]
    }

    /// Which copy of node `ni` a read sees: the copy being evaluated when
    /// the node reads itself (or the read is the evaluation itself), else 0.
    /// `repeat`: the read is of its `repeat`, which every copy shares.
    fn copy_for(&self, ni: usize, repeat: bool) -> usize {
        match self.copy {
            Some((node, k))
                if node == ni && !repeat && self.visiting.last().is_none_or(|v| v.node == ni) =>
            {
                k
            }
            _ => 0,
        }
    }

    /// How many copies node `ni` draws: its `repeat`, rounded and clamped,
    /// or 1.
    fn count(&mut self, ni: usize) -> Result<usize, EvalError> {
        if !self.repeating(ni) {
            return Ok(1);
        }
        let n = self.prop(ni, "repeat")?.as_number().unwrap_or(1.0);
        Ok(if n.is_finite() {
            n.round().clamp(0.0, MAX_COPIES as f64) as usize
        } else {
            0
        })
    }

    /// A property by name.
    fn prop(&mut self, ni: usize, prop: &str) -> Result<Value, EvalError> {
        let found = self
            .c
            .node_type(ni)
            .props
            .iter()
            .position(|p| p.name == prop);
        match found {
            Some(pi) => self.prop_at(ni, pi),
            None => Err(EvalError::new(format!(
                "unknown property `{}.{prop}`",
                self.c.doc.nodes[ni].id
            ))),
        }
    }

    /// A property by its place in its node's type.
    fn prop_at(&mut self, ni: usize, pi: usize) -> Result<Value, EvalError> {
        let c = self.c;
        let node = &c.doc.nodes[ni];
        let spec = &c.node_type(ni).props[pi];
        let prop = spec.name.as_str();
        let at = || format!("{}.{prop}", node.id);
        if let ValueType::Function(_) | ValueType::VecFunction(..) = spec.ty {
            return Err(EvalError::new(format!("`{}` is a function", at())));
        }
        let repeat = prop == "repeat";
        let k = self.copy_for(ni, repeat);
        let key = (ni, pi, k);

        if let Some(expr) = c.exprs[ni].get(prop) {
            if let Some(value) = self.cache.get(&key) {
                return Ok(value.clone());
            }
            let visit = Visit {
                node: ni,
                prop: pi,
                copy: k,
                repeat,
            };
            if self.visiting.contains(&visit) {
                return Err(EvalError::new("expression cycle").at(at));
            }
            self.visiting.push(visit);
            let result = expr.eval(self);
            self.visiting.pop();
            let value = result.map_err(|e| e.at(at))?;
            if !value.is_finite() {
                return Err(EvalError::new("value is not finite").at(at));
            }
            self.cache.insert(key, value.clone());
            return Ok(value);
        }

        let base = || match node.props.get(prop) {
            Some(Prop::Const(value)) => Ok(value.clone()),
            _ => spec
                .default
                .clone()
                .ok_or_else(|| EvalError::new("property is not set").at(at)),
        };
        // Nothing animates it and its node is not repeated: it is what the
        // document says.
        let tweens = c.clips[ni].tweens_on(prop);
        let repeating = self.repeating(ni);
        if tweens.is_empty() && !repeating {
            return base();
        }
        if let Some(value) = self.cache.get(&key) {
            return Ok(value.clone());
        }
        let base = base()?;
        // Staggered tweens need the count; not while the count itself is
        // being worked out (a `repeat` reading this node indirectly).
        let counting = self.visiting.iter().any(|v| v.node == ni && v.repeat);
        let part = if repeating && !repeat && !counting {
            Some((k, self.count(ni)?))
        } else {
            None
        };
        let value = c.tweened(tweens, base, self.frame, part);
        self.cache.insert(key, value.clone());
        Ok(value)
    }

    /// Function prop `pi` of node `ni` with what it reads captured.
    fn function(
        &mut self,
        ni: usize,
        pi: usize,
        vars: &[String],
        expr: &Expr,
    ) -> Result<FunctionState, EvalError> {
        let prop = self.c.node_type(ni).props[pi].name.as_str();
        let mut captured = BTreeMap::new();
        // Captured as a read by this node, so `i` and `n` are this copy's.
        let k = self.copy_for(ni, false);
        self.visiting.push(Visit {
            node: ni,
            prop: pi,
            copy: k,
            repeat: false,
        });
        let mut result = Ok(());
        for name in expr.names() {
            if let Name::Var(v) = name
                && vars.iter().any(|b| b == v)
            {
                continue;
            }
            match self.get(name) {
                Ok(value) => {
                    captured.insert(name.to_string(), value);
                }
                Err(e) => {
                    result = Err(e.at(|| format!("{}.{prop}", self.c.doc.nodes[ni].id)));
                    break;
                }
            }
        }
        self.visiting.pop();
        result?;
        let source = match self.c.doc.nodes[ni].props.get(prop) {
            Some(Prop::Expr(src)) => src.expr.clone(),
            _ => String::new(),
        };
        Ok(FunctionState {
            vars: vars.to_vec(),
            source,
            captured,
            expr: expr.clone(),
        })
    }
}

impl Scope for Resolver<'_, '_> {
    fn get(&mut self, name: Name<'_>) -> Result<Value, EvalError> {
        match name {
            Name::Var(v) => {
                // Inside a repeated node, `i` and `n` are the copy and count.
                if (v == "i" || v == "n")
                    && let Some(visit) = self.visiting.last().copied()
                    && !visit.repeat
                    && self.repeating(visit.node)
                {
                    let value = if v == "i" {
                        visit.copy
                    } else {
                        self.count(visit.node)?
                    };
                    return Ok(Value::Number(value as f64));
                }
                let &i = self
                    .c
                    .params
                    .get(v)
                    .ok_or_else(|| EvalError::new(format!("unknown param `{v}`")))?;
                Ok(self.param(i))
            }
            Name::Prop { node, prop } => {
                let &ni = self
                    .c
                    .nodes
                    .get(node)
                    .ok_or_else(|| EvalError::new(format!("unknown node `{node}`")))?;
                self.prop(ni, prop)
            }
            Name::Call { node, prop } => Err(EvalError::new(format!(
                "`{node}.{prop}` is a function: call it with arguments"
            ))),
        }
    }

    fn call(&mut self, node: &str, prop: &str, args: &[f64]) -> Result<Value, EvalError> {
        let &ni = self
            .c
            .nodes
            .get(node)
            .ok_or_else(|| EvalError::new(format!("unknown node `{node}`")))?;
        if let Some(computed) = self.c.node_type(ni).computed_fn(prop) {
            // Within this frame, a node's values do not change.
            let memo = (ni, prop.to_owned());
            if let Some(sampled) = self.prepared.get(&memo).cloned() {
                return self.sample(node, prop, sampled, args);
            }
            let values = self.values(ni)?;
            // Prepared once per evaluation for the values it depends on.
            let key = format!("{ni}.{prop} {}", (computed.key)(&values));
            let cached = self.solutions.borrow().get(&key).cloned();
            let sampled = match cached {
                Some(s) => s,
                None => {
                    let s = (computed.build)(&values);
                    self.solutions.borrow_mut().insert(key, s.clone());
                    s
                }
            };
            self.prepared.insert(memo, sampled.clone());
            return self.sample(node, prop, sampled, args);
        }
        let specs = &self.c.node_type(ni).props;
        let found = specs.iter().position(|s| s.name == prop);
        let (pi, vars, vector) = match found.map(|pi| (pi, &specs[pi].ty)) {
            Some((pi, ValueType::Function(v))) => (pi, v.clone(), false),
            Some((pi, ValueType::VecFunction(v, _))) => (pi, v.clone(), true),
            _ => return Err(EvalError::new(format!("`{node}.{prop}` is not a function"))),
        };
        let expr = self.c.exprs[ni]
            .get(prop)
            .cloned()
            .ok_or_else(|| EvalError::new(format!("`{node}.{prop}` has no formula")))?;
        let f = self.function(ni, pi, &vars, &expr)?;
        if vector {
            f.call_vec(args).map(Value::Vector)
        } else {
            f.call(args).map(Value::Number)
        }
    }
}
