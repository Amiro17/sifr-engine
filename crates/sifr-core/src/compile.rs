//! Validation.
//!
//! [`compile`] checks a document against a [`Registry`] and, if it is valid,
//! returns a [`Compiled`] view with every expression parsed and the timeline
//! computed, ready for [`Compiled::evaluate`](crate::scene). A document that
//! passes always evaluates without cycles, missing references or type errors;
//! only numeric problems (such as `sqrt(-1)`) can still fail at a frame.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use crate::document::{ClipKind, Document, Node, Prop, PropPath, Value, is_identifier};
use crate::error::ValidationError;
use crate::expr::{self, Expr, Name, Ty};
use crate::registry::{NodeType, PropSpec, Registry, ValueType};
use crate::timeline::Timeline;

/// What validation works out from a document: its expressions parsed, its
/// timing, who belongs to whom. It borrows nothing, so a
/// [`Session`](crate::session::Session) keeps it for as long as its document
/// does not change, instead of validating again for every frame.
#[derive(Debug)]
pub struct Prepared {
    pub(crate) params: HashMap<String, usize>,
    pub(crate) nodes: HashMap<String, usize>,
    /// Per node (same index as `doc.nodes`): parsed expression props.
    pub(crate) exprs: Vec<BTreeMap<String, Expr>>,
    pub(crate) timeline: Timeline,
    /// Per node: the index of the group it belongs to.
    pub(crate) parents: Vec<Option<usize>>,
    /// Per node: the nodes whose `group` is this node, in document order.
    pub(crate) members: Vec<Vec<usize>>,
    /// Per node: the 3D view it is drawn in (its `view` prop).
    pub(crate) views: Vec<Option<usize>>,
    /// Per node: whether it has a `repeat` (it draws copies).
    pub(crate) repeating: Vec<bool>,
    /// Per node: the clips on it, so a frame never searches the timeline
    /// by name.
    pub(crate) clips: Vec<NodeClips>,
    /// Per param: the tweens on it (indices into the timeline's spans),
    /// sorted by start frame.
    pub(crate) param_tweens: Vec<Vec<usize>>,
    /// The frames during which something moves: sorted runs that do not
    /// touch, each `[first, end)`. See [`Prepared::still`].
    pub(crate) moving: Vec<(u32, u32)>,
}

/// The clips on one node, as indices into the timeline's spans.
#[derive(Debug, Clone, Default)]
pub(crate) struct NodeClips {
    /// Its create clip (not one on a part).
    pub(crate) create: Option<usize>,
    /// Its exit clip (not one on a part).
    pub(crate) exit: Option<usize>,
    /// Creates and exits on its parts, in document order.
    pub(crate) parts: Vec<usize>,
    /// Morphs from it or into it, in document order.
    pub(crate) morphs: Vec<usize>,
    /// Tweens on its props, by prop, each list sorted by start frame.
    pub(crate) tweens: Vec<(String, Vec<usize>)>,
}

impl NodeClips {
    /// The tweens on `prop`, sorted by start frame.
    pub(crate) fn tweens_on(&self, prop: &str) -> &[usize] {
        self.tweens
            .iter()
            .find(|(name, _)| name == prop)
            .map_or(&[], |(_, list)| list.as_slice())
    }
}

impl Prepared {
    /// The run of frames around `frame` in which nothing moves, as
    /// `(first, last)`, both inclusive: every frame of it draws the same
    /// picture, so a renderer draws one and repeats it. `(frame, frame)`
    /// while something moves. `frame` is clamped to the timeline.
    ///
    /// A frame depends on its number only through the clips: a clip changes
    /// the scene during its own frames, and the frames before it and after
    /// it each look alike. A node that traces another over time (a trail)
    /// keeps changing for as long as its window reaches back into a clip,
    /// and while its window grows from frame 0.
    pub fn still(&self, frame: u32) -> (u32, u32) {
        let frame = self.timeline.clamp(frame);
        let after = self.moving.partition_point(|run| run.0 <= frame);
        if after > 0 && frame < self.moving[after - 1].1 {
            return (frame, frame);
        }
        let first = if after > 0 {
            self.moving[after - 1].1
        } else {
            0
        };
        let last = match self.moving.get(after) {
            Some(run) => run.0 - 1,
            None => self.timeline.total_frames().saturating_sub(1),
        };
        (first, last.max(first))
    }

    /// The frames to draw for `[first, end)`: each run of still frames is
    /// given once, as `(frame, repeats)` with the number of frames that
    /// show it (itself included); a moving frame is `(frame, 1)`. Frames
    /// past the timeline's end repeat its last frame.
    pub fn distinct_frames(&self, first: u32, end: u32) -> Vec<(u32, u32)> {
        let final_frame = self.timeline.total_frames().saturating_sub(1);
        let mut out = Vec::new();
        let mut f = first;
        while f < end {
            // A run that reaches the last frame goes on past the end.
            let last = match self.still(f).1 {
                last if last >= final_frame => end - 1,
                last => last.min(end - 1),
            };
            out.push((f, last - f + 1));
            f = last + 1;
        }
        out
    }
}

/// A validated document with its expressions parsed and timing computed:
/// a document, its registry and what validation prepared from them.
#[derive(Debug, Clone)]
pub struct Compiled<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) registry: &'a Registry,
    pub(crate) prepared: Arc<Prepared>,
    /// Per node: its type, looked up once.
    types: OnceLock<Vec<&'a NodeType>>,
    /// The files handed over by the host (images, SVG files).
    pub(crate) assets: std::sync::Arc<crate::assets::Assets>,
    /// The editor's own viewpoint into a 3D view, for the scene as its
    /// canvas shows it ([`Compiled::seen`]); `None` outside the editor.
    pub(crate) world: Option<crate::world::World>,
}

impl std::ops::Deref for Compiled<'_> {
    type Target = Prepared;

    fn deref(&self) -> &Prepared {
        &self.prepared
    }
}

impl<'a> Compiled<'a> {
    /// A document with what [`prepare`] made of it. `prepared` must come
    /// from this registry and this document, unchanged since.
    pub(crate) fn of(
        registry: &'a Registry,
        doc: &'a Document,
        prepared: Arc<Prepared>,
    ) -> Compiled<'a> {
        Compiled {
            doc,
            registry,
            prepared,
            types: OnceLock::new(),
            assets: Default::default(),
            world: None,
        }
    }

    /// The scene at `frame` as the editor's canvas shows it: through its
    /// own viewpoint into a 3D view when it has one (see [`crate::world`]),
    /// else as [`Compiled::evaluate`] gives it.
    pub fn seen(&self, frame: u32) -> Result<crate::scene::SceneState, crate::error::EvalError> {
        let scene = self.evaluate(frame)?;
        Ok(match &self.world {
            Some(world) => crate::world::look(&scene, world),
            None => scene,
        })
    }

    pub fn document(&self) -> &'a Document {
        self.doc
    }

    pub fn registry(&self) -> &'a Registry {
        self.registry
    }

    pub fn timeline(&self) -> &Timeline {
        &self.prepared.timeline
    }

    /// Start frame of the beat with this id.
    pub fn beat_start(&self, id: &str) -> Option<u32> {
        let index = self.doc.beats.iter().position(|b| b.id == id)?;
        Some(self.prepared.timeline.beat_starts()[index])
    }

    pub(crate) fn node_type(&self, node: usize) -> &'a NodeType {
        self.types.get_or_init(|| {
            self.doc
                .nodes
                .iter()
                .map(|n| self.registry.get(&n.ty).expect("validated node type"))
                .collect()
        })[node]
    }

    /// The span of clip `index` (an index into the timeline's spans).
    pub(crate) fn span(&self, index: usize) -> &crate::timeline::ClipSpan {
        &self.prepared.timeline.spans()[index]
    }
}

/// Check that a document is valid.
pub fn validate(registry: &Registry, doc: &Document) -> Result<(), ValidationError> {
    compile(registry, doc).map(drop)
}

/// Validate a document and prepare it for evaluation.
pub fn compile<'a>(
    registry: &'a Registry,
    doc: &'a Document,
) -> Result<Compiled<'a>, ValidationError> {
    Ok(Compiled::of(
        registry,
        doc,
        Arc::new(prepare(registry, doc)?),
    ))
}

/// Validate a document and work out what evaluating it needs.
pub fn prepare(registry: &Registry, doc: &Document) -> Result<Prepared, ValidationError> {
    if doc.schema != crate::document::SCHEMA_VERSION {
        return Err(ValidationError::Schema { found: doc.schema });
    }
    if doc.fps == 0 {
        return Err(ValidationError::Fps);
    }
    check_ids(doc)?;
    if let Some([w, h]) = doc.aspect
        && (w == 0 || h == 0 || w > 4 * h || h > 4 * w)
    {
        return Err(ValidationError::Invalid {
            at: "aspect".into(),
            message: format!(
                "aspect [{w}, {h}]: give the frame's width and height, neither more than four times the other, e.g. [16, 9], [9, 16], [1, 1] or [4, 5]"
            ),
        });
    }
    if let Some(text) = &doc.description {
        let n = text.chars().count();
        if n > crate::document::MAX_DESCRIPTION {
            return Err(ValidationError::Invalid {
                at: "description".into(),
                message: format!(
                    "the description is {n} characters: at most {} (a sentence or two for viewers)",
                    crate::document::MAX_DESCRIPTION
                ),
            });
        }
    }

    let params: HashMap<&str, usize> = doc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    let nodes: HashMap<&str, usize> = doc
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();

    for param in &doc.params {
        let at = format!("param `{}`", param.id);
        match &param.value {
            Value::Number(_) => {}
            Value::Vector(v) if !v.is_empty() => {}
            other => {
                return Err(ValidationError::TypeMismatch {
                    at,
                    expected: "number or vector".into(),
                    found: other.type_name(),
                });
            }
        }
        if !param.value.is_finite() {
            return Err(ValidationError::NonFinite { at });
        }
    }

    let checker = Checker {
        doc,
        registry,
        params: &params,
        nodes: &nodes,
    };
    let mut exprs = Vec::with_capacity(doc.nodes.len());
    for node in &doc.nodes {
        exprs.push(checker.check_node(node)?);
    }
    check_cycles(doc, &nodes, &exprs)?;
    check_attach(registry, doc, &nodes)?;
    check_chain(doc, &nodes, "group")?;
    check_group_views(doc, &nodes)?;
    check_chain(doc, &nodes, "target")?;
    check_operands(registry, doc, &nodes)?;
    check_targets(&checker)?;
    check_planes(&checker)?;

    let timeline = Timeline::new(doc)?;
    checker.check_clips(&timeline)?;
    check_audio(doc)?;

    let parents: Vec<Option<usize>> = doc
        .nodes
        .iter()
        .map(|n| match n.props.get("group") {
            Some(Prop::Const(Value::Text(id))) => nodes.get(id.as_str()).copied(),
            _ => None,
        })
        .collect();
    let views = doc
        .nodes
        .iter()
        .map(|n| match n.props.get("view") {
            Some(Prop::Const(Value::Text(id))) => nodes.get(id.as_str()).copied(),
            _ => None,
        })
        .collect();
    let mut members = vec![Vec::new(); doc.nodes.len()];
    for (i, parent) in parents.iter().enumerate() {
        if let Some(g) = parent {
            members[*g].push(i);
        }
    }

    // Each node's clips, and each param's tweens.
    let mut clips = vec![NodeClips::default(); doc.nodes.len()];
    let mut param_tweens = vec![Vec::new(); doc.params.len()];
    for (index, span) in timeline.spans().iter().enumerate() {
        let on = |id: &crate::document::Id| nodes.get(id.as_str()).copied();
        match &doc.beats[span.beat].clips[span.clip].kind {
            ClipKind::Create {
                node,
                part: Some(_),
                ..
            }
            | ClipKind::Exit {
                node,
                part: Some(_),
                ..
            } => {
                if let Some(ni) = on(node) {
                    clips[ni].parts.push(index);
                }
            }
            ClipKind::Create { node, .. } => {
                if let Some(ni) = on(node) {
                    clips[ni].create.get_or_insert(index);
                }
            }
            ClipKind::Exit { node, .. } => {
                if let Some(ni) = on(node) {
                    clips[ni].exit.get_or_insert(index);
                }
            }
            ClipKind::Morph { from, to, .. } => {
                for id in [from, to] {
                    if let Some(ni) = on(id) {
                        clips[ni].morphs.push(index);
                    }
                }
            }
            ClipKind::Tween { .. } | ClipKind::Indicate { .. } => {}
        }
    }
    for (target, list) in timeline.tween_lists() {
        match target {
            PropPath::Param(id) => {
                if let Some(&pi) = params.get(id.as_str()) {
                    param_tweens[pi] = list.to_vec();
                }
            }
            PropPath::NodeProp { node, prop } => {
                if let Some(&ni) = nodes.get(node.as_str()) {
                    clips[ni].tweens.push((prop.clone(), list.to_vec()));
                }
            }
        }
    }

    let moving = moving_runs(registry, doc, &timeline);
    Ok(Prepared {
        params: params
            .into_iter()
            .map(|(id, i)| (id.to_owned(), i))
            .collect(),
        nodes: nodes
            .into_iter()
            .map(|(id, i)| (id.to_owned(), i))
            .collect(),
        exprs: exprs
            .into_iter()
            .map(|map| {
                map.into_iter()
                    .map(|(name, expr)| (name.to_owned(), expr))
                    .collect()
            })
            .collect(),
        timeline,
        parents,
        members,
        views,
        repeating: doc
            .nodes
            .iter()
            .map(|n| n.props.contains_key("repeat"))
            .collect(),
        clips,
        param_tweens,
        moving,
    })
}

/// The longest a trail reaches back, in frames (what the scene clamps a
/// tracing node's `length` to).
pub(crate) const MAX_TRAIL: u32 = 3600;

/// The frames during which something moves, as sorted runs that do not
/// touch: the frames of every clip, each stretched by the longest window of
/// the nodes that trace another over time (and that window from frame 0,
/// while it grows).
fn moving_runs(registry: &Registry, doc: &Document, timeline: &Timeline) -> Vec<(u32, u32)> {
    // How far back a tracing node looks: its `length` when that is a plain
    // number nothing animates, else the most it can be.
    let mut reach = 0u32;
    for node in &doc.nodes {
        let Some(ty) = registry.get(&node.ty).filter(|t| t.traces) else {
            continue;
        };
        let animated = timeline.tween_lists().any(|(target, _)| {
            matches!(target, PropPath::NodeProp { node: n, prop } if *n == node.id && prop == "length")
        });
        let constant = match node.props.get("length") {
            Some(Prop::Const(value)) => value.as_number(),
            Some(Prop::Expr(_)) => None,
            None => ty
                .prop_spec("length")
                .and_then(|s| s.default.as_ref())
                .and_then(Value::as_number),
        };
        let length = match constant {
            Some(n) if !animated && n.is_finite() => {
                n.round().clamp(0.0, f64::from(MAX_TRAIL)) as u32
            }
            _ => MAX_TRAIL,
        };
        // One more frame: the window holds both its ends.
        reach = reach.max(length + 1);
    }
    let total = timeline.total_frames();
    let mut runs: Vec<(u32, u32)> = timeline
        .spans()
        .iter()
        .map(|s| (s.start, s.end.saturating_add(reach).min(total)))
        .collect();
    if reach > 0 {
        runs.push((0, reach.min(total)));
    }
    runs.retain(|run| run.1 > run.0);
    runs.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
    for run in runs {
        match merged.last_mut() {
            Some(last) if run.0 <= last.1 => last.1 = last.1.max(run.1),
            _ => merged.push(run),
        }
    }
    merged
}

fn check_ids(doc: &Document) -> Result<(), ValidationError> {
    let kinds = doc
        .params
        .iter()
        .map(|p| (&p.id, "param"))
        .chain(doc.nodes.iter().map(|n| (&n.id, "node")))
        .chain(doc.beats.iter().map(|b| (&b.id, "beat")))
        .chain(
            doc.beats
                .iter()
                .flat_map(|b| &b.clips)
                .map(|c| (&c.id, "clip")),
        )
        .chain(doc.audio.iter().map(|a| (&a.id, "audio track")));
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for (id, kind) in kinds {
        if !is_identifier(id.as_str()) {
            return Err(ValidationError::InvalidId(id.to_string()));
        }
        if let Some(first) = seen.insert(id.as_str(), kind) {
            return Err(ValidationError::DuplicateId(format!(
                "`{id}` names both a {first} and a {kind}"
            )));
        }
    }
    // Params are read by bare name, so they may not shadow constants.
    if let Some(p) = doc
        .params
        .iter()
        .find(|p| expr::constant(p.id.as_str()).is_some())
    {
        return Err(ValidationError::ReservedId(p.id.to_string()));
    }
    Ok(())
}

/// Whether a property type can be read by expressions and animated.
fn numeric_ty(ty: &ValueType) -> Option<Ty> {
    match ty {
        ValueType::Number => Some(Ty::Number),
        ValueType::Vector(n) => Some(Ty::Vector(*n)),
        _ => None,
    }
}

/// The expression type of a node prop as it stands: like [`numeric_ty`],
/// except that a list of points has the length of its current (or default)
/// value. `None` for non-numeric props and for points given by an
/// expression, whose length is only known once evaluated.
fn prop_ty(node: &Node, spec: &PropSpec) -> Option<Ty> {
    if !matches!(spec.ty, ValueType::Points | ValueType::Numbers) {
        return numeric_ty(&spec.ty);
    }
    match node.props.get(&spec.name) {
        Some(Prop::Const(Value::Vector(v))) => Some(Ty::Vector(v.len())),
        Some(_) => None,
        None => match &spec.default {
            Some(Value::Vector(v)) => Some(Ty::Vector(v.len())),
            _ => None,
        },
    }
}

/// A flat list of points: an even number of coordinates, at least one point.
fn is_points(len: usize) -> bool {
    len >= 2 && len.is_multiple_of(2)
}

fn matches_type(value: &Value, ty: &ValueType) -> bool {
    match (value, ty) {
        (Value::Number(_), ValueType::Number)
        | (
            Value::Text(_),
            ValueType::Text
            | ValueType::NodeRef(_)
            | ValueType::Color
            | ValueType::Tex
            | ValueType::TexTable
            | ValueType::Code
            | ValueType::Label
            | ValueType::Choice(_),
        )
        | (Value::Bool(_), ValueType::Bool) => true,
        (Value::Vector(v), ValueType::Vector(n)) => v.len() == *n,
        (Value::Vector(v), ValueType::Points) => is_points(v.len()),
        (Value::Vector(v), ValueType::Numbers) => !v.is_empty(),
        _ => false,
    }
}

/// The named parts of a laid-out node (`\part{name}{...}` in a formula,
/// a table's rows and cells, a code block's lines, a chart's bars),
/// outermost first. Empty for other nodes and for one that does not lay
/// out. An expression prop counts as zeros of its type, so a chart whose
/// values are an expression still has a part per value.
pub fn formula_parts(registry: &Registry, doc: &Document, node: &Node) -> Vec<String> {
    let params: HashMap<&str, usize> = doc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    let nodes: HashMap<&str, usize> = doc
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    Checker {
        doc,
        registry,
        params: &params,
        nodes: &nodes,
    }
    .parts(node)
}

/// [`formula_parts`] of every node, in document order.
pub fn all_parts(registry: &Registry, doc: &Document) -> Vec<Vec<String>> {
    let params: HashMap<&str, usize> = doc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    let nodes: HashMap<&str, usize> = doc
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let checker = Checker {
        doc,
        registry,
        params: &params,
        nodes: &nodes,
    };
    doc.nodes.iter().map(|node| checker.parts(node)).collect()
}

/// Answers that depend only on a text, kept per thread: validating a
/// document after every edit asks the same questions of the same formulas
/// (does this TeX lay out? what are this node's parts?), and typesetting is
/// most of what validation costs. Each holds a bounded number of answers.
struct Memo<V> {
    answers: std::cell::RefCell<HashMap<String, V>>,
}

impl<V: Clone> Memo<V> {
    /// Past this many answers the memo starts over.
    const LIMIT: usize = 4096;

    fn new() -> Self {
        Memo {
            answers: Default::default(),
        }
    }

    fn get(&self, key: &str, work_out: impl FnOnce() -> V) -> V {
        if let Some(answer) = self.answers.borrow().get(key) {
            return answer.clone();
        }
        let answer = work_out();
        let mut answers = self.answers.borrow_mut();
        if answers.len() >= Self::LIMIT {
            answers.clear();
        }
        answers.insert(key.to_owned(), answer.clone());
        answer
    }
}

thread_local! {
    /// Whether a text lays out, by what it is (`t` TeX, `b` a table, `l` a
    /// label with its options) and its source: the error's message if not.
    static LAYS_OUT: Memo<Result<(), String>> = Memo::new();
    /// A laid-out node's part names, by its type and the props it is laid
    /// out from.
    static PARTS: Memo<std::rc::Rc<[String]>> = Memo::new();
}

/// Lay a node out from its constant props, defaults and `filled`
/// expression props, and name its parts.
fn laid_out_parts(
    registry: &Registry,
    node: &Node,
    filled: &dyn Fn(&str, &str) -> Option<Value>,
) -> Vec<String> {
    let Some(ty) = registry.get(&node.ty) else {
        return Vec::new();
    };
    let Some(layout) = ty.layout else {
        return Vec::new();
    };
    let mut props = BTreeMap::new();
    for spec in &ty.props {
        match node.props.get(&spec.name) {
            Some(Prop::Const(value)) => {
                props.insert(spec.name.clone(), value.clone());
            }
            Some(Prop::Expr(src)) => {
                if let Some(value) = filled(&spec.name, &src.expr) {
                    props.insert(spec.name.clone(), value);
                }
            }
            None => {
                if let Some(value) = &spec.default {
                    props.insert(spec.name.clone(), value.clone());
                }
            }
        }
    }
    // The layout reads the node's type and props, nothing else.
    let key = format!("{}\u{1f}{props:?}", node.ty);
    let work_out = || -> std::rc::Rc<[String]> {
        let state = crate::scene::NodeState {
            id: node.id.clone(),
            ty: node.ty.clone(),
            visible: true,
            created: 1.0,
            appear: Default::default(),
            props,
            functions: BTreeMap::new(),
            parent: None,
            alpha: 1.0,
            copies: Vec::new(),
            parts: Vec::new(),
            trace: Vec::new(),
            solved: Vec::new(),
        };
        layout(&state, &crate::assets::Assets::default())
            .map(|f| f.part_names().into_iter().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    PARTS.with(|memo| memo.get(&key, work_out)).to_vec()
}

struct Checker<'c, 'a> {
    doc: &'a Document,
    registry: &'a Registry,
    params: &'c HashMap<&'a str, usize>,
    nodes: &'c HashMap<&'a str, usize>,
}

impl<'a> Checker<'_, 'a> {
    /// A node's parts, its expression props as zeros of their types.
    fn parts(&self, node: &Node) -> Vec<String> {
        let repeating = node.props.contains_key("repeat");
        let filled = |name: &str, src: &str| -> Option<Value> {
            let spec = self.registry.get(&node.ty)?.prop_spec(name)?;
            let at = String::new;
            let (_, found) = self
                .check_expr_typed(&at, src, &spec.ty, repeating && name != "repeat")
                .ok()?;
            Some(match found {
                Ty::Number => Value::Number(0.0),
                Ty::Vector(n) => Value::Vector(vec![0.0; n]),
            })
        };
        laid_out_parts(self.registry, node, &filled)
    }

    fn node(&self, at: &dyn Fn() -> String, id: &str) -> Result<&'a Node, ValidationError> {
        self.nodes
            .get(id)
            .map(|&i| &self.doc.nodes[i])
            .ok_or_else(|| ValidationError::UnknownNode {
                at: at(),
                id: id.to_owned(),
            })
    }

    /// Whether a node is drawn by a 3D view.
    /// A clip on part `part` of `node`: the node is a formula with that part,
    /// and there is at most one create and one exit on the part, in order.
    fn check_part(
        &self,
        at: &dyn Fn() -> String,
        node: &Node,
        part: &str,
        timeline: &Timeline,
    ) -> Result<(), ValidationError> {
        let laid_out = self
            .registry
            .get(&node.ty)
            .is_some_and(|t| t.layout.is_some());
        if !laid_out {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "`{}` is a {}: only formulas, tables and code have parts",
                    node.id, node.ty
                ),
            });
        }
        let known = self.parts(node);
        if !known.iter().any(|p| p == part) {
            return Err(ValidationError::UnknownPart {
                at: at(),
                node: node.id.to_string(),
                part: part.to_owned(),
                known,
            });
        }
        // Starts of the creates and exits on this part.
        let (mut creates, mut exits) = (Vec::new(), Vec::new());
        for span in timeline.part_clips(node.id.as_str()) {
            match &self.doc.beats[span.beat].clips[span.clip].kind {
                ClipKind::Create { part: Some(p), .. } if p == part => creates.push(span.start),
                ClipKind::Exit { part: Some(p), .. } if p == part => exits.push(span.start),
                _ => {}
            }
        }
        if creates.len() > 1 || exits.len() > 1 {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "part `{part}` of `{}` has more than one {} clip",
                    node.id,
                    if creates.len() > 1 { "create" } else { "exit" }
                ),
            });
        }
        if let (Some(&create), Some(&exit)) = (creates.first(), exits.first())
            && exit < create
        {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "part `{part}` of `{}` exits (frame {exit}) before it is created (frame {create})",
                    node.id
                ),
            });
        }
        Ok(())
    }

    /// Members of a 3D view come in with their view, so their creates and
    /// exits take no style or shift.
    fn check_appear(
        &self,
        at: &dyn Fn() -> String,
        node: &Node,
        style: crate::document::AppearStyle,
        shift: Option<[f64; 2]>,
    ) -> Result<(), ValidationError> {
        if self.in_view(node) && (!style.is_auto() || shift.is_some()) {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "`{}` is drawn by its 3D view, so its create and exit take no style or shift; give them to the view",
                    node.id
                ),
            });
        }
        Ok(())
    }

    fn in_view(&self, node: &Node) -> bool {
        self.registry.get(&node.ty).is_some_and(|t| t.in_space())
    }

    /// The group3d whose plane a 2D node stands on: its group, or the
    /// nearest one around its groups. `None` for a node in the frame, and
    /// for what lives in a 3D view itself.
    fn plane_of(&self, node: &Node) -> Option<String> {
        if self.in_view(node) {
            return None;
        }
        let mut at = node;
        for _ in 0..self.doc.nodes.len() {
            let Some(Prop::Const(Value::Text(group))) = at.props.get("group") else {
                return None;
            };
            let g = &self.doc.nodes[*self.nodes.get(group.as_str())?];
            if self.in_view(g) {
                return Some(group.clone());
            }
            at = g;
        }
        None
    }

    /// The registry descriptor of a node prop.
    fn spec(
        &self,
        at: &dyn Fn() -> String,
        node: &Node,
        prop: &str,
    ) -> Result<&'a PropSpec, ValidationError> {
        let ty = self
            .registry
            .get(&node.ty)
            .ok_or_else(|| ValidationError::UnknownNodeType {
                at: at(),
                ty: node.ty.clone(),
            })?;
        ty.props
            .iter()
            .find(|p| p.name == prop)
            .ok_or_else(|| ValidationError::UnknownProp {
                at: at(),
                ty: node.ty.clone(),
                prop: prop.to_owned(),
            })
    }

    fn check_node(&self, node: &'a Node) -> Result<BTreeMap<&'a str, Expr>, ValidationError> {
        let node_at = || format!("node `{}`", node.id);
        let ty = self
            .registry
            .get(&node.ty)
            .ok_or_else(|| ValidationError::UnknownNodeType {
                at: node_at(),
                ty: node.ty.clone(),
            })?;
        for spec in &ty.props {
            if spec.required && !node.props.contains_key(&spec.name) {
                return Err(ValidationError::MissingProp {
                    at: format!("node `{}` prop `{}`", node.id, spec.name),
                });
            }
        }
        if let Some(check) = ty.check {
            check(node).map_err(|message| ValidationError::Invalid {
                at: node_at(),
                message,
            })?;
        }
        let repeating = node.props.contains_key("repeat");
        let mut exprs = BTreeMap::new();
        for (name, prop) in &node.props {
            let at = || format!("node `{}` prop `{name}`", node.id);
            let spec = self.spec(&node_at, node, name)?;
            match prop {
                Prop::Const(value) => {
                    self.check_const(&at, value, &spec.ty)?;
                    // Text is laid out with the node's own text props.
                    if let (ValueType::Label, Value::Text(src)) = (&spec.ty, value) {
                        let get = |n: &str| match node.props.get(n) {
                            Some(Prop::Const(v)) => Some(v.clone()),
                            Some(Prop::Expr(_)) => None,
                            None => ty.prop_spec(n).and_then(|s| s.default.clone()),
                        };
                        let options = crate::text::options(&get, false, None);
                        let key = format!("l{options:?}\u{1f}{src}");
                        LAYS_OUT
                            .with(|memo| {
                                memo.get(&key, || {
                                    crate::text::layout(src, &options)
                                        .map(drop)
                                        .map_err(|e| e.to_string())
                                })
                            })
                            .map_err(|message| ValidationError::Tex { at: at(), message })?;
                    }
                    if name == "repeat" {
                        check_count(&at, value)?;
                    }
                }
                Prop::Expr(src) => {
                    let copy_names = repeating && name != "repeat";
                    let expr = self.check_expr(&at, &src.expr, &spec.ty, copy_names)?;
                    if name == "repeat"
                        && expr
                            .names()
                            .iter()
                            .any(|n| matches!(n, Name::Prop { node: target, .. } | Name::Call { node: target, .. } if *target == node.id.as_str()))
                    {
                        return Err(ValidationError::Invalid {
                            at: at(),
                            message: "`repeat` cannot read its own node's props: the count would depend on the copies".into(),
                        });
                    }
                    exprs.insert(name.as_str(), expr);
                }
            }
        }
        Ok(exprs)
    }

    fn check_const(
        &self,
        at: &dyn Fn() -> String,
        value: &Value,
        ty: &ValueType,
    ) -> Result<(), ValidationError> {
        if let ValueType::Function(_) | ValueType::VecFunction(..) = ty {
            return Err(ValidationError::TypeMismatch {
                at: at(),
                expected: format!("an expression ({})", ty.name()),
                found: value.type_name(),
            });
        }
        if let (ValueType::Points, Value::Vector(v)) = (ty, value)
            && !is_points(v.len())
        {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "points need an even number of coordinates ([x1, y1, x2, y2, ...]), found {}",
                    v.len()
                ),
            });
        }
        if !matches_type(value, ty) {
            return Err(ValidationError::TypeMismatch {
                at: at(),
                expected: ty.name(),
                found: value.type_name(),
            });
        }
        if let (ValueType::Tex, Value::Text(src)) = (ty, value) {
            let checked = LAYS_OUT.with(|memo| {
                memo.get(&format!("t{src}"), || {
                    crate::typeset::check(src).map_err(|e| e.to_string())
                })
            });
            if let Err(message) = checked {
                return Err(ValidationError::Tex { at: at(), message });
            }
        }
        if let (ValueType::TexTable, Value::Text(src)) = (ty, value) {
            let checked = LAYS_OUT.with(|memo| {
                memo.get(&format!("b{src}"), || {
                    crate::typeset::table(src, "c", "none")
                        .map(drop)
                        .map_err(|e| e.to_string())
                })
            });
            if let Err(message) = checked {
                return Err(ValidationError::Tex { at: at(), message });
            }
        }
        if let (ValueType::Code, Value::Text(src)) = (ty, value)
            && let Some((offset, c)) = src
                .char_indices()
                .find(|(_, c)| !c.is_whitespace() && crate::font::mono().glyph(*c).is_none())
        {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "the code font has no glyph for `{c}` (U+{:04X}) (at offset {offset})",
                    u32::from(c)
                ),
            });
        }
        if let (ValueType::Choice(options), Value::Text(s)) = (ty, value)
            && !options.contains(s)
        {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!("`{s}` is not one of: {}", options.join(", ")),
            });
        }
        if let (ValueType::Color, Value::Text(s)) = (ty, value)
            && crate::display::Paint::parse(s).is_none()
        {
            return Err(ValidationError::Invalid {
                at: at(),
                message: format!(
                    "`{s}` is not a colour: use #rgb, #rrggbb, #rrggbbaa or one of white, black, red, green, blue, yellow, orange, purple, pink, teal, gray"
                ),
            });
        }
        if !value.is_finite() {
            return Err(ValidationError::NonFinite { at: at() });
        }
        if let (ValueType::NodeRef(want), Value::Text(id)) = (ty, value) {
            let target = self.node(at, id)?;
            if let Some(want) = want
                && !want.split('|').any(|w| w == target.ty)
            {
                return Err(ValidationError::TypeMismatch {
                    at: at(),
                    expected: ty.name(),
                    found: format!("reference to a `{}` node", target.ty),
                });
            }
        }
        Ok(())
    }

    /// Check an expression prop. `copy_names`: it belongs to a repeated
    /// node, so `i` and `n` name the copy and the count.
    fn check_expr(
        &self,
        at: &dyn Fn() -> String,
        src: &str,
        ty: &ValueType,
        copy_names: bool,
    ) -> Result<Expr, ValidationError> {
        self.check_expr_typed(at, src, ty, copy_names)
            .map(|(expr, _)| expr)
    }

    /// `check_expr`, also giving the expression's type.
    fn check_expr_typed(
        &self,
        at: &dyn Fn() -> String,
        src: &str,
        ty: &ValueType,
        copy_names: bool,
    ) -> Result<(Expr, Ty), ValidationError> {
        let (expected, vars): (Ty, &[String]) = match ty {
            ValueType::Function(vars) => (Ty::Number, vars),
            ValueType::VecFunction(vars, n) => (Ty::Vector(*n), vars),
            // Checked below once the length is known.
            ValueType::Points | ValueType::Numbers => (Ty::Vector(0), &[]),
            other => match numeric_ty(other) {
                Some(t) => (t, &[]),
                None => {
                    return Err(ValidationError::Expr {
                        at: at(),
                        message: format!("a {} property cannot be an expression", other.name()),
                    });
                }
            },
        };
        let expr = expr::parse(src).map_err(|e| ValidationError::Expr {
            at: at(),
            message: e.to_string(),
        })?;
        let mut bound: Vec<String> = vars.to_vec();
        if copy_names {
            for name in ["i", "n"] {
                if expr
                    .names()
                    .iter()
                    .any(|n| matches!(n, Name::Var(v) if *v == name))
                {
                    if self.params.contains_key(name) {
                        return Err(ValidationError::Invalid {
                            at: at(),
                            message: format!(
                                "`{name}` is ambiguous: in a repeated node it is the copy {}, but there is also a param `{name}`; rename the param",
                                if name == "i" { "index" } else { "count" }
                            ),
                        });
                    }
                    bound.push(name.to_owned());
                }
            }
        }
        let bound = bound.as_slice();

        // Every name must exist and be readable before types are inferred.
        for name in expr.names() {
            match name {
                Name::Var(v) if bound.iter().any(|b| b == v) => {}
                Name::Var(v) => {
                    if !self.params.contains_key(v) {
                        return Err(ValidationError::UnknownParam {
                            at: at(),
                            id: v.to_owned(),
                        });
                    }
                }
                Name::Call { node, prop } => {
                    let target = self.node(at, node)?;
                    let computed = self
                        .registry
                        .get(&target.ty)
                        .and_then(|t| t.computed_fn(prop));
                    let params: Option<Vec<String>> = match computed {
                        Some(c) => Some(c.vars.clone()),
                        None => match &self.spec(at, target, prop)?.ty {
                            ValueType::Function(v) | ValueType::VecFunction(v, _) => {
                                Some(v.clone())
                            }
                            _ => None,
                        },
                    };
                    let Some(params) = params else {
                        let spec = self.spec(at, target, prop)?;
                        return Err(ValidationError::Expr {
                            at: at(),
                            message: format!(
                                "`{node}.{prop}` is a {}, not a function: only fn props can be called",
                                spec.ty.name()
                            ),
                        });
                    };
                    if !vars.is_empty() {
                        return Err(ValidationError::Expr {
                            at: at(),
                            message: format!(
                                "a function cannot call another node's function (`{node}.{prop}`); write its formula out instead"
                            ),
                        });
                    }
                    for (n, p, count) in expr.calls() {
                        if (n, p) == (node, prop) && count != params.len() {
                            return Err(ValidationError::Expr {
                                at: at(),
                                message: format!(
                                    "`{node}.{prop}` takes {} argument{} ({}), found {count}",
                                    params.len(),
                                    if params.len() == 1 { "" } else { "s" },
                                    params.join(", ")
                                ),
                            });
                        }
                    }
                }
                Name::Prop { node, prop } => {
                    let target = self.node(at, node)?;
                    let spec = self.spec(at, target, prop)?;
                    if let ValueType::Function(v) | ValueType::VecFunction(v, _) = &spec.ty {
                        return Err(ValidationError::Expr {
                            at: at(),
                            message: format!(
                                "`{name}` is a function: call it, as in `{name}({})`",
                                v.join(", ")
                            ),
                        });
                    }
                    if !spec.ty.is_numeric() {
                        return Err(ValidationError::Expr {
                            at: at(),
                            message: format!("cannot read `{name}`: it is a {}", spec.ty.name()),
                        });
                    }
                    if matches!(spec.ty, ValueType::Points | ValueType::Numbers)
                        && prop_ty(target, spec).is_none()
                    {
                        return Err(ValidationError::Expr {
                            at: at(),
                            message: format!(
                                "cannot read `{name}`: points given by an expression cannot be read"
                            ),
                        });
                    }
                    if spec.default.is_none() && !target.props.contains_key(prop) {
                        return Err(ValidationError::Expr {
                            at: at(),
                            message: format!(
                                "cannot read `{name}`: it is not set and has no default"
                            ),
                        });
                    }
                }
            }
        }

        let mut types = |name: Name<'_>| -> Result<Ty, String> {
            match name {
                Name::Var(v) if bound.iter().any(|b| b == v) => Ok(Ty::Number),
                Name::Var(v) => {
                    let value = &self.doc.params[self.params[v]].value;
                    Ty::of(value).ok_or_else(|| format!("param `{v}` is not numeric"))
                }
                Name::Prop { node, prop } => {
                    let target = &self.doc.nodes[self.nodes[node]];
                    let ty = self
                        .registry
                        .get(&target.ty)
                        .and_then(|t| t.props.iter().find(|p| p.name == prop));
                    ty.and_then(|spec| prop_ty(target, spec))
                        .ok_or_else(|| format!("`{name}` is not numeric"))
                }
                Name::Call { node, prop } => {
                    let target = &self.doc.nodes[self.nodes[node]];
                    if let Some(c) = self
                        .registry
                        .get(&target.ty)
                        .and_then(|t| t.computed_fn(prop))
                    {
                        return Ok(Ty::Vector(c.dim));
                    }
                    match self
                        .registry
                        .get(&target.ty)
                        .and_then(|t| t.prop_spec(prop))
                        .map(|s| &s.ty)
                    {
                        Some(ValueType::Function(_)) => Ok(Ty::Number),
                        Some(ValueType::VecFunction(_, n)) => Ok(Ty::Vector(*n)),
                        _ => Err(format!("`{name}` is not a function")),
                    }
                }
            }
        };
        let found = expr
            .infer(&mut types)
            .map_err(|message| ValidationError::Expr { at: at(), message })?;
        if *ty == ValueType::Numbers {
            return match found {
                Ty::Vector(n) if n > 0 => Ok((expr, found)),
                other => Err(ValidationError::TypeMismatch {
                    at: at(),
                    expected: "numbers (a vector: [a, b, c, ...])".into(),
                    found: other.name(),
                }),
            };
        }
        if *ty == ValueType::Points {
            return match found {
                Ty::Vector(n) if is_points(n) => Ok((expr, found)),
                other => Err(ValidationError::TypeMismatch {
                    at: at(),
                    expected: "points (a vector of even length: [x1, y1, x2, y2, ...])".into(),
                    found: other.name(),
                }),
            };
        }
        if found != expected {
            return Err(ValidationError::TypeMismatch {
                at: at(),
                expected: if vars.is_empty() {
                    expected.name()
                } else {
                    format!("{} returning {}", ty.name(), expected.name())
                },
                found: found.name(),
            });
        }
        Ok((expr, found))
    }

    fn check_clips(&self, timeline: &Timeline) -> Result<(), ValidationError> {
        // Spans are in document order, as the loops below go.
        let mut spans = timeline.spans().iter();
        for beat in &self.doc.beats {
            for clip in &beat.clips {
                let at = || format!("clip `{}`", clip.id);
                let span = spans.next().expect("a span per clip");
                let repeat = clip.kind.repeat();
                if repeat > span.frames() {
                    return Err(ValidationError::Invalid {
                        at: at(),
                        message: format!(
                            "plays {repeat} times in {} frames; each play needs at least a frame",
                            span.frames()
                        ),
                    });
                }
                match &clip.kind {
                    ClipKind::Exit {
                        node,
                        part: Some(part),
                        lag,
                        ..
                    }
                    | ClipKind::Create {
                        node,
                        part: Some(part),
                        lag,
                        ..
                    } => {
                        check_lag(&at, *lag)?;
                        let n = self.node(&at, node.as_str())?;
                        self.check_part(&at, n, part, timeline)?;
                    }
                    ClipKind::Exit {
                        node,
                        lag,
                        style,
                        shift,
                        ..
                    } => {
                        check_lag(&at, *lag)?;
                        let n = self.node(&at, node.as_str())?;
                        self.check_appear(&at, n, *style, *shift)?;
                        if timeline.exits(node.as_str()).count() > 1 {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: format!("node `{node}` has more than one exit clip"),
                            });
                        }
                        let exit = timeline.exits(node.as_str()).next().map(|s| s.start);
                        let create = timeline.creates(node.as_str()).next().map(|s| s.start);
                        if let (Some(exit), Some(create)) = (exit, create)
                            && exit < create
                        {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: format!(
                                    "node `{node}` exits (frame {exit}) before it is created (frame {create})"
                                ),
                            });
                        }
                    }
                    ClipKind::Create {
                        node,
                        lag,
                        style,
                        shift,
                        ..
                    } => {
                        check_lag(&at, *lag)?;
                        let n = self.node(&at, node.as_str())?;
                        self.check_appear(&at, n, *style, *shift)?;
                        if timeline.creates(node.as_str()).count() > 1 {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: format!("node `{node}` has more than one create clip"),
                            });
                        }
                    }
                    ClipKind::Tween {
                        target, to, lag, ..
                    } => {
                        check_lag(&at, *lag)?;
                        self.check_tween(&at, target, to)?;
                        if matches!(target, PropPath::NodeProp { prop, .. } if prop == "repeat") {
                            check_count(&at, to)?;
                        }
                    }
                    ClipKind::Indicate {
                        node,
                        part,
                        scale,
                        color,
                        wiggle,
                        lag,
                        style,
                        ..
                    } => {
                        check_lag(&at, *lag)?;
                        let n = self.node(&at, node.as_str())?;
                        if let Some(part) = part {
                            self.check_part(&at, n, part, timeline)?;
                        }
                        // In a 3D view a node pulses in 3D, and boxes, circles,
                        // flashes and spotlights go around where it is drawn; a
                        // trace would run around every face.
                        if part.is_some()
                            && self.plane_of(n).is_some()
                            && !matches!(
                                style,
                                crate::document::IndicateStyle::Pulse
                                    | crate::document::IndicateStyle::Trace
                            )
                        {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: format!(
                                    "`{}` stands on a plane of a 3D view, where nothing goes around a part of it; pulse or trace the part, or go around the whole node",
                                    n.id
                                ),
                            });
                        }
                        if self.in_view(n) && *style == crate::document::IndicateStyle::Trace {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: "a node in a 3D view cannot be traced (its outline is every face); use pulse, box, circle, flash or spotlight".into(),
                            });
                        }
                        if !scale.is_finite() || *scale <= 0.0 || !wiggle.is_finite() {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: "`scale` must be a positive number and `wiggle` a finite number of degrees".into(),
                            });
                        }
                        if crate::display::Paint::parse(color).is_none() {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: format!(
                                    "`{color}` is not a colour: use #rgb, #rrggbb, #rrggbbaa or one of white, black, red, green, blue, yellow, orange, purple, pink, teal, gray"
                                ),
                            });
                        }
                    }
                    ClipKind::Morph { from, to, .. } => {
                        let a = self.node(&at, from.as_str())?;
                        let b = self.node(&at, to.as_str())?;
                        if self.in_view(a) || self.in_view(b) {
                            let view = |n: &Node| match n.props.get("view") {
                                Some(Prop::Const(Value::Text(v))) => Some(v.clone()),
                                _ => None,
                            };
                            if view(a).is_none() || view(a) != view(b) {
                                return Err(ValidationError::Invalid {
                                    at: at(),
                                    message: "a node in a 3D view can only morph into another node of the same view".into(),
                                });
                            }
                        }
                        if self.plane_of(a) != self.plane_of(b) {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: "a node on a plane of a 3D view can only morph into another node on the same plane (in the same group3d)".into(),
                            });
                        }
                        if from == to {
                            return Err(ValidationError::Invalid {
                                at: at(),
                                message: "a node cannot morph into itself".into(),
                            });
                        }
                        let family = |n: &Node| self.registry.get(&n.ty).and_then(|t| t.family);
                        let same_family = family(a).is_some() && family(a) == family(b);
                        // In a 3D view any two members morph (or crossfade).
                        if a.ty != b.ty && !same_family && !self.in_view(a) {
                            let expected = match family(a) {
                                Some(f) => format!(
                                    "a node of the `{f}` family ({}) to morph into",
                                    self.registry
                                        .types()
                                        .filter(|t| t.family == Some(f))
                                        .map(|t| t.name.as_str())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ),
                                None => format!("a `{}` node to morph into", a.ty),
                            };
                            return Err(ValidationError::TypeMismatch {
                                at: at(),
                                expected,
                                found: format!("a `{}` node", b.ty),
                            });
                        }
                    }
                }
            }
        }

        // Two tweens may not drive the same target at the same time.
        for (target, spans) in timeline.tween_targets() {
            for pair in spans.windows(2) {
                if pair[1].start < pair[0].end {
                    let id =
                        |s: &crate::timeline::ClipSpan| &self.doc.beats[s.beat].clips[s.clip].id;
                    return Err(ValidationError::Invalid {
                        at: format!("clip `{}`", id(pair[1])),
                        message: format!(
                            "overlaps tween `{}` on the same target `{target}`",
                            id(pair[0])
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    fn check_tween(
        &self,
        at: &dyn Fn() -> String,
        target: &PropPath,
        to: &Value,
    ) -> Result<(), ValidationError> {
        let ty = match target {
            PropPath::Param(id) => {
                let index =
                    self.params
                        .get(id.as_str())
                        .ok_or_else(|| ValidationError::UnknownParam {
                            at: at(),
                            id: id.to_string(),
                        })?;
                Ty::of(&self.doc.params[*index].value).expect("validated param")
            }
            PropPath::NodeProp { node, prop } => {
                let n = self.node(at, node.as_str())?;
                let spec = self.spec(at, n, prop)?;
                let invalid = |message: String| ValidationError::Invalid { at: at(), message };
                if let Some(Prop::Expr(_)) = n.props.get(prop) {
                    return Err(invalid(format!(
                        "cannot tween `{target}`: it is an expression"
                    )));
                }
                if spec.default.is_none() && !n.props.contains_key(prop) {
                    return Err(invalid(format!(
                        "cannot tween `{target}`: it is not set and has no default"
                    )));
                }
                prop_ty(n, spec).ok_or_else(|| {
                    invalid(format!(
                        "cannot tween `{target}`: it is a {}",
                        spec.ty.name()
                    ))
                })?
            }
        };
        if Ty::of(to) != Some(ty) {
            return Err(ValidationError::TypeMismatch {
                at: at(),
                expected: ty.name(),
                found: to.type_name(),
            });
        }
        if !to.is_finite() {
            return Err(ValidationError::NonFinite { at: at() });
        }
        Ok(())
    }
}

/// Reject expressions that depend on themselves, directly or indirectly.
fn check_cycles(
    doc: &Document,
    nodes: &HashMap<&str, usize>,
    exprs: &[BTreeMap<&str, Expr>],
) -> Result<(), ValidationError> {
    type Key<'k> = (usize, &'k str);
    // Edges between expression props only: params and constant props are
    // leaves and cannot be part of a cycle.
    let mut edges: BTreeMap<Key<'_>, Vec<Key<'_>>> = BTreeMap::new();
    for (ni, props) in exprs.iter().enumerate() {
        for (prop, expr) in props {
            let deps = expr
                .names()
                .into_iter()
                .flat_map(|name| match name {
                    // A call depends on the function as a read does.
                    Name::Prop { node, prop } => {
                        let target = nodes[node];
                        exprs[target]
                            .get_key_value(prop)
                            .map(|(p, _)| (target, *p))
                            .into_iter()
                            .collect::<Vec<_>>()
                    }
                    Name::Call { node, prop } => {
                        let target = nodes[node];
                        match exprs[target].get_key_value(prop) {
                            Some((p, _)) => vec![(target, *p)],
                            // A computed function (an ODE's path) depends
                            // on all of its node's props.
                            None => exprs[target].keys().map(|p| (target, *p)).collect(),
                        }
                    }
                    Name::Var(_) => Vec::new(),
                })
                .collect();
            edges.insert((ni, prop), deps);
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Visiting,
        Done,
    }
    let mut marks: HashMap<Key<'_>, Mark> = HashMap::new();
    let name = |(ni, prop): Key<'_>| format!("{}.{prop}", doc.nodes[ni].id);

    for &root in edges.keys() {
        if marks.contains_key(&root) {
            continue;
        }
        // Iterative depth-first search; `stack` is the current path.
        let mut stack: Vec<(Key<'_>, usize)> = vec![(root, 0)];
        marks.insert(root, Mark::Visiting);
        while let Some((key, next)) = stack.last_mut() {
            let key = *key;
            let Some(&dep) = edges[&key].get(*next) else {
                marks.insert(key, Mark::Done);
                stack.pop();
                continue;
            };
            *next += 1;
            match marks.get(&dep) {
                Some(Mark::Done) => {}
                Some(Mark::Visiting) => {
                    let start = stack.iter().position(|(k, _)| *k == dep).expect("on path");
                    let mut path: Vec<String> =
                        stack[start..].iter().map(|(k, _)| name(*k)).collect();
                    path.push(name(dep));
                    return Err(ValidationError::Cycle(path));
                }
                None => {
                    marks.insert(dep, Mark::Visiting);
                    stack.push((dep, 0));
                }
            }
        }
    }
    Ok(())
}

/// `attach` points at a node with a position (`pos`, or `from` and `to`),
/// and following attachments never comes back to where it started.
fn check_attach(
    registry: &Registry,
    doc: &Document,
    nodes: &HashMap<&str, usize>,
) -> Result<(), ValidationError> {
    let target_of = |n: &Node| match n.props.get("attach") {
        Some(Prop::Const(Value::Text(id))) => nodes.get(id.as_str()).copied(),
        _ => None,
    };
    for (i, node) in doc.nodes.iter().enumerate() {
        let Some(target) = target_of(node) else {
            continue;
        };
        let target_node = &doc.nodes[target];
        let ty = registry.get(&target_node.ty).expect("validated node type");
        let has = |p: &str| ty.prop_spec(p).is_some();
        if !has("pos") && !(has("from") && has("to")) {
            return Err(ValidationError::Invalid {
                at: format!("node `{}` prop `attach`", node.id),
                message: format!(
                    "cannot attach to `{}`: a `{}` node has no position",
                    target_node.id, target_node.ty
                ),
            });
        }
        let mut path = vec![i];
        let mut at = target;
        loop {
            if let Some(start) = path.iter().position(|&p| p == at) {
                let mut names: Vec<String> = path[start..]
                    .iter()
                    .map(|&p| format!("{}.attach", doc.nodes[p].id))
                    .collect();
                names.push(format!("{}.attach", doc.nodes[at].id));
                return Err(ValidationError::Cycle(names));
            }
            path.push(at);
            match target_of(&doc.nodes[at]) {
                Some(next) => at = next,
                None => break,
            }
        }
    }
    Ok(())
}

/// A group of a 3D view holds members of that view only.
fn check_group_views(doc: &Document, nodes: &HashMap<&str, usize>) -> Result<(), ValidationError> {
    let view = |n: &Node| match n.props.get("view") {
        Some(Prop::Const(Value::Text(v))) => Some(v.clone()),
        _ => None,
    };
    for node in &doc.nodes {
        let Some(Prop::Const(Value::Text(group))) = node.props.get("group") else {
            continue;
        };
        let Some(g) = nodes.get(group.as_str()).map(|&gi| &doc.nodes[gi]) else {
            continue;
        };
        if let (Some(theirs), Some(own)) = (view(g), view(node))
            && theirs != own
        {
            return Err(ValidationError::Invalid {
                at: format!("node `{}` prop `group`", node.id),
                message: format!(
                    "`{}` is in view `{own}`, but its group `{group}` is in view `{theirs}`: a group3d holds members of its own view",
                    node.id
                ),
            });
        }
    }
    Ok(())
}

/// Following `prop` (a node reference) from node to node never comes back to
/// where it started.
fn check_chain(
    doc: &Document,
    nodes: &HashMap<&str, usize>,
    prop: &str,
) -> Result<(), ValidationError> {
    let next = |n: &Node| match n.props.get(prop) {
        Some(Prop::Const(Value::Text(id))) => nodes.get(id.as_str()).copied(),
        _ => None,
    };
    for i in 0..doc.nodes.len() {
        let mut path = vec![i];
        let mut at = i;
        while let Some(n) = next(&doc.nodes[at]) {
            if let Some(start) = path.iter().position(|&p| p == n) {
                let mut names: Vec<String> = path[start..]
                    .iter()
                    .map(|&p| format!("{}.{prop}", doc.nodes[p].id))
                    .collect();
                names.push(format!("{}.{prop}", doc.nodes[n].id));
                return Err(ValidationError::Cycle(names));
            }
            path.push(n);
            at = n;
        }
    }
    Ok(())
}

/// Shapes made from other shapes (a boolean's `a` and `b`) may not loop.
fn check_operands(
    registry: &Registry,
    doc: &Document,
    nodes: &HashMap<&str, usize>,
) -> Result<(), ValidationError> {
    // Each node's operands, by prop name.
    let operands = |i: usize| -> Vec<(&str, usize)> {
        let node = &doc.nodes[i];
        let Some(ty) = registry.get(&node.ty) else {
            return Vec::new();
        };
        ["a", "b"]
            .into_iter()
            .filter(|name| {
                ty.prop_spec(name)
                    .is_some_and(|s| matches!(s.ty, ValueType::NodeRef(_)))
            })
            .filter_map(|name| match node.props.get(name) {
                Some(Prop::Const(Value::Text(id))) => nodes.get(id.as_str()).map(|&j| (name, j)),
                _ => None,
            })
            .collect()
    };
    // Depth first; 1: on the current path, 2: done.
    let mut mark = vec![0u8; doc.nodes.len()];
    for root in 0..doc.nodes.len() {
        if mark[root] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        let mut path: Vec<(usize, &str)> = Vec::new();
        mark[root] = 1;
        while let Some(&mut (i, ref mut k)) = stack.last_mut() {
            let ops = operands(i);
            if *k >= ops.len() {
                mark[i] = 2;
                stack.pop();
                path.pop();
                continue;
            }
            let (name, j) = ops[*k];
            *k += 1;
            match mark[j] {
                0 => {
                    mark[j] = 1;
                    path.push((i, name));
                    stack.push((j, 0));
                }
                1 => {
                    path.push((i, name));
                    let start = path.iter().position(|&(n, _)| n == j).unwrap_or(0);
                    let mut names: Vec<String> = path[start..]
                        .iter()
                        .map(|&(n, p)| format!("{}.{p}", doc.nodes[n].id))
                        .collect();
                    names.push(names[0].clone());
                    return Err(ValidationError::Cycle(names));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// What stands on a plane of a 3D view (a 2D node in a group3d) is drawn
/// by that view: not what is only ever drawn in the frame, and not what
/// another node places.
fn check_planes(checker: &Checker) -> Result<(), ValidationError> {
    for node in &checker.doc.nodes {
        let Some(group) = checker.plane_of(node) else {
            continue;
        };
        let at = format!("node `{}` prop `group`", node.id);
        if checker.registry.get(&node.ty).is_some_and(|ty| ty.screen) {
            return Err(ValidationError::Invalid {
                at,
                message: format!(
                    "a `{}` is drawn in the frame and cannot stand on a plane of a 3D view; leave `{}` out of `{group}`",
                    node.ty, node.id
                ),
            });
        }
        let follows =
            |prop: &str| matches!(node.props.get(prop), Some(Prop::Const(Value::Text(_))));
        if follows("attach") || follows("target") {
            return Err(ValidationError::Invalid {
                at,
                message: format!(
                    "`{}` is placed by another node (`attach` or `target`), so it is drawn in the frame, where that node is seen; leave it out of `{group}`",
                    node.id
                ),
            });
        }
    }
    Ok(())
}

/// Nodes that go around another (`target`, and optionally a formula
/// `part`): the target is not inside a 3D view (go around the view), and
/// the part is one the target formula has.
fn check_targets(checker: &Checker) -> Result<(), ValidationError> {
    let (registry, doc, nodes) = (checker.registry, checker.doc, checker.nodes);
    for node in &doc.nodes {
        let Some(Prop::Const(Value::Text(target))) = node.props.get("target") else {
            continue;
        };
        let Some(&ti) = nodes.get(target.as_str()) else {
            continue;
        };
        let t = &doc.nodes[ti];
        if registry.get(&t.ty).is_some_and(|ty| ty.in_space()) || checker.plane_of(t).is_some() {
            return Err(ValidationError::Invalid {
                at: format!("node `{}` prop `target`", node.id),
                message: format!("`{target}` is drawn by its 3D view; go around the view instead"),
            });
        }
        if let Some(Prop::Const(Value::Text(part))) = node.props.get("part") {
            let known = checker.parts(t);
            if !known.iter().any(|p| p == part) {
                return Err(ValidationError::UnknownPart {
                    at: format!("node `{}` prop `part`", node.id),
                    node: target.clone(),
                    part: part.clone(),
                    known,
                });
            }
        }
    }
    Ok(())
}

/// A staggered clip's `lag`: a finite number, at least 0.
fn check_lag(at: &dyn Fn() -> String, lag: f64) -> Result<(), ValidationError> {
    if lag.is_finite() && lag >= 0.0 {
        Ok(())
    } else {
        Err(ValidationError::Invalid {
            at: at(),
            message: format!(
                "`lag` must be a number from 0 (together) up; 1 runs the parts one after another (found {lag})"
            ),
        })
    }
}

/// A copy count: from 0 to [`crate::scene::MAX_COPIES`].
fn check_count(at: &dyn Fn() -> String, value: &Value) -> Result<(), ValidationError> {
    match value.as_number() {
        Some(n) if (0.0..=crate::scene::MAX_COPIES as f64).contains(&n) => Ok(()),
        _ => Err(ValidationError::Invalid {
            at: at(),
            message: format!(
                "`repeat` must be a number of copies from 0 to {}",
                crate::scene::MAX_COPIES
            ),
        }),
    }
}

fn check_audio(doc: &Document) -> Result<(), ValidationError> {
    for track in &doc.audio {
        let at = || format!("audio `{}`", track.id);
        if doc.beat(track.beat.as_str()).is_none() {
            return Err(ValidationError::UnknownBeat {
                at: at(),
                id: track.beat.to_string(),
            });
        }
        if track.src.is_empty() {
            return Err(ValidationError::Invalid {
                at: at(),
                message: "audio source is empty".into(),
            });
        }
        if !track.gain.is_finite() || track.gain < 0.0 {
            return Err(ValidationError::Invalid {
                at: at(),
                message: "gain must be a finite, non-negative number".into(),
            });
        }
        if let Some(caption) = &track.caption {
            crate::captions::check(caption).map_err(|message| ValidationError::Caption {
                at: format!("audio `{}` caption", track.id),
                message,
            })?;
        }
    }
    Ok(())
}
