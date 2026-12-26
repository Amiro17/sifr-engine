//! `sifr mcp`: a Model Context Protocol server on stdio, so an AI client
//! (Claude Code, Claude Desktop, ...) can author Sifr scenes directly.
//!
//! - **Stateless.** Every call loads the scene file fresh: the editor, the
//!   CLI or a person may change it between calls. Edits write the file
//!   atomically and return the inverse transaction, which `apply` undoes.
//! - **Sandboxed.** Every path (scene, output, audio sources) must resolve
//!   inside the root folder given at start-up (default: the current
//!   folder). There is no tool argument for executables.
//! - **Visual.** `render` and `storyboard` return PNG images the model can
//!   look at, with a text line for clients without vision.
//! - **Problems are results.** A failure comes back as a tool error whose
//!   text is the `Problem` JSON (code, at, message, hint), so the model can
//!   fix and retry.
//! - **Stdout is the protocol.** Nothing else is printed to it.

use std::path::{Component, Path, PathBuf};

use base64::Engine;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{
    ErrorData as McpError, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router,
};
use serde::Deserialize;
use serde_json::json;
use sifr_core::{Problem, Session};

use crate::{export, raster};

const DEFAULT_SIZE: (u32, u32) = (960, 540);
const MAX_SIZE: (u32, u32) = (1920, 1080);

#[derive(Clone)]
pub struct SifrMcp {
    root: PathBuf,
    ffmpeg: PathBuf,
}

// ------------------------------------------------------------- arguments

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SceneArgs {
    #[schemars(
        description = "Scene file, relative to the server's root folder, e.g. \"scratch/intro.json\""
    )]
    pub scene: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EvalArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(description = "Frame spec: 130, 2.5s, b2, b2+30, b2@0.5 or end (default 0)")]
    pub frame: Option<String>,
    #[schemars(description = "Only this value: a param (\"a\") or node prop (\"dot.pos\")")]
    pub prop: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RenderArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(description = "Frame spec: 130, 2.5s, b2, b2+30, b2@0.5 or end (default 0)")]
    pub frame: Option<String>,
    #[schemars(
        description = "Image width in pixels (default 960, or the scene's aspect; at most 1920 on the longer side)"
    )]
    pub width: Option<u32>,
    #[schemars(
        description = "Image height in pixels (default 540, or the scene's aspect; at most 1080 on the shorter side)"
    )]
    pub height: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct StoryboardArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(
        description = "Comma-separated frame specs, e.g. \"0,b2@0.5,end\" (default: start, middle and end of every beat)"
    )]
    pub frames: Option<String>,
    #[schemars(description = "Instead of `frames`: this many evenly spaced frames (1 to 24)")]
    pub count: Option<u32>,
    #[schemars(description = "Tiles per row (default 3)")]
    pub cols: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(description = "What to set: a param (\"a\") or node prop (\"dot.color\")")]
    pub path: String,
    #[schemars(
        description = "The value as JSON: 0.5, [1, 2], \"#ff0000\", or {\"expr\": \"[a, a^2]\"} to make a node prop an expression"
    )]
    pub value: serde_json::Value,
    #[schemars(
        description = "Frame the value should show at (default 0). Before any tween it edits the document value; after a tween, that tween's end value; mid-tween it is refused"
    )]
    pub frame: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ApplyArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(
        description = "A transaction {\"ops\": [...]}, an array of ops, or one op such as {\"op\": \"resizeBeat\", \"id\": \"b2\", \"frames\": 90}. See the guide tool for every op"
    )]
    pub transaction: serde_json::Value,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct NewArgs {
    #[schemars(description = "New scene file, relative to the root folder (folders are created)")]
    pub scene: String,
    #[schemars(description = "Overwrite an existing file")]
    pub force: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ExportArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(
        description = "Output file: .mp4, .webm, .mov or .gif (default: the scene's name with .mp4)"
    )]
    pub out: Option<String>,
    #[schemars(
        description = "Width in pixels (default 1920, or the scene's aspect with its shorter side 1080; even for video)"
    )]
    pub width: Option<u32>,
    #[schemars(
        description = "Height in pixels (default 1080, or the scene's aspect; even for video)"
    )]
    pub height: Option<u32>,
    #[schemars(description = "First frame (frame spec), default 0")]
    pub from: Option<String>,
    #[schemars(description = "Last frame, inclusive (frame spec), default the end")]
    pub to: Option<String>,
    #[schemars(description = "Also write the captions next to the video as .srt")]
    pub captions: Option<bool>,
    #[serde(rename = "burnCaptions")]
    #[schemars(description = "Draw the captions into the video")]
    pub burn_captions: Option<bool>,
    #[schemars(description = "Draw Sifr's mark into a corner of every frame")]
    pub watermark: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct FitAudioArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(description = "Seconds of quiet after the audio (default 0.3)")]
    pub pad: Option<f64>,
    #[serde(rename = "growOnly")]
    #[schemars(description = "Only lengthen beats, never shorten them")]
    pub grow_only: Option<bool>,
    #[schemars(
        description = "Scale each fitted beat's clips with it, so the animation spreads over the narration"
    )]
    pub stretch: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CaptionsArgs {
    #[schemars(description = "Scene file, relative to the root folder")]
    pub scene: String,
    #[schemars(description = "Output file, .srt or .vtt, relative to the root folder")]
    pub out: String,
}

// --------------------------------------------------------------- helpers

fn problem_result(p: &Problem) -> CallToolResult {
    let text = serde_json::to_string_pretty(&json!({ "ok": false, "problem": p }))
        .unwrap_or_else(|_| p.to_string());
    CallToolResult::error(vec![ContentBlock::text(text)])
}

fn json_result(value: serde_json::Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(
        serde_json::to_string_pretty(&value).unwrap_or_default(),
    )])
}

fn to_problem(f: crate::Failure) -> Problem {
    match f {
        crate::Failure::Invalid(p) | crate::Failure::Io(p) => p,
        crate::Failure::Reported => Problem::new("internal", "already reported"),
    }
}

/// Run CPU or file work off the async runtime, turning a `Problem` into a
/// tool error result.
async fn blocking<F>(work: F) -> Result<CallToolResult, McpError>
where
    F: FnOnce() -> Result<CallToolResult, Problem> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(p)) => Ok(problem_result(&p)),
        Err(e) => Ok(problem_result(&Problem::new(
            "internal",
            format!("tool crashed: {e}"),
        ))),
    }
}

impl SifrMcp {
    pub fn new(root: PathBuf, ffmpeg: PathBuf) -> SifrMcp {
        SifrMcp { root, ffmpeg }
    }

    /// Resolve a path inside the root. The nearest existing ancestor is
    /// canonicalised (so links and `..` cannot escape) and the rest must be
    /// plain names.
    fn resolve(&self, path: &str) -> Result<PathBuf, Problem> {
        let outside = || {
            Problem::new(
                "outside-root",
                format!("`{path}` is outside the server's root folder"),
            )
            .with_hint(format!("use a path inside {}", display(&self.root)))
        };
        let given = Path::new(path);
        let joined = if given.is_absolute() {
            given.to_path_buf()
        } else if crate::assets::names_drive(path) {
            return Err(outside());
        } else {
            self.root.join(given)
        };
        let mut existing = joined.as_path();
        let mut rest: Vec<std::ffi::OsString> = Vec::new();
        while !existing.exists() {
            let name = existing.file_name().ok_or_else(outside)?;
            rest.push(name.to_owned());
            existing = existing.parent().ok_or_else(outside)?;
        }
        let mut resolved = std::fs::canonicalize(existing).map_err(|_| outside())?;
        for part in rest.iter().rev() {
            if Path::new(part)
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err(outside());
            }
            resolved.push(part);
        }
        if !resolved.starts_with(&self.root) {
            return Err(outside());
        }
        Ok(resolved)
    }

    /// A path as shown to the model: relative to the root.
    /// Audio sources must be inside the root too.
    fn check_audio(&self, session: &sifr_core::Session, scene_dir: &Path) -> Result<(), Problem> {
        for track in &session.document().audio {
            let src = scene_dir.join(&track.src);
            self.resolve(&src.display().to_string())?;
        }
        Ok(())
    }

    fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map(|p| p.display().to_string().replace('\\', "/"))
            .unwrap_or_else(|_| display(path))
    }
}

fn display(path: &Path) -> String {
    let s = path.display().to_string();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
}

fn load(path: &Path) -> Result<Session, Problem> {
    crate::load(path).map_err(to_problem)
}

fn save(path: &Path, session: &Session) -> Result<(), Problem> {
    crate::write_atomic(path, (session.to_json() + "\n").as_bytes()).map_err(to_problem)
}

/// A requested image size: by default 960x540 (or the scene's aspect with
/// its shorter side 540); a width alone keeps the scene's shape. At most
/// 1920 on the longer side and 1080 on the shorter.
fn size(width: Option<u32>, height: Option<u32>, session: &Session) -> Result<(u32, u32), Problem> {
    let doc = session.document();
    let [aw, ah] = doc.aspect.unwrap_or([16, 9]);
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (
            w,
            (u64::from(w) * u64::from(ah) / u64::from(aw.max(1))) as u32,
        ),
        (None, Some(h)) => (
            (u64::from(h) * u64::from(aw) / u64::from(ah.max(1))) as u32,
            h,
        ),
        (None, None) if doc.aspect.is_none() => DEFAULT_SIZE,
        (None, None) => doc.frame_size(DEFAULT_SIZE.1),
    };
    if w == 0 || h == 0 || w.max(h) > MAX_SIZE.0 || w.min(h) > MAX_SIZE.1 {
        return Err(
            Problem::new("usage", format!("image size {w}x{h} is out of range"))
                .with_hint(format!("use up to {}x{}", MAX_SIZE.0, MAX_SIZE.1)),
        );
    }
    Ok((w, h))
}

/// The guide's sections for scene authors.
fn guide_text() -> String {
    format!(
        "# Sifr scenes\n\nTools: guide, types, check, lint, info, eval, render, storyboard, set, apply, new_scene, export, fit_audio, captions.\n\
         Loop: types -> edit (set/apply, or write the JSON yourself) -> check -> lint -> render/storyboard -> export.\n\n{}",
        include_str!(concat!(env!("OUT_DIR"), "/scene-reference.md"))
    )
}

// ------------------------------------------------------------------ tools

#[tool_router]
impl SifrMcp {
    #[tool(
        description = "How Sifr scenes work: the JSON document format, TeX formulas, expressions, clips and timing, every operation for `apply`, and problem codes. Read this first."
    )]
    async fn guide(&self) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            guide_text(),
        )]))
    }

    #[tool(
        description = "Every node type with its properties: type, default, whether required or animatable, and help text."
    )]
    async fn types(&self) -> Result<CallToolResult, McpError> {
        Ok(json_result(json!(
            sifr_core::Registry::builtin().describe()
        )))
    }

    #[tool(
        description = "Validate a scene. Returns a summary, or the problem (code, location, message, hint)."
    )]
    async fn check(
        &self,
        Parameters(args): Parameters<SceneArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let session = load(&path)?;
            // Files the scene draws that cannot be used are problems too.
            if let Some(problem) = crate::assets::problem(&session) {
                return Err(problem);
            }
            let info = session.info()?;
            Ok(json_result(
                json!({ "ok": true, "scene": this.shown(&path), "info": info }),
            ))
        })
        .await
    }

    #[tool(
        description = "Check a scene's layout at frame 0 and the end of every beat, judged at the export size (1920x1080, or the scene's aspect): nodes off-screen or cut off by the frame, formulas or labels that overlap or have a line through them, text too small to read, labels shown without what they label. Returns findings with codes, node ids, the frame and a hint; an empty list means none found."
    )]
    async fn lint(
        &self,
        Parameters(args): Parameters<SceneArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let session = load(&path)?;
            let (width, height) = session.document().frame_size(1080);
            let opts = sifr_core::lint::LintOptions {
                width,
                height,
                ..Default::default()
            };
            let findings = sifr_core::lint::lint(&session, &opts)?;
            Ok(json_result(
                json!({ "ok": findings.is_empty(), "findings": findings }),
            ))
        })
        .await
    }

    #[tool(
        description = "A scene's timeline: fps, total frames, beats with their frame ranges and clips, params and nodes."
    )]
    async fn info(
        &self,
        Parameters(args): Parameters<SceneArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            Ok(json_result(json!(load(&path)?.info()?)))
        })
        .await
    }

    #[tool(
        description = "The resolved scene state at a frame (every param and node prop, visibility, morphs), or one value with `prop`."
    )]
    async fn eval(
        &self,
        Parameters(args): Parameters<EvalArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let session = load(&path)?;
            let frame = session.resolve_frame(args.frame.as_deref().unwrap_or("0"))?;
            match args.prop {
                Some(prop) => {
                    let target = sifr_core::edit::parse_path(&prop)?;
                    let value = session
                        .compiled()?
                        .value_at(&target, frame)
                        .map_err(|e| Problem::from(&e))?;
                    Ok(json_result(
                        json!({ "frame": frame, "path": prop, "value": value }),
                    ))
                }
                None => Ok(json_result(json!(session.evaluate(frame)?))),
            }
        })
        .await
    }

    #[tool(
        description = "Render one frame as a PNG image you can look at. Use it to check layout and appearance after an edit."
    )]
    async fn render(
        &self,
        Parameters(args): Parameters<RenderArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let session = load(&path)?;
            let (w, h) = size(args.width, args.height, &session)?;
            let frame = session.resolve_frame(args.frame.as_deref().unwrap_or("0"))?;
            let list = session.display_list(frame, w, h)?;
            let images = crate::assets::bitmaps(&session)?;
            let png =
                sifr_raster::render_with(&list, sifr_raster::Backdrop::Opaque([0, 0, 0]), &images)
                    .and_then(|p| sifr_raster::png(&p))
                    .map_err(|e| Problem::new("render", e.to_string()))?;
            let info = session.info()?;
            let beat = info
                .beats
                .iter()
                .find(|b| (b.start..b.end).contains(&frame))
                .map(|b| format!(", beat {}", b.id))
                .unwrap_or_default();
            let caption = format!(
                "{} at frame {frame}{beat} ({:.2} s of {:.2} s), {w}x{h}",
                this.shown(&path),
                f64::from(frame) / f64::from(info.fps),
                info.seconds
            );
            Ok(CallToolResult::success(vec![
                ContentBlock::text(caption),
                ContentBlock::image(
                    base64::engine::general_purpose::STANDARD.encode(png),
                    "image/png",
                ),
            ]))
        })
        .await
    }

    #[tool(
        description = "Render a grid of labelled frames as one PNG image: the whole animation at a glance. By default the start, middle and end of every beat."
    )]
    async fn storyboard(
        &self,
        Parameters(args): Parameters<StoryboardArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let session = load(&path)?;
            let count = args.count.map(|n| n.clamp(1, 24));
            let mut frames = crate::storyboard_frames(&session, args.frames.as_deref(), count)
                .map_err(to_problem)?;
            frames.truncate(24);
            let (tile_w, tile_h) = match session.document().aspect {
                None => (400, 225),
                Some(_) => session.document().frame_size(226),
            };
            let (svg, w, h) = raster::storyboard(
                &session,
                &frames,
                tile_w,
                tile_h,
                args.cols.unwrap_or(3).clamp(1, 6),
            )?;
            let png = raster::png(&svg, w, h).map_err(|e| Problem::new("render", e))?;
            Ok(CallToolResult::success(vec![
                ContentBlock::text(format!("{}: frames {:?}", this.shown(&path), frames)),
                ContentBlock::image(
                    base64::engine::general_purpose::STANDARD.encode(png),
                    "image/png",
                ),
            ]))
        })
        .await
    }

    #[tool(
        description = "Set a param or node prop to a value as shown at a frame, and save the scene. Returns the inverse transaction (pass it to `apply` to undo)."
    )]
    async fn set(&self, Parameters(args): Parameters<SetArgs>) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let mut session = load(&path)?;
            let frame = session.resolve_frame(args.frame.as_deref().unwrap_or("0"))?;
            let inverse = if args.value.get("expr").is_some() {
                let sifr_core::PropPath::NodeProp { node, prop } =
                    sifr_core::edit::parse_path(&args.path)?
                else {
                    return Err(Problem::new("usage", "params cannot be expressions"));
                };
                let op =
                    json!({ "op": "setProp", "node": node, "prop": prop, "value": args.value });
                session.apply_json(&op.to_string())?
            } else {
                let value: sifr_core::Value = serde_json::from_value(args.value)
                    .map_err(|e| Problem::new("usage", format!("not a value: {e}")))?;
                session.set_value(&args.path, frame, value)?
            };
            save(&path, &session)?;
            Ok(json_result(
                json!({ "ok": true, "frame": frame, "inverse": inverse }),
            ))
        })
        .await
    }

    #[tool(
        description = "Apply a transaction of operations to a scene as one step and save it. Returns the inverse transaction (apply it to undo)."
    )]
    async fn apply(
        &self,
        Parameters(args): Parameters<ApplyArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let mut session = load(&path)?;
            let inverse = session.apply_json(&args.transaction.to_string())?;
            save(&path, &session)?;
            Ok(json_result(json!({ "ok": true, "inverse": inverse })))
        })
        .await
    }

    #[tool(
        description = "Resize every beat that has audio so it lasts until its audio ends plus pad seconds (voiceover-driven timing), measuring the files with ffmpeg, and save. Returns the measured seconds per track and the inverse transaction."
    )]
    async fn fit_audio(
        &self,
        Parameters(args): Parameters<FitAudioArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let mut session = load(&path)?;
            let scene_dir = path.parent().unwrap_or(&this.root).to_path_buf();
            this.check_audio(&session, &scene_dir)?;
            let seconds = export::measure_audio(&session, &scene_dir, &this.ffmpeg, false)?;
            let tx = sifr_core::captions::fit_beats(
                session.document(),
                &seconds,
                sifr_core::captions::Fit {
                    pad: args.pad.unwrap_or(0.3),
                    grow_only: args.grow_only.unwrap_or(false),
                    stretch: args.stretch.unwrap_or(false),
                },
            );
            let inverse = session.apply(&tx)?;
            save(&path, &session)?;
            Ok(json_result(
                json!({ "ok": true, "seconds": seconds, "transaction": tx, "inverse": inverse }),
            ))
        })
        .await
    }

    #[tool(
        description = "Write the scene's captions (beat captions and audio-track captions, timed by the measured audio) as .srt or .vtt. Returns the cues."
    )]
    async fn captions(
        &self,
        Parameters(args): Parameters<CaptionsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let out = this.resolve(&args.out)?;
            let session = load(&path)?;
            let scene_dir = path.parent().unwrap_or(&this.root).to_path_buf();
            this.check_audio(&session, &scene_dir)?;
            let seconds = export::measure_audio(&session, &scene_dir, &this.ffmpeg, true)?;
            let cues = sifr_core::captions::cues(&session.compiled()?, &seconds);
            let text = match out.extension().and_then(|e| e.to_str()) {
                Some(e) if e.eq_ignore_ascii_case("vtt") => sifr_core::captions::vtt(&cues),
                Some(e) if e.eq_ignore_ascii_case("srt") => sifr_core::captions::srt(&cues),
                _ => {
                    return Err(
                        Problem::new("usage", "captions are written as .srt or .vtt")
                            .with_hint("use an out path ending in .srt or .vtt"),
                    );
                }
            };
            std::fs::write(&out, text).map_err(|e| {
                Problem::new("io", format!("cannot write {}: {e}", this.shown(&out)))
            })?;
            let cues: Vec<_> = cues
                .iter()
                .map(|c| json!({ "start": c.start, "end": c.end, "text": c.text }))
                .collect();
            Ok(json_result(
                json!({ "ok": true, "written": this.shown(&out), "cues": cues }),
            ))
        })
        .await
    }

    #[tool(
        description = "Create a new scene file from the starter example (axes, a parabola, a dot, two formulas, three beats)."
    )]
    async fn new_scene(
        &self,
        Parameters(args): Parameters<NewArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            if path.exists() && !args.force.unwrap_or(false) {
                return Err(Problem::new(
                    "exists",
                    format!("{} already exists", this.shown(&path)),
                )
                .with_hint("pass force: true to overwrite"));
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| Problem::new("io", e.to_string()))?;
            }
            crate::write_atomic(
                &path,
                include_str!("../../../examples/parabola.json").as_bytes(),
            )
            .map_err(to_problem)?;
            Ok(json_result(
                json!({ "ok": true, "written": this.shown(&path) }),
            ))
        })
        .await
    }

    #[tool(
        description = "Export the animation as video (.mp4, .webm, .mov or .gif, by the output extension), with its audio tracks. A .gif needs no ffmpeg; the others do. Takes a few seconds."
    )]
    async fn export(
        &self,
        Parameters(args): Parameters<ExportArgs>,
    ) -> Result<CallToolResult, McpError> {
        let this = self.clone();
        blocking(move || {
            let path = this.resolve(&args.scene)?;
            let session = load(&path)?;
            if let Some(problem) = crate::assets::problem(&session) {
                return Err(problem);
            }
            let out = match &args.out {
                Some(out) => this.resolve(out)?,
                None => path.with_extension("mp4"),
            };
            let scene_dir = path.parent().unwrap_or(&this.root).to_path_buf();
            this.check_audio(&session, &scene_dir)?;
            let total = session.total_frames();
            let first = match &args.from {
                Some(spec) => session.resolve_frame(spec)?,
                None => 0,
            };
            let end = match &args.to {
                Some(spec) => session.resolve_frame(spec)?.saturating_add(1),
                None => total,
            }
            .min(total);
            let report = export::export(
                &session,
                &scene_dir,
                &export::Options {
                    out,
                    width: args
                        .width
                        .unwrap_or_else(|| session.document().frame_size(1080).0),
                    height: args
                        .height
                        .unwrap_or_else(|| session.document().frame_size(1080).1),
                    range: (first, end),
                    crf: None,
                    gif_fps: 25,
                    threads: 0,
                    ffmpeg: this.ffmpeg.clone(),
                    progress: export::Progress::None,
                    audio: true,
                    captions: args.captions.unwrap_or(false),
                    burn_captions: args.burn_captions.unwrap_or(false),
                    watermark: args.watermark.unwrap_or(false),
                },
            )?;
            let written = this.shown(&report.written);
            let mut value = json!(report);
            value["written"] = json!(written);
            Ok(json_result(json!({ "ok": true, "export": value })))
        })
        .await
    }
}

#[tool_handler]
impl ServerHandler for SifrMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("sifr", env!("CARGO_PKG_VERSION")).with_title("Sifr explanatory animation"),
            )
            .with_instructions(format!(
                "Sifr: explanatory animation scenes as JSON documents. Call `guide` first, then `types`. \
                 Edit with `set`/`apply` (or write the JSON), check with `check`, look with `render`/`storyboard`, \
                 export with `export`. Scene paths are relative to {}.",
                display(&self.root)
            ))
    }
}

/// Serve MCP on stdio until the client disconnects.
pub fn serve(root: &Path, ffmpeg: PathBuf) -> Result<(), Problem> {
    let root = std::fs::canonicalize(root)
        .map_err(|e| Problem::new("io", format!("root folder {}: {e}", root.display())))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Problem::new("internal", e.to_string()))?;
    runtime.block_on(async move {
        let service = SifrMcp::new(root, ffmpeg)
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| Problem::new("mcp", format!("cannot start: {e}")))?;
        service
            .waiting()
            .await
            .map_err(|e| Problem::new("mcp", e.to_string()))?;
        Ok(())
    })
}
