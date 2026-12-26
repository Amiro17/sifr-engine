//! WebAssembly bindings for the Sifr core.
//!
//! Everything crosses the boundary as JSON strings, which keeps the
//! interface small, debuggable and identical to the CLI's `--json` output.
//! Errors are thrown as the JSON of a `Problem`
//! (`{"code", "at"?, "message", "hint"?}`).

use sifr_core::{Problem, Registry, Session};
use wasm_bindgen::prelude::*;

fn thrown(p: Problem) -> JsValue {
    JsValue::from_str(&p.to_json())
}

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("serialisable")
}

/// An editing session: one valid document plus its undo history.
#[wasm_bindgen]
pub struct Engine {
    session: Session,
}

#[wasm_bindgen]
impl Engine {
    /// Load a document. Throws a Problem if it is invalid.
    #[wasm_bindgen(constructor)]
    pub fn new(json: &str) -> Result<Engine, JsValue> {
        Session::from_json(json)
            .map(|session| Engine { session })
            .map_err(thrown)
    }

    /// Replace the document, keeping this engine. Clears undo history. On
    /// error the previous document stays loaded.
    pub fn load(&mut self, json: &str) -> Result<(), JsValue> {
        self.session.load_json(json).map_err(thrown)
    }

    /// The files the document draws (images, SVG files) and whether each
    /// has been handed over, as JSON.
    pub fn assets(&self) -> String {
        serde_json::to_string(&self.session.assets()).expect("serialisable")
    }

    /// Hand over an SVG file's text. Throws a Problem (code `asset`) if the
    /// file cannot be drawn; it is then recorded as failed.
    #[wasm_bindgen(js_name = setSvg)]
    pub fn set_svg(&mut self, src: &str, text: &str) -> Result<(), JsValue> {
        self.session.set_svg(src, text).map_err(thrown)
    }

    /// Hand over a font file's bytes (TrueType or OpenType). Throws a
    /// Problem (code `asset`) if it is not a font; it is then recorded as
    /// failed.
    #[wasm_bindgen(js_name = setFont)]
    pub fn set_font(&mut self, src: &str, bytes: &[u8]) -> Result<(), JsValue> {
        self.session.set_font(src, bytes).map_err(thrown)
    }

    /// Hand over a bitmap's size in pixels.
    #[wasm_bindgen(js_name = setImageSize)]
    pub fn set_image_size(&mut self, src: &str, width: f64, height: f64) {
        self.session.set_image_size(src, width, height);
    }

    /// Record that a file could not be read.
    #[wasm_bindgen(js_name = setAssetProblem)]
    pub fn set_asset_problem(&mut self, src: &str, message: &str) {
        self.session.set_asset_problem(src, message);
    }

    /// The current document as pretty-printed JSON.
    #[wasm_bindgen(js_name = toJson)]
    pub fn to_json(&self) -> String {
        self.session.to_json()
    }

    #[wasm_bindgen(getter)]
    pub fn fps(&self) -> u32 {
        self.session.document().fps
    }

    #[wasm_bindgen(getter, js_name = totalFrames)]
    pub fn total_frames(&self) -> u32 {
        self.session.total_frames()
    }

    /// Timeline, params, nodes and clips (the CLI's `info --json`).
    pub fn info(&self) -> Result<String, JsValue> {
        self.session.info().map(|i| json(&i)).map_err(thrown)
    }

    /// The caption cues, as `[{"start", "end", "text"}]` in seconds, lines
    /// separated by `\n` (what `sifr captions` writes and an export burns
    /// in). `seconds` is a JSON object of measured track lengths by id (`{}`:
    /// a track counts its own `seconds`, or runs to the end of its beat).
    pub fn captions(&self, seconds: &str) -> Result<String, JsValue> {
        let seconds: std::collections::HashMap<String, f64> = serde_json::from_str(seconds)
            .map_err(|e| thrown(Problem::new("usage", format!("track lengths: {e}"))))?;
        let compiled = self.session.compiled().map_err(thrown)?;
        let cues: Vec<serde_json::Value> = sifr_core::captions::cues(&compiled, &seconds)
            .into_iter()
            .map(|c| serde_json::json!({"start": c.start, "end": c.end, "text": c.text}))
            .collect();
        Ok(json(&cues))
    }

    /// What the video says, in time order: each narration track's words
    /// (without cue brackets and directions) and each beat's own caption,
    /// whole: `[{"start", "end", "beat", "track"?, "text"}]` (seconds).
    /// `seconds` as for `captions`.
    pub fn transcript(&self, seconds: &str) -> Result<String, JsValue> {
        let seconds: std::collections::HashMap<String, f64> = serde_json::from_str(seconds)
            .map_err(|e| thrown(Problem::new("usage", format!("track lengths: {e}"))))?;
        let compiled = self.session.compiled().map_err(thrown)?;
        let lines: Vec<serde_json::Value> = sifr_core::captions::transcript(&compiled, &seconds)
            .into_iter()
            .map(|l| {
                let mut v = serde_json::json!({"start": l.start, "end": l.end, "beat": l.beat, "text": l.text});
                if let Some(track) = l.track {
                    v["track"] = track.into();
                }
                v
            })
            .collect();
        Ok(json(&lines))
    }

    /// The resolved scene state at a frame (the CLI's `eval`).
    pub fn scene(&self, frame: u32) -> Result<String, JsValue> {
        self.session.scene(frame).map(|s| json(&*s)).map_err(thrown)
    }

    /// What changes from frame to frame without redrawing a panel: every
    /// param's value now and the nodes that are not shown, as
    /// `{"params": {id: value}, "hidden": [id]}`. A small part of `scene`.
    pub fn shown(&self, frame: u32) -> Result<String, JsValue> {
        let scene = self.session.scene(frame).map_err(thrown)?;
        let hidden: Vec<&str> = scene
            .nodes
            .iter()
            .filter(|n| !n.visible)
            .map(|n| n.id.as_str())
            .collect();
        Ok(json(&serde_json::json!({
            "params": scene.params,
            "hidden": hidden,
        })))
    }

    /// The display list at a frame for a canvas of `width` x `height` pixels.
    #[wasm_bindgen(js_name = displayList)]
    pub fn display_list(&self, frame: u32, width: u32, height: u32) -> Result<String, JsValue> {
        self.session
            .drawing(frame, width, height)
            .map(|d| json(&d.list))
            .map_err(thrown)
    }

    /// The run of frames around `frame` in which nothing moves, as
    /// `[first, last]`: every frame of it draws the same picture, so a
    /// player draws one of them and holds it. `[frame, frame]` while
    /// something moves.
    pub fn still(&self, frame: u32) -> Vec<u32> {
        let (first, last) = self.session.prepared().still(frame);
        vec![first, last]
    }

    /// The frame as an SVG document.
    pub fn svg(&self, frame: u32, width: u32, height: u32) -> Result<String, JsValue> {
        self.session.svg(frame, width, height).map_err(thrown)
    }

    /// Apply a transaction (`{"ops": [...]}`, an array of ops, or one op)
    /// as one undo step. Returns the inverse transaction as JSON.
    pub fn apply(&mut self, transaction: &str) -> Result<String, JsValue> {
        self.session
            .apply_json(transaction)
            .map(|tx| json(&tx))
            .map_err(thrown)
    }

    /// Replace the last undo step with a transaction: the same as `undo`
    /// then `apply`, validated once. A gesture (a drag) is one `apply` and
    /// then one of these per move, so it stays one undo step. On an error
    /// nothing changes: the last step stays. Returns the inverse.
    pub fn amend(&mut self, transaction: &str) -> Result<String, JsValue> {
        self.session
            .amend_json(transaction)
            .map(|tx| json(&tx))
            .map_err(thrown)
    }

    /// Undo the last transaction; false if there was nothing to undo.
    pub fn undo(&mut self) -> Result<bool, JsValue> {
        self.session.undo().map_err(thrown)
    }

    /// Redo the last undone transaction; false if there was nothing to redo.
    pub fn redo(&mut self) -> Result<bool, JsValue> {
        self.session.redo().map_err(thrown)
    }

    #[wasm_bindgen(getter, js_name = canUndo)]
    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    #[wasm_bindgen(getter, js_name = canRedo)]
    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    /// Frame number for a spec: `130`, `2.5s`, `b2`, `b2+30`, `b2@0.5`, `end`.
    #[wasm_bindgen(js_name = resolveFrame)]
    pub fn resolve_frame(&self, spec: &str) -> Result<u32, JsValue> {
        self.session.resolve_frame(spec).map_err(thrown)
    }
}

/// Validate a document without loading it. Returns the Problem as JSON, or
/// `undefined` if the document is valid.
#[wasm_bindgen]
pub fn check(json: &str) -> Option<String> {
    Session::from_json(json).err().map(|p| p.to_json())
}

/// Every node type and property (the CLI's `types --json`).
#[wasm_bindgen]
pub fn types() -> String {
    json(&Registry::builtin().describe())
}

/// The categories a picker files node types under, in order, as JSON
/// `[{id, title, types}]`: `types` lists the category's node types in the
/// order a picker shows them (each type's `category` in `types()` names
/// one).
#[wasm_bindgen(js_name = typeCategories)]
pub fn type_categories() -> String {
    let catalogue = sifr_core::catalogue::catalogue();
    let list: Vec<serde_json::Value> = catalogue
        .categories
        .iter()
        .map(|c| {
            let types: Vec<&str> = catalogue
                .entries
                .iter()
                .filter(|e| e.category == c.id)
                .map(|e| e.ty.as_str())
                .collect();
            serde_json::json!({"id": c.id, "title": c.title, "types": types})
        })
        .collect();
    json(&list)
}

/// A node type's figure: its starter (what adding one gives) drawn as an
/// SVG document cut to what is drawn, for a picker's tile.
#[wasm_bindgen(js_name = typeFigure)]
pub fn type_figure(ty: &str) -> Result<String, JsValue> {
    sifr_core::catalogue::figure_svg(&Registry::builtin(), ty).map_err(thrown)
}

/// An expression written as TeX math, for showing it as a formula
/// (`exprTex("x^2/2")` is `\frac{x^{2}}{2}`). Thrown (code `expression`)
/// when it does not parse.
#[wasm_bindgen(js_name = exprTex)]
pub fn expr_tex(src: &str) -> Result<String, JsValue> {
    sifr_core::mathview::expr_tex(src).map_err(thrown)
}

/// TeX math drawn as an SVG document cut to what is drawn, in `color`, for
/// a field's preview. Thrown (code `tex`) for TeX the typesetter refuses.
#[wasm_bindgen(js_name = formulaSvg)]
pub fn formula_svg(src: &str, color: &str) -> Result<String, JsValue> {
    sifr_core::mathview::formula_svg(&Registry::builtin(), src, color).map_err(thrown)
}

/// TeX math set for a page of text, as JSON: `{svg, width, height, depth}`
/// (the sizes in em; `depth` is how far it reaches below the line's
/// baseline). `inline`: in text style, as `$...$` in a line of text; else
/// displayed. What the TeX does not colour itself is `currentColor`. Thrown
/// (code `tex`) for TeX the typesetter refuses.
#[wasm_bindgen(js_name = pageFormula)]
pub fn page_formula(src: &str, inline: bool) -> Result<String, JsValue> {
    let set =
        sifr_core::mathview::page_formula(&Registry::builtin(), src, inline).map_err(thrown)?;
    serde_json::to_string(&set).map_err(|e| thrown(Problem::from(&e)))
}

/// An ease's curve, for drawing it: its value at `samples` evenly spaced
/// points from 0 to 1 (both ends included). Thrown for an unknown name.
#[wasm_bindgen(js_name = easeCurve)]
pub fn ease_curve(name: &str, samples: u32) -> Result<Vec<f64>, JsValue> {
    let ease: sifr_core::document::Ease =
        serde_json::from_value(serde_json::Value::String(name.to_owned()))
            .map_err(|e| thrown(Problem::from(&e)))?;
    let n = samples.clamp(2, 1000);
    Ok((0..n)
        .map(|i| ease.apply(f64::from(i) / f64::from(n - 1)))
        .collect())
}

/// The core's version.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Editing and direct manipulation. The `*Tx` methods return a transaction
/// as JSON without applying it, so the editor can make one undo step per
/// gesture (apply on each move after undoing the previous move's step).
#[wasm_bindgen]
impl Engine {
    /// Where an edit of `path` at `frame` lands:
    /// `{"kind": "base" | "tweenEnd" | "animating", ...}`.
    #[wasm_bindgen(js_name = editTarget)]
    pub fn edit_target(&self, path: &str, frame: u32) -> Result<String, JsValue> {
        self.session
            .edit_target(path, frame)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction making `path` show `value` (JSON) at `frame`.
    #[wasm_bindgen(js_name = setValueTx)]
    pub fn set_value_tx(&self, path: &str, frame: u32, value: &str) -> Result<String, JsValue> {
        let value = serde_json::from_str(value).map_err(|e| thrown(Problem::from(&e)))?;
        self.session
            .set_value_tx(path, frame, value)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction dragging handle `prop` of `node` to pixel (x, y).
    /// `lock` says how a 3D handle moves: view (default), x, y, z, yz, xz
    /// or xy.
    #[wasm_bindgen(js_name = dragTx)]
    #[allow(clippy::too_many_arguments)]
    pub fn drag_tx(
        &self,
        node: &str,
        prop: &str,
        frame: u32,
        width: u32,
        height: u32,
        x: f64,
        y: f64,
        lock: Option<String>,
    ) -> Result<String, JsValue> {
        let how = sifr_core::edit::Drag3 {
            lock: lock_named(lock)?,
            ..Default::default()
        };
        self.session
            .drag3_tx(node, prop, frame, width, height, [x, y], &how)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// Pan a 3D view (or the view `view` is in) by (dx, dy) pixels. `from`:
    /// the target `[x, y, z]` to pan from (a gesture's start).
    #[wasm_bindgen(js_name = panTx)]
    #[allow(clippy::too_many_arguments)]
    pub fn pan_tx(
        &self,
        view: &str,
        frame: u32,
        width: u32,
        height: u32,
        dx: f64,
        dy: f64,
        from: Option<Vec<f64>>,
    ) -> Result<String, JsValue> {
        let from = match from.as_deref() {
            None => None,
            Some([x, y, z]) => Some([*x, *y, *z]),
            Some(_) => {
                return Err(thrown(sifr_core::Problem::new(
                    "invalid",
                    "`from` must be [x, y, z]",
                )));
            }
        };
        self.session
            .pan_tx(view, frame, width, height, [dx, dy], from)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// Zoom a 3D view (or the view `view` is in): scale = `from` (or the
    /// current scale) times `factor`.
    #[wasm_bindgen(js_name = zoomTx)]
    pub fn zoom_tx(
        &self,
        view: &str,
        frame: u32,
        factor: f64,
        from: Option<f64>,
    ) -> Result<String, JsValue> {
        self.session
            .zoom_tx(view, frame, factor, from)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction adding a node of type `ty` at scene point (x, y).
    #[wasm_bindgen(js_name = addNodeTx)]
    pub fn add_node_tx(&self, ty: &str, x: Option<f64>, y: Option<f64>) -> Result<String, JsValue> {
        let at = x.zip(y).map(|(x, y)| [x, y]);
        self.session
            .add_node_tx(ty, at)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction removing a node and the clips that refer to it.
    /// Layout findings (see `sifr lint`) at frame 0 and the end of every
    /// beat, judged at `width` x `height`.
    pub fn lint(&self, width: u32, height: u32) -> Result<String, JsValue> {
        let opts = sifr_core::lint::LintOptions {
            width,
            height,
            ..Default::default()
        };
        sifr_core::lint::lint(&self.session, &opts)
            .map(|f| json(&f))
            .map_err(thrown)
    }

    /// The 3D view that dragging `node` would turn, if any.
    #[wasm_bindgen(js_name = orbitTarget)]
    pub fn orbit_target(&self, node: &str) -> Option<String> {
        self.session.orbit_target(node).map(|id| id.to_string())
    }

    /// Turn a 3D view to `yaw` and `pitch` (degrees) at `frame`.
    #[wasm_bindgen(js_name = orbitTx)]
    pub fn orbit_tx(
        &self,
        view: &str,
        frame: u32,
        yaw: f64,
        pitch: f64,
    ) -> Result<String, JsValue> {
        self.session
            .orbit_tx(view, frame, yaw, pitch)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// `ids`: a JSON array of node ids.
    #[wasm_bindgen(js_name = removeNodesTx)]
    pub fn remove_nodes_tx(&self, ids: &str) -> Result<String, JsValue> {
        let ids = id_list(ids)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.session
            .remove_nodes_tx(&ids)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// `ids`: a JSON array of node ids.
    #[wasm_bindgen(js_name = groupTx)]
    pub fn group_tx(&self, ids: &str) -> Result<String, JsValue> {
        let ids = id_list(ids)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.session
            .group_tx(&ids)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// `frames` below 0 keeps the clip's length.
    #[wasm_bindgen(js_name = retimeClipTx)]
    pub fn retime_clip_tx(&self, id: &str, offset: f64, frames: f64) -> Result<String, JsValue> {
        let frames = (frames >= 0.0).then_some(frames.round() as i64);
        self.session
            .retime_clip_tx(id, offset.round() as i64, frames)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction removing clip `id`; clips placed `after` or `with`
    /// it keep their place on the timeline.
    #[wasm_bindgen(js_name = removeClipTx)]
    pub fn remove_clip_tx(&self, id: &str) -> Result<String, JsValue> {
        self.session
            .remove_clip_tx(id)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// `retimeClipTx` for several clips at once (a camera move's): `ids`
    /// is a JSON array of clip ids; `frames` below 0 keeps their lengths.
    #[wasm_bindgen(js_name = retimeClipsTx)]
    pub fn retime_clips_tx(&self, ids: &str, offset: f64, frames: f64) -> Result<String, JsValue> {
        let ids = id_list(ids)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let frames = (frames >= 0.0).then_some(frames.round() as i64);
        self.session
            .retime_clips_tx(&ids, offset.round() as i64, frames)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction removing the clips `ids` (a JSON array) together.
    #[wasm_bindgen(js_name = removeClipsTx)]
    pub fn remove_clips_tx(&self, ids: &str) -> Result<String, JsValue> {
        let ids = id_list(ids)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.session
            .remove_clips_tx(&ids)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The transaction making the camera move clip `id` belongs to end
    /// where the world view looks from (same frames, same ease).
    #[wasm_bindgen(js_name = moveToViewTx)]
    pub fn move_to_view_tx(&self, id: &str) -> Result<String, JsValue> {
        self.session
            .move_to_view_tx(id)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// `nodes`: a JSON array of node ids.
    #[wasm_bindgen(js_name = movableHandles)]
    pub fn movable_handles(
        &self,
        nodes: &str,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<String, JsValue> {
        let ids = id_list(nodes)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.session
            .movable_handles(&ids, frame, width, height)
            .map(|h| json(&h))
            .map_err(thrown)
    }

    /// `targets`: a JSON array of `{node, prop, pos: [x, y], from?: [x, y, z]}`
    /// in frame px (`from`: where a 3D handle was when the gesture began).
    /// `lock` and `snap` (px) say how 3D handles move.
    #[wasm_bindgen(js_name = dragManyTx)]
    #[allow(clippy::too_many_arguments)]
    pub fn drag_many_tx(
        &self,
        targets: &str,
        frame: u32,
        width: u32,
        height: u32,
        lock: Option<String>,
        snap: Option<f64>,
    ) -> Result<String, JsValue> {
        let targets: Vec<sifr_core::session::DragTarget> = serde_json::from_str(targets)
            .map_err(|e| thrown(sifr_core::Problem::new("json", e.to_string())))?;
        self.session
            .drag_many3_tx(
                &targets,
                frame,
                width,
                height,
                lock_named(lock)?,
                snap.unwrap_or(0.0),
            )
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// `nodes`: a JSON array of node ids.
    #[wasm_bindgen(js_name = moveByTx)]
    #[allow(clippy::too_many_arguments)]
    pub fn move_by_tx(
        &self,
        nodes: &str,
        frame: u32,
        width: u32,
        height: u32,
        dx: f64,
        dy: f64,
        lock: Option<String>,
    ) -> Result<String, JsValue> {
        let ids = id_list(nodes)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.session
            .move_by3_tx(&ids, frame, width, height, [dx, dy], lock_named(lock)?)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// Snap a frame-pixel point; `exclude`: a JSON array of node ids.
    #[allow(clippy::too_many_arguments)]
    pub fn snap(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        x: f64,
        y: f64,
        exclude: &str,
        tolerance: f64,
    ) -> Result<Vec<f64>, JsValue> {
        let ids = id_list(exclude)?;
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.session
            .snap(frame, width, height, [x, y], &ids, tolerance)
            .map(|p| p.to_vec())
            .map_err(thrown)
    }

    /// The scene point under frame pixel (x, y), on the quarter-unit grid:
    /// where something dropped there lands (see `addNodeTx`).
    #[wasm_bindgen(js_name = scenePoint)]
    pub fn scene_point(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        x: f64,
        y: f64,
    ) -> Result<Vec<f64>, JsValue> {
        self.session
            .scene_point(frame, width, height, [x, y])
            .map(|p| p.to_vec())
            .map_err(thrown)
    }

    #[wasm_bindgen(js_name = removeNodeTx)]
    pub fn remove_node_tx(&self, id: &str) -> Result<String, JsValue> {
        self.session
            .remove_node_tx(id)
            .map(|t| json(&t))
            .map_err(thrown)
    }

    /// The topmost node within `tolerance` pixels of (x, y), if any.
    pub fn pick(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        x: f64,
        y: f64,
        tolerance: f64,
    ) -> Result<Option<String>, JsValue> {
        self.session
            .pick(frame, width, height, [x, y], tolerance)
            .map(|id| id.map(|id| id.to_string()))
            .map_err(thrown)
    }

    /// The nodes drawn entirely inside the box from (x0, y0) to (x1, y1), in
    /// drawing order: a selection box. JSON: `["id", ...]`.
    #[allow(clippy::too_many_arguments)]
    pub fn within(
        &self,
        frame: u32,
        width: u32,
        height: u32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> Result<String, JsValue> {
        self.session
            .within(frame, width, height, [x0, y0], [x1, y1])
            .map(|ids| json(&ids))
            .map_err(thrown)
    }

    /// On-screen bounds of every drawn node: `[{"node", "rect": {x, y, w, h}}]`.
    pub fn bounds(&self, frame: u32, width: u32, height: u32) -> Result<String, JsValue> {
        self.session
            .bounds(frame, width, height)
            .map(|b| json(&b))
            .map_err(thrown)
    }

    /// Drag handles of visible nodes: `[{"node", "prop", "pos", "expression"}]`.
    pub fn handles(&self, frame: u32, width: u32, height: u32) -> Result<String, JsValue> {
        self.session
            .handles(frame, width, height)
            .map(|h| json(&h))
            .map_err(thrown)
    }
}

/// The world view: a 3D view seen from the editor's own viewpoint, with the
/// video's camera standing in it (see `sifr_core::world`). A viewpoint
/// crosses as JSON: `{"view", "yaw", "pitch", "target": [x, y, z],
/// "distance", "scale"}`. It is never part of the document.
#[wasm_bindgen]
impl Engine {
    /// Look into a 3D view from `world` (a viewpoint's JSON), or back at
    /// the frame (`null` or empty). With one, `displayList`, `handles`,
    /// `pick`, `within`, `bounds`, `snap` and drags see through it, and the
    /// camera's handles are `eye` and `target` of the view; `svg`, `lint`
    /// and `previewDisplayList` still show the video's frame.
    #[wasm_bindgen(js_name = setWorld)]
    pub fn set_world(&mut self, world: Option<String>) -> Result<(), JsValue> {
        let world = match world.as_deref().map(str::trim) {
            None | Some("") | Some("null") => None,
            Some(text) => Some(viewpoint(text)?),
        };
        self.session.set_world(world).map_err(thrown)
    }

    /// The viewpoint the canvas looks from, as JSON, or `undefined`.
    pub fn world(&self) -> Option<String> {
        self.session.world().map(json)
    }

    /// A viewpoint to start a world view of `view` (a 3D view or a node in
    /// one) from at `frame`: the camera seen from the side, framed.
    #[wasm_bindgen(js_name = worldStart)]
    pub fn world_start(
        &self,
        view: &str,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<String, JsValue> {
        self.session
            .world_start(view, frame, width, height)
            .map(|w| json(&w))
            .map_err(thrown)
    }

    /// `world` turned to `yaw` and `pitch` (degrees; pitch kept within ±90).
    #[wasm_bindgen(js_name = orbitWorld)]
    pub fn orbit_world(world: &str, yaw: f64, pitch: f64) -> Result<String, JsValue> {
        Ok(json(&viewpoint(world)?.orbit(yaw, pitch)))
    }

    /// Where the x, y and z axes point on screen for a camera turned to
    /// `yaw`, `pitch` and `roll` (degrees): nine numbers, for each axis how
    /// far right, up and towards the viewer a unit along it goes.
    #[wasm_bindgen(js_name = axesOnScreen)]
    pub fn axes_on_screen(yaw: f64, pitch: f64, roll: f64) -> Vec<f64> {
        sifr_core::world::axes_on_screen(yaw, pitch, roll)
            .iter()
            .flatten()
            .copied()
            .collect()
    }

    /// `world` zoomed by `factor`.
    #[wasm_bindgen(js_name = zoomWorld)]
    pub fn zoom_world(world: &str, factor: f64) -> Result<String, JsValue> {
        Ok(json(&viewpoint(world)?.zoom(factor)))
    }

    /// `world` slid by (dx, dy) frame pixels: what was under the pointer at
    /// its target's depth follows it.
    #[wasm_bindgen(js_name = panWorld)]
    #[allow(clippy::too_many_arguments)]
    pub fn pan_world(
        &self,
        world: &str,
        frame: u32,
        width: u32,
        height: u32,
        dx: f64,
        dy: f64,
    ) -> Result<String, JsValue> {
        let from = viewpoint(world)?;
        self.session
            .pan_world(frame, width, height, [dx, dy], &from)
            .map(|w| json(&w))
            .map_err(thrown)
    }

    /// The display list of the frame as the video shows it, whatever the
    /// canvas looks from: the preview beside a world view.
    #[wasm_bindgen(js_name = previewDisplayList)]
    pub fn preview_display_list(
        &self,
        frame: u32,
        width: u32,
        height: u32,
    ) -> Result<String, JsValue> {
        self.session
            .preview(frame, width, height)
            .map(|d| json(&d.list))
            .map_err(thrown)
    }

    /// The transaction putting the video's camera where the world looks
    /// from: at `frame`, or with `camera_move` (`{"beat", "offset"?, "frames",
    /// "ease"?}`) as tweens of what changes.
    #[wasm_bindgen(js_name = cameraToViewTx)]
    pub fn camera_to_view_tx(
        &self,
        frame: u32,
        camera_move: Option<String>,
    ) -> Result<String, JsValue> {
        let mv = match camera_move.as_deref().map(str::trim) {
            None | Some("") | Some("null") => None,
            Some(text) => Some(
                serde_json::from_str::<sifr_core::world::Move>(text).map_err(|e| {
                    thrown(
                        Problem::new("json", format!("not a camera move: {e}")).with_hint(
                            r#"{"beat": "b2", "offset": 0, "frames": 60, "ease": "smooth"}"#,
                        ),
                    )
                })?,
            ),
        };
        self.session
            .camera_to_view_tx(frame, mv.as_ref())
            .map(|t| json(&t))
            .map_err(thrown)
    }
}

/// A viewpoint from its JSON.
fn viewpoint(text: &str) -> Result<sifr_core::world::World, JsValue> {
    serde_json::from_str(text).map_err(|e| {
        thrown(
            Problem::new("json", format!("not a viewpoint: {e}")).with_hint(
                r#"{"view": "v", "yaw": 30, "pitch": 25, "target": [0, 0, 0], "distance": 20, "scale": 0.5}"#,
            ),
        )
    })
}

/// A 3D drag lock by name (`None`: view).
fn lock_named(name: Option<String>) -> Result<sifr_core::space::Lock, JsValue> {
    match name.as_deref() {
        None | Some("") => Ok(sifr_core::space::Lock::View),
        Some(n) => sifr_core::space::Lock::named(n).map_err(thrown),
    }
}

/// A JSON array of ids.
fn id_list(json: &str) -> Result<Vec<String>, JsValue> {
    serde_json::from_str(json).map_err(|e| thrown(sifr_core::Problem::new("json", e.to_string())))
}
