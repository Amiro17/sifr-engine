//! An owned editing session: registry, document and undo history together.
//!
//! This is the one type the WebAssembly bindings and the CLI share. Its
//! document is always valid: loading or applying something invalid returns a
//! [`Problem`] and leaves the session as it was.
//!
//! A session validates its document once, when it changes, and keeps what
//! that prepared ([`Prepared`]): asking for a frame never validates again.
//! It also keeps the frame it drew last, so the questions an editor asks
//! about one frame (its display list, its handles, what is under the
//! pointer) evaluate and draw it once.

use serde::{Deserialize, Serialize};

use std::sync::{Arc, Mutex};

use crate::compile::{Compiled, Prepared, prepare};
use crate::display::DisplayList;
use crate::document::{ClipKind, Document, Id, Value};
use crate::edit::{self, Drag3, EditTarget};
use crate::error::{OpError, Problem, ValidationError};
use crate::expr;
use crate::hit;
use crate::ops::{History, Transaction};
use crate::registry::Registry;
use crate::scene::SceneState;
use crate::space::Lock;
use crate::world::{self, Move, World};

pub struct Session {
    registry: Registry,
    doc: Document,
    history: History,
    /// Files the host has handed over (images, SVG files); not part of the
    /// document.
    assets: std::sync::Arc<crate::assets::Assets>,
    /// What validating `doc` prepared; replaced whenever `doc` is.
    prepared: Arc<Prepared>,
    /// The frame evaluated and drawn last; forgotten when the document or
    /// the files change.
    shown: Mutex<Shown>,
    /// The editor's own viewpoint into a 3D view (see [`crate::world`]):
    /// the canvas's questions see the scene through it.
    world: Option<World>,
}

/// What a session keeps of the last frame it was asked about.
#[derive(Default)]
struct Shown {
    /// The scene at a frame.
    scene: Option<(u32, Arc<SceneState>)>,
    /// The scene at a frame through the world's viewpoint, when the
    /// session has one.
    seen: Option<(u32, Arc<SceneState>)>,
    /// The canvas's drawing: through the world's viewpoint, if any.
    drawing: Option<Drawn>,
    /// The frame as the video shows it, while the canvas shows the world.
    plain: Option<Drawn>,
}

/// A drawing a session keeps: the frame size it was made for, the still run
/// of frames it holds for (first and last, see [`Prepared::still`]), and
/// the drawing.
struct Drawn {
    size: (u32, u32),
    run: (u32, u32),
    drawing: Arc<crate::draw::Drawing>,
}

impl Session {
    /// A session over a valid document.
    pub fn new(registry: Registry, doc: Document) -> Result<Session, Problem> {
        let prepared = match prepare(&registry, &doc) {
            Ok(prepared) => Arc::new(prepared),
            Err(e) => return Err(explain(&e, &registry, &doc)),
        };
        Ok(Session {
            registry,
            doc,
            history: History::new(),
            assets: Default::default(),
            prepared,
            shown: Mutex::default(),
            world: None,
        })
    }

    /// Take a new document with what validating it prepared. A world
    /// viewpoint whose view is gone goes with it.
    fn replace(&mut self, doc: Document, prepared: Prepared) {
        self.doc = doc;
        self.prepared = Arc::new(prepared);
        if self
            .world
            .as_ref()
            .is_some_and(|w| w.check(&self.doc).is_err())
        {
            self.world = None;
        }
        self.forget();
    }

    /// Drop the frame kept from before: the document or a file changed.
    fn forget(&mut self) {
        *self.shown.get_mut().unwrap_or_else(|e| e.into_inner()) = Shown::default();
    }

    /// Parse and validate a document with the built-in node types.
    pub fn from_json(json: &str) -> Result<Session, Problem> {
        Session::new(Registry::builtin(), parse(json)?)
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn to_json(&self) -> String {
        self.doc.to_json().expect("documents always serialise")
    }

    /// Replace the document (e.g. after the file changed on disk). Clears
    /// the undo history. On error the old document stays.
    pub fn load_json(&mut self, json: &str) -> Result<(), Problem> {
        let doc = parse(json)?;
        let prepared = match prepare(&self.registry, &doc) {
            Ok(prepared) => prepared,
            Err(e) => return Err(explain(&e, &self.registry, &doc)),
        };
        self.replace(doc, prepared);
        self.history = History::new();
        Ok(())
    }

    /// Apply a transaction as one undo step and return its inverse.
    pub fn apply(&mut self, tx: &Transaction) -> Result<Transaction, Problem> {
        match self.history.apply_prepared(&self.registry, &self.doc, tx) {
            Ok((doc, prepared)) => {
                self.replace(doc, prepared);
                Ok(self.history.last_inverse().cloned().unwrap_or_default())
            }
            Err(e) => Err(explain_op(&e, &self.registry, &self.doc)),
        }
    }

    /// Replace the last undo step with `tx`: the same as undoing it and
    /// applying `tx`, but validated once. A gesture (a drag) is one
    /// [`Session::apply`] and then one of these for every further move, so
    /// it stays one undo step. With nothing to undo it is
    /// [`Session::apply`]. Returns the new step's inverse; on an error
    /// nothing changes and the last step stays.
    pub fn amend(&mut self, tx: &Transaction) -> Result<Transaction, Problem> {
        match self.history.amend_prepared(&self.registry, &self.doc, tx) {
            Ok((doc, prepared)) => {
                self.replace(doc, prepared);
                Ok(self.history.last_inverse().cloned().unwrap_or_default())
            }
            Err(e) => Err(explain_op(&e, &self.registry, &self.doc)),
        }
    }

    /// [`Session::amend`] from transaction JSON (see
    /// [`Session::apply_json`]).
    pub fn amend_json(&mut self, json: &str) -> Result<Transaction, Problem> {
        let tx = parse_transaction(json)?;
        self.amend(&tx)
    }

    /// [`Session::apply`] from transaction JSON (`{"ops": [...]}`), or a single
    /// op object, or an array of ops.
    pub fn apply_json(&mut self, json: &str) -> Result<Transaction, Problem> {
        let tx = parse_transaction(json)?;
        self.apply(&tx)
    }

    /// Undo the last transaction. `false` if there was nothing to undo.
    pub fn undo(&mut self) -> Result<bool, Problem> {
        self.step(true)
    }

    /// Redo the last undone transaction. `false` if there was nothing to redo.
    pub fn redo(&mut self) -> Result<bool, Problem> {
        self.step(false)
    }

    fn step(&mut self, undo: bool) -> Result<bool, Problem> {
        match self.history.step_prepared(&self.registry, &self.doc, undo) {
            Ok(Some((doc, prepared))) => {
                self.replace(doc, prepared);
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(e) => Err(explain_op(&e, &self.registry, &self.doc)),
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// The document ready to evaluate. It was validated when it was loaded
    /// or last changed, so this costs nothing and never fails; it returns a
    /// `Result` because it used to validate.
    pub fn compiled(&self) -> Result<Compiled<'_>, Problem> {
        let mut c = Compiled::of(&self.registry, &self.doc, self.prepared.clone());
        c.assets = self.assets.clone();
        Ok(c)
    }

    /// What validating the document prepared: its timing, and which frames
    /// repeat the one before (see [`Prepared::still`]).
    pub fn prepared(&self) -> &Prepared {
        &self.prepared
    }

    /// Hand over a bitmap file (PNG or JPEG) for `image` nodes with this
    /// `src`: its size comes from its header, and SVG output embeds it. A
    /// file that is neither is recorded as failed and the problem returned
    /// (code `asset`).
    pub fn set_image(&mut self, src: &str, bytes: Vec<u8>) -> Result<(), Problem> {
        self.forget();
        let assets = std::sync::Arc::make_mut(&mut self.assets);
        match crate::assets::image_size(&bytes) {
            Some(size) => {
                assets.problems.remove(src);
                assets.sizes.insert(src.to_owned(), size);
                assets
                    .bytes
                    .insert(src.to_owned(), std::sync::Arc::new(bytes));
                Ok(())
            }
            None => {
                let message = "not a PNG or JPEG file (or its size cannot be read)";
                assets.problems.insert(src.to_owned(), message.to_owned());
                Err(Problem::new("asset", format!("`{src}`: {message}")))
            }
        }
    }

    /// A bitmap's bytes, if the host handed them over.
    pub fn image_bytes(&self, src: &str) -> Option<&[u8]> {
        self.assets.bytes.get(src).map(|b| b.as_slice())
    }

    /// Hand over a bitmap's size in pixels only (for `image` nodes with this
    /// `src`), when the host draws it itself (the editor).
    pub fn set_image_size(&mut self, src: &str, width: f64, height: f64) {
        self.forget();
        let assets = std::sync::Arc::make_mut(&mut self.assets);
        assets.problems.remove(src);
        assets.sizes.insert(src.to_owned(), [width, height]);
    }

    /// Hand over an SVG file's text (for `svg` nodes with this `src`). A
    /// file the parser refuses is recorded as failed and the problem
    /// returned (code `asset`).
    pub fn set_svg(&mut self, src: &str, text: &str) -> Result<(), Problem> {
        self.forget();
        let assets = std::sync::Arc::make_mut(&mut self.assets);
        match crate::svgfile::parse(text) {
            Ok(image) => {
                assets.problems.remove(src);
                assets
                    .vectors
                    .insert(src.to_owned(), std::sync::Arc::new(image));
                Ok(())
            }
            Err(message) => {
                assets.vectors.remove(src);
                assets.problems.insert(src.to_owned(), message.clone());
                Err(Problem::new("asset", format!("`{src}`: {message}"))
                    .with_hint("SVG files may hold paths and basic shapes with flat colours; text, gradients, <use>, clip paths, masks and <style> are not supported"))
            }
        }
    }

    /// Record that a file could not be read (not found, unreadable).
    pub fn set_asset_problem(&mut self, src: &str, message: &str) {
        self.forget();
        std::sync::Arc::make_mut(&mut self.assets)
            .problems
            .insert(src.to_owned(), message.to_owned());
    }

    /// The files the document draws, with whether each has been handed
    /// over. A font file counts as failed when its text needs a character
    /// neither it nor the bundled faces have.
    pub fn assets(&self) -> Vec<crate::assets::AssetInfo> {
        use crate::assets::{AssetInfo, AssetKind};
        use crate::document::Prop;
        let mut out: Vec<AssetInfo> = Vec::new();
        for node in &self.doc.nodes {
            let Some(ty) = self.registry.get(&node.ty) else {
                continue;
            };
            for &(prop, kind) in &ty.assets {
                let Some(Prop::Const(Value::Text(src))) = node.props.get(prop) else {
                    continue;
                };
                if let Some(info) = out.iter_mut().find(|a| &a.src == src) {
                    info.nodes.push(node.id.to_string());
                    continue;
                }
                let (status, problem, size) = if let Some(p) = self.assets.problems.get(src) {
                    ("failed", Some(p.clone()), None)
                } else {
                    let ready = match kind {
                        AssetKind::Image => self.assets.sizes.get(src).map(|s| Some(*s)),
                        AssetKind::Vector => self
                            .assets
                            .vectors
                            .get(src)
                            .map(|v| Some([v.width, v.height])),
                        AssetKind::Font => self.assets.fonts.get(src).map(|_| None),
                    };
                    match ready {
                        Some(size) => ("ready", None, size),
                        None => ("missing", None, None),
                    }
                };
                out.push(AssetInfo {
                    src: src.clone(),
                    kind,
                    nodes: vec![node.id.to_string()],
                    status: status.into(),
                    problem,
                    size,
                });
            }
        }
        // Text in a font file: every character must be in it or in the
        // bundled faces.
        for info in out
            .iter_mut()
            .filter(|a| a.kind == AssetKind::Font && a.status == "ready")
        {
            for id in info.nodes.clone() {
                let Some(node) = self.doc.nodes.iter().find(|n| n.id.as_str() == id) else {
                    continue;
                };
                let Some(ty) = self.registry.get(&node.ty) else {
                    continue;
                };
                let get = |n: &str| match node.props.get(n) {
                    Some(Prop::Const(v)) => Some(v.clone()),
                    Some(Prop::Expr(_)) => None,
                    None => ty.prop_spec(n).and_then(|s| s.default.clone()),
                };
                let options = crate::text::options(&get, false, Some(&self.assets));
                for spec in ty
                    .props
                    .iter()
                    .filter(|s| s.ty == crate::registry::ValueType::Label)
                {
                    let Some(Prop::Const(Value::Text(text))) = node.props.get(&spec.name) else {
                        continue;
                    };
                    if let Err(e) = crate::text::layout(text, &options) {
                        info.status = "failed".into();
                        info.problem = Some(format!("node `{id}`: {e}"));
                    }
                }
            }
        }
        out
    }

    /// Hand over a font file's bytes (TrueType or OpenType, for text whose
    /// `fontFile` is `src`). A file that is not a font is recorded as
    /// failed and the problem returned (code `asset`).
    pub fn set_font(&mut self, src: &str, bytes: &[u8]) -> Result<(), Problem> {
        self.forget();
        let assets = std::sync::Arc::make_mut(&mut self.assets);
        match crate::font::register_face(bytes) {
            Ok(face) => {
                assets.problems.remove(src);
                assets.fonts.insert(src.to_owned(), face);
                Ok(())
            }
            Err(message) => {
                assets.fonts.remove(src);
                assets.problems.insert(src.to_owned(), message.clone());
                Err(Problem::new("asset", format!("`{src}`: {message}")))
            }
        }
    }

    pub fn total_frames(&self) -> u32 {
        self.prepared.timeline.total_frames()
    }

    /// The resolved scene at a frame.
    pub fn evaluate(&self, frame: u32) -> Result<SceneState, Problem> {
        Ok((*self.scene(frame)?).clone())
    }

    /// The resolved scene at a frame, shared: asking again for the same
    /// frame gives the one already worked out.
    pub fn scene(&self, frame: u32) -> Result<Arc<SceneState>, Problem> {
        let frame = self.prepared.timeline.clamp(frame);
        let kept = |shown: &Shown| match &shown.scene {
            Some((f, scene)) if *f == frame => Some(scene.clone()),
            _ => None,
        };
        if let Some(scene) = kept(&self.shown.lock().unwrap_or_else(|e| e.into_inner())) {
            return Ok(scene);
        }
        let scene = Arc::new(
            self.compiled()?
                .evaluate(frame)
                .map_err(|e| Problem::from(&e))?,
        );
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).scene = Some((frame, scene.clone()));
        Ok(scene)
    }

    /// The display list at a frame, for a frame size in pixels.
    pub fn display_list(
        &self,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<DisplayList, Problem> {
        Ok(self.drawing(frame, width, height)?.list.clone())
    }

    /// The display list and hit regions at a frame, shared. Asking again
    /// for that frame and size, or for another frame of the same still run
    /// (see [`Prepared::still`]), gives the drawing already made.
    pub fn drawing(
        &self,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<Arc<crate::draw::Drawing>, Problem> {
        let frame = self.prepared.timeline.clamp(frame);
        let size = (width, height);
        let kept = |shown: &Shown| match &shown.drawing {
            Some(d) if d.size == size && (d.run.0..=d.run.1).contains(&frame) => {
                Some(d.drawing.clone())
            }
            _ => None,
        };
        if let Some(drawing) = kept(&self.shown.lock().unwrap_or_else(|e| e.into_inner())) {
            return Ok(drawing);
        }
        let scene = self.canvas_scene(frame)?;
        let mut drawing = crate::draw::build_drawing(&self.registry, &scene, width, height);
        // The video's camera, standing in the world.
        if let Some(world) = &self.world {
            let real = self.scene(frame)?;
            if let Some(rig) = world::rig(&self.registry, &real, world.view.as_str(), width, height)
            {
                drawing.list.items.extend(world::draw_rig(
                    &self.registry,
                    &scene,
                    world,
                    &rig,
                    width,
                    height,
                ));
            }
        }
        let drawing = Arc::new(drawing);
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).drawing = Some(Drawn {
            size,
            run: self.prepared.still(frame),
            drawing: drawing.clone(),
        });
        Ok(drawing)
    }

    /// The frame as the video shows it, whatever the canvas shows: the
    /// same as [`Session::drawing`] without a world viewpoint, and the
    /// preview beside the world view with one.
    pub fn preview(
        &self,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<Arc<crate::draw::Drawing>, Problem> {
        if self.world.is_none() {
            return self.drawing(frame, width, height);
        }
        let frame = self.prepared.timeline.clamp(frame);
        let size = (width, height);
        let kept = |shown: &Shown| match &shown.plain {
            Some(d) if d.size == size && (d.run.0..=d.run.1).contains(&frame) => {
                Some(d.drawing.clone())
            }
            _ => None,
        };
        if let Some(drawing) = kept(&self.shown.lock().unwrap_or_else(|e| e.into_inner())) {
            return Ok(drawing);
        }
        let scene = self.scene(frame)?;
        let drawing = Arc::new(crate::draw::build_drawing(
            &self.registry,
            &scene,
            width,
            height,
        ));
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).plain = Some(Drawn {
            size,
            run: self.prepared.still(frame),
            drawing: drawing.clone(),
        });
        Ok(drawing)
    }

    /// The scene at a frame as the canvas shows it: through the world's
    /// viewpoint when the session has one.
    fn canvas_scene(&self, frame: u32) -> Result<Arc<SceneState>, Problem> {
        let Some(world) = &self.world else {
            return self.scene(frame);
        };
        let frame = self.prepared.timeline.clamp(frame);
        let kept = |shown: &Shown| match &shown.seen {
            Some((f, scene)) if *f == frame => Some(scene.clone()),
            _ => None,
        };
        if let Some(scene) = kept(&self.shown.lock().unwrap_or_else(|e| e.into_inner())) {
            return Ok(scene);
        }
        let scene = Arc::new(world::look(&*self.scene(frame)?, world));
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).seen = Some((frame, scene.clone()));
        Ok(scene)
    }

    /// The editor's own viewpoint into a 3D view, or `None` (the default)
    /// for the frame as the video shows it. See [`crate::world`]: with one,
    /// the canvas's questions ([`Session::drawing`], [`Session::handles`],
    /// picking, snapping and drags) see the world through it, and the
    /// video's camera stands in it with the handles `eye` and `target`.
    /// The document, lint, SVG and [`Session::preview`] are untouched.
    pub fn set_world(&mut self, world: Option<World>) -> Result<(), Problem> {
        if let Some(w) = &world {
            w.check(&self.doc)?;
        }
        if self.world != world {
            self.world = world;
            let shown = self.shown.get_mut().unwrap_or_else(|e| e.into_inner());
            shown.seen = None;
            shown.drawing = None;
        }
        Ok(())
    }

    /// The world viewpoint, if the canvas has one.
    pub fn world(&self) -> Option<&World> {
        self.world.as_ref()
    }

    /// A viewpoint to start a world view of `view` (a 3D view, or a node
    /// drawn in one) from at `frame`: the video's camera seen from a little
    /// to the side and further back, so both it and what it sees show.
    pub fn world_start(
        &self,
        view: &str,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<World, Problem> {
        let id = self.view_of(view)?;
        let scene = self.scene(frame)?;
        world::start(&self.registry, &scene, id.as_str(), width, height).ok_or_else(|| {
            Problem::new("invalid", format!("`{id}` has no camera to look around"))
                .with_hint("give the view a scale above 0")
        })
    }

    /// `from` slid by `delta` frame pixels: what was under the pointer at
    /// the target's depth follows it.
    pub fn pan_world(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        delta: [f64; 2],
        from: &World,
    ) -> Result<World, Problem> {
        let scene = self.scene(frame)?;
        let px = crate::draw::View::of(&scene, width, height);
        let view = from.view.as_str();
        let state = scene
            .node(view)
            .ok_or_else(|| Problem::new("not-found", format!("no node `{view}`")))?;
        let ctx = crate::draw::DrawContext {
            scene: &scene,
            view: px,
            registry: &self.registry,
        };
        // In the view's own coordinates, so a view in a turned or scaled
        // group slides with the pointer too.
        let local = |p: [f64; 2]| ctx.unplace(state, px.from_px(p));
        let (Some(a), Some(b)) = (local([0.0, 0.0]), local(delta)) else {
            return Ok(from.clone());
        };
        Ok(from.pan([b[0] - a[0], b[1] - a[1]]))
    }

    /// The transaction putting the video's camera where the world
    /// viewpoint looks from: at `frame`, or as a camera move (see
    /// [`crate::world::to_view`]).
    pub fn camera_to_view_tx(&self, frame: u32, mv: Option<&Move>) -> Result<Transaction, Problem> {
        let world = self.world.as_ref().ok_or_else(|| {
            Problem::new("invalid", "there is no world view to take the camera to")
                .with_hint("look into a 3D view first (set_world)")
        })?;
        world::to_view(&self.compiled()?, world, frame, mv)
    }

    /// [`Session::compiled`], for the canvas's edits: drags see the scene
    /// through the world's viewpoint.
    fn compiled_seen(&self) -> Result<Compiled<'_>, Problem> {
        let mut c = self.compiled()?;
        c.world = self.world.clone();
        Ok(c)
    }

    /// Whether `node.prop` is a handle of the video's camera in the world
    /// view.
    fn camera_handle(&self, node: &str, prop: &str) -> Option<&World> {
        self.world
            .as_ref()
            .filter(|w| w.view == node && (prop == "eye" || prop == "target"))
    }

    /// The frame as an SVG document, as the video shows it.
    pub fn svg(&self, frame: u32, width: u32, height: u32) -> Result<String, Problem> {
        Ok(crate::svg::to_svg_with(
            &self.preview(frame, width, height)?.list,
            &|src| self.image_href(src),
        ))
    }

    /// Where SVG output finds an image: a `data:` URL embedding it if the
    /// host handed its bytes over, else its `src`.
    pub fn image_href(&self, src: &str) -> String {
        self.assets
            .bytes
            .get(src)
            .and_then(|b| crate::assets::data_url(b))
            .unwrap_or_else(|| src.to_owned())
    }

    /// Turn a frame spec into a frame number. Accepts `130` (a frame),
    /// `2.5s` (seconds), `b2` (a beat's first frame), `b2+30` (frames into a
    /// beat), `b2@0.5` (a fraction of the way through a beat) and `end` (the
    /// last frame).
    pub fn resolve_frame(&self, spec: &str) -> Result<u32, Problem> {
        let timeline = &self.prepared.timeline;
        let spec = spec.trim();
        let last = timeline.total_frames().saturating_sub(1);
        let bad = || {
            Problem::new("frame", format!("cannot read frame `{spec}`"))
                .with_hint("use 130, 2.5s, b2, b2+30, b2@0.5 or end")
        };
        if spec == "end" || spec == "last" {
            return Ok(last);
        }
        if let Ok(n) = spec.parse::<u32>() {
            return Ok(n);
        }
        if let Some(secs) = spec.strip_suffix('s').and_then(|s| s.parse::<f64>().ok()) {
            if secs >= 0.0 && secs.is_finite() {
                return Ok((secs * f64::from(self.doc.fps)).round() as u32);
            }
            return Err(bad());
        }
        let (beat, rest) = match spec.find(['+', '@']) {
            Some(i) => (&spec[..i], &spec[i..]),
            None => (spec, ""),
        };
        let Some(index) = self.doc.beats.iter().position(|b| b.id == beat) else {
            let beats: Vec<&str> = self.doc.beats.iter().map(|b| b.id.as_str()).collect();
            return Err(bad().with_hint(format!(
                "use 130, 2.5s, b2, b2+30, b2@0.5 or end; beats are: {}",
                beats.join(", ")
            )));
        };
        let start = timeline.beat_starts()[index];
        let frames = self.doc.beats[index].frames;
        if let Some(n) = rest.strip_prefix('+') {
            let n: u32 = n.parse().map_err(|_| bad())?;
            Ok(start.saturating_add(n))
        } else if let Some(t) = rest.strip_prefix('@') {
            let t: f64 = t.parse().map_err(|_| bad())?;
            if !(0.0..=1.0).contains(&t) {
                return Err(bad());
            }
            Ok(start + ((f64::from(frames) * t).round() as u32).min(frames - 1))
        } else {
            Ok(start)
        }
    }

    /// A summary of the timeline and contents, for tools and agents.
    pub fn info(&self) -> Result<Info, Problem> {
        let timeline = &self.prepared.timeline;
        let fps = self.doc.fps;
        let total = timeline.total_frames();
        let starts = timeline.beat_starts();
        let spans = timeline.spans();
        let mut parts = crate::compile::all_parts(&self.registry, &self.doc).into_iter();
        let mut span_index = 0;
        let beats = self
            .doc
            .beats
            .iter()
            .enumerate()
            .map(|(bi, beat)| BeatInfo {
                id: beat.id.clone(),
                name: beat.name.clone(),
                start: starts[bi],
                end: starts[bi] + beat.frames,
                frames: beat.frames,
                clips: beat
                    .clips
                    .iter()
                    .map(|clip| {
                        let span = spans[span_index];
                        span_index += 1;
                        ClipInfo {
                            id: clip.id.clone(),
                            start: span.start,
                            end: span.end,
                            summary: summarize(&clip.kind),
                            after: clip.after.clone(),
                            with: clip.with.clone(),
                            plays: clip.kind.repeat(),
                        }
                    })
                    .collect(),
                moves: edit::camera_moves(&self.registry, &self.doc, timeline, bi),
            })
            .collect();
        Ok(Info {
            fps,
            total_frames: total,
            seconds: f64::from(total) / f64::from(fps),
            params: self
                .doc
                .params
                .iter()
                .map(|p| ParamInfo {
                    id: p.id.clone(),
                    value: p.value.clone(),
                })
                .collect(),
            nodes: self
                .doc
                .nodes
                .iter()
                .map(|n| NodeInfo {
                    id: n.id.clone(),
                    ty: n.ty.clone(),
                    parts: parts.next().unwrap_or_default(),
                })
                .collect(),
            beats,
            cues: self
                .doc
                .audio
                .iter()
                .flat_map(|t| {
                    crate::captions::marks(t.caption.as_deref().unwrap_or(""))
                        .into_iter()
                        .map(move |m| format!("{}.{}", t.id, m.name))
                })
                .collect(),
            assets: self.assets(),
        })
    }
}

/// Editing and direct manipulation. These build transactions without
/// applying them (except [`Session::set_value`]), so an editor can turn a
/// whole gesture into one undo step.
impl Session {
    /// Where an edit of `path` (`a` or `dot.pos`) at `frame` would land.
    pub fn edit_target(&self, path: &str, frame: u32) -> Result<EditTarget, Problem> {
        let path = edit::parse_path(path)?;
        Ok(edit::edit_target(&self.compiled()?, &path, frame))
    }

    /// The transaction that makes `path` show `value` at `frame`.
    pub fn set_value_tx(
        &self,
        path: &str,
        frame: u32,
        value: Value,
    ) -> Result<Transaction, Problem> {
        let path = edit::parse_path(path)?;
        edit::set_value(&self.compiled()?, &path, frame, value)
    }

    /// Make `path` show `value` at `frame`, as one undo step. Returns the
    /// inverse transaction.
    pub fn set_value(
        &mut self,
        path: &str,
        frame: u32,
        value: Value,
    ) -> Result<Transaction, Problem> {
        let tx = self.set_value_tx(path, frame, value)?;
        self.apply(&tx)
    }

    /// The transaction that drags handle `prop` of `node` to pixel `px` in a
    /// `width` x `height` frame.
    pub fn drag_tx(
        &self,
        node: &str,
        prop: &str,
        frame: u32,
        width: u32,
        height: u32,
        px: [f64; 2],
    ) -> Result<Transaction, Problem> {
        self.drag3_tx(node, prop, frame, width, height, px, &Drag3::default())
    }

    /// [`Session::drag_tx`], saying how a 3D handle moves: kept at its
    /// depth, on an axis or in a plane, snapped, from where the gesture
    /// began.
    #[allow(clippy::too_many_arguments)]
    pub fn drag3_tx(
        &self,
        node: &str,
        prop: &str,
        frame: u32,
        width: u32,
        height: u32,
        px: [f64; 2],
        how: &Drag3,
    ) -> Result<Transaction, Problem> {
        if let Some(world) = self.camera_handle(node, prop) {
            return world::drag_camera(
                &self.compiled()?,
                world,
                prop,
                frame,
                (width, height),
                px,
                how,
            );
        }
        edit::drag(
            &self.compiled_seen()?,
            &self.registry,
            node,
            prop,
            frame,
            (width, height),
            px,
            how,
        )
    }

    /// The transaction adding a node of type `ty`, placed at `at` (scene units).
    pub fn add_node_tx(&self, ty: &str, at: Option<[f64; 2]>) -> Result<Transaction, Problem> {
        edit::add_node(&self.registry, &self.doc, ty, at)
    }

    /// The transaction removing a node and the clips that refer to it.
    pub fn remove_node_tx(&self, id: &str) -> Result<Transaction, Problem> {
        edit::remove_node(&self.doc, id)
    }

    /// The transaction removing several nodes (and their clips) at once.
    pub fn remove_nodes_tx(&self, ids: &[&str]) -> Result<Transaction, Problem> {
        let mut doc = self.doc.clone();
        let mut ops = Vec::new();
        for id in ids {
            if doc.node(id).is_none() {
                continue; // already gone with an earlier one
            }
            let tx = edit::remove_node(&doc, id)?;
            doc = crate::ops::apply(&self.registry, &doc, &tx)
                .map_err(|e| Problem::from(&e))?
                .doc;
            ops.extend(tx.ops);
        }
        Ok(Transaction::labelled(
            format!("remove {}", ids.join(", ")),
            ops,
        ))
    }

    /// The transaction putting nodes into a new group at the scene origin,
    /// so nothing moves. If they all share a group, the new group goes
    /// inside it.
    pub fn group_tx(&self, ids: &[&str]) -> Result<Transaction, Problem> {
        if ids.is_empty() {
            return Err(Problem::new("invalid", "nothing to group"));
        }
        let mut parents = ids.iter().map(|id| {
            self.doc
                .node(id)
                .map(|n| n.props.get("group").cloned())
                .ok_or_else(|| Problem::new("not-found", format!("no node `{id}`")))
        });
        let first = parents.next().expect("not empty")?;
        let mut shared = first;
        for parent in parents {
            if parent? != shared {
                shared = None;
            }
        }
        // Members of a 3D view go into a group3d of that view; everything
        // else into a group.
        let view_of = |id: &str| {
            let n = self.doc.node(id)?;
            self.registry.get(&n.ty).filter(|t| t.in_space())?;
            n.props.get("view").cloned()
        };
        let views: Vec<_> = ids.iter().map(|id| view_of(id)).collect();
        let in_space = views.iter().filter(|v| v.is_some()).count();
        if in_space > 0 && (in_space < ids.len() || views.iter().any(|v| *v != views[0])) {
            return Err(Problem::new(
                "invalid",
                "these nodes cannot share a group: a group3d holds members of one 3D view, a group holds 2D nodes",
            )
            .with_hint("group the members of one view, or 2D nodes, on their own"));
        }
        let ty = if in_space > 0 { "group3d" } else { "group" };
        let tx = edit::add_bare_node(&self.registry, &self.doc, ty, None)?;
        let mut ops = tx.ops;
        let Some(crate::Op::AddNode { node, .. }) = ops.first_mut() else {
            return Err(Problem::new("internal", "addNode expected"));
        };
        if let Some(view) = views[0].clone() {
            node.props.insert("view".into(), view);
        }
        if let Some(parent) = shared {
            node.props.insert("group".into(), parent);
        }
        let group = node.id.clone();
        for id in ids {
            ops.push(crate::Op::SetProp {
                node: Id::from(*id),
                prop: "group".into(),
                value: Some(crate::document::Prop::Const(Value::Text(group.to_string()))),
            });
        }
        Ok(Transaction::labelled(
            format!("group {}", ids.join(", ")),
            ops,
        ))
    }

    /// The transaction moving clip `id` to `offset` frames into its beat,
    /// `frames` long (`None` keeps its length); see [`edit::retime_clip`].
    pub fn retime_clip_tx(
        &self,
        id: &str,
        offset: i64,
        frames: Option<i64>,
    ) -> Result<Transaction, Problem> {
        edit::retime_clip(&self.doc, id, offset, frames)
    }

    /// The transaction removing clip `id`; clips placed by it keep their
    /// place. See [`edit::remove_clip`].
    pub fn remove_clip_tx(&self, id: &str) -> Result<Transaction, Problem> {
        edit::remove_clip(&self.doc, id)
    }

    /// [`Session::retime_clip_tx`] for several clips at once (a camera
    /// move's); see [`edit::retime_clips`].
    pub fn retime_clips_tx(
        &self,
        ids: &[&str],
        offset: i64,
        frames: Option<i64>,
    ) -> Result<Transaction, Problem> {
        edit::retime_clips(&self.doc, ids, offset, frames)
    }

    /// The transaction removing the clips `ids` together; see
    /// [`edit::remove_clips`].
    pub fn remove_clips_tx(&self, ids: &[&str]) -> Result<Transaction, Problem> {
        edit::remove_clips(&self.doc, ids)
    }

    /// The camera move clip `id` belongs to, if any (see
    /// [`edit::CameraMove`]).
    pub fn camera_move(&self, id: &str) -> Option<edit::CameraMove> {
        edit::camera_move_of(&self.registry, &self.doc, &self.prepared.timeline, id)
    }

    /// The transaction making the camera move that clip `id` belongs to end
    /// where the world looks from, over the same frames with the same ease;
    /// see [`world::move_to_view`].
    pub fn move_to_view_tx(&self, id: &str) -> Result<Transaction, Problem> {
        let world = self.world.as_ref().ok_or_else(|| {
            Problem::new("invalid", "there is no world view to take the camera to")
                .with_hint("look into a 3D view first (set_world)")
        })?;
        world::move_to_view(&self.compiled()?, world, id)
    }

    /// The 3D view that turning `node` would orbit: the node itself if it is
    /// a view (it has `yaw` and `pitch`), or the view it is drawn in.
    pub fn orbit_target(&self, node: &str) -> Option<Id> {
        let n = self.doc.node(node)?;
        let ty = self.registry.get(&n.ty)?;
        if ty.prop_spec("yaw").is_some() && ty.prop_spec("pitch").is_some() {
            return Some(n.id.clone());
        }
        match n.props.get("view") {
            Some(crate::document::Prop::Const(Value::Text(v))) => Some(Id::from(v.as_str())),
            _ => None,
        }
    }

    /// The transaction turning 3D view `view` to `yaw` and `pitch` (degrees,
    /// pitch clamped to ±90) at `frame`, as one edit at that frame.
    pub fn orbit_tx(
        &self,
        view: &str,
        frame: u32,
        yaw: f64,
        pitch: f64,
    ) -> Result<Transaction, Problem> {
        let mut ops = self
            .set_value_tx(&format!("{view}.yaw"), frame, Value::Number(yaw))?
            .ops;
        ops.extend(
            self.set_value_tx(
                &format!("{view}.pitch"),
                frame,
                Value::Number(pitch.clamp(-90.0, 90.0)),
            )?
            .ops,
        );
        Ok(Transaction::labelled(format!("orbit {view}"), ops))
    }

    /// The 3D view named by `node`: the node itself or the view it is in.
    fn view_of(&self, node: &str) -> Result<Id, Problem> {
        self.orbit_target(node).ok_or_else(|| {
            let views: Vec<&str> = self
                .doc
                .nodes
                .iter()
                .filter(|n| self.orbit_target(n.id.as_str()).as_ref() == Some(&n.id))
                .map(|n| n.id.as_str())
                .collect();
            Problem::new(
                "invalid",
                format!("`{node}` is not a 3D view, nor drawn in one"),
            )
            .with_hint(if views.is_empty() {
                "add a view3d node first".to_owned()
            } else {
                format!("3D views: {}", views.join(", "))
            })
        })
    }

    /// The transaction panning 3D view `view` (or the view `view` is drawn
    /// in) by `delta` frame pixels: its `target` moves so that what is
    /// under the pointer at the target's depth follows it. `from` is the
    /// target to pan from (a gesture's start); `None` pans from the current
    /// one.
    pub fn pan_tx(
        &self,
        view: &str,
        frame: u32,
        width: u32,
        height: u32,
        delta: [f64; 2],
        from: Option<[f64; 3]>,
    ) -> Result<Transaction, Problem> {
        let id = self.view_of(view)?;
        let scene = self.scene(frame)?;
        let px = crate::draw::View::of(&scene, width, height);
        let ctx = crate::draw::DrawContext {
            scene: &scene,
            view: px,
            registry: &self.registry,
        };
        let state = scene
            .node(id.as_str())
            .ok_or_else(|| Problem::new("not-found", format!("no node `{id}`")))?;
        let camera = crate::space::Camera3::of(state)
            .ok_or_else(|| Problem::new("invalid", format!("`{id}` has no camera")))?;
        // The pointer's travel in the view's own frame (its groups').
        let back = ctx.frame(state).inverse();
        let a = back.apply(px.from_px([0.0, 0.0]));
        let b = back.apply(px.from_px(delta));
        let (dx, dy) = ((b[0] - a[0]) / camera.scale, (b[1] - a[1]) / camera.scale);
        let t = from.unwrap_or(camera.target);
        let target: Vec<f64> = (0..3)
            .map(|i| t[i] - dx * camera.right[i] - dy * camera.up[i])
            .collect();
        let tx = self.set_value_tx(&format!("{id}.target"), frame, Value::Vector(target))?;
        Ok(Transaction::labelled(format!("pan {id}"), tx.ops))
    }

    /// The transaction zooming 3D view `view` (or the view `view` is drawn
    /// in): its `scale` becomes `from` (or the current scale) times
    /// `factor`, kept between 0.01 and 1000.
    pub fn zoom_tx(
        &self,
        view: &str,
        frame: u32,
        factor: f64,
        from: Option<f64>,
    ) -> Result<Transaction, Problem> {
        let id = self.view_of(view)?;
        if !(factor.is_finite() && factor > 0.0) {
            return Err(Problem::new(
                "invalid",
                format!("zoom factor {factor} is not a positive number"),
            )
            .with_hint("2 doubles the view's scale, 0.5 halves it"));
        }
        let start = match from {
            Some(s) => s,
            None => self
                .compiled()?
                .value_at(
                    &crate::document::PropPath::node(id.as_str(), "scale"),
                    frame,
                )
                .ok()
                .and_then(|v| v.as_number())
                .unwrap_or(1.0),
        };
        let scale = (start * factor).clamp(0.01, 1000.0);
        let tx = self.set_value_tx(&format!("{id}.scale"), frame, Value::Number(scale))?;
        Ok(Transaction::labelled(format!("zoom {id}"), tx.ops))
    }

    /// The handles to move when `nodes` are dragged by their bodies: every
    /// handle of each node, except nodes that move anyway (members of a
    /// moved group, nodes attached to a moved node). In frame pixels.
    pub fn movable_handles(
        &self,
        nodes: &[&str],
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<Vec<HandleInfo>, Problem> {
        let moved = |id: &str| nodes.contains(&id);
        let carried = |id: &str| {
            // Inside a moved group (at any depth), or attached to a moved node.
            let mut at = self.doc.node(id);
            let mut depth = 0;
            while let Some(n) = at {
                if let Some(crate::document::Prop::Const(Value::Text(t))) = n.props.get("attach")
                    && moved(t)
                {
                    return true;
                }
                let Some(crate::document::Prop::Const(Value::Text(g))) = n.props.get("group")
                else {
                    return false;
                };
                if moved(g) {
                    return true;
                }
                at = self.doc.node(g);
                depth += 1;
                if depth > self.doc.nodes.len() {
                    return false;
                }
            }
            false
        };
        // In the world view, the video's camera moves as a body by where it
        // stands (see `drag_many3_tx`).
        let aim = |h: &HandleInfo| {
            self.camera_handle(h.node.as_str(), &h.prop).is_some() && h.prop != "eye"
        };
        Ok(self
            .handles(frame, width, height)?
            .into_iter()
            .filter(|h| moved(h.node.as_str()) && !carried(h.node.as_str()) && !aim(h))
            .collect())
    }

    /// The transaction dragging several handles to frame-pixel targets at
    /// once (one undo step), as `(node, prop, [x, y])`.
    pub fn drag_many_tx(
        &self,
        targets: &[(String, String, [f64; 2])],
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<Transaction, Problem> {
        let targets: Vec<DragTarget> = targets
            .iter()
            .map(|(node, prop, px)| DragTarget {
                node: node.clone(),
                prop: prop.clone(),
                pos: *px,
                from: None,
            })
            .collect();
        self.drag_many3_tx(&targets, frame, width, height, Lock::View, 0.0)
    }

    /// [`Session::drag_many_tx`] with a lock and snapping for 3D handles.
    /// In each 3D view the first constant handle leads: the view's other
    /// constant handles move by the same 3D step, so a line keeps its
    /// length and direction under perspective.
    pub fn drag_many3_tx(
        &self,
        targets: &[DragTarget],
        frame: u32,
        width: u32,
        height: u32,
        lock: Lock,
        snap: f64,
    ) -> Result<Transaction, Problem> {
        let compiled = self.compiled_seen()?;
        let mut steps: Vec<(Id, [f64; 3])> = Vec::new();
        let mut ops = Vec::new();
        for t in targets {
            let how = Drag3 {
                lock,
                snap,
                from: t.from,
            };
            if let Some(world) = self.camera_handle(&t.node, &t.prop) {
                if t.prop != "eye" {
                    ops.extend(
                        self.drag3_tx(&t.node, &t.prop, frame, width, height, t.pos, &how)?
                            .ops,
                    );
                    continue;
                }
                // Moved as a body: it slides, keeping where it looks
                // relative to where it stands, by the step it shares with
                // what moves beside it in its view.
                let shared = steps
                    .iter()
                    .find(|(v, _)| *v == world.view)
                    .map(|(_, s)| *s);
                let (tx, step) = world::slide_camera(
                    &self.compiled()?,
                    world,
                    frame,
                    (width, height),
                    t.pos,
                    &how,
                    shared,
                )?;
                if shared.is_none() {
                    steps.push((world.view.clone(), step));
                }
                ops.extend(tx.ops);
                continue;
            }
            let size = (width, height);
            let point = edit::drag_point3(
                &compiled,
                &self.registry,
                &t.node,
                &t.prop,
                frame,
                size,
                t.pos,
                &how,
            )?;
            let Some((view, from, to, group)) = point else {
                ops.extend(
                    self.drag3_tx(&t.node, &t.prop, frame, width, height, t.pos, &how)?
                        .ops,
                );
                continue;
            };
            // The step is shared in the view: inside a group3d it is the
            // step in the group's own coordinates that makes it.
            let to = match steps.iter().find(|(v, _)| *v == view) {
                Some((_, step)) => {
                    let own = if group.is_identity() {
                        *step
                    } else {
                        group
                            .inverse()
                            .ok_or_else(|| {
                                Problem::new(
                                    "not-draggable",
                                    format!(
                                        "the group of `{}` flattens space, so it cannot be moved in it",
                                        t.node
                                    ),
                                )
                            })?
                            .turn(*step)
                    };
                    [from[0] + own[0], from[1] + own[1], from[2] + own[2]]
                }
                None => {
                    let own = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                    steps.push((
                        view,
                        if group.is_identity() {
                            own
                        } else {
                            group.turn(own)
                        },
                    ));
                    to
                }
            };
            let path = format!("{}.{}", t.node, t.prop);
            ops.extend(
                self.set_value_tx(&path, frame, Value::Vector(to.to_vec()))?
                    .ops,
            );
        }
        if ops.is_empty() {
            return Err(Problem::new("not-draggable", "nothing to move")
                .with_hint("plots, areas and other nodes placed by another node move with it"));
        }
        Ok(Transaction::labelled("move", ops))
    }

    /// The transaction moving `nodes` by `delta` frame pixels, by their
    /// handles (see [`Session::movable_handles`]).
    pub fn move_by_tx(
        &self,
        nodes: &[&str],
        frame: u32,
        width: u32,
        height: u32,
        delta: [f64; 2],
    ) -> Result<Transaction, Problem> {
        self.move_by3_tx(nodes, frame, width, height, delta, Lock::View)
    }

    /// [`Session::move_by_tx`], moving 3D nodes under `lock`.
    pub fn move_by3_tx(
        &self,
        nodes: &[&str],
        frame: u32,
        width: u32,
        height: u32,
        delta: [f64; 2],
        lock: Lock,
    ) -> Result<Transaction, Problem> {
        let targets: Vec<DragTarget> = self
            .movable_handles(nodes, frame, width, height)?
            .into_iter()
            .map(|h| DragTarget {
                pos: [h.pos[0] + delta[0], h.pos[1] + delta[1]],
                node: h.node.to_string(),
                prop: h.prop,
                from: None,
            })
            .collect();
        self.drag_many3_tx(&targets, frame, width, height, lock, 0.0)
    }

    /// Snap a frame-pixel point: to another node's handle within
    /// `tolerance` px (nodes in `exclude` are skipped), else each axis to
    /// the nearest quarter scene unit within `tolerance`.
    pub fn snap(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        px: [f64; 2],
        exclude: &[&str],
        tolerance: f64,
    ) -> Result<[f64; 2], Problem> {
        let nearest = self
            .handles(frame, width, height)?
            .into_iter()
            .filter(|h| !exclude.contains(&h.node.as_str()))
            .map(|h| (h.pos, (h.pos[0] - px[0]).hypot(h.pos[1] - px[1])))
            .filter(|(_, d)| *d <= tolerance)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((pos, _)) = nearest {
            return Ok(pos);
        }
        let scene = self.scene(frame)?;
        let view = crate::draw::View::of(&scene, width, height);
        let p = view.from_px(px);
        let grid = view.to_px([(p[0] * 4.0).round() / 4.0, (p[1] * 4.0).round() / 4.0]);
        Ok([
            if (grid[0] - px[0]).abs() <= tolerance {
                grid[0]
            } else {
                px[0]
            },
            if (grid[1] - px[1]).abs() <= tolerance {
                grid[1]
            } else {
                px[1]
            },
        ])
    }

    /// The scene point (scene units) under a frame pixel, as the video's
    /// camera shows the frame, on the quarter-unit grid that drags snap to:
    /// where something dropped there lands.
    pub fn scene_point(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        px: [f64; 2],
    ) -> Result<[f64; 2], Problem> {
        let scene = self.scene(frame)?;
        let p = crate::draw::View::of(&scene, width, height).from_px(px);
        Ok([(p[0] * 4.0).round() / 4.0, (p[1] * 4.0).round() / 4.0])
    }

    /// The topmost node within `tolerance` pixels of `px`.
    pub fn pick(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        px: [f64; 2],
        tolerance: f64,
    ) -> Result<Option<Id>, Problem> {
        let drawing = self.drawing(frame, width, height)?;
        Ok(hit::pick(&drawing.list, &drawing.regions, px, tolerance))
    }

    /// The nodes drawn entirely inside the box from `a` to `b` (frame
    /// pixels, either corner first): a selection box.
    pub fn within(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        a: [f64; 2],
        b: [f64; 2],
    ) -> Result<Vec<Id>, Problem> {
        let drawing = self.drawing(frame, width, height)?;
        let area = hit::Rect {
            x: a[0].min(b[0]),
            y: a[1].min(b[1]),
            w: (a[0] - b[0]).abs(),
            h: (a[1] - b[1]).abs(),
        };
        Ok(hit::within(&drawing.list, &drawing.regions, area))
    }

    /// On-screen bounds of every drawn node, including hit regions.
    pub fn bounds(
        &self,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<Vec<hit::NodeBounds>, Problem> {
        let drawing = self.drawing(frame, width, height)?;
        Ok(hit::bounds(&drawing.list, &drawing.regions))
    }

    /// Drag handles of the visible nodes, in frame pixels.
    pub fn handles(&self, frame: u32, width: u32, height: u32) -> Result<Vec<HandleInfo>, Problem> {
        let scene = self.canvas_scene(frame)?;
        let scene = &*scene;
        let view = crate::draw::View::of(scene, width, height);
        let ctx = crate::draw::DrawContext {
            scene,
            view,
            registry: &self.registry,
        };
        let is_expression = |node: &Id, prop: &str| {
            self.doc
                .node(node.as_str())
                .is_some_and(|n| matches!(n.props.get(prop), Some(crate::document::Prop::Expr(_))))
        };
        let mut out = Vec::new();
        for node in scene.nodes.iter().filter(|n| n.visible) {
            let Some(ty) = self.registry.get(&node.ty) else {
                continue;
            };
            // The world view shows the view from inside: where it stands
            // in the frame is not its to move there.
            if self.world.as_ref().is_some_and(|w| w.view == node.id) {
                continue;
            }
            // An attached node is placed by its anchor and offset: its one
            // handle sits where it is drawn and moves the offset.
            if matches!(node.prop("attach"), Some(Value::Text(_))) {
                if let Some(p) = ctx.position(node).and_then(|p| ctx.place(node, p)) {
                    out.push(HandleInfo {
                        node: node.id.clone(),
                        prop: "offset".into(),
                        pos: view.to_px(p),
                        expression: is_expression(&node.id, "offset"),
                        view: None,
                        point: None,
                    });
                }
                continue;
            }
            // Placed along another node (a brace with a target): its ends
            // are not its own to drag.
            if matches!(node.prop("target"), Some(Value::Text(_))) && ty.prop_spec("side").is_some()
            {
                continue;
            }
            let axes = match node.prop("axes") {
                Some(Value::Text(id)) => scene.node(id).and_then(crate::draw::AxesMap::of),
                _ => None,
            };
            if let Some((view_node, camera)) = crate::space::camera_of(&ctx, node) {
                for prop in &ty.handles {
                    let Some(p) = node.prop(prop).and_then(crate::space::v3) else {
                        continue;
                    };
                    let seen = crate::space::frame_of(&ctx, node).apply(p);
                    let Some(s) = camera.project(seen).and_then(|(s, _)| ctx.place(node, s)) else {
                        continue;
                    };
                    out.push(HandleInfo {
                        node: node.id.clone(),
                        prop: prop.clone(),
                        pos: view.to_px(s),
                        expression: is_expression(&node.id, prop),
                        view: Some(view_node.id.clone()),
                        point: Some(p),
                    });
                }
                continue;
            }
            for prop in &ty.handles {
                let Some([x, y]) = node.prop(prop).and_then(|v| match v.as_vector()? {
                    [x, y] => Some([*x, *y]),
                    _ => None,
                }) else {
                    continue;
                };
                // Where it is drawn: through its group frame, or bend.
                let Some(scene_point) =
                    ctx.place(node, axes.map_or([x, y], |a| a.to_scene([x, y])))
                else {
                    continue;
                };
                out.push(HandleInfo {
                    node: node.id.clone(),
                    prop: prop.clone(),
                    pos: view.to_px(scene_point),
                    expression: is_expression(&node.id, prop),
                    view: None,
                    point: None,
                });
            }
        }
        // The video's camera in the world: where it stands and looks.
        if let Some(world) = &self.world {
            let real = self.scene(frame)?;
            if let Some(rig) = world::rig(&self.registry, &real, world.view.as_str(), width, height)
            {
                for (prop, point, pos) in
                    world::rig_handles(&self.registry, scene, world, &rig, width, height)
                {
                    out.push(HandleInfo {
                        node: world.view.clone(),
                        prop: prop.into(),
                        pos,
                        expression: false,
                        view: Some(world.view.clone()),
                        point: Some(point),
                    });
                }
            }
        }
        Ok(out)
    }
}

/// A draggable handle; see [`Session::handles`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HandleInfo {
    pub node: Id,
    pub prop: String,
    /// Position in frame pixels.
    pub pos: [f64; 2],
    /// The prop is an expression: dragging solves for the param behind it.
    pub expression: bool,
    /// For a 3D point: the view it is drawn in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<Id>,
    /// For a 3D point: its value, in the view's 3D units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<[f64; 3]>,
}

/// One handle of [`Session::drag_many3_tx`]: drag `prop` of `node` to frame
/// pixel `pos`. `from` is where a 3D handle was when the gesture began.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DragTarget {
    pub node: String,
    pub prop: String,
    pub pos: [f64; 2],
    #[serde(default)]
    pub from: Option<[f64; 3]>,
}

/// A clip's style as `"name, "`, or nothing for the default.
fn named(style: &impl Serialize, default: &str) -> String {
    serde_json::to_value(style)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| s != default)
        .map(|s| format!("{s}, "))
        .unwrap_or_default()
}

/// `.part` for a clip on a part of a formula.
fn dotted(part: &Option<String>) -> String {
    part.as_deref().map(|p| format!(".{p}")).unwrap_or_default()
}

/// ` ×3` for a clip that plays three times, ` ×2 ⇄` going there and back.
fn times(repeat: u32, alternate: bool) -> String {
    match (repeat, alternate) {
        (1, _) => String::new(),
        (n, false) => format!(" ×{n}"),
        (n, true) => format!(" ×{n} ⇄"),
    }
}

fn summarize(kind: &ClipKind) -> String {
    let ease = |e: &crate::document::Ease| {
        serde_json::to_value(e)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    match kind {
        ClipKind::Create {
            node,
            part,
            style,
            ease: e,
            ..
        } => format!(
            "create {node}{} ({}{})",
            dotted(part),
            named(style, "auto"),
            ease(e)
        ),
        ClipKind::Tween {
            target,
            to,
            ease: e,
            repeat,
            alternate,
            ..
        } => {
            format!(
                "tween {target} -> {}{} ({})",
                serde_json::to_string(to).unwrap_or_default(),
                times(*repeat, *alternate),
                ease(e)
            )
        }
        ClipKind::Morph {
            from, to, ease: e, ..
        } => format!("morph {from} -> {to} ({})", ease(e)),
        ClipKind::Indicate {
            node,
            part,
            style,
            ease: e,
            repeat,
            ..
        } => format!(
            "indicate {node}{}{} ({}{})",
            dotted(part),
            times(*repeat, false),
            named(style, "pulse"),
            ease(e)
        ),
        ClipKind::Exit {
            node,
            part,
            style,
            ease: e,
            ..
        } => format!(
            "exit {node}{} ({}{})",
            dotted(part),
            named(style, "auto"),
            ease(e)
        ),
    }
}

/// See [`Session::info`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub fps: u32,
    pub total_frames: u32,
    pub seconds: f64,
    pub params: Vec<ParamInfo>,
    pub nodes: Vec<NodeInfo>,
    pub beats: Vec<BeatInfo>,
    /// Words marked in audio captions that clips can start on, as
    /// `track.cue`.
    pub cues: Vec<String>,
    /// Files the scene draws (images, SVG files) and whether each is ready.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<crate::assets::AssetInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamInfo {
    pub id: Id,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeInfo {
    pub id: Id,
    #[serde(rename = "type")]
    pub ty: String,
    /// A formula's named parts (`\part{name}{...}`), outermost first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BeatInfo {
    pub id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub start: u32,
    pub end: u32,
    pub frames: u32,
    pub clips: Vec<ClipInfo>,
    /// Its camera moves: tweens of one camera that run together, shown and
    /// edited as one (see [`edit::CameraMove`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<edit::CameraMove>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClipInfo {
    pub id: Id,
    pub start: u32,
    pub end: u32,
    pub summary: String,
    /// The clip it starts after (at its end), if it is placed by one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Id>,
    /// The clip it starts with (at its start), if it is placed by one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<Id>,
    /// How many times it plays (a tween or a highlight with `repeat`):
    /// each play takes an equal share of `start..end`.
    #[serde(skip_serializing_if = "is_one")]
    pub plays: u32,
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

fn parse(json: &str) -> Result<Document, Problem> {
    Document::from_json(json).map_err(|e| {
        let problem = Problem::from(&e);
        if e.is_data() {
            problem.with_hint(
                "the JSON is well-formed but does not match the document format; run `sifr types` for node types and see AGENTS.md",
            )
        } else {
            problem
        }
    })
}

/// Accepts `{"label"?, "ops": [...]}`, `[op, ...]` or a single `{"op": ...}`.
pub fn parse_transaction(json: &str) -> Result<Transaction, Problem> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| Problem::from(&e))?;
    let parsed = match &value {
        serde_json::Value::Array(_) => serde_json::from_value(value).map(Transaction::new),
        serde_json::Value::Object(map) if map.contains_key("op") => {
            serde_json::from_value(value).map(|op| Transaction::new(vec![op]))
        }
        _ => serde_json::from_value(value),
    };
    parsed.map_err(|e| {
        Problem::from(&e).with_hint(
            "ops look like {\"op\": \"setProp\", \"node\": \"dot\", \"prop\": \"color\", \"value\": \"#ff0000\"}; see AGENTS.md",
        )
    })
}

/// A validation error as a [`Problem`], with a hint drawn from the document.
pub fn explain(e: &ValidationError, registry: &Registry, doc: &Document) -> Problem {
    let problem = Problem::from(e);
    let list = |items: Vec<&str>| {
        if items.is_empty() {
            "(none)".to_owned()
        } else {
            items.join(", ")
        }
    };
    let hint = match e {
        ValidationError::UnknownNodeType { .. } => Some(format!(
            "node types are: {}",
            list(registry.types().map(|t| t.name.as_str()).collect())
        )),
        ValidationError::UnknownProp { ty, .. } => registry.get(ty).map(|t| {
            format!(
                "`{ty}` props are: {}",
                list(t.props.iter().map(|p| p.name.as_str()).collect())
            )
        }),
        ValidationError::MissingProp { .. } => {
            Some("run `sifr types` to see each type's required props".into())
        }
        ValidationError::DuplicateId(_) => Some(
            "params, nodes, beats, clips and audio tracks share one set of ids: rename one of them"
                .into(),
        ),
        ValidationError::UnknownNode { .. } => Some(format!(
            "nodes are: {}",
            list(doc.nodes.iter().map(|n| n.id.as_str()).collect())
        )),
        ValidationError::UnknownParam { .. } => Some(format!(
            "params are: {}",
            list(doc.params.iter().map(|p| p.id.as_str()).collect())
        )),
        ValidationError::UnknownBeat { .. } => Some(format!(
            "beats are: {}",
            list(doc.beats.iter().map(|b| b.id.as_str()).collect())
        )),
        ValidationError::Cycle(path) if path.iter().any(|p| p.ends_with(".after") || p.ends_with(".with")) => Some(
            "clips may not start by each other in a loop: give one of them its own place in the beat (remove its `after` or `with`)"
                .into(),
        ),
        ValidationError::Cycle(_) => Some(
            "expressions may not depend on themselves; make one property in the loop a constant"
                .into(),
        ),
        ValidationError::Expr { .. } => Some(format!(
            "expressions use numbers, [x, y] vectors, + - * / ^, params by id, node props as node.prop, another node's function as node.fn(x) (e.g. parabola.fn(a)), constants pi and tau, and functions: {}",
            expr::functions().collect::<Vec<_>>().join(", ")
        )),
        ValidationError::ReservedId(_) => Some("pick another id: pi and tau are constants".into()),
        ValidationError::UnknownCue { known, .. } => Some(if known.is_empty() {
            "mark a word in an audio track's caption with brackets, e.g. \"The [slope] is 2x\", and cue it as \"track.slope\"".to_owned()
        } else {
            format!("cues are: {}", known.join(", "))
        }),
        ValidationError::UnknownClip { beat, known, .. } => {
            let own = "or give it its own place (an `offset` without `after` or `with`); to remove a clip others start by, give them theirs in the same transaction (the editor's Delete and `window.sifr.removeClip` do this)";
            Some(if known.is_empty() {
                format!("beat `{beat}` has no other clips to start by: a clip starts `after` or `with` another clip of its own beat, {own}")
            } else {
                format!("start it by another clip of beat `{beat}` ({}), {own}", known.join(", "))
            })
        }
        ValidationError::Caption { .. } => Some(
            "a delivery direction is a few words in braces, outside any [cue], e.g. \"{warmly} The [slope] is 2x\"; it reaches the voice, never the captions".into(),
        ),
        ValidationError::UnknownPart { node, known, .. } => Some(if known.is_empty() {
            format!(
                "`{node}` has no parts: name one in its TeX with \\part{{name}}{{...}}, e.g. f(x) = \\part{{rhs}}{{x^2}}"
            )
        } else {
            format!("parts of `{node}` are: {}", known.join(", "))
        }),
        ValidationError::Tex { message, .. } => Some(crate::tex::hint(message)),
        _ => None,
    };
    match hint {
        Some(h) => problem.with_hint(h),
        None => problem,
    }
}

fn explain_op(e: &OpError, registry: &Registry, doc: &Document) -> Problem {
    match e {
        OpError::Invalid(v) => explain(v, registry, doc),
        other => other.into(),
    }
}
