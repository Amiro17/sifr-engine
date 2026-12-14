//! Groups that bend their members: a `matrix` (a linear map) and a `warp`
//! (any function of x and y), applied in the group's own coordinates before
//! its move, turn and scale.
//!
//! Most members bend with the plane: their outlines are mapped point by
//! point (split into short pieces first under a warp, so straight lines
//! curve). Rigid types (dots, arrows, text) keep their shape instead: their
//! handle points are mapped and they are drawn there as themselves. Nodes
//! placed by another node (attached labels, boxes and braces along a
//! target) follow it and are not bent again.

use crate::display::{DisplayItem, Path, PathCmd};
use crate::document::Value;
use crate::draw::{DrawContext, Similarity, View};
use crate::hit::{HitRegion, Rect};
use crate::scene::{FunctionState, NodeState};

/// One step from a node's own coordinates towards the scene.
#[derive(Debug, Clone, Copy)]
enum Step<'a> {
    /// `x' = a x + b y, y' = c x + d y`.
    Matrix([f64; 4]),
    /// `p -> p + amount * (fn(p) - p)`.
    Warp(&'a FunctionState, f64),
    Similar(Similarity),
}

/// How the groups a node is in carry it to the scene when at least one of
/// them bends: their steps, innermost first.
#[derive(Debug, Clone)]
pub struct Bend<'a> {
    steps: Vec<Step<'a>>,
}

/// Mapped points farther out than this (frame px) count as failures: the
/// warp has a pole there.
const FAR: f64 = 1e6;

impl Bend<'_> {
    /// No warp: straight lines stay straight, so path control points map
    /// exactly.
    pub fn is_affine(&self) -> bool {
        self.steps.iter().all(|s| !matches!(s, Step::Warp(..)))
    }

    /// Where a point of the node's own coordinates lands in the scene;
    /// `None` where a warp fails.
    pub fn apply(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let mut p = p;
        for step in &self.steps {
            p = match *step {
                Step::Matrix([a, b, c, d]) => [a * p[0] + b * p[1], c * p[0] + d * p[1]],
                Step::Warp(f, amount) => {
                    let q = f.call_vec(&p).ok()?;
                    let q = [*q.first()?, *q.get(1)?];
                    [p[0] + amount * (q[0] - p[0]), p[1] + amount * (q[1] - p[1])]
                }
                Step::Similar(s) => s.apply(p),
            };
            if !(p[0].is_finite() && p[1].is_finite()) {
                return None;
            }
        }
        Some(p)
    }

    /// The point of the node's own coordinates drawn at scene point `q`:
    /// exact for matrices and moves, by Newton's method through a warp.
    /// `None` where it cannot be undone (a matrix that flattens the plane, a
    /// warp that does not reach `q`).
    pub fn invert(&self, q: [f64; 2]) -> Option<[f64; 2]> {
        let mut q = q;
        for step in self.steps.iter().rev() {
            q = match *step {
                Step::Matrix([a, b, c, d]) => {
                    let det = a * d - b * c;
                    if det.abs() < 1e-12 {
                        return None;
                    }
                    [(d * q[0] - b * q[1]) / det, (a * q[1] - c * q[0]) / det]
                }
                Step::Warp(f, amount) => {
                    let one = Bend {
                        steps: vec![Step::Warp(f, amount)],
                    };
                    solve(&one, q)?
                }
                Step::Similar(s) => {
                    if s.scale == 0.0 {
                        return None;
                    }
                    s.inverse().apply(q)
                }
            };
        }
        Some(q)
    }
}

/// Newton's method for `bend(p) = q`, from `p = q`, with a numerical
/// Jacobian.
fn solve(bend: &Bend<'_>, q: [f64; 2]) -> Option<[f64; 2]> {
    let mut p = q;
    let tolerance = 1e-9 * (1.0 + q[0].abs() + q[1].abs());
    for _ in 0..50 {
        let f = bend.apply(p)?;
        let r = [f[0] - q[0], f[1] - q[1]];
        if r[0].abs() + r[1].abs() < tolerance {
            return Some(p);
        }
        let h = 1e-6 * (1.0 + p[0].abs() + p[1].abs());
        let fx = bend.apply([p[0] + h, p[1]])?;
        let fy = bend.apply([p[0], p[1] + h])?;
        let (a, b) = ((fx[0] - f[0]) / h, (fy[0] - f[0]) / h);
        let (c, d) = ((fx[1] - f[1]) / h, (fy[1] - f[1]) / h);
        let det = a * d - b * c;
        if det.abs() < 1e-14 || !det.is_finite() {
            return None;
        }
        p = [
            p[0] - (d * r[0] - b * r[1]) / det,
            p[1] - (a * r[1] - c * r[0]) / det,
        ];
    }
    None
}

impl<'s> DrawContext<'s> {
    /// How `node`'s groups bend it, or `None` when none of them does or the
    /// node follows another node (an attached label, a box or a brace
    /// along a target), which places it already bent.
    pub fn bend(&self, node: &NodeState) -> Option<Bend<'s>> {
        if follows(node) {
            return None;
        }
        // A 3D view's member is drawn by the view, bent with it.
        if let Some((view, _)) = crate::space::camera_of(self, node) {
            return self.bend(view);
        }
        let mut steps = Vec::new();
        let mut bends = false;
        let mut parent = node.parent.as_ref();
        while let Some(id) = parent {
            let Some(g) = self.scene.node(id.as_str()) else {
                break;
            };
            if steps.len() > 3 * self.scene.nodes.len() {
                break; // validation rejects group cycles; stay safe anyway
            }
            // A group3d ends the 2D groups: the node stands on its plane.
            if matches!(g.prop("view"), Some(Value::Text(_))) {
                break;
            }
            let amount = g.prop("bend").and_then(Value::as_number).unwrap_or(1.0);
            if amount != 0.0 {
                if let Some([a, b, c, d]) = g.prop("matrix").and_then(|v| match v.as_vector()? {
                    [a, b, c, d] => Some([*a, *b, *c, *d]),
                    _ => None,
                }) {
                    let m = [
                        1.0 + amount * (a - 1.0),
                        amount * b,
                        amount * c,
                        1.0 + amount * (d - 1.0),
                    ];
                    if m != [1.0, 0.0, 0.0, 1.0] {
                        steps.push(Step::Matrix(m));
                        bends = true;
                    }
                }
                if let Some(f) = g.functions.get("warp") {
                    steps.push(Step::Warp(f, amount));
                    bends = true;
                }
            }
            steps.push(Step::Similar(Similarity::of_group(g)));
            parent = g.parent.as_ref();
        }
        bends.then_some(Bend { steps })
    }

    /// Where point `p` of `node`'s own coordinates is drawn in the scene:
    /// through its groups' frames, and their bends unless it follows
    /// another node. `None` where a warp fails.
    pub fn place(&self, node: &NodeState, p: [f64; 2]) -> Option<[f64; 2]> {
        let q = match self.bend(node) {
            Some(b) => b.apply(p)?,
            None => self.frame(node).apply(p),
        };
        match self.plane(node) {
            // On a plane of a 3D view: where the view draws that point.
            Some(plane) => self.place(plane.view, plane.project(q)?),
            None => Some(q),
        }
    }

    /// The point of `node`'s own coordinates drawn at scene point `q` (the
    /// inverse of [`DrawContext::place`]); `None` where a bend cannot be
    /// undone.
    pub fn unplace(&self, node: &NodeState, q: [f64; 2]) -> Option<[f64; 2]> {
        let q = match self.plane(node) {
            Some(plane) => plane.unproject(self.unplace(plane.view, q)?)?,
            None => q,
        };
        match self.bend(node) {
            Some(b) => b.invert(q),
            None => Some(self.frame(node).inverse().apply(q)),
        }
    }

    /// A rigid node moved by its groups' bend: its handle points mapped
    /// (in its own coordinates, through its axes if it has some), to be
    /// drawn as itself and then placed by its group frame. `None` when a
    /// point falls where the warp fails.
    pub(crate) fn ridden(&self, node: &NodeState, bend: &Bend<'_>) -> Option<NodeState> {
        let ty = self.registry.get(&node.ty)?;
        let axes = self.axes_of(node);
        let back = self.frame(node).inverse();
        // Its own state alone (not its copies: each copy rides on its own).
        let mut out = NodeState {
            id: node.id.clone(),
            ty: node.ty.clone(),
            visible: node.visible,
            created: node.created,
            appear: node.appear,
            props: node.props.clone(),
            functions: node.functions.clone(),
            parent: node.parent.clone(),
            alpha: node.alpha,
            copies: Vec::new(),
            parts: node.parts.clone(),
            trace: node.trace.clone(),
            solved: node.solved.clone(),
        };
        for prop in &ty.handles {
            let Some(&[x, y]) = node.prop(prop).and_then(Value::as_vector) else {
                continue;
            };
            let own = axes.map_or([x, y], |a| a.to_scene([x, y]));
            let moved = back.apply(bend.apply(own)?);
            let [x, y] = axes.map_or(moved, |a| a.from_scene(moved));
            out.props.insert(prop.clone(), Value::Vector(vec![x, y]));
        }
        Some(out)
    }
}

/// Placed by another node: attached, or a box or brace along a target.
fn follows(node: &NodeState) -> bool {
    matches!(node.prop("attach"), Some(Value::Text(_)))
        || matches!(node.prop("target"), Some(Value::Text(_)))
}

/// Map drawn items and hit regions (frame px, in the node's own
/// coordinates) through `bend` to the scene. Under a warp, paths are split
/// until the mapped pieces are straight to a quarter pixel, and break where
/// the warp fails.
pub(crate) fn bend_items(
    view: &View,
    bend: &Bend<'_>,
    items: &mut [DisplayItem],
    regions: &mut [HitRegion],
) {
    let g = |p: [f64; 2]| -> Option<[f64; 2]> {
        let q = view.to_px(bend.apply(view.from_px(p))?);
        (q[0].abs() < FAR && q[1].abs() < FAR).then_some(q)
    };
    map_all(&g, bend.is_affine(), items, regions);
}

/// Map drawn items and hit regions (frame px) through `g`, the way a plane
/// of a 3D view is seen: straight lines stay straight. `even` says they
/// also stay evenly divided (no perspective), so every control point maps
/// exactly; otherwise curves are first split into short straight pieces.
/// An item with a point that does not map (behind the camera) is left out.
pub(crate) fn map_items(
    g: &dyn Fn([f64; 2]) -> Option<[f64; 2]>,
    even: bool,
    items: &mut Vec<DisplayItem>,
    regions: &mut [HitRegion],
) {
    let whole = |path: &Path| {
        path.0.iter().all(|cmd| match cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => g(*p).is_some(),
            PathCmd::QuadTo(c, p) => g(*c).is_some() && g(*p).is_some(),
            PathCmd::CubicTo(a, b, p) => g(*a).is_some() && g(*b).is_some() && g(*p).is_some(),
            PathCmd::Close => true,
        })
    };
    items.retain(|item| match item {
        DisplayItem::Fill { path, .. }
        | DisplayItem::Stroke { path, .. }
        | DisplayItem::Image { path, .. } => whole(path),
        _ => true,
    });
    map_all(g, even, items, regions);
}

fn map_all(
    g: &dyn Fn([f64; 2]) -> Option<[f64; 2]>,
    affine: bool,
    items: &mut [DisplayItem],
    regions: &mut [HitRegion],
) {
    let map = |path: &Path| -> Path {
        if affine {
            map_exact(path, g)
        } else {
            bend_path(path, g)
        }
    };
    for item in items.iter_mut() {
        match item {
            DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. } => {
                *path = map(path);
            }
            // A bitmap keeps its quad (its corners mapped); it cannot curve.
            DisplayItem::Image { path, .. } => *path = map_exact(path, g),
            _ => {}
        }
    }
    for region in regions.iter_mut() {
        let r = region.rect;
        let (bounds, grow) = match &mut region.outline {
            Some((path, width)) => {
                *path = map(path);
                (path_bounds(path), *width)
            }
            None => {
                let mut edge = Path::default();
                edge.move_to([r.x, r.y]);
                edge.line_to([r.x + r.w, r.y]);
                edge.line_to([r.x + r.w, r.y + r.h]);
                edge.line_to([r.x, r.y + r.h]);
                edge.0.push(PathCmd::Close);
                (path_bounds(&map(&edge)), 0.0)
            }
        };
        if let Some([x0, y0, x1, y1]) = bounds {
            region.rect = Rect {
                x: x0 - grow,
                y: y0 - grow,
                w: x1 - x0 + 2.0 * grow,
                h: y1 - y0 + 2.0 * grow,
            };
        }
    }
}

/// Every point (control points too) mapped: exact for an affine map.
fn map_exact(path: &Path, g: &dyn Fn([f64; 2]) -> Option<[f64; 2]>) -> Path {
    let f = |p: [f64; 2]| g(p).unwrap_or(p);
    Path(
        path.0
            .iter()
            .map(|cmd| match *cmd {
                PathCmd::MoveTo(p) => PathCmd::MoveTo(f(p)),
                PathCmd::LineTo(p) => PathCmd::LineTo(f(p)),
                PathCmd::QuadTo(c, p) => PathCmd::QuadTo(f(c), f(p)),
                PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(f(a), f(b), f(p)),
                PathCmd::Close => PathCmd::Close,
            })
            .collect(),
    )
}

fn path_bounds(path: &Path) -> Option<[f64; 4]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for cmd in &path.0 {
        let points: &[[f64; 2]] = match cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => std::slice::from_ref(p),
            PathCmd::QuadTo(c, p) => &[*c, *p],
            PathCmd::CubicTo(a, b, p) => &[*a, *b, *p],
            PathCmd::Close => &[],
        };
        for p in points {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
    }
    lo[0].is_finite().then_some([lo[0], lo[1], hi[0], hi[1]])
}

/// Builds a bent path: segments in, mapped polylines out.
struct Bender<'g> {
    g: &'g dyn Fn([f64; 2]) -> Option<[f64; 2]>,
    out: Vec<PathCmd>,
    /// The output has an open subpath to continue.
    open: bool,
    /// The current subpath broke where the map failed.
    broken: bool,
}

/// Longest source piece (px) left unsplit, however straight it maps.
const LONGEST: f64 = 48.0;
/// How far (px) a mapped piece may bow from a straight line.
const FLATNESS: f64 = 0.25;
const DEPTH: u32 = 12;

impl Bender<'_> {
    fn point(&mut self, q: Option<[f64; 2]>) {
        match q {
            Some(q) => {
                self.out.push(if self.open {
                    PathCmd::LineTo(q)
                } else {
                    PathCmd::MoveTo(q)
                });
                self.open = true;
            }
            None => {
                self.open = false;
                self.broken = true;
            }
        }
    }

    /// The source segment `a`→`b` (whose start is already emitted).
    fn segment(
        &mut self,
        a: [f64; 2],
        fa: Option<[f64; 2]>,
        b: [f64; 2],
        fb: Option<[f64; 2]>,
        depth: u32,
    ) {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if depth < DEPTH && len > 0.5 {
            let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let fm = (self.g)(m);
            let split = len > LONGEST
                || match (fa, fb, fm) {
                    (Some(fa), Some(fb), Some(fm)) => {
                        let chord = [(fa[0] + fb[0]) / 2.0, (fa[1] + fb[1]) / 2.0];
                        (fm[0] - chord[0]).hypot(fm[1] - chord[1]) > FLATNESS
                    }
                    (None, None, None) => false,
                    // Part of it fails: find where.
                    _ => true,
                };
            if split {
                self.segment(a, fa, m, fm, depth + 1);
                self.segment(m, fm, b, fb, depth + 1);
                return;
            }
        }
        self.point(fb);
    }
}

/// `path` mapped through `g`, which may bend straight lines: segments (and
/// curves, flattened first) are split until each mapped piece is straight
/// to a quarter pixel; the path breaks where `g` fails.
fn bend_path(path: &Path, g: &dyn Fn([f64; 2]) -> Option<[f64; 2]>) -> Path {
    let mut b = Bender {
        g,
        out: Vec::new(),
        open: false,
        broken: false,
    };
    let (mut start, mut at) = ([0.0; 2], [0.0; 2]);
    let mut f_at = None;
    let mut f_start = None;
    let flat = |b: &mut Bender<'_>, at: &mut [f64; 2], f_at: &mut Option<[f64; 2]>, p: [f64; 2]| {
        let fp = g(p);
        b.segment(*at, *f_at, p, fp, 0);
        *at = p;
        *f_at = fp;
    };
    for cmd in &path.0 {
        match *cmd {
            PathCmd::MoveTo(p) => {
                b.open = false;
                b.broken = false;
                start = p;
                at = p;
                f_at = g(p);
                f_start = f_at;
                b.point(f_at);
            }
            PathCmd::LineTo(p) => flat(&mut b, &mut at, &mut f_at, p),
            PathCmd::QuadTo(c, p) => {
                let n = pieces(&[at, c, p]);
                let a = at;
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    let q = [
                        u * u * a[0] + 2.0 * u * t * c[0] + t * t * p[0],
                        u * u * a[1] + 2.0 * u * t * c[1] + t * t * p[1],
                    ];
                    flat(&mut b, &mut at, &mut f_at, if i == n { p } else { q });
                }
            }
            PathCmd::CubicTo(c1, c2, p) => {
                let n = pieces(&[at, c1, c2, p]);
                let a = at;
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let q = [
                        w0 * a[0] + w1 * c1[0] + w2 * c2[0] + w3 * p[0],
                        w0 * a[1] + w1 * c1[1] + w2 * c2[1] + w3 * p[1],
                    ];
                    flat(&mut b, &mut at, &mut f_at, if i == n { p } else { q });
                }
            }
            PathCmd::Close => {
                if at != start {
                    b.segment(at, f_at, start, f_start, 0);
                }
                at = start;
                f_at = f_start;
                if b.open && !b.broken {
                    b.out.push(PathCmd::Close);
                }
                b.open = false;
            }
        }
    }
    Path(b.out)
}

/// How many straight pieces to flatten a curve into before bending it:
/// about one per 8 px of its control polygon.
fn pieces(points: &[[f64; 2]]) -> usize {
    let length: f64 = points
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum();
    ((length / 8.0).ceil() as usize).clamp(1, 64)
}
