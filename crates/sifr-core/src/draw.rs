//! Building the display list from an evaluated scene.
//!
//! Each node type draws itself through the [`DrawFn`] in its registry
//! descriptor. The builder supplies the camera mapping, wraps nodes in
//! opacity layers and handles morphs; draw functions only emit paths (text
//! included, as glyph outlines) in frame pixels, plus optional hit regions.
//!
//! A node's `created` progress (from its create clip) is handed to its draw
//! function, which decides what "appearing" means: plots and axes draw on,
//! dots grow, formulas fade in.

use crate::display::{
    DisplayItem, DisplayList, FillRule, LineCap, LineJoin, Paint, Path, PathCmd, Transform,
};
use crate::document::{
    Appear, AppearStyle, Edge, Id, IndicateStyle, MatchRule, Origin, Value, stagger,
};
use crate::font::{Seg, font};
use crate::hit::{HitRegion, Rect};
use crate::registry::Registry;
use crate::scene::{EmphasisState, NodeState, SceneState};
use crate::shape::{self, Dash, Shape};
use crate::typeset::{self, Formula, Item, MarkShape};

/// Draws one node. Called with the node's state and a painter that tags
/// every item with the node's id.
pub type DrawFn = fn(&DrawContext<'_>, &NodeState, &mut Painter<'_>);

/// Draws a morph from one node to another at eased `progress` (0 shows
/// `from` exactly as drawn normally, 1 shows `to`). The painter is tagged
/// with `from`'s id. Node opacity is the morph function's job.
pub type MorphFn = fn(&DrawContext<'_>, &NodeState, &NodeState, f64, &mut Painter<'_>);

/// The camera mapping from scene units (y up) to frame pixels (y down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub width: u32,
    pub height: u32,
    pub center: [f64; 2],
    /// Pixels per scene unit.
    pub scale: f64,
    pub background: Paint,
}

impl View {
    /// The view of the first `camera` node in the scene, or the default
    /// camera (16 units across, centred on the origin).
    ///
    /// With the document's `aspect` set, the camera's `width` counts units
    /// across the frame's longer side (so a 9:16 frame shows 9 by 16), and
    /// a frame of another shape shows that region whole, with more around
    /// it rather than less. Without it, `width` is always across the
    /// frame, as it always was.
    pub fn of(scene: &SceneState, width: u32, height: u32) -> View {
        let camera = scene.nodes.iter().find(|n| n.ty == "camera");
        let get = |name: &str| camera.and_then(|c| c.props.get(name));
        let center = get("center").and_then(vec2).unwrap_or([0.0, 0.0]);
        let units = get("width")
            .and_then(Value::as_number)
            .filter(|w| *w > 0.0)
            .unwrap_or(16.0);
        let background = get("background")
            .and_then(text)
            .and_then(Paint::parse)
            .unwrap_or(Paint {
                rgba: [0.08, 0.086, 0.1, 1.0],
            });
        let scale = match scene.aspect {
            None => f64::from(width.max(1)) / units,
            Some([aw, ah]) => {
                let (aw, ah) = (f64::from(aw.max(1)), f64::from(ah.max(1)));
                let (rw, rh) = if aw >= ah {
                    (units, units * ah / aw)
                } else {
                    (units * aw / ah, units)
                };
                (f64::from(width.max(1)) / rw).min(f64::from(height.max(1)) / rh)
            }
        };
        View {
            width,
            height,
            center,
            scale,
            background,
        }
    }

    /// Scene point to frame pixel.
    pub fn to_px(&self, p: [f64; 2]) -> [f64; 2] {
        [
            (p[0] - self.center[0]) * self.scale + f64::from(self.width) / 2.0,
            f64::from(self.height) / 2.0 - (p[1] - self.center[1]) * self.scale,
        ]
    }

    /// Frame pixel to scene point (the inverse of [`View::to_px`]).
    pub fn from_px(&self, p: [f64; 2]) -> [f64; 2] {
        [
            (p[0] - f64::from(self.width) / 2.0) / self.scale + self.center[0],
            (f64::from(self.height) / 2.0 - p[1]) / self.scale + self.center[1],
        ]
    }

    /// A length in scene units, in pixels.
    pub fn px(&self, units: f64) -> f64 {
        units * self.scale
    }
}

/// What a draw function can see.
pub struct DrawContext<'s> {
    pub scene: &'s SceneState,
    pub view: View,
    pub registry: &'s Registry,
}

impl DrawContext<'_> {
    pub fn node(&self, id: &str) -> Option<&NodeState> {
        self.scene.node(id)
    }

    /// Where a node sits, in scene units: its `pos` (through its axes, if
    /// any), or, when it is attached to another node, that node's anchor
    /// plus `offset`.
    pub fn position(&self, node: &NodeState) -> Option<[f64; 2]> {
        self.position_at(node, 0)
    }

    fn position_at(&self, node: &NodeState, depth: u32) -> Option<[f64; 2]> {
        if let Some(target) = node.prop("attach").and_then(text) {
            if depth > 16 {
                return None; // validation rejects attach cycles; stay safe anyway
            }
            // The anchor and offset are in the scene; the result is mapped
            // back into this node's own frame (its groups').
            let target = self.node(target)?;
            let anchor = self.place(target, self.anchor_at(target, depth + 1)?)?;
            let [dx, dy] = node.prop("offset").and_then(vec2).unwrap_or([0.0, 0.0]);
            let p = [anchor[0] + dx, anchor[1] + dy];
            let frame = self.frame(node);
            return Some(if frame.is_identity() {
                p
            } else {
                frame.inverse().apply(p)
            });
        }
        if let Some((_, camera)) = crate::space::camera_of(self, node) {
            let pos = node.prop("pos").and_then(vec3)?;
            let pos = crate::space::frame_of(self, node).apply(pos);
            return camera.project(pos).map(|(p, _)| p);
        }
        let pos = node.prop("pos").and_then(vec2)?;
        Some(match self.axes_of(node) {
            Some(axes) => axes.to_scene(pos),
            None => pos,
        })
    }

    /// The frame a node's coordinates are in: the moves, turns and scales of
    /// the groups it is in, mapping its own coordinates to the scene. The
    /// identity for a node in no group.
    pub fn frame(&self, node: &NodeState) -> Similarity {
        // A 3D view's member is drawn by the view, in the view's frame.
        if let Some((view, _)) = crate::space::camera_of(self, node) {
            return self.frame(view);
        }
        let mut chain = Vec::new();
        let mut parent = node.parent.as_ref();
        while let Some(id) = parent {
            let Some(g) = self.node(id.as_str()) else {
                break;
            };
            if chain.len() > self.scene.nodes.len() {
                break; // validation rejects group cycles; stay safe anyway
            }
            // A group3d ends the 2D groups: the node stands on its plane
            // (see `DrawContext::plane`).
            if g.prop("view").and_then(text).is_some() {
                break;
            }
            chain.push(Similarity::of_group(g));
            parent = g.parent.as_ref();
        }
        chain
            .iter()
            .rev()
            .fold(Similarity::IDENTITY, |outer, inner| outer.then(inner))
    }

    /// The plane of a 3D view a 2D node stands on (it is in a group3d, or
    /// in groups inside one): the view draws it there.
    pub fn plane(&self, node: &NodeState) -> Option<crate::space::Plane3<'_>> {
        crate::space::plane_of(self, node)
    }

    /// The point other nodes attach to: a node's position, or the middle of
    /// a line-like node's `from` and `to` (of its arc, when it is bowed).
    pub fn anchor(&self, node: &NodeState) -> Option<[f64; 2]> {
        self.anchor_at(node, 0)
    }

    fn anchor_at(&self, node: &NodeState, depth: u32) -> Option<[f64; 2]> {
        if let Some(p) = self.position_at(node, depth) {
            return Some(p);
        }
        // A brace along another node: the middle of where it runs.
        if let Some((a, b)) = crate::figures::sided_ends(self, node) {
            return Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
        }
        if let Some((_, camera)) = crate::space::camera_of(self, node) {
            let a = node.prop("from").and_then(vec3)?;
            let b = node.prop("to").and_then(vec3)?;
            let mid = [
                (a[0] + b[0]) / 2.0,
                (a[1] + b[1]) / 2.0,
                (a[2] + b[2]) / 2.0,
            ];
            let mid = crate::space::frame_of(self, node).apply(mid);
            return camera.project(mid).map(|(p, _)| p);
        }
        let map = |p: [f64; 2]| match self.axes_of(node) {
            Some(axes) => axes.to_scene(p),
            None => p,
        };
        let a = map(node.prop("from").and_then(vec2)?);
        let b = map(node.prop("to").and_then(vec2)?);
        let arc = node.prop("arc").and_then(|v| v.as_number()).unwrap_or(0.0);
        Some(crate::figures::arc_middle(a, b, arc))
    }

    /// The coordinate system of the axes `node` refers to in its `axes` prop.
    pub fn axes_of(&self, node: &NodeState) -> Option<AxesMap> {
        let id = node.prop("axes").and_then(text)?;
        AxesMap::of(self.node(id)?)
    }
}

/// Maps an axes node's coordinates to scene units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxesMap {
    pub pos: [f64; 2],
    pub size: [f64; 2],
    pub x: [f64; 2],
    pub y: [f64; 2],
    /// Whether x and y are on log scales (base 10; their ranges positive).
    pub log: [bool; 2],
}

impl AxesMap {
    /// The coordinates of an axes node, or of a number line (a node with
    /// `length` and `range`): x along the line, y upwards in the same unit.
    pub fn of(axes: &NodeState) -> Option<AxesMap> {
        let get = |name| axes.prop(name).and_then(vec2);
        if let (Some(range), Some(length)) =
            (get("range"), axes.prop("length").and_then(Value::as_number))
        {
            let half = (range[1] - range[0]) / 2.0;
            return Some(AxesMap {
                pos: get("pos")?,
                size: [length, length],
                x: range,
                y: [-half, half],
                log: [false; 2],
            });
        }
        let (x, y) = (get("xRange")?, get("yRange")?);
        // A log scale needs a positive range; otherwise it stays linear.
        let log = |name, [lo, hi]: [f64; 2]| {
            matches!(axes.prop(name), Some(Value::Text(s)) if s == "log") && lo > 0.0 && hi > 0.0
        };
        Some(AxesMap {
            pos: get("pos")?,
            size: get("size")?,
            log: [log("xScale", x), log("yScale", y)],
            x,
            y,
        })
    }

    /// Scene point to axes coordinates (the inverse of [`AxesMap::to_scene`]).
    pub fn from_scene(&self, p: [f64; 2]) -> [f64; 2] {
        let along = |s: f64, [lo, hi]: [f64; 2], center: f64, size: f64, log: bool| {
            let (lo, hi) = if log {
                (lo.log10(), hi.log10())
            } else {
                (lo, hi)
            };
            let v = if size == 0.0 {
                lo
            } else {
                lo + ((s - center) / size + 0.5) * (hi - lo)
            };
            if log { 10f64.powf(v) } else { v }
        };
        [
            along(p[0], self.x, self.pos[0], self.size[0], self.log[0]),
            along(p[1], self.y, self.pos[1], self.size[1], self.log[1]),
        ]
    }

    /// Axes coordinates to a scene point; a value on a log axis that is not
    /// positive has no place (not finite).
    pub fn to_scene(&self, p: [f64; 2]) -> [f64; 2] {
        let along = |v: f64, [lo, hi]: [f64; 2], center: f64, size: f64, log: bool| {
            let (v, lo, hi) = if log {
                (v.log10(), lo.log10(), hi.log10())
            } else {
                (v, lo, hi)
            };
            let span = hi - lo;
            if span == 0.0 {
                center
            } else {
                center + ((v - lo) / span - 0.5) * size
            }
        };
        [
            along(p[0], self.x, self.pos[0], self.size[0], self.log[0]),
            along(p[1], self.y, self.pos[1], self.size[1], self.log[1]),
        ]
    }

    /// The marks along one axis (0: x, 1: y): major ticks (multiples of
    /// `step`, or powers of ten on a log axis) and minor ones (2 to 9
    /// times each power of ten, on a log axis).
    pub fn marks(&self, axis: usize, step: f64) -> (Vec<f64>, Vec<f64>) {
        let [a, b] = if axis == 0 { self.x } else { self.y };
        let (lo, hi) = (a.min(b), a.max(b));
        if !self.log[axis] {
            return (ticks(lo, hi, step), Vec::new());
        }
        let (mut major, mut minor) = (Vec::new(), Vec::new());
        let (e0, e1) = (lo.log10().floor() as i32, hi.log10().ceil() as i32);
        for e in e0.max(-300)..=e1.min(300) {
            let base = 10f64.powi(e);
            if base >= lo * (1.0 - 1e-12) && base <= hi * (1.0 + 1e-12) {
                major.push(base);
            }
            for k in 2..10 {
                let v = base * f64::from(k);
                if v > lo && v < hi {
                    minor.push(v);
                }
            }
        }
        (major, minor)
    }
}

/// A tick label: the number, or on a log axis a power of ten (as a
/// number from 0.01 to 1000, else as 10 to the power).
fn tick_label(v: f64, log: bool) -> Formula {
    if log {
        let e = v.log10().round() as i32;
        if !(-2..=3).contains(&e) {
            return typeset::typeset(&format!("10^{{{e}}}"))
                .unwrap_or_else(|_| typeset::plain(&label(v)));
        }
    }
    typeset::plain(&label(v))
}

/// Collects one node's display items and hit regions.
/// The node a display item belongs to (`None` for a `PopLayer`).
fn item_node(item: &DisplayItem) -> Option<&Id> {
    match item {
        DisplayItem::Fill { node, .. }
        | DisplayItem::Stroke { node, .. }
        | DisplayItem::Image { node, .. }
        | DisplayItem::PushLayer { node, .. } => Some(node),
        DisplayItem::PopLayer => None,
    }
}

pub struct Painter<'a> {
    node: Id,
    items: &'a mut Vec<DisplayItem>,
    regions: &'a mut Vec<HitRegion>,
    /// The display items each named formula part became, as they are
    /// drawn (see [`ItemPart`]).
    parts: Vec<ItemPart>,
}

/// The display items a named part of a formula (`\part{name}{...}`)
/// became: indices into the display list being built.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemPart {
    pub node: Id,
    pub part: String,
    pub items: std::ops::Range<usize>,
}

impl<'a> Painter<'a> {
    /// Add items and hit regions drawn elsewhere (a 2D node on a plane of
    /// a 3D view), as they are.
    pub(crate) fn append(&mut self, items: Vec<DisplayItem>, regions: Vec<HitRegion>) {
        self.items.extend(items);
        self.regions.extend(regions);
    }

    pub fn fill(&mut self, path: Path, paint: Paint) {
        self.fill_with(path, paint, FillRule::Nonzero);
    }

    /// A bitmap onto the quad `path` (see [`DisplayItem::Image`]).
    pub fn image(&mut self, src: &str, path: Path, size: [f64; 2], opacity: f64) {
        if opacity > 0.0 {
            self.items.push(DisplayItem::Image {
                node: self.node.clone(),
                src: src.to_owned(),
                path,
                size,
                opacity,
            });
        }
    }

    /// Everything drawn before this painter's node (the display list so
    /// far, up to its own first item).
    pub(crate) fn drawn_before(&self) -> &[DisplayItem] {
        let own = self
            .items
            .iter()
            .position(|i| item_node(i) == Some(&self.node))
            .unwrap_or(self.items.len());
        &self.items[..own]
    }

    /// An item as it is (a magnifier's copies of layers).
    pub(crate) fn push_item(&mut self, item: DisplayItem) {
        self.items.push(item);
    }

    /// A fill under another rule (an SVG file's `evenodd`).
    pub fn fill_with(&mut self, path: Path, paint: Paint, rule: FillRule) {
        if !path.is_empty() && paint.alpha() > 0.0 {
            self.items.push(DisplayItem::Fill {
                node: self.node.clone(),
                path,
                paint,
                rule,
            });
        }
    }

    pub fn stroke(&mut self, path: Path, paint: Paint, width: f64) {
        self.stroke_with(path, paint, width, LineCap::Round, LineJoin::Round);
    }

    pub fn stroke_with(
        &mut self,
        path: Path,
        paint: Paint,
        width: f64,
        cap: LineCap,
        join: LineJoin,
    ) {
        if !path.is_empty() && paint.alpha() > 0.0 && width > 0.0 {
            self.items.push(DisplayItem::Stroke {
                node: self.node.clone(),
                path,
                paint,
                width,
                cap,
                join,
            });
        }
    }

    /// A painter tagging items with `node`, for calling draw and morph
    /// functions directly (tests, tools).
    pub fn new(
        node: Id,
        items: &'a mut Vec<DisplayItem>,
        regions: &'a mut Vec<HitRegion>,
    ) -> Painter<'a> {
        Painter {
            node,
            items,
            regions,
            parts: Vec::new(),
        }
    }

    /// One formula item being written: its outline draws on over the first
    /// 60% of `w`, its fill fades in from 45% as the outline fades out.
    fn write_item(&mut self, item: &Item, origin: [f64; 2], em: f64, paint: Paint, w: f64) {
        let (path, filled, color, width) = match *item {
            Item::Glyph {
                glyph,
                x,
                y,
                scale,
                color,
                ..
            } => (
                glyph_path(glyph, [origin[0] + x * em, origin[1] - y * em], em * scale),
                true,
                color,
                0.03 * em * scale,
            ),
            Item::Rule { x, y, w, h, color } => (
                Path::rect(origin[0] + x * em, origin[1] - (y + h) * em, w * em, h * em),
                true,
                color,
                0.03 * em,
            ),
            Item::Mark {
                shape,
                x,
                y,
                w,
                h,
                thickness,
                color,
            } => (
                mark_path(
                    shape,
                    [origin[0] + x * em, origin[1] - (y + h) * em, w * em, h * em],
                ),
                false,
                color,
                thickness * em,
            ),
        };
        let paint = tint(paint, color);
        let outline = Shape {
            paths: shape::from_path(&path),
            style: shape::Style::default(),
        };
        if !filled {
            self.stroke(shape::to_path(&outline.partial(w)), paint, width);
            return;
        }
        let fill = ((w - 0.45) / 0.55).clamp(0.0, 1.0);
        if fill > 0.0 {
            self.fill(path, paint.fade(fill));
        }
        if fill < 1.0 {
            let drawn = outline.partial((w / 0.6).min(1.0));
            self.stroke(
                shape::to_path(&drawn),
                paint.fade(1.0 - fill),
                width.max(0.75),
            );
        }
    }

    /// A painter for the same items under another node's id (a 3D view
    /// draws its members' primitives under their own ids, so picking and
    /// checks name them).
    pub fn for_node(&mut self, node: Id) -> Painter<'_> {
        Painter {
            node,
            items: &mut *self.items,
            regions: &mut *self.regions,
            parts: Vec::new(),
        }
    }

    /// Draw a shape (fill, then stroke).
    pub fn shape(&mut self, shape: &Shape) {
        self.items.extend(shape.items(&self.node));
    }

    /// Register a rectangle (frame px) that picks this node, for shapes
    /// such as formulas whose gaps should still be clickable.
    pub fn region(&mut self, rect: Rect) {
        self.regions.push(HitRegion {
            node: self.node.clone(),
            rect,
            outline: None,
        });
    }

    /// Clickable along `path` as if stroked `width` wide (a dashed line's
    /// gaps), though nothing is drawn there.
    pub fn region_outline(&mut self, path: Path, width: f64) {
        let Some(r) = Rect::of_points(crate::hit::path_points(&path)) else {
            return;
        };
        let pad = width / 2.0;
        self.regions.push(HitRegion {
            node: self.node.clone(),
            rect: Rect {
                x: r.x - pad,
                y: r.y - pad,
                w: r.w + 2.0 * pad,
                h: r.h + 2.0 * pad,
            },
            outline: Some((path, width)),
        });
    }

    /// Draw a laid-out formula with its origin (left end of the baseline)
    /// at `origin` (frame px), one em being `em` px.
    /// Coloured parts (`\textcolor`) keep their colour, with `paint`'s
    /// alpha.
    pub fn formula(&mut self, formula: &Formula, origin: [f64; 2], em: f64, paint: Paint) {
        self.formula_with(formula, origin, em, paint, None);
    }

    /// [`Painter::formula`] with a [`Looks`] per item: faded by its alpha
    /// (0 leaves it out), and written on by its write progress.
    pub fn formula_with(
        &mut self,
        formula: &Formula,
        origin: [f64; 2],
        em: f64,
        paint: Paint,
        looks: Option<&Looks>,
    ) {
        // Where each formula item's display item goes, for the part table.
        let mut at = Vec::with_capacity(formula.items.len() + 1);
        for (i, item) in formula.items.iter().enumerate() {
            at.push(self.items.len());
            let f = looks.map_or(1.0, |l| l.alpha.get(i).copied().unwrap_or(1.0));
            if f <= 0.0 {
                continue;
            }
            let paint = if f < 1.0 { paint.fade(f) } else { paint };
            let w = looks.map_or(1.0, |l| l.write.get(i).copied().unwrap_or(1.0));
            if w < 1.0 {
                if w > 0.0 {
                    self.write_item(item, origin, em, paint, w);
                }
                continue;
            }
            match *item {
                Item::Glyph {
                    glyph,
                    x,
                    y,
                    scale,
                    color,
                    ..
                } => self.fill(
                    glyph_path(glyph, [origin[0] + x * em, origin[1] - y * em], em * scale),
                    tint(paint, color),
                ),
                Item::Rule { x, y, w, h, color } => self.fill(
                    Path::rect(origin[0] + x * em, origin[1] - (y + h) * em, w * em, h * em),
                    tint(paint, color),
                ),
                Item::Mark {
                    shape,
                    x,
                    y,
                    w,
                    h,
                    thickness,
                    color,
                } => {
                    let rect = [origin[0] + x * em, origin[1] - (y + h) * em, w * em, h * em];
                    self.stroke(mark_path(shape, rect), tint(paint, color), thickness * em);
                }
            }
        }
        at.push(self.items.len());
        for part in &formula.parts {
            self.parts.push(ItemPart {
                node: self.node.clone(),
                part: part.name.clone(),
                items: at[part.items.start]..at[part.items.end],
            });
        }
    }
}

/// The outline of a formula mark in its box `[left, top, width, height]`
/// (frame px).
pub fn mark_path(shape: MarkShape, rect: [f64; 4]) -> Path {
    let [x, y, w, h] = rect;
    match shape {
        MarkShape::Frame => {
            let mut p = Path::default();
            p.0.push(PathCmd::MoveTo([x, y]));
            p.0.push(PathCmd::LineTo([x + w, y]));
            p.0.push(PathCmd::LineTo([x + w, y + h]));
            p.0.push(PathCmd::LineTo([x, y + h]));
            p.0.push(PathCmd::Close);
            p
        }
        MarkShape::Slash | MarkShape::Line => Path::polyline(&[[x, y + h], [x + w, y]]),
        MarkShape::Ellipse => shape::to_path(&[shape::SubPath::ellipse(
            [x + w / 2.0, y + h / 2.0],
            [w.abs() / 2.0, h.abs() / 2.0],
        )]),
        MarkShape::Backslash => Path::polyline(&[[x, y], [x + w, y + h]]),
        MarkShape::BraceUnder | MarkShape::BraceOver => {
            // Ends on the edge next to the body, the tip in the middle of
            // the far edge (pixels: y grows downwards).
            let (edge, dir) = if shape == MarkShape::BraceUnder {
                (y, 1.0)
            } else {
                (y + h, -1.0)
            };
            let d = h.min(w / 4.0);
            let mid = w / 2.0;
            let at = |u: f64, v: f64| [x + u, edge + dir * v];
            let flat = h * 0.5;
            let third = (mid - 2.0 * d) / 3.0;
            let mut p = Path::default();
            p.0.push(PathCmd::MoveTo(at(0.0, 0.0)));
            p.0.push(PathCmd::CubicTo(
                at(0.0, flat),
                at(d * 0.2, flat),
                at(d, flat),
            ));
            p.0.push(PathCmd::CubicTo(
                at(d + third, flat),
                at(mid - d - third, flat),
                at(mid - d, flat),
            ));
            p.0.push(PathCmd::CubicTo(
                at(mid - d * 0.3, flat),
                at(mid, h * 0.6),
                at(mid, h),
            ));
            p.0.push(PathCmd::CubicTo(
                at(mid, h * 0.6),
                at(mid + d * 0.3, flat),
                at(mid + d, flat),
            ));
            p.0.push(PathCmd::CubicTo(
                at(mid + d + third, flat),
                at(w - d - third, flat),
                at(w - d, flat),
            ));
            p.0.push(PathCmd::CubicTo(
                at(w - d * 0.2, flat),
                at(w, flat),
                at(w, 0.0),
            ));
            p
        }
    }
}

/// `color` (a formula part's own colour) if set, with `base`'s alpha
/// applied; else `base`.
fn tint(base: Paint, color: Option<Paint>) -> Paint {
    match color {
        Some(c) => Paint {
            rgba: [c.rgba[0], c.rgba[1], c.rgba[2], c.rgba[3] * base.rgba[3]],
        },
        None => base,
    }
}

/// A glyph's outline with its origin at `origin` (frame px), `size` px per em.
pub fn glyph_path(glyph: crate::font::Glyph, origin: [f64; 2], size: f64) -> Path {
    let [ox, oy] = origin;
    let p = |x: f64, y: f64| [ox + x * size, oy - y * size];
    Path(
        crate::font::outline_of(glyph)
            .iter()
            .map(|seg| match *seg {
                Seg::Move(x, y) => PathCmd::MoveTo(p(x, y)),
                Seg::Line(x, y) => PathCmd::LineTo(p(x, y)),
                Seg::Quad(x1, y1, x, y) => PathCmd::QuadTo(p(x1, y1), p(x, y)),
                Seg::Cubic(x1, y1, x2, y2, x, y) => PathCmd::CubicTo(p(x1, y1), p(x2, y2), p(x, y)),
                Seg::Close => PathCmd::Close,
            })
            .collect(),
    )
}

fn vec2(v: &Value) -> Option<[f64; 2]> {
    match v.as_vector()? {
        [x, y] => Some([*x, *y]),
        _ => None,
    }
}

fn vec3(v: &Value) -> Option<[f64; 3]> {
    match v.as_vector()? {
        [x, y, z] => Some([*x, *y, *z]),
        _ => None,
    }
}

fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Text(s) => Some(s),
        _ => None,
    }
}

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .unwrap_or(fallback)
}

fn color(node: &NodeState, name: &str) -> Paint {
    node.prop(name)
        .and_then(text)
        .and_then(Paint::parse)
        .unwrap_or(Paint::WHITE)
}

/// A display list plus the hit regions registered while drawing it. Hit
/// regions are for picking only; renderers never see them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    pub list: DisplayList,
    pub regions: Vec<HitRegion>,
}

/// Build the display list for a scene at a frame size in pixels.
pub fn build(registry: &Registry, scene: &SceneState, width: u32, height: u32) -> DisplayList {
    build_drawing(registry, scene, width, height).list
}

/// Build the display list and the hit regions.
pub fn build_drawing(registry: &Registry, scene: &SceneState, width: u32, height: u32) -> Drawing {
    let view = View::of(scene, width, height);
    let ctx = DrawContext {
        scene,
        view,
        registry,
    };
    // The background belongs to the camera node, or to no node at all
    // (empty id) when the default camera is in use.
    let camera = scene.nodes.iter().find(|n| n.ty == "camera");
    let mut items = vec![DisplayItem::Fill {
        node: camera.map(|c| c.id.clone()).unwrap_or_else(|| Id::from("")),
        path: Path::rect(0.0, 0.0, f64::from(width), f64::from(height)),
        paint: view.background,
        rule: FillRule::Nonzero,
    }];

    let mut regions = Vec::new();
    // Boxes, circles, flashes and spotlights go around everything their
    // clip emphasises (a group's members, a node's copies) as one, so they
    // are drawn after every node: per clip, the first target's id and the
    // union of the targets' bounds in frame px.
    let mut around: Vec<(&EmphasisState, Id, [f64; 4])> = Vec::new();

    // Nodes on a plane of a 3D view are drawn by that view.
    draw_nodes(
        registry,
        &ctx,
        &|n: &NodeState| ctx.plane(n).is_none(),
        &mut items,
        &mut regions,
        &mut around,
    );
    for (e, id, bounds) in around {
        let mut no_regions = Vec::new();
        if e.style == IndicateStyle::Spotlight {
            // The veil belongs to no node (an empty id), so it is not picked
            // and layout checks pass over it.
            spotlight(
                &ctx,
                e,
                bounds,
                &mut Painter::new(Id::from(""), &mut items, &mut no_regions),
            );
        } else {
            decorate(
                &ctx,
                e,
                bounds,
                &Shape::default(),
                &mut Painter::new(id, &mut items, &mut no_regions),
            );
        }
    }
    Drawing {
        list: DisplayList {
            width,
            height,
            items,
        },
        regions,
    }
}

/// Draw the nodes `which` picks, in document order: each with its copies,
/// appearing, transformed, pulsed and placed by its groups, and the morphs
/// that start from it. `around` collects what boxes, circles, flashes and
/// spotlights go around, for the caller to draw last.
fn draw_nodes<'s>(
    registry: &Registry,
    ctx: &DrawContext<'s>,
    which: &dyn Fn(&NodeState) -> bool,
    items_out: &mut Vec<DisplayItem>,
    regions_out: &mut Vec<HitRegion>,
    around_out: &mut Vec<(&'s EmphasisState, Id, [f64; 4])>,
) {
    let (scene, view) = (ctx.scene, ctx.view);
    let mut items = std::mem::take(items_out);
    let mut regions = std::mem::take(regions_out);
    let mut around = std::mem::take(around_out);
    for node in scene.nodes.iter().filter(|n| which(n)) {
        let frame = ctx.frame(node);
        let bend = ctx.bend(node);
        let rigid = registry.get(&node.ty).is_some_and(|t| t.rigid);
        // The node, then its copies if it is repeated.
        let parts = std::iter::once(node).chain(&node.copies).enumerate();
        for (k, part) in parts.filter(|(_, part)| part.visible) {
            // On the first frame of its create (or after its exit) a node has
            // nothing to show, whatever its style.
            if part.created <= 0.0 {
                continue;
            }
            let (i0, r0) = (items.len(), regions.len());
            // Faded or grown in, a node is drawn whole and then faded or
            // scaled.
            let whole;
            let state = if part.created < 1.0
                && matches!(part.appear.style, AppearStyle::Fade | AppearStyle::Grow)
            {
                whole = NodeState {
                    created: 1.0,
                    ..part.clone()
                };
                &whole
            } else {
                part
            };
            // A rigid node rides its groups' bend: drawn as itself where its
            // points map.
            let ridden;
            let state = match (&bend, rigid) {
                (Some(b), true) => match ctx.ridden(state, b) {
                    Some(s) => {
                        ridden = s;
                        &ridden
                    }
                    None => continue,
                },
                _ => state,
            };
            let named = draw_node(registry, ctx, state, part.alpha, &mut items, &mut regions);
            if part.created < 1.0 {
                appear(
                    ctx,
                    &part.appear,
                    part.created,
                    &mut items[i0..],
                    &mut regions[r0..],
                );
            }
            // Parts grown or slid in on their own.
            for p in &part.parts {
                let moving = p.appear.style == AppearStyle::Grow || p.appear.shift.is_some();
                if p.shown > 0.0
                    && p.shown < 1.0
                    && moving
                    && let Some(n) = named.iter().find(|n| n.part == p.part)
                {
                    // A part's fade is in its looks; here it only grows and slides.
                    let look = Appear {
                        style: if p.appear.style == AppearStyle::Grow {
                            AppearStyle::Grow
                        } else {
                            AppearStyle::Auto
                        },
                        shift: p.appear.shift,
                        origin: p.appear.origin,
                    };
                    appear(ctx, &look, p.shown, &mut items[n.items.clone()], &mut []);
                }
            }
            if let Some(t) = node_transform(ctx, state) {
                t.apply(&mut items[i0..], &mut regions[r0..]);
            }
            let drawn = items.len();
            pulse_drawn(ctx, node, k, &named, &mut items, i0, &mut regions[r0..]);
            let mut later = Vec::new();
            for e in scene.emphasis.iter().filter(|e| {
                e.node == node.id && e.copy as usize == k && e.style != IndicateStyle::Pulse
            }) {
                // The whole node, or one part of its formula.
                let range = match &e.part {
                    None => i0..drawn,
                    Some(p) => match named.iter().find(|n| &n.part == p) {
                        Some(n) => n.items.clone(),
                        None => continue,
                    },
                };
                // A trace runs along each target's own outline, in place.
                if e.style == IndicateStyle::Trace {
                    if let Some(bounds) = items_bounds(&items[range.clone()]) {
                        let outline = outline_of(&items[range]);
                        let mut no_regions = Vec::new();
                        let mut painter =
                            Painter::new(node.id.clone(), &mut items, &mut no_regions);
                        decorate(ctx, e, bounds, &outline, &mut painter);
                    }
                } else {
                    later.push((e, range));
                }
            }
            place_items(
                &view,
                &frame,
                bend.as_ref().filter(|_| !rigid),
                &mut items[i0..],
                &mut regions[r0..],
            );
            // Members of a 3D view drawn by this node: boxes, circles,
            // flashes and spotlights go around what was drawn for them
            // (their pulse is the view's own, in 3D).
            for e in scene.emphasis.iter().filter(|e| {
                e.node != node.id && !matches!(e.style, IndicateStyle::Pulse | IndicateStyle::Trace)
            }) {
                let theirs: Vec<DisplayItem> = items[i0..]
                    .iter()
                    .filter(|i| {
                        matches!(i, DisplayItem::Fill { node: n, .. } | DisplayItem::Stroke { node: n, .. } if *n == e.node)
                    })
                    .cloned()
                    .collect();
                if theirs.is_empty() {
                    continue;
                }
                let Some(b) = items_bounds(&theirs) else {
                    continue;
                };
                match around.iter_mut().find(|(a, _, _)| a.clip == e.clip) {
                    Some((_, _, u)) => {
                        *u = [
                            u[0].min(b[0]),
                            u[1].min(b[1]),
                            u[2].max(b[2]),
                            u[3].max(b[3]),
                        ];
                    }
                    None => around.push((e, e.node.clone(), b)),
                }
            }
            // Where the node ended up, now its group frame is applied.
            for (e, range) in later {
                let Some(b) = items_bounds(&items[range]) else {
                    continue;
                };
                match around.iter_mut().find(|(a, _, _)| a.clip == e.clip) {
                    Some((_, _, u)) => {
                        *u = [
                            u[0].min(b[0]),
                            u[1].min(b[1]),
                            u[2].max(b[2]),
                            u[3].max(b[3]),
                        ];
                    }
                    None => around.push((e, node.id.clone(), b)),
                }
            }
        }
        // A morph is drawn where its `from` node sits in the drawing order:
        // by the type's morph function for match rule `auto`, otherwise as
        // a crossfade.
        for morph in scene.morphs.iter().filter(|m| m.from == node.id) {
            let Some(to) = scene.node(morph.to.as_str()) else {
                continue;
            };
            let morph_fn = registry.get(&node.ty).and_then(|t| t.morph);
            let (i0, r0) = (items.len(), regions.len());
            // Between bent nodes a morph crossfades: each end is drawn as
            // its bend places it.
            let bent = ctx.bend(node).is_some() || ctx.bend(to).is_some();
            match (morph_fn, morph.match_rule) {
                (Some(f), MatchRule::Auto) if !bent => {
                    f(
                        ctx,
                        node,
                        to,
                        morph.progress,
                        &mut Painter::new(node.id.clone(), &mut items, &mut regions),
                    );
                    // Each end's rotate/scale and group frame, blended, so the
                    // morph starts and ends exactly as the two nodes are drawn.
                    if let Some(t) = morph_transform(ctx, node, to, morph.progress) {
                        t.apply(&mut items[i0..], &mut regions[r0..]);
                    }
                    let blended = frame.lerp(&ctx.frame(to), morph.progress);
                    apply_frame(&view, &blended, &mut items[i0..], &mut regions[r0..]);
                    // Group opacity, blended, as one layer.
                    let alpha = lerp(node.alpha, to.alpha, morph.progress).clamp(0.0, 1.0);
                    if alpha < 1.0 && items.len() > i0 {
                        items.insert(
                            i0,
                            DisplayItem::PushLayer {
                                node: node.id.clone(),
                                opacity: alpha,
                                transform: Transform::IDENTITY,
                            },
                        );
                        items.push(DisplayItem::PopLayer);
                    }
                }
                _ => {
                    // A crossfade: each node (with its copies) as itself, with
                    // its own transform and frame.
                    for (n, weight) in [(node, 1.0 - morph.progress), (to, morph.progress)] {
                        let frame = ctx.frame(n);
                        let bend = ctx.bend(n);
                        let rigid = registry.get(&n.ty).is_some_and(|t| t.rigid);
                        for part in std::iter::once(n).chain(&n.copies) {
                            let ridden;
                            let part = match (&bend, rigid) {
                                (Some(b), true) => match ctx.ridden(part, b) {
                                    Some(s) => {
                                        ridden = s;
                                        &ridden
                                    }
                                    None => continue,
                                },
                                _ => part,
                            };
                            let (i1, r1) = (items.len(), regions.len());
                            draw_node(
                                registry,
                                ctx,
                                part,
                                weight * part.alpha,
                                &mut items,
                                &mut regions,
                            );
                            if let Some(t) = node_transform(ctx, part) {
                                t.apply(&mut items[i1..], &mut regions[r1..]);
                            }
                            place_items(
                                &view,
                                &frame,
                                bend.as_ref().filter(|_| !rigid),
                                &mut items[i1..],
                                &mut regions[r1..],
                            );
                        }
                    }
                }
            }
        }
    }
    *items_out = items;
    *regions_out = regions;
    *around_out = around;
}

/// A 2D node standing on a plane of a 3D view, as that view draws it.
pub(crate) struct Flat {
    pub id: Id,
    /// The middle of what it draws, in the view's 3D space: where the view
    /// sorts it by depth.
    pub at: crate::space::V3,
    /// What it draws, mapped onto the plane as the camera sees it: one
    /// piece for the view's sort. Empty for a node made of lines alone.
    pub items: Vec<DisplayItem>,
    pub regions: Vec<HitRegion>,
    /// A node made of lines alone (a grid, a plot, an outline) as short
    /// pieces in the view's 3D space, each (from, to, paint, width in scene
    /// units): the view sorts and hides them like any of its lines.
    pub lines: Vec<(crate::space::V3, crate::space::V3, Paint, f64)>,
}

/// The longest piece of a line on a plane, in scene units: short enough
/// to be sorted by its middle among a view's other pieces.
const PLANE_PIECE: f64 = 0.25;

/// The strokes of `items` as pieces on `plane`, if strokes are all they
/// are (layers aside, whose opacity goes into the pieces).
fn plane_lines(
    view: &View,
    plane: &crate::space::Plane3<'_>,
    items: &[DisplayItem],
) -> Option<Vec<(crate::space::V3, crate::space::V3, Paint, f64)>> {
    let mut out = Vec::new();
    let mut layers: Vec<f64> = Vec::new();
    for item in items {
        match item {
            DisplayItem::PushLayer { opacity, .. } => layers.push(*opacity),
            DisplayItem::PopLayer => {
                layers.pop();
            }
            DisplayItem::Stroke {
                path, paint, width, ..
            } => {
                let paint = paint.fade(layers.iter().product());
                let width = width / view.px(1.0);
                for (points, closed) in crate::hit::flatten(path) {
                    let count = points.len();
                    let ends = if closed {
                        count
                    } else {
                        count.saturating_sub(1)
                    };
                    for k in 0..ends {
                        let (a, b) = (
                            view.from_px(points[k]),
                            view.from_px(points[(k + 1) % count]),
                        );
                        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                        let pieces = ((length / PLANE_PIECE).ceil() as usize).clamp(1, 400);
                        for j in 0..pieces {
                            let at = |t: f64| {
                                plane.lift([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
                            };
                            out.push((
                                at(j as f64 / pieces as f64),
                                at((j + 1) as f64 / pieces as f64),
                                paint,
                                width,
                            ));
                        }
                    }
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// What the 2D nodes on the planes of `view` draw: each drawn as in the
/// frame (with its copies, clips and 2D groups), then mapped onto its
/// plane as the view's camera sees it.
pub(crate) fn flats_of(ctx: &DrawContext<'_>, view: &NodeState) -> Vec<Flat> {
    let mut out = Vec::new();
    for node in &ctx.scene.nodes {
        let Some(plane) = ctx.plane(node) else {
            continue;
        };
        if plane.view.id != view.id {
            continue;
        }
        let (mut items, mut regions, mut around) = (Vec::new(), Vec::new(), Vec::new());
        draw_nodes(
            ctx.registry,
            ctx,
            &|n: &NodeState| n.id == node.id,
            &mut items,
            &mut regions,
            &mut around,
        );
        let Some([x0, y0, x1, y1]) = items_bounds(&items) else {
            continue;
        };
        let at = plane.lift(ctx.view.from_px([(x0 + x1) / 2.0, (y0 + y1) / 2.0]));
        let g = |p: [f64; 2]| Some(ctx.view.to_px(plane.project(ctx.view.from_px(p))?));
        // Lines alone go to the view as lines in its space.
        if let Some(lines) = plane_lines(&ctx.view, &plane, &items) {
            let mut none = Vec::new();
            crate::bend::map_items(&g, plane.is_even(), &mut none, &mut regions);
            out.push(Flat {
                id: node.id.clone(),
                at,
                items: Vec::new(),
                regions,
                lines,
            });
            continue;
        }
        crate::bend::map_items(&g, plane.is_even(), &mut items, &mut regions);
        if items_bounds(&items).is_some() {
            out.push(Flat {
                id: node.id.clone(),
                at,
                items,
                regions,
                lines: Vec::new(),
            });
        }
    }
    out
}

fn draw_node(
    registry: &Registry,
    ctx: &DrawContext<'_>,
    node: &NodeState,
    weight: f64,
    items: &mut Vec<DisplayItem>,
    regions: &mut Vec<HitRegion>,
) -> Vec<ItemPart> {
    let Some(draw) = registry.get(&node.ty).and_then(|t| t.draw) else {
        return Vec::new();
    };
    // On the first frame of its create clip a node has nothing to show yet
    // (no zero-length strokes drawn as round-capped dots).
    if node.created <= 0.0 {
        return Vec::new();
    }
    let opacity = (number(node, "opacity", 1.0) * weight).clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return Vec::new();
    }
    let layered = opacity < 1.0;
    if layered {
        items.push(DisplayItem::PushLayer {
            node: node.id.clone(),
            opacity,
            transform: Transform::IDENTITY,
        });
    }
    let start = items.len();
    let mut painter = Painter::new(node.id.clone(), items, regions);
    draw(ctx, node, &mut painter);
    let parts = std::mem::take(&mut painter.parts);
    if layered {
        if items.len() == start {
            items.pop(); // nothing drawn: drop the empty layer
        } else {
            items.push(DisplayItem::PopLayer);
        }
    }
    parts
}

// ---------------------------------------------------------- built-in types

/// The part of the segment `a`→`b` drawn when `t` of it is done.
fn partial(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Multiples of `step` inside `[lo, hi]`.
pub(crate) fn ticks(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    if step <= 0.0 || !step.is_finite() || hi <= lo || (hi - lo) / step > 1000.0 {
        return Vec::new();
    }
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    (first..=last).map(|i| i as f64 * step).collect()
}

pub(crate) fn label(v: f64) -> String {
    let rounded = (v * 1000.0).round() / 1000.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
    .replace('-', "\u{2212}")
}

/// The box a file is fitted into: `width` and/or `height` (scene units),
/// keeping the file's shape `aspect` (height over width); 3 wide by
/// default.
fn fitted(node: &NodeState, aspect: f64) -> [f64; 2] {
    let get = |name| {
        node.prop(name)
            .and_then(Value::as_number)
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    match (get("width"), get("height")) {
        (Some(w), Some(h)) => {
            if h / w > aspect {
                [w, w * aspect]
            } else {
                [h / aspect, h]
            }
        }
        (Some(w), None) => [w, w * aspect],
        (None, Some(h)) => [h / aspect, h],
        (None, None) => [3.0, 3.0 * aspect],
    }
}

/// A crossed box where a file that has not been handed over (or failed)
/// would be drawn, `size` scene units about `pos`.
fn missing_file(ctx: &DrawContext<'_>, pos: [f64; 2], size: [f64; 2], p: &mut Painter<'_>) {
    let [x0, y0] = ctx
        .view
        .to_px([pos[0] - size[0] / 2.0, pos[1] + size[1] / 2.0]);
    let [x1, y1] = ctx
        .view
        .to_px([pos[0] + size[0] / 2.0, pos[1] - size[1] / 2.0]);
    let mut path = Path::rect(x0, y0, x1 - x0, y1 - y0);
    path.move_to([x0, y0]);
    path.line_to([x1, y1]);
    path.move_to([x1, y0]);
    path.line_to([x0, y1]);
    let grey = Paint {
        rgba: [0.55, 0.57, 0.6, 1.0],
    };
    p.stroke(path, grey, ctx.view.px(0.03));
}

/// A bitmap fitted about the node's position, fading in as it is created.
pub fn draw_image(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let pos = ctx.position(node).unwrap_or([0.0, 0.0]);
    let src = node.prop("src").and_then(text).unwrap_or("");
    let Some(&[iw, ih]) = ctx.scene.assets.sizes.get(src) else {
        missing_file(ctx, pos, fitted(node, 1.0), p);
        return;
    };
    let [w, h] = fitted(node, ih / iw);
    let at = |dx: f64, dy: f64| {
        ctx.view
            .to_px([pos[0] + dx * w / 2.0, pos[1] + dy * h / 2.0])
    };
    let mut quad = Path::polyline(&[at(-1.0, 1.0), at(1.0, 1.0), at(1.0, -1.0), at(-1.0, -1.0)]);
    quad.0.push(PathCmd::Close);
    p.image(src, quad, [iw, ih], node.created.clamp(0.0, 1.0));
}

/// An SVG file's shapes, fitted about the node's position; fading in as it
/// is created. `color` (if set) recolours every fill and stroke and is the
/// file's `currentColor`.
pub fn draw_svg(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let pos = ctx.position(node).unwrap_or([0.0, 0.0]);
    let src = node.prop("src").and_then(text).unwrap_or("");
    let Some(image) = ctx.scene.assets.vectors.get(src) else {
        missing_file(ctx, pos, fitted(node, 1.0), p);
        return;
    };
    let [w, _] = fitted(node, image.height / image.width);
    let s = w / image.width;
    let (cx, cy) = (image.x + image.width / 2.0, image.y + image.height / 2.0);
    let map = |q: [f64; 2]| {
        ctx.view
            .to_px([pos[0] + (q[0] - cx) * s, pos[1] - (q[1] - cy) * s])
    };
    let fade = node.created.clamp(0.0, 1.0);
    let own = node.prop("color").and_then(text).and_then(Paint::parse);
    let resolve = |paint: crate::svgfile::SvgPaint| {
        let (rgb, alpha) = match paint {
            crate::svgfile::SvgPaint::Color(c) => (own.unwrap_or(c), c.rgba[3]),
            crate::svgfile::SvgPaint::Current { alpha } => (own.unwrap_or(Paint::WHITE), alpha),
        };
        let mut c = rgb;
        c.rgba[3] = rgb.rgba[3] * alpha;
        c.fade(fade)
    };
    for item in &image.items {
        let path = Path(
            item.path
                .0
                .iter()
                .map(|cmd| match *cmd {
                    PathCmd::MoveTo(q) => PathCmd::MoveTo(map(q)),
                    PathCmd::LineTo(q) => PathCmd::LineTo(map(q)),
                    PathCmd::QuadTo(c, q) => PathCmd::QuadTo(map(c), map(q)),
                    PathCmd::CubicTo(a, b, q) => PathCmd::CubicTo(map(a), map(b), map(q)),
                    PathCmd::Close => PathCmd::Close,
                })
                .collect(),
        );
        if let Some((paint, rule)) = item.fill {
            p.fill_with(path.clone(), resolve(paint), rule);
        }
        if let Some((paint, width, cap, join)) = item.stroke {
            p.stroke_with(path, resolve(paint), ctx.view.px(width * s), cap, join);
        }
    }
}

/// Where a trail's target was drawn over the last frames (sampled during
/// evaluation, in scene units), as a line from the tail to the head, in up
/// to 24 pieces each a little more opaque than the one before.
pub fn draw_trail(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let back = ctx.frame(node).inverse();
    let points: Vec<Option<[f64; 2]>> = node
        .trace
        .iter()
        .map(|q| q.map(|q| ctx.view.to_px(back.apply(q))))
        .collect();
    let n = points.len();
    if n < 2 {
        return;
    }
    let paint = color(node, "color");
    let width = ctx.view.px(number(node, "width", 0.04));
    let fade = !matches!(node.prop("fade"), Some(Value::Bool(false)));
    let pieces = if fade { 24.min(n - 1) } else { 1 };
    for i in 0..pieces {
        let (a, b) = (i * (n - 1) / pieces, (i + 1) * (n - 1) / pieces);
        let mut path = Path::default();
        let mut open = false;
        for q in &points[a..=b] {
            match q {
                Some(q) if open => path.line_to(*q),
                Some(q) => {
                    path.move_to(*q);
                    open = true;
                }
                None => open = false,
            }
        }
        if fade {
            // Flat ends, so neighbouring pieces do not overlap in brighter
            // dots.
            let alpha = (i + 1) as f64 / pieces as f64;
            p.stroke_with(
                path,
                paint.fade(alpha),
                width,
                LineCap::Butt,
                LineJoin::Round,
            );
        } else {
            p.stroke(path, paint, width);
        }
    }
}

/// A coordinate plane: faint lines, grid lines, then the two lines through
/// 0, each drawing on from its start (left, or bottom) as it is created.
pub fn draw_plane(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let view = &ctx.view;
    let range = |name, fallback: [f64; 2]| {
        let [a, b] = node.prop(name).and_then(vec2).unwrap_or(fallback);
        (a.min(b), a.max(b))
    };
    let (x0, x1) = range("xRange", [-16.0, 16.0]);
    let (y0, y1) = range("yRange", [-9.0, 9.0]);
    let [sx, sy] = node.prop("step").and_then(vec2).unwrap_or([1.0, 1.0]);
    let t = node.created.clamp(0.0, 1.0);
    let paint = color(node, "color");
    let width = view.px(number(node, "width", 0.02));
    // While it is created, lines come in turn (left to right, bottom to
    // top), each drawing on from its start: the grid sweeps in from the
    // bottom left. A line at fraction f across starts at f / 2 and takes
    // half the time.
    let line_t = |v: f64, lo: f64, hi: f64| {
        let f = if hi > lo { (v - lo) / (hi - lo) } else { 0.0 };
        ((t - f / 2.0) * 2.0).clamp(0.0, 1.0)
    };
    let lines = |xs: &[f64], ys: &[f64]| {
        let mut path = Path::default();
        for &x in xs {
            let k = line_t(x, x0, x1);
            if k > 0.0 {
                let a = view.to_px([x, y0]);
                path.move_to(a);
                path.line_to(partial(a, view.to_px([x, y1]), k));
            }
        }
        for &y in ys {
            let k = line_t(y, y0, y1);
            if k > 0.0 {
                let a = view.to_px([x0, y]);
                path.move_to(a);
                path.line_to(partial(a, view.to_px([x1, y]), k));
            }
        }
        path
    };
    // Faint lines between the grid lines: multiples of a fraction of the
    // step that are not multiples of the step.
    let faint = number(node, "faint", 1.0);
    if faint.is_finite() && faint >= 1.0 {
        let k = faint.round().min(9.0) + 1.0;
        let between = |lo: f64, hi: f64, step: f64| -> Vec<f64> {
            ticks(lo, hi, step / k)
                .into_iter()
                .filter(|v| ((v / step).round() * step - v).abs() > step * 1e-6)
                .collect()
        };
        let path = lines(&between(x0, x1, sx), &between(y0, y1, sy));
        p.stroke(path, paint.fade(0.35), width * 0.6);
    }
    p.stroke(lines(&ticks(x0, x1, sx), &ticks(y0, y1, sy)), paint, width);
    let axes = lines(
        &[0.0]
            .into_iter()
            .filter(|&x| x0 <= x && x <= x1)
            .collect::<Vec<_>>(),
        &[0.0]
            .into_iter()
            .filter(|&y| y0 <= y && y <= y1)
            .collect::<Vec<_>>(),
    );
    let axis_width = view.px(number(node, "axisWidth", 0.035));
    p.stroke(axes, color(node, "axisColor"), axis_width);
}

pub fn draw_axes(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let Some(axes) = AxesMap::of(node) else {
        return;
    };
    let view = &ctx.view;
    let paint = color(node, "color");
    let width = view.px(number(node, "width", 0.03));
    let t = node.created.clamp(0.0, 1.0);
    let px = |x: f64, y: f64| view.to_px(axes.to_scene([x, y]));
    let [x0, x1] = axes.x;
    let [y0, y1] = axes.y;
    // Axis lines sit at 0 when 0 is in range, otherwise at the near edge
    // (a log axis has no 0: its low end).
    let ax = 0.0f64.clamp(x0.min(x1), x0.max(x1));
    let ay = 0.0f64.clamp(y0.min(y1), y0.max(y1));
    let detail_alpha = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
    let [step_x, step_y] = node.prop("ticks").and_then(vec2).unwrap_or([1.0, 1.0]);
    let (major_x, minor_x) = axes.marks(0, step_x);
    let (major_y, minor_y) = axes.marks(1, step_y);

    // A faint grid under everything (fainter still at minor marks).
    if matches!(node.prop("grid"), Some(Value::Bool(true))) {
        for (xs, ys, k) in [(&major_x, &major_y, 0.25), (&minor_x, &minor_y, 0.1)] {
            let mut grid = Path::default();
            for &x in xs {
                grid.move_to(px(x, y0));
                grid.line_to(px(x, y1));
            }
            for &y in ys {
                grid.move_to(px(x0, y));
                grid.line_to(px(x1, y));
            }
            p.stroke(grid, paint.fade(k * detail_alpha), width * 0.6);
        }
    }

    let x_axis = (px(x0, ay), px(x1, ay));
    let y_axis = (px(ax, y0), px(ax, y1));
    p.stroke(
        Path::polyline(&[x_axis.0, partial(x_axis.0, x_axis.1, t)]),
        paint,
        width,
    );
    p.stroke(
        Path::polyline(&[y_axis.0, partial(y_axis.0, y_axis.1, t)]),
        paint,
        width,
    );

    // Ticks and labels fade in over the second half of the create clip.
    let detail = paint.fade(detail_alpha);
    let show_labels = !matches!(node.prop("labels"), Some(Value::Bool(false)));
    // With arrowheads, the last number on each axis would sit under one.
    let tips = matches!(node.prop("tips"), Some(Value::Bool(true)));
    let tick = view.px(0.08);
    let label_em = view.px(0.24);
    let mut marks = Path::default();
    for &x in &minor_x {
        let [cx, cy] = px(x, ay);
        marks.move_to([cx, cy - tick * 0.5]);
        marks.line_to([cx, cy + tick * 0.5]);
    }
    for &y in &minor_y {
        let [cx, cy] = px(ax, y);
        marks.move_to([cx - tick * 0.5, cy]);
        marks.line_to([cx + tick * 0.5, cy]);
    }
    for &x in &major_x {
        let [cx, cy] = px(x, ay);
        marks.move_to([cx, cy - tick]);
        marks.line_to([cx, cy + tick]);
        // On a log axis the corner number is drawn on the x axis only.
        let at_corner = x == ax && !axes.log[0];
        if show_labels && !at_corner && !(tips && x == x0.max(x1)) {
            // Centred under the tick, top a little below it.
            let run = tick_label(x, axes.log[0]);
            let origin = [
                cx - run.width * label_em / 2.0,
                cy + tick * 1.6 + run.height * label_em,
            ];
            p.formula(&run, origin, label_em, detail);
        }
    }
    for &y in &major_y {
        let [cx, cy] = px(ax, y);
        marks.move_to([cx - tick, cy]);
        marks.line_to([cx + tick, cy]);
        let at_corner = y == ay && !(axes.log[1] && !axes.log[0]);
        if show_labels && !at_corner && !(tips && y == y0.max(y1)) {
            // Right-aligned left of the tick, centred on it.
            let run = tick_label(y, axes.log[1]);
            let origin = [
                cx - tick * 1.6 - run.width * label_em,
                cy + (run.height - run.depth) * label_em / 2.0,
            ];
            p.formula(&run, origin, label_em, detail);
        }
    }
    p.stroke(marks, detail, width);

    // Arrowheads at the positive ends, and the axis labels beyond them.
    let x_end = px(x0.max(x1), ay);
    let y_end = px(ax, y0.max(y1));
    if tips {
        let (len, half) = (view.px(0.22), view.px(0.09));
        let head = |tip: [f64; 2], dir: [f64; 2]| {
            let n = [-dir[1], dir[0]];
            let base = [tip[0] - dir[0] * len, tip[1] - dir[1] * len];
            let mut path = Path::polyline(&[
                tip,
                [base[0] + n[0] * half, base[1] + n[1] * half],
                [base[0] - n[0] * half, base[1] - n[1] * half],
            ]);
            path.0.push(PathCmd::Close);
            path
        };
        p.fill(head(x_end, [1.0, 0.0]), detail);
        p.fill(head(y_end, [0.0, -1.0]), detail);
    }
    let em = view.px(number(node, "labelSize", 0.4));
    let gap = view.px(0.2);
    let axis_height = font().constants.axis_height;
    if let Some(f) = node
        .prop("xLabel")
        .and_then(text)
        .and_then(|s| typeset::typeset(s).ok())
    {
        // Right of the x axis, centred on it.
        p.formula(
            &f,
            [x_end[0] + gap, x_end[1] + axis_height * em],
            em,
            detail,
        );
    }
    if let Some(f) = node
        .prop("yLabel")
        .and_then(text)
        .and_then(|s| typeset::typeset(s).ok())
    {
        // Above the y axis, centred on it.
        let origin = [y_end[0] - f.width * em / 2.0, y_end[1] - gap - f.depth * em];
        p.formula(&f, origin, em, detail);
    }
}

/// A number line: its line, ticks and tips drawn (on) from its geometry,
/// then its numbers, which fade in over the second half of a create clip.
pub fn draw_number_line(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    draw_geometry(ctx, node, p);
    if matches!(node.prop("numbers"), Some(Value::Bool(false))) {
        return;
    }
    let (Some(axes), Some([lo, hi])) = (AxesMap::of(node), node.prop("range").and_then(vec2))
    else {
        return;
    };
    let paint = color(node, "color").fade(((node.created - 0.5) * 2.0).clamp(0.0, 1.0));
    let em = ctx.view.px(number(node, "labelSize", 0.3));
    let tick = ctx.view.px(number(node, "tickSize", 0.2) / 2.0);
    let decimals = node.prop("decimals").and_then(Value::as_number);
    for x in ticks(lo.min(hi), lo.max(hi), number(node, "step", 1.0)) {
        let text = match decimals {
            Some(d) => {
                format!("{x:.*}", d.round().clamp(0.0, 10.0) as usize).replace('-', "\u{2212}")
            }
            None => label(x),
        };
        let run = typeset::plain(&text);
        let [cx, cy] = ctx.view.to_px(axes.to_scene([x, 0.0]));
        let origin = [cx - run.width * em / 2.0, cy + tick * 1.6 + run.height * em];
        p.formula(&run, origin, em, paint);
    }
    p.region(Rect {
        x: ctx.view.to_px(axes.to_scene([lo, 0.0]))[0]
            .min(ctx.view.to_px(axes.to_scene([hi, 0.0]))[0]),
        y: ctx.view.to_px(axes.to_scene([lo, 0.0]))[1] - tick * 2.0,
        w: (ctx.view.to_px(axes.to_scene([hi, 0.0]))[0]
            - ctx.view.to_px(axes.to_scene([lo, 0.0]))[0])
            .abs(),
        h: tick * 4.0 + em,
    });
}

pub fn draw_dot(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let Some(scene_pos) = ctx.position(node) else {
        return;
    };
    let radius = ctx.view.px(number(node, "radius", 0.1)) * node.created.clamp(0.0, 1.0);
    if radius > 0.0 {
        p.fill(
            Path::circle(ctx.view.to_px(scene_pos), radius),
            color(node, "color"),
        );
    }
}

/// A glyph node (formula, text) laid out and placed in frame pixels.
struct PlacedFormula {
    formula: Formula,
    /// Left end of the baseline, frame px.
    origin: [f64; 2],
    /// Pixels per em.
    em: f64,
    paint: Paint,
}

impl PlacedFormula {
    /// `pos` is the centre of the formula's width, on its math axis, so
    /// formulas of different heights sit on a common baseline.
    fn of(ctx: &DrawContext<'_>, node: &NodeState) -> Option<PlacedFormula> {
        let layout = ctx.registry.get(&node.ty)?.layout?;
        let pos = ctx.position(node)?;
        let formula = layout(node, &ctx.scene.assets)?;
        let em = ctx.view.px(number(node, "size", 0.6));
        let [cx, cy] = ctx.view.to_px(pos);
        let axis = font().constants.axis_height;
        Some(PlacedFormula {
            origin: [cx - formula.width * em / 2.0, cy + axis * em],
            em,
            paint: color(node, "color"),
            formula,
        })
    }

    fn rect(&self) -> Rect {
        let f = &self.formula;
        Rect {
            x: self.origin[0],
            y: self.origin[1] - f.height * self.em,
            w: f.width * self.em,
            h: (f.height + f.depth) * self.em,
        }
    }

    /// Glyphs as `(glyph, key, origin px, size px, paint)`, rules as (px
    /// rectangle, paint) and marks as (shape, px box, px thickness, paint),
    /// each paint the part's own colour or the node's.
    /// Items hidden by their part (factor 0) are left out and partly shown
    /// ones faded. Also returns, for each named part, the indices of its
    /// glyphs in the glyph list.
    fn parts(&self, looks: Option<&Looks>) -> (FormulaParts, Named) {
        let factors = looks.map(|l| l.alpha.as_slice());
        let (mut glyphs, mut rules, mut marks) = (Vec::new(), Vec::new(), Vec::new());
        let [ox, oy] = self.origin;
        let em = self.em;
        let mut glyph_of_item = vec![None; self.formula.items.len()];
        for (i, item) in self.formula.items.iter().enumerate() {
            let f = factors.map_or(1.0, |v| v.get(i).copied().unwrap_or(1.0));
            if f <= 0.0 {
                continue;
            }
            let tint = |color| {
                let p = tint(self.paint, color);
                if f < 1.0 { p.fade(f) } else { p }
            };
            if matches!(item, Item::Glyph { .. }) {
                glyph_of_item[i] = Some(glyphs.len());
            }
            match *item {
                Item::Glyph {
                    glyph,
                    key,
                    x,
                    y,
                    scale,
                    color,
                } => glyphs.push((
                    glyph,
                    key,
                    [ox + x * em, oy - y * em],
                    scale * em,
                    tint(color),
                )),
                Item::Rule { x, y, w, h, color } => rules.push((
                    [ox + x * em, oy - (y + h) * em, w * em, h * em],
                    tint(color),
                )),
                Item::Mark {
                    shape,
                    x,
                    y,
                    w,
                    h,
                    thickness,
                    color,
                } => marks.push((
                    shape,
                    [ox + x * em, oy - (y + h) * em, w * em, h * em],
                    thickness * em,
                    tint(color),
                )),
            }
        }
        let named = self
            .formula
            .parts
            .iter()
            .map(|part| {
                let glyphs = part
                    .items
                    .clone()
                    .filter_map(|i| glyph_of_item[i])
                    .collect();
                (part.name.clone(), glyphs)
            })
            .collect();
        ((glyphs, rules, marks), named)
    }

    /// The box around the items that show (factor above 0), in frame px.
    fn visible_rect(&self, factors: &[f64]) -> Option<Rect> {
        let [ox, oy] = self.origin;
        let em = self.em;
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        let mut add = |x0: f64, y0: f64, x1: f64, y1: f64| {
            lo = [lo[0].min(x0), lo[1].min(y0)];
            hi = [hi[0].max(x1), hi[1].max(y1)];
        };
        for (i, item) in self.formula.items.iter().enumerate() {
            if factors.get(i).copied().unwrap_or(1.0) <= 0.0 {
                continue;
            }
            match *item {
                Item::Glyph {
                    glyph, x, y, scale, ..
                } => {
                    let (bx0, by0, bx1, by1) = crate::font::bbox_of(glyph);
                    let s = scale * em;
                    let (gx, gy) = (ox + x * em, oy - y * em);
                    add(gx + bx0 * s, gy - by1 * s, gx + bx1 * s, gy - by0 * s);
                }
                Item::Rule { x, y, w, h, .. } => add(
                    ox + x * em,
                    oy - (y + h) * em,
                    ox + (x + w) * em,
                    oy - y * em,
                ),
                Item::Mark {
                    shape,
                    x,
                    y,
                    w,
                    h,
                    thickness,
                    ..
                } => {
                    // A line's box may run either way; lines and ellipses
                    // reach half their stroke beyond it.
                    let pad = match shape {
                        MarkShape::Line | MarkShape::Ellipse => thickness * em / 2.0,
                        _ => 0.0,
                    };
                    let (x0, x1) = (ox + x * em, ox + (x + w) * em);
                    let (y0, y1) = (oy - (y + h) * em, oy - y * em);
                    add(
                        x0.min(x1) - pad,
                        y0.min(y1) - pad,
                        x0.max(x1) + pad,
                        y0.max(y1) + pad,
                    );
                }
            }
        }
        lo[0].is_finite().then(|| Rect {
            x: lo[0],
            y: lo[1],
            w: hi[0] - lo[0],
            h: hi[1] - lo[1],
        })
    }
}

/// How each item of a formula looks while it, or a part of it, comes or
/// goes: `alpha` (0 leaves it out) and `write` (how far it is written on;
/// 1 is whole).
#[derive(Debug, Clone, PartialEq)]
pub struct Looks {
    pub alpha: Vec<f64>,
    pub write: Vec<f64>,
}

/// Write letters one after another, the way a hand would: each starts a
/// little after the one before (at most a fifth of its own time).
fn write_lag(n: usize) -> f64 {
    (4.0 / n.max(1) as f64).min(0.2)
}

/// The looks of a formula's items for `node`: written while the node is
/// created with `write`, faded or written per part while a part comes or
/// goes. `None` when every item looks as usual.
fn looks(formula: &Formula, node: &NodeState) -> Option<Looks> {
    let writing = node.appear.style == AppearStyle::Write && node.created < 1.0;
    if node.parts.is_empty() && !writing {
        return None;
    }
    let n = formula.items.len();
    let mut l = Looks {
        alpha: vec![1.0; n],
        write: vec![1.0; n],
    };
    if writing {
        let lag = write_lag(n);
        for (k, w) in l.write.iter_mut().enumerate() {
            *w = stagger(node.created.clamp(0.0, 1.0), k, n, lag);
        }
    }
    for state in &node.parts {
        let Some(range) = formula.part(&state.part) else {
            continue;
        };
        let shown = state.shown.clamp(0.0, 1.0);
        if shown <= 0.0 {
            l.alpha[range].fill(0.0);
            continue;
        }
        if shown >= 1.0 {
            continue;
        }
        match state.appear.style {
            AppearStyle::Auto | AppearStyle::Fade => {
                for a in &mut l.alpha[range] {
                    *a *= shown;
                }
            }
            AppearStyle::Write => {
                let len = range.len();
                for (j, k) in range.enumerate() {
                    l.write[k] = l.write[k].min(stagger(shown, j, len, write_lag(len)));
                }
            }
            // Grown (and slid) after drawing, by the part's display items.
            AppearStyle::Grow => {}
        }
    }
    Some(l)
}

pub fn draw_glyphs(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let Some(placed) = PlacedFormula::of(ctx, node) else {
        return;
    };
    // Written letters come in by their outlines, not by fading the whole.
    let paint = if node.appear.style == AppearStyle::Write {
        placed.paint
    } else {
        placed.paint.fade(node.created)
    };
    let looks = looks(&placed.formula, node);
    p.formula_with(
        &placed.formula,
        placed.origin,
        placed.em,
        paint,
        looks.as_ref(),
    );
    // Hidden parts are not clickable.
    match &looks {
        None => p.region(placed.rect()),
        Some(l) => {
            if let Some(rect) = placed.visible_rect(&l.alpha) {
                p.region(rect);
            }
        }
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_paint(a: Paint, b: Paint, t: f64) -> Paint {
    let mut rgba = [0.0f32; 4];
    for (i, v) in rgba.iter_mut().enumerate() {
        *v = a.rgba[i] + (b.rgba[i] - a.rgba[i]) * t as f32;
    }
    Paint { rgba }
}

/// Morph between two formulas: glyphs that match (same glyph, paired by
/// [`typeset::match_glyphs`]) move and scale from their place in `from` to
/// their place in `to`; the rest fade out during the first half and in
/// during the second. Fraction bars and radical overbars pair up in order.
pub fn morph_glyphs(
    ctx: &DrawContext<'_>,
    from: &NodeState,
    to: &NodeState,
    t: f64,
    p: &mut Painter<'_>,
) {
    let (Some((a, ga, ra, ma, na)), Some((b, gb, rb, mb, nb))) =
        (glyph_parts(ctx, from), glyph_parts(ctx, to))
    else {
        return;
    };
    let t = t.clamp(0.0, 1.0);
    let alpha_a = number(from, "opacity", 1.0).clamp(0.0, 1.0);
    let alpha_b = number(to, "opacity", 1.0).clamp(0.0, 1.0);
    let out_weight = (1.0 - 2.0 * t).clamp(0.0, 1.0);
    let in_weight = (2.0 * t - 1.0).clamp(0.0, 1.0);
    let keys_a: Vec<u32> = ga.iter().map(|g| g.1).collect();
    let keys_b: Vec<u32> = gb.iter().map(|g| g.1).collect();
    let mut used_a = vec![false; ga.len()];
    let mut used_b = vec![false; gb.len()];
    // Parts with the same name pair first, among themselves; then the rest.
    let mut pairs = Vec::new();
    let mut pair_up = |ia: Vec<usize>, ib: Vec<usize>, used_a: &mut [bool], used_b: &mut [bool]| {
        let ka: Vec<u32> = ia.iter().map(|&i| keys_a[i]).collect();
        let kb: Vec<u32> = ib.iter().map(|&j| keys_b[j]).collect();
        for (x, y) in typeset::match_glyphs(&ka, &kb) {
            used_a[ia[x]] = true;
            used_b[ib[y]] = true;
            pairs.push((ia[x], ib[y]));
        }
    };
    for (name, ia) in &na {
        let Some((_, ib)) = nb.iter().find(|(n, _)| n == name) else {
            continue;
        };
        let ia = ia.iter().copied().filter(|&i| !used_a[i]).collect();
        let ib = ib.iter().copied().filter(|&j| !used_b[j]).collect();
        pair_up(ia, ib, &mut used_a, &mut used_b);
    }
    let rest_a = (0..ga.len()).filter(|&i| !used_a[i]).collect();
    let rest_b = (0..gb.len()).filter(|&j| !used_b[j]).collect();
    pair_up(rest_a, rest_b, &mut used_a, &mut used_b);
    let fade = lerp(alpha_a, alpha_b, t);

    // Rules first (a code block's panel lies behind its text).
    for k in 0..ra.len().max(rb.len()) {
        match (ra.get(k), rb.get(k)) {
            (Some((x, pa)), Some((y, pb))) => {
                let r: Vec<f64> = (0..4).map(|i| lerp(x[i], y[i], t)).collect();
                p.fill(
                    Path::rect(r[0], r[1], r[2], r[3]),
                    lerp_paint(*pa, *pb, t).fade(fade),
                );
            }
            (Some((x, pa)), None) => p.fill(
                Path::rect(x[0], x[1], x[2], x[3]),
                pa.fade(alpha_a * out_weight),
            ),
            (None, Some((y, pb))) => p.fill(
                Path::rect(y[0], y[1], y[2], y[3]),
                pb.fade(alpha_b * in_weight),
            ),
            (None, None) => {}
        }
    }
    for (i, j) in pairs {
        used_a[i] = true;
        used_b[j] = true;
        let (glyph_a, _, pa, sa, paint_a) = ga[i];
        let (glyph_b, _, pb, sb, paint_b) = gb[j];
        let origin = [lerp(pa[0], pb[0], t), lerp(pa[1], pb[1], t)];
        let size = lerp(sa, sb, t);
        let matched = lerp_paint(paint_a, paint_b, t).fade(fade);
        if glyph_a == glyph_b {
            p.fill(glyph_path(glyph_a, origin, size), matched);
        } else {
            // Same character, different outline (a script-size or taller
            // variant): move as one and dissolve between the two shapes.
            p.fill(glyph_path(glyph_a, origin, size), matched.fade(1.0 - t));
            p.fill(glyph_path(glyph_b, origin, size), matched.fade(t));
        }
    }
    for (k, (glyph, _, origin, size, paint)) in ga.iter().enumerate() {
        if !used_a[k] {
            p.fill(
                glyph_path(*glyph, *origin, *size),
                paint.fade(alpha_a * out_weight),
            );
        }
    }
    for (k, (glyph, _, origin, size, paint)) in gb.iter().enumerate() {
        if !used_b[k] {
            p.fill(
                glyph_path(*glyph, *origin, *size),
                paint.fade(alpha_b * in_weight),
            );
        }
    }
    // Marks (braces, frames, cancel strokes) pair in order within each
    // shape; the rest fade like unmatched glyphs.
    let mut used_mb = vec![false; mb.len()];
    for (i, (shape, x, wa, pa)) in ma.iter().enumerate() {
        let nth = ma[..i].iter().filter(|m| m.0 == *shape).count();
        let partner = mb
            .iter()
            .enumerate()
            .filter(|(_, m)| m.0 == *shape)
            .nth(nth)
            .map(|(j, _)| j);
        match partner {
            Some(j) => {
                used_mb[j] = true;
                let (_, y, wb, pb) = &mb[j];
                let r: Vec<f64> = (0..4).map(|k| lerp(x[k], y[k], t)).collect();
                p.stroke(
                    mark_path(*shape, [r[0], r[1], r[2], r[3]]),
                    lerp_paint(*pa, *pb, t).fade(fade),
                    lerp(*wa, *wb, t),
                );
            }
            None => p.stroke(mark_path(*shape, *x), pa.fade(alpha_a * out_weight), *wa),
        }
    }
    for (j, (shape, y, wb, pb)) in mb.iter().enumerate() {
        if !used_mb[j] {
            p.stroke(mark_path(*shape, *y), pb.fade(alpha_b * in_weight), *wb);
        }
    }
    let (r0, r1) = (a.rect(), b.rect());
    p.region(Rect {
        x: lerp(r0.x, r1.x, t),
        y: lerp(r0.y, r1.y, t),
        w: lerp(r0.w, r1.w, t),
        h: lerp(r0.h, r1.h, t),
    });
}

/// A placed glyph: `(glyph, key, origin px, size px, paint)`.
type GlyphPart = (crate::font::Glyph, crate::font::Glyph, [f64; 2], f64, Paint);
/// A placed rule: `(px rectangle, paint)`.
type RulePart = ([f64; 4], Paint);
/// A placed mark: `(shape, box px, thickness px, paint)`.
type MarkPart = (MarkShape, [f64; 4], f64, Paint);
/// A formula's glyphs, rules and marks, placed.
type FormulaParts = (Vec<GlyphPart>, Vec<RulePart>, Vec<MarkPart>);
/// Each named part with the indices of its glyphs.
type Named = Vec<(String, Vec<usize>)>;
type GlyphParts = (
    PlacedFormula,
    Vec<GlyphPart>,
    Vec<RulePart>,
    Vec<MarkPart>,
    Named,
);

/// A glyph node's placed formula with the glyphs and rules of all its
/// copies, so a repeated node morphs as a whole.
fn glyph_parts(ctx: &DrawContext<'_>, node: &NodeState) -> Option<GlyphParts> {
    let placed = PlacedFormula::of(ctx, node)?;
    let l = looks(&placed.formula, node);
    let ((mut glyphs, mut rules, mut marks), mut named) = placed.parts(l.as_ref());
    for copy in &node.copies {
        if let Some(c) = PlacedFormula::of(ctx, copy) {
            let l = looks(&c.formula, copy);
            let ((g, r, m), n) = c.parts(l.as_ref());
            let base = glyphs.len();
            for (name, indices) in n {
                let shifted = indices.into_iter().map(|i| i + base);
                match named.iter_mut().find(|(k, _)| *k == name) {
                    Some((_, list)) => list.extend(shifted),
                    None => named.push((name, shifted.collect())),
                }
            }
            glyphs.extend(g);
            rules.extend(r);
            marks.extend(m);
        }
    }
    Some((placed, glyphs, rules, marks, named))
}

// ------------------------------------------------------------ shape types

fn geometry(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    ctx.registry
        .get(&node.ty)?
        .geometry
        .and_then(|g| g(ctx, node))
}

/// A node's geometry together with all its copies', in the node's own
/// placement: each copy's own rotate/scale is applied relative to the
/// node's, which the builder applies to the whole morph.
fn geometry_all(ctx: &DrawContext<'_>, node: &NodeState) -> Option<Shape> {
    let mut shape = geometry(ctx, node)?;
    if node.copies.is_empty() {
        return Some(shape);
    }
    let base = own_similarity(ctx, node).inverse();
    for copy in &node.copies {
        if let Some(g) = geometry(ctx, copy) {
            let m = base.then(&own_similarity(ctx, copy));
            shape.paths.extend(g.map(|p| m.apply(p)).paths);
        }
    }
    Some(shape)
}

/// A node's own rotate/scale about its position, in scene units.
fn own_similarity(ctx: &DrawContext<'_>, node: &NodeState) -> Similarity {
    if !transformable(ctx, node) {
        return Similarity::IDENTITY;
    }
    let degrees = node
        .prop("rotate")
        .and_then(Value::as_number)
        .unwrap_or(0.0);
    let scale = node.prop("scale").and_then(Value::as_number).unwrap_or(1.0);
    match ctx.position(node) {
        Some(c) if degrees != 0.0 || scale != 1.0 => {
            let turn = Similarity {
                offset: [0.0, 0.0],
                angle: degrees.to_radians(),
                scale,
            };
            let moved = turn.apply(c);
            Similarity {
                offset: [c[0] - moved[0], c[1] - moved[1]],
                ..turn
            }
        }
        _ => Similarity::IDENTITY,
    }
}

/// Draw a path-family node from its geometry. While it is being created
/// the outline is drawn on first, then the fill fades in (a fill-only shape
/// gets a thin temporary outline in its fill colour).
pub fn draw_geometry(ctx: &DrawContext<'_>, node: &NodeState, p: &mut Painter<'_>) {
    let Some(shape) = geometry(ctx, node) else {
        return;
    };
    let t = node.created.clamp(0.0, 1.0);
    let dash = dash_of(ctx, node, &shape);
    if dash != Dash::Solid
        && let Some(stroke) = shape.style.stroke
    {
        // The gaps stay clickable.
        p.region_outline(shape::to_path(&shape.partial(t)), stroke.width);
    }
    if t >= 1.0 {
        paint_shape(p, &shape, dash, 1.0);
        return;
    }
    if t <= 0.0 {
        return;
    }
    let has_fill = shape.style.fill.is_some();
    // With a fill, the outline takes the first half and the fill the second.
    let outline_t = if has_fill { (t * 2.0).min(1.0) } else { t };
    let fill_t = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
    if let Some(fill) = shape.style.fill {
        let filled = Shape::with_style(
            shape.paths.clone(),
            shape::Style {
                fill: Some(fill.fade(fill_t)),
                stroke: None,
            },
        );
        p.shape(&filled);
    }
    let outline = shape.style.stroke.or_else(|| {
        shape.style.fill.map(|paint| shape::Stroke {
            paint: paint.fade(1.0 - fill_t),
            width: 2.0,
            cap: LineCap::Round,
            join: LineJoin::Round,
        })
    });
    if let Some(stroke) = outline {
        paint_stroke(p, &shape, stroke, dash, outline_t);
    }
}

/// A node's `dash` as lengths in frame px, sized to its stroke: dashes of
/// at least 0.15 units (three widths), dots two and a half widths apart.
fn dash_of(ctx: &DrawContext<'_>, node: &NodeState, shape: &Shape) -> Dash {
    let Some(stroke) = shape.style.stroke else {
        return Dash::Solid;
    };
    let w = stroke.width;
    match node.prop("dash").and_then(text) {
        Some("dashed") => {
            let on = (3.0 * w).max(ctx.view.px(0.15));
            Dash::Dashed { on, off: on * 0.6 }
        }
        Some("dotted") => Dash::Dotted {
            gap: (2.5 * w).max(ctx.view.px(0.08)),
        },
        _ => Dash::Solid,
    }
}

/// A shape with its outline dashed or dotted.
fn paint_shape(p: &mut Painter<'_>, shape: &Shape, dash: Dash, upto: f64) {
    let Some(stroke) = shape.style.stroke.filter(|_| dash != Dash::Solid) else {
        p.shape(shape);
        return;
    };
    if shape.style.fill.is_some() {
        p.shape(&Shape::with_style(
            shape.paths.clone(),
            shape::Style {
                fill: shape.style.fill,
                stroke: None,
            },
        ));
    }
    paint_stroke(p, shape, stroke, dash, upto);
}

/// The first `upto` of a shape's outline, stroked solid, dashed (square
/// ends) or dotted (round dots).
fn paint_stroke(p: &mut Painter<'_>, shape: &Shape, stroke: shape::Stroke, dash: Dash, upto: f64) {
    match dash {
        Dash::Solid => p.shape(&Shape::with_style(
            shape.partial(upto),
            shape::Style {
                fill: None,
                stroke: Some(stroke),
            },
        )),
        Dash::Dashed { on, off } => p.shape(&Shape::with_style(
            shape.dashes(on, off, upto),
            shape::Style {
                fill: None,
                stroke: Some(shape::Stroke {
                    cap: LineCap::Butt,
                    ..stroke
                }),
            },
        )),
        Dash::Dotted { gap } => {
            for c in shape.dots(gap, upto) {
                p.fill(Path::circle(c, stroke.width / 2.0), stroke.paint);
            }
        }
    }
}

/// Morph between any two path-family nodes: their outlines are aligned
/// (subpath and curve counts) and interpolated, with their styles.
pub fn morph_shapes(
    ctx: &DrawContext<'_>,
    from: &NodeState,
    to: &NodeState,
    t: f64,
    p: &mut Painter<'_>,
) {
    let (Some(a), Some(b)) = (geometry_all(ctx, from), geometry_all(ctx, to)) else {
        return;
    };
    let mut shape = shape::morph(&a, &b, t);
    let alpha = lerp(number(from, "opacity", 1.0), number(to, "opacity", 1.0), t).clamp(0.0, 1.0);
    shape.style.fill = shape.style.fill.map(|f| f.fade(alpha));
    if let Some(s) = shape.style.stroke.as_mut() {
        s.paint = s.paint.fade(alpha);
    }
    // Dashed as the nearer end is.
    let dash = dash_of(ctx, if t < 0.5 { from } else { to }, &shape);
    paint_shape(p, &shape, dash, 1.0);
}

/// The blended rotate/scale of a morph between two nodes. An end without
/// either is the identity about its anchor or, for nodes with none (a plot),
/// about the other end's origin. `None` when neither end has one.
fn morph_transform(
    ctx: &DrawContext<'_>,
    from: &NodeState,
    to: &NodeState,
    t: f64,
) -> Option<NodeTransform> {
    let (ta, tb) = (node_transform(ctx, from), node_transform(ctx, to));
    if ta.is_none() && tb.is_none() {
        return None;
    }
    let identity = |n: &NodeState, other: Option<NodeTransform>| {
        let origin = ctx
            .anchor(n)
            .map(|p| ctx.view.to_px(p))
            .or(other.map(|o| o.origin))?;
        Some(NodeTransform {
            origin,
            angle: 0.0,
            scale: 1.0,
        })
    };
    let a = ta.or_else(|| identity(from, tb))?;
    let b = tb.or_else(|| identity(to, ta))?;
    Some(a.blend(&b, t))
}

/// A move, turn and uniform scale in scene units: `p -> offset + scale *
/// R(angle) p`. Group frames are compositions of these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Similarity {
    pub offset: [f64; 2],
    /// Radians, counter-clockwise.
    pub angle: f64,
    pub scale: f64,
}

impl Similarity {
    pub const IDENTITY: Similarity = Similarity {
        offset: [0.0, 0.0],
        angle: 0.0,
        scale: 1.0,
    };

    /// A group's own frame: scale and turn about its origin, then move the
    /// origin to its `pos`.
    pub fn of_group(g: &NodeState) -> Similarity {
        Similarity {
            offset: g.prop("pos").and_then(vec2).unwrap_or([0.0, 0.0]),
            angle: g
                .prop("rotate")
                .and_then(Value::as_number)
                .unwrap_or(0.0)
                .to_radians(),
            scale: g.prop("scale").and_then(Value::as_number).unwrap_or(1.0),
        }
    }

    pub fn is_identity(&self) -> bool {
        *self == Similarity::IDENTITY
    }

    pub fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        if self.is_identity() {
            return p;
        }
        let (s, c) = self.angle.sin_cos();
        [
            self.offset[0] + self.scale * (c * p[0] - s * p[1]),
            self.offset[1] + self.scale * (s * p[0] + c * p[1]),
        ]
    }

    /// `self` after `inner`: apply `inner` first.
    pub fn then(&self, inner: &Similarity) -> Similarity {
        Similarity {
            offset: self.apply(inner.offset),
            angle: self.angle + inner.angle,
            scale: self.scale * inner.scale,
        }
    }

    pub fn inverse(&self) -> Similarity {
        if self.is_identity() {
            return *self;
        }
        let scale = if self.scale == 0.0 {
            0.0
        } else {
            1.0 / self.scale
        };
        let undo = Similarity {
            offset: [0.0, 0.0],
            angle: -self.angle,
            scale,
        };
        let o = undo.apply(self.offset);
        Similarity {
            offset: [-o[0], -o[1]],
            ..undo
        }
    }

    /// Blend move, turn and scale separately, so a turn stays a turn.
    pub fn lerp(&self, other: &Similarity, t: f64) -> Similarity {
        if self == other {
            return *self;
        }
        Similarity {
            offset: [
                lerp(self.offset[0], other.offset[0], t),
                lerp(self.offset[1], other.offset[1], t),
            ],
            angle: lerp(self.angle, other.angle, t),
            scale: lerp(self.scale, other.scale, t),
        }
    }
}

/// Map a node's drawn items and hit regions from its own coordinates to
/// the scene: through its groups' bend when they bend it, else its group
/// frame.
fn place_items(
    view: &View,
    frame: &Similarity,
    bend: Option<&crate::bend::Bend<'_>>,
    items: &mut [DisplayItem],
    regions: &mut [HitRegion],
) {
    match bend {
        Some(b) => crate::bend::bend_items(view, b, items, regions),
        None => apply_frame(view, frame, items, regions),
    }
}

/// Map drawn items and hit regions (frame px) by a group frame (scene
/// units).
fn apply_frame(
    view: &View,
    frame: &Similarity,
    items: &mut [DisplayItem],
    regions: &mut [HitRegion],
) {
    if frame.is_identity() {
        return;
    }
    map_items(items, regions, &|p| {
        view.to_px(frame.apply(view.from_px(p)))
    });
}

/// Map every path point of these items, and the corners of these hit
/// regions (keeping each an upright box), through `f`.
fn map_items(
    items: &mut [DisplayItem],
    regions: &mut [HitRegion],
    f: &dyn Fn([f64; 2]) -> [f64; 2],
) {
    let map_path = |path: &mut Path| {
        for cmd in path.0.iter_mut() {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => *p = f(*p),
                PathCmd::QuadTo(c, p) => {
                    *c = f(*c);
                    *p = f(*p);
                }
                PathCmd::CubicTo(c1, c2, p) => {
                    *c1 = f(*c1);
                    *c2 = f(*c2);
                    *p = f(*p);
                }
                PathCmd::Close => {}
            }
        }
    };
    for item in items.iter_mut() {
        if let DisplayItem::Fill { path, .. }
        | DisplayItem::Stroke { path, .. }
        | DisplayItem::Image { path, .. } = item
        {
            map_path(path);
        }
    }
    for region in regions.iter_mut() {
        if let Some((path, _)) = region.outline.as_mut() {
            map_path(path);
        }
        let r = region.rect;
        let corners = [
            [r.x, r.y],
            [r.x + r.w, r.y],
            [r.x, r.y + r.h],
            [r.x + r.w, r.y + r.h],
        ]
        .map(f);
        let (x0, x1) = corners
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                (a.min(p[0]), b.max(p[0]))
            });
        let (y0, y1) = corners
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                (a.min(p[1]), b.max(p[1]))
            });
        region.rect = Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        };
    }
}

/// A node's rotate/scale about its position, in frame pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct NodeTransform {
    origin: [f64; 2],
    /// Radians, counter-clockwise in scene space.
    angle: f64,
    scale: f64,
}

/// Whether the node's `rotate` and `scale` turn and size it (not, say, a
/// 3D view's `scale`, its units).
fn transformable(ctx: &DrawContext<'_>, node: &NodeState) -> bool {
    ctx.registry.get(&node.ty).is_some_and(|t| t.transformable)
}

/// A node's own `rotate` and `scale` as a map on frame pixels, as they
/// turn and size what it draws.
pub(crate) fn own_turn(ctx: &DrawContext<'_>, node: &NodeState) -> impl Fn([f64; 2]) -> [f64; 2] {
    let t = node_transform(ctx, node);
    move |p| t.as_ref().map_or(p, |t| t.map(p))
}

fn node_transform(ctx: &DrawContext<'_>, node: &NodeState) -> Option<NodeTransform> {
    if !transformable(ctx, node) {
        return None;
    }
    let degrees = node
        .prop("rotate")
        .and_then(Value::as_number)
        .unwrap_or(0.0);
    let scale = node.prop("scale").and_then(Value::as_number).unwrap_or(1.0);
    if degrees == 0.0 && scale == 1.0 {
        return None;
    }
    Some(NodeTransform {
        origin: ctx.view.to_px(ctx.position(node)?),
        angle: degrees.to_radians(),
        scale,
    })
}

impl NodeTransform {
    fn blend(&self, other: &NodeTransform, t: f64) -> NodeTransform {
        NodeTransform {
            origin: [
                lerp(self.origin[0], other.origin[0], t),
                lerp(self.origin[1], other.origin[1], t),
            ],
            angle: lerp(self.angle, other.angle, t),
            scale: lerp(self.scale, other.scale, t),
        }
    }

    /// Map a frame-pixel point. y points down in pixels, so a scene-space
    /// counter-clockwise angle turns the other way here.
    fn map(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = (-self.angle).sin_cos();
        let [dx, dy] = [
            (p[0] - self.origin[0]) * self.scale,
            (p[1] - self.origin[1]) * self.scale,
        ];
        [
            self.origin[0] + c * dx - s * dy,
            self.origin[1] + s * dx + c * dy,
        ]
    }

    fn apply(&self, items: &mut [DisplayItem], regions: &mut [HitRegion]) {
        map_items(items, regions, &|p| self.map(p));
    }
}

/// The centre of the box around every path point of these items (control
/// points included, which is close enough for an origin).
fn items_center(items: &[DisplayItem]) -> Option<[f64; 2]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut add = |p: &[f64; 2]| {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    };
    for item in items {
        let (DisplayItem::Fill { path, .. }
        | DisplayItem::Stroke { path, .. }
        | DisplayItem::Image { path, .. }) = item
        else {
            continue;
        };
        for cmd in &path.0 {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => add(p),
                PathCmd::QuadTo(c, p) => {
                    add(c);
                    add(p);
                }
                PathCmd::CubicTo(c1, c2, p) => {
                    add(c1);
                    add(c2);
                    add(p);
                }
                PathCmd::Close => {}
            }
        }
    }
    lo[0]
        .is_finite()
        .then(|| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
}

/// Where node `id` (or part `part` of its formula) is drawn, whole: the box
/// `[x0, y0, x1, y1]` (frame px) around its display items after its own
/// rotate/scale, any pulse on it and its group frame, as if fully created
/// and shown. A node that draws nothing itself (a group) covers its
/// members. `None` if nothing is drawn.
pub(crate) fn drawn_bounds(
    ctx: &DrawContext<'_>,
    id: &str,
    part: Option<&str>,
) -> Option<[f64; 4]> {
    drawn_bounds_at(ctx, id, part, 0)
}

fn drawn_bounds_at(
    ctx: &DrawContext<'_>,
    id: &str,
    part: Option<&str>,
    depth: u32,
) -> Option<[f64; 4]> {
    if depth > 32 {
        return None; // validation rejects group cycles; stay safe anyway
    }
    let node = ctx.node(id)?;
    let mut acc: Option<[f64; 4]> = None;
    let mut add = |b: [f64; 4]| {
        acc = Some(match acc {
            None => b,
            Some(a) => [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ],
        });
    };
    if ctx.registry.get(&node.ty).and_then(|t| t.draw).is_none() {
        for member in ctx
            .scene
            .nodes
            .iter()
            .filter(|n| n.parent.as_ref().is_some_and(|p| p.as_str() == id))
        {
            if let Some(b) = drawn_bounds_at(ctx, member.id.as_str(), None, depth + 1) {
                add(b);
            }
        }
        return acc;
    }
    let (mut items, mut regions) = (Vec::new(), Vec::new());
    let bend = ctx.bend(node);
    let rigid = ctx.registry.get(&node.ty).is_some_and(|t| t.rigid);
    for (k, state) in std::iter::once(node).chain(&node.copies).enumerate() {
        let mut whole = NodeState {
            created: 1.0,
            appear: Appear::default(),
            parts: Vec::new(),
            ..state.clone()
        };
        whole.props.insert("opacity".into(), Value::Number(1.0));
        if let (Some(b), true) = (&bend, rigid) {
            match ctx.ridden(&whole, b) {
                Some(s) => whole = s,
                None => continue,
            }
        }
        let i0 = items.len();
        let named = draw_node(ctx.registry, ctx, &whole, 1.0, &mut items, &mut regions);
        if let Some(t) = node_transform(ctx, &whole) {
            t.apply(&mut items[i0..], &mut []);
        }
        // Swollen as a pulse draws it, so what goes around it grows with it.
        pulse_drawn(ctx, node, k, &named, &mut items, i0, &mut []);
        place_items(
            &ctx.view,
            &ctx.frame(node),
            bend.as_ref().filter(|_| !rigid),
            &mut items[i0..],
            &mut [],
        );
        let range = match part {
            None => i0..items.len(),
            Some(p) => match named.iter().find(|n| n.part == p) {
                Some(n) => n.items.clone(),
                None => continue,
            },
        };
        if let Some(b) = items_bounds(&items[range]) {
            add(b);
        }
    }
    acc
}

/// A node (or part) partway in or out, `t` of the way there: faded or
/// grown about its centre by its style, and slid from `shift` (scene
/// units) away.
fn appear(
    ctx: &DrawContext<'_>,
    a: &Appear,
    t: f64,
    items: &mut [DisplayItem],
    regions: &mut [HitRegion],
) {
    let t = t.clamp(0.0, 1.0);
    match a.style {
        AppearStyle::Fade => {
            for item in items.iter_mut() {
                match item {
                    DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } => {
                        *paint = paint.fade(t);
                    }
                    DisplayItem::Image { opacity, .. } => *opacity *= t,
                    _ => {}
                }
            }
        }
        AppearStyle::Grow => {
            // From the centre, an edge's middle, or a point of the scene.
            let origin = match a.origin {
                Some(Origin::Point(p)) => Some(ctx.view.to_px(p)),
                Some(Origin::Edge(edge)) => items_bounds(items).map(|[x0, y0, x1, y1]| {
                    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                    match edge {
                        Edge::Center => [mx, my],
                        Edge::Left => [x0, my],
                        Edge::Right => [x1, my],
                        Edge::Top => [mx, y0],
                        Edge::Bottom => [mx, y1],
                    }
                }),
                None => items_center(items),
            };
            if let Some(origin) = origin {
                NodeTransform {
                    origin,
                    angle: 0.0,
                    scale: t,
                }
                .apply(items, regions);
            }
        }
        AppearStyle::Auto | AppearStyle::Write => {}
    }
    if let Some([dx, dy]) = a.shift {
        let (x, y) = (ctx.view.px(dx) * (1.0 - t), -ctx.view.px(dy) * (1.0 - t));
        map_items(items, regions, &|p| [p[0] + x, p[1] + y]);
    }
}

/// The box around every path point of these items (control points
/// included): `[x0, y0, x1, y1]` in frame px.
fn items_bounds(items: &[DisplayItem]) -> Option<[f64; 4]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for item in items {
        let (DisplayItem::Fill { path, .. }
        | DisplayItem::Stroke { path, .. }
        | DisplayItem::Image { path, .. }) = item
        else {
            continue;
        };
        for cmd in &path.0 {
            let points: &[[f64; 2]] = match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => std::slice::from_ref(p),
                PathCmd::QuadTo(c, p) => &[*c, *p],
                PathCmd::CubicTo(c1, c2, p) => &[*c1, *c2, *p],
                PathCmd::Close => &[],
            };
            for p in points {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
    }
    lo[0].is_finite().then_some([lo[0], lo[1], hi[0], hi[1]])
}

/// The outlines of these items (fills and strokes), as one shape.
fn outline_of(items: &[DisplayItem]) -> Shape {
    let mut paths = Vec::new();
    for item in items {
        if let DisplayItem::Fill { path, .. }
        | DisplayItem::Stroke { path, .. }
        | DisplayItem::Image { path, .. } = item
        {
            paths.extend(shape::from_path(path));
        }
    }
    Shape {
        paths,
        style: shape::Style::default(),
    }
}

/// Draw an indicate clip's decoration around `bounds` (frame px): a box or
/// an ellipse that draws itself on and away, a burst of rays, a highlight
/// running along `outline`, or a disc closing in.
fn decorate(
    ctx: &DrawContext<'_>,
    e: &EmphasisState,
    bounds: [f64; 4],
    outline: &Shape,
    p: &mut Painter<'_>,
) {
    let Some(paint) = Paint::parse(&e.color) else {
        return;
    };
    let q = e.progress.clamp(0.0, 1.0);
    let [x0, y0, x1, y1] = bounds;
    let center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let pad = ctx.view.px(0.08);
    let width = ctx.view.px(0.05);
    let (hw, hh) = ((x1 - x0) / 2.0 + pad, (y1 - y0) / 2.0 + pad);
    // Drawn on over the first half, drawn away over the second.
    let on_and_off = |path: shape::SubPath| {
        let s = Shape {
            paths: vec![path],
            style: shape::Style::default(),
        };
        if q < 0.5 {
            s.partial(q * 2.0)
        } else {
            s.between(q * 2.0 - 1.0, 1.0)
        }
    };
    match e.style {
        IndicateStyle::Pulse => {}
        IndicateStyle::Box => {
            let rect = shape::SubPath::rect(center, [2.0 * hw, 2.0 * hh], 0.0);
            p.stroke(shape::to_path(&on_and_off(rect)), paint, width);
        }
        IndicateStyle::Circle => {
            let r = [hw * std::f64::consts::SQRT_2, hh * std::f64::consts::SQRT_2];
            p.stroke(
                shape::to_path(&on_and_off(shape::SubPath::ellipse(center, r))),
                paint,
                width,
            );
        }
        IndicateStyle::Flash => {
            // Twelve rays: each grows out from just beyond the node, then its
            // inner end follows until it is gone.
            let r0 = hw.max(hh);
            let len = ctx.view.px(0.4);
            let (a, b) = ((q * 2.0 - 1.0).max(0.0), (q * 2.0).min(1.0));
            if b > a {
                for k in 0..12 {
                    let angle = k as f64 / 12.0 * std::f64::consts::TAU;
                    let (s, c) = angle.sin_cos();
                    let at = |t: f64| {
                        [
                            center[0] + c * (r0 + len * t),
                            center[1] + s * (r0 + len * t),
                        ]
                    };
                    p.stroke(Path::polyline(&[at(a), at(b)]), paint, width);
                }
            }
        }
        IndicateStyle::Trace => {
            // A highlight a third of the outline long runs from its start to
            // its end.
            let head = q * 1.35;
            let tail = head - 0.35;
            p.stroke(
                shape::to_path(&outline.between(tail, head)),
                paint,
                width * 1.4,
            );
        }
        IndicateStyle::Spotlight => {}
    }
}

/// A spotlight: everything but the node dims, through a hole that closes in
/// from beyond the frame to just around the node (`bounds`, frame px) over
/// the first half, then the dimming lifts.
fn spotlight(ctx: &DrawContext<'_>, e: &EmphasisState, bounds: [f64; 4], p: &mut Painter<'_>) {
    let q = e.progress.clamp(0.0, 1.0);
    let alpha = 0.6 * (q / 0.25).min(1.0).min((1.0 - q) / 0.25).max(0.0);
    if alpha <= 0.0 {
        return;
    }
    let [x0, y0, x1, y1] = bounds;
    let center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let pad = ctx.view.px(0.2);
    let small = ((x1 - x0) / 2.0 + pad).hypot((y1 - y0) / 2.0 + pad);
    let (w, h) = (f64::from(ctx.view.width), f64::from(ctx.view.height));
    let big = w.hypot(h);
    let t = (q / 0.5).min(1.0);
    let r = lerp(big, small, t * t * (3.0 - 2.0 * t));
    // The frame clockwise and the hole the other way: nonzero filling
    // leaves the hole clear.
    let mut path = Path::polyline(&[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]);
    path.0.push(PathCmd::Close);
    let hole: Vec<[f64; 2]> = (0..64)
        .map(|k| {
            let a = -(k as f64) / 64.0 * std::f64::consts::TAU;
            [center[0] + r * a.cos(), center[1] + r * a.sin()]
        })
        .collect();
    path.0.extend(Path::polyline(&hole).0);
    path.0.push(PathCmd::Close);
    p.fill(
        path,
        Paint {
            rgba: [0.0, 0.0, 0.0, alpha as f32],
        },
    );
}

/// Apply the pulses on copy `copy` of `node` to what that copy drew,
/// `items[i0..]` (frame px, before its group frame), each on the whole node
/// or on one part of its formula (`named`). A pulse on the whole node
/// moves its hit regions too. Drawing and [`drawn_bounds`] both go through
/// here, so what goes around a node sees it as drawn.
fn pulse_drawn(
    ctx: &DrawContext<'_>,
    node: &NodeState,
    copy: usize,
    named: &[ItemPart],
    items: &mut [DisplayItem],
    i0: usize,
    regions: &mut [HitRegion],
) {
    for e in
        ctx.scene.emphasis.iter().filter(|e| {
            e.style == IndicateStyle::Pulse && e.node == node.id && e.copy as usize == copy
        })
    {
        let (range, regions): (_, &mut [HitRegion]) = match &e.part {
            None => (i0..items.len(), &mut *regions),
            Some(p) => match named.iter().find(|n| &n.part == p) {
                Some(n) => (n.items.clone(), &mut []),
                None => continue,
            },
        };
        let swell = !follows_pulse(ctx, node, e);
        emphasize(e, swell, &mut items[range], regions);
    }
}

/// Whether `node` is drawn around a target (a box) that pulse `e`'s clip
/// also pulses, itself or a member of it: it already grows with the
/// target, so swelling it again would grow it twice.
fn follows_pulse(ctx: &DrawContext<'_>, node: &NodeState, e: &EmphasisState) -> bool {
    if !ctx.registry.get(&node.ty).is_some_and(|t| t.surrounds) {
        return false;
    }
    let Some(Value::Text(target)) = node.prop("target") else {
        return false;
    };
    ctx.scene
        .emphasis
        .iter()
        .any(|o| o.clip == e.clip && within(ctx, o.node.as_str(), target))
}

/// Whether node `id` is `outer` or a member of it, at any depth.
fn within(ctx: &DrawContext<'_>, id: &str, outer: &str) -> bool {
    let mut at = Some(id);
    // At most one step per node: validation rejects group cycles.
    for _ in 0..=ctx.scene.nodes.len() {
        match at {
            Some(n) if n == outer => return true,
            Some(n) => at = ctx.node(n).and_then(|s| s.parent.as_ref()).map(Id::as_str),
            None => return false,
        }
    }
    false
}

/// Apply an indicate clip to a node's drawing: swell and turn about its
/// centre (unless `swell` is false), and tint every paint towards the
/// clip's colour (alpha kept).
fn emphasize(e: &EmphasisState, swell: bool, items: &mut [DisplayItem], regions: &mut [HitRegion]) {
    // At the clip's ends nothing changes, exactly.
    if e.amount == 0.0 && e.rotate == 0.0 {
        return;
    }
    if swell && let Some(origin) = items_center(items) {
        NodeTransform {
            origin,
            angle: e.rotate.to_radians(),
            scale: lerp(1.0, e.scale, e.amount),
        }
        .apply(items, regions);
    }
    let Some(tint) = Paint::parse(&e.color) else {
        return;
    };
    let amount = e.amount.clamp(0.0, 1.0) as f32;
    for item in items.iter_mut() {
        if let DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } = item {
            for k in 0..3 {
                paint.rgba[k] += (tint.rgba[k] - paint.rgba[k]) * amount;
            }
        }
    }
}

/// Sifr's mark burnt into a frame (`sifr export --watermark`): the wordmark
/// "sıfr" in Latin Modern italic at the bottom right, translucent white, the
/// dot of its ı in saffron as in the logo. Sized by the frame's shorter side.
/// Not part of any node (an empty id).
pub fn watermark_items(width: u32, height: u32) -> Vec<DisplayItem> {
    let (w, h) = (f64::from(width), f64::from(height));
    let side = w.min(h);
    let em = side * 0.055;
    let style = crate::text::Style {
        family: crate::text::Family::Serif,
        bold: false,
        italic: true,
    };
    let word = crate::text::layout(
        "sıfr",
        &crate::text::Options {
            style,
            lenient: true,
            ..Default::default()
        },
    )
    .unwrap_or_default();
    let glyphs: Vec<_> = word
        .items
        .iter()
        .filter_map(|i| match *i {
            Item::Glyph { glyph, x, y, .. } => Some((glyph, x, y)),
            _ => None,
        })
        .collect();
    if glyphs.len() < 2 {
        return Vec::new();
    }
    let margin = side * 0.04;
    let origin = [w - margin - word.width * em, h - margin - word.depth * em];
    let mut items = Vec::new();
    let mut no_regions = Vec::new();
    let mut painter = Painter::new(Id::from(""), &mut items, &mut no_regions);
    painter.formula(
        &word,
        origin,
        em,
        Paint {
            rgba: [1.0, 1.0, 1.0, 0.6],
        },
    );
    // The ı's dot sits above its top, leaning with the italic (as make_logo.py places it).
    let (glyph, gx, gy) = glyphs[1];
    let (x0, y0, x1, y1) = crate::font::bbox_of(glyph);
    let x_height = y1 - y0;
    let centre = [
        origin[0] + (gx + (x0 + x1) / 2.0 + x_height * 0.2) * em,
        origin[1] - (gy + y1 + x_height * 0.3) * em,
    ];
    painter.fill(
        Path::circle(centre, x_height * 0.15 * em),
        Paint {
            rgba: [0.886, 0.682, 0.290, 0.85],
        },
    );
    items
}

/// A caption burnt into a frame: its lines centred near the bottom, white
/// on a translucent dark box. Not part of any node (an empty id).
pub fn caption_items(text: &str, width: u32, height: u32) -> Vec<DisplayItem> {
    let (w, h) = (f64::from(width), f64::from(height));
    // A frame narrower than 16:9 (vertical, square) sizes captions by its
    // shorter side and wraps them to its width.
    let narrow = w * 9.0 < h * 16.0;
    let em = if narrow { w.min(h) * 0.045 } else { h * 0.045 };
    let lines: Vec<Formula> = if narrow {
        text.lines()
            .flat_map(|line| crate::text::caption_lines(line, w * 0.9 / em))
            .collect()
    } else {
        text.lines().map(typeset::caption_line).collect()
    };
    if lines.is_empty() {
        return Vec::new();
    }
    let line_height = em * 1.3;
    let widest = lines.iter().map(|f| f.width).fold(0.0, f64::max) * em;
    let pad = em * 0.4;
    let bottom = h * 0.94;
    let top = bottom - line_height * lines.len() as f64 - pad * 2.0;
    let mut items = Vec::new();
    let node = Id::from("");
    let mut no_regions = Vec::new();
    let mut painter = Painter::new(node.clone(), &mut items, &mut no_regions);
    painter.fill(
        Path::rect(
            w / 2.0 - widest / 2.0 - pad,
            top,
            widest + pad * 2.0,
            bottom - top,
        ),
        Paint {
            rgba: [0.0, 0.0, 0.0, 0.6],
        },
    );
    for (i, line) in lines.iter().enumerate() {
        let baseline = top + pad + line_height * (i as f64 + 0.78);
        let origin = [w / 2.0 - line.width * em / 2.0, baseline];
        painter.formula(line, origin, em, Paint::WHITE);
    }
    items
}
