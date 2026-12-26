//! `sifr`: command-line tools for Sifr scenes, built for people and AI
//! agents alike.
//!
//! - stdout carries data only (text summaries, or JSON with `--json`).
//! - Problems go to stderr as text, or to stdout as JSON with `--json`:
//!   `{"ok": false, "problem": {"code", "at", "message", "hint"}}`.
//! - Exit codes: 0 success, 1 the scene or transaction is invalid, 2 usage
//!   or I/O error.

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;
use sifr_core::session::Info;
use sifr_core::{Problem, PropPath, Session};

/// As the standard one, but it does not panic when the reader has gone.
macro_rules! println {
    () => { crate::say(format_args!("\n")) };
    ($($arg:tt)*) => { crate::say(format_args!("{}\n", format_args!($($arg)*))) };
}

mod assets;
mod demo;
mod export;
mod gif;
mod mcp;
mod raster;
mod studio;

const STARTER_SCENE: &str = include_str!("../../../examples/parabola.json");

#[derive(Parser)]
#[command(
    name = "sifr",
    version,
    about = "Turn a scene written in JSON into an animation.",
    after_help = "Start here:\n  sifr demo                  make a first animation and open it\n  sifr new                   write scene.json, a scene to start from\n  sifr export scene.json     make scene.mp4\n  sifr <command> --help      everything a command can do\n\nFrame specs: 130 (frame), 2.5s (seconds), b2 (beat start), b2+30 (frames into a beat), b2@0.5 (fraction of a beat), end.\nAuthoring guide: AGENTS.md at the repository root."
)]
struct Cli {
    /// Print machine-readable JSON on stdout, including problems.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make a first animation right away: demo.json and demo.gif.
    Demo(demo::Demo),
    /// Write a starter scene to a new file (scene.json by default).
    New {
        #[arg(default_value = "scene.json")]
        path: PathBuf,
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
    /// Make the video: .mp4, .webm or .mov (these need ffmpeg), or .gif.
    ///
    /// The output extension picks the format: .mp4 (H.264), .webm (VP9),
    /// .mov (ProRes 422 HQ) or .gif, which needs no ffmpeg. Frames render in parallel; audio tracks
    /// are mixed in.
    Export {
        scene: PathBuf,
        /// Output file; defaults to <scene>.mp4 next to the scene.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Pixel size as WIDTHxHEIGHT (even numbers for video); default
        /// 1920x1080, or the scene's aspect with its shorter side 1080.
        #[arg(short, long)]
        size: Option<String>,
        /// First frame to export (frame spec); default 0.
        #[arg(long)]
        from: Option<String>,
        /// Last frame to export, inclusive (frame spec); default the end.
        #[arg(long)]
        to: Option<String>,
        /// Quality (lower is better): default 18 for mp4, 30 for webm.
        #[arg(long)]
        crf: Option<u32>,
        /// Frame rate for GIF output (GIF timing is in 1/100 s).
        #[arg(long, default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=100))]
        gif_fps: u32,
        /// Render threads; 0 uses every core.
        #[arg(long, default_value_t = 0)]
        threads: usize,
        /// Path to the ffmpeg executable (default: ffmpeg on PATH).
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
        /// Progress on stderr: human, json (one line per 10 frames) or none
        /// (default: human in a terminal, otherwise none).
        #[arg(long)]
        progress: Option<String>,
        /// Leave the audio tracks out.
        #[arg(long)]
        no_audio: bool,
        /// Also write the captions (beat and audio captions) as <out>.srt.
        #[arg(long)]
        captions: bool,
        /// Draw the captions into the video.
        #[arg(long)]
        burn_captions: bool,
        /// Draw Sifr's mark (the wordmark) into the bottom right of every frame.
        #[arg(long)]
        watermark: bool,
    },
    /// Edit a scene by hand, in the browser (needs Node.js 24).
    Studio(studio::Studio),
    /// Say whether a scene is valid, or what is wrong and how to fix it.
    Check { scene: PathBuf },
    /// Find layout mistakes: things cut off, overlapping or too small.
    ///
    /// Checks settled frames (frame 0 and the end of every beat): things off-screen or cut off, formulas or labels that overlap
    /// or have a line through them, text too small to read at the export
    /// size, and labels shown without what they label. Exits 1 if it finds
    /// anything.
    Lint {
        scene: PathBuf,
        /// Frames to check instead, as frame specs separated by commas.
        #[arg(short, long)]
        frames: Option<String>,
        /// The export size to judge by, as WIDTHxHEIGHT; default the
        /// export's (1920x1080, or the scene's aspect).
        #[arg(short, long)]
        size: Option<String>,
    },
    /// Draw one frame as a picture (.png or .svg).
    Render {
        scene: PathBuf,
        #[arg(short, long, default_value = "0")]
        frame: String,
        /// Output file; defaults to <scene>-<frame>.png next to the scene.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Pixel size as WIDTHxHEIGHT; default 1280x720, or the scene's
        /// aspect with its shorter side 720.
        #[arg(short, long)]
        size: Option<String>,
        /// Look into a 3D view from outside, as the editor's world view
        /// does, with the video's camera drawn in it: a view's id (from a
        /// little to the side of its camera), or a viewpoint as JSON
        /// (`{"view", "yaw", "pitch", "target", "distance", "scale"}`).
        /// With `--json`, the report gives the viewpoint drawn (`world`).
        #[arg(long)]
        world: Option<String>,
    },
    /// Draw the whole animation at a glance, as one picture.
    ///
    /// A grid of labelled frames in one PNG. By default: the start, middle
    /// and end of every beat.
    Storyboard {
        scene: PathBuf,
        /// Output file; defaults to <scene>-storyboard.png.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Comma-separated frame specs, e.g. `0,b2@0.5,end`.
        #[arg(long, conflicts_with = "count")]
        frames: Option<String>,
        /// This many evenly spaced frames instead.
        #[arg(long)]
        count: Option<u32>,
        /// Size of each tile as WIDTHxHEIGHT; default 480x270, or the
        /// scene's aspect with its shorter side 270.
        #[arg(short, long)]
        size: Option<String>,
        /// Tiles per row.
        #[arg(long, default_value_t = 3)]
        cols: u32,
    },
    /// Change one value in a scene.
    ///
    /// Sets a param or node prop as shown at a frame. Before any
    /// tween on it, this edits the document value; after a tween, that
    /// tween's end value; mid-tween it is refused. VALUE is JSON (`0.5`,
    /// `[1, 2]`, `"red"`, `{"expr": "[a, a^2]"}`) or a bare word (`red`).
    Set {
        scene: PathBuf,
        /// `a` (param) or `dot.pos` (node prop).
        path: String,
        value: String,
        #[arg(short, long, default_value = "0")]
        frame: String,
        /// Save the result back to the scene file.
        #[arg(short, long)]
        write: bool,
    },
    /// Apply edit operations to a scene.
    ///
    /// The transaction is a file, `-` for stdin, or inline JSON. Accepts
    /// `{"ops": [...]}`, an array of ops, or one op. Prints the new scene,
    /// or with --write saves it and prints the inverse transaction (undo).
    Apply {
        scene: PathBuf,
        transaction: String,
        /// Save the result back to the scene file.
        #[arg(short, long)]
        write: bool,
    },
    /// List everything a scene can contain, with its properties.
    Types {
        /// Only these types (`dot`, `plot`, ...).
        names: Vec<String>,
        /// Also write a picture of each type into this folder, as
        /// <type>.svg.
        #[arg(long, value_name = "FOLDER")]
        figures: Option<PathBuf>,
    },
    /// List a scene's timeline, params, nodes and clips.
    Info { scene: PathBuf },
    /// Print the values at a frame, as JSON.
    Eval {
        scene: PathBuf,
        /// Frame spec (see below).
        #[arg(short, long, default_value = "0")]
        frame: String,
        /// Only this value: a param (`a`) or node property (`dot.pos`).
        #[arg(short, long)]
        prop: Option<String>,
    },
    /// Fit the beats to the length of their audio.
    ///
    /// Resizes every beat with audio to last until its audio ends (plus
    /// --pad seconds), measuring the files with ffmpeg. Prints the inverse
    /// transaction with --write, like apply.
    FitAudio {
        scene: PathBuf,
        /// Seconds of quiet after the audio.
        #[arg(long, default_value_t = 0.3)]
        pad: f64,
        /// Only lengthen beats, never shorten them.
        #[arg(long)]
        grow_only: bool,
        /// Scale each fitted beat's clips (offsets and lengths) with it, so
        /// the animation spreads over the narration.
        #[arg(long)]
        stretch: bool,
        /// Save the result back to the scene file.
        #[arg(short, long)]
        write: bool,
        /// Path to the ffmpeg executable (default: ffmpeg on PATH).
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
    },
    /// Write the scene's captions as .srt or .vtt.
    Captions {
        scene: PathBuf,
        /// Output file: .srt or .vtt.
        #[arg(short, long)]
        out: PathBuf,
        /// Path to the ffmpeg executable, to time audio captions.
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
    },
    /// Print the text of the narration.
    ///
    /// What each audio track says: its caption without cue
    /// brackets or delivery directions, with the file it should be spoken
    /// into (relative to the scene). With --json, also `directed` (the
    /// directions as audio tags, for expressive voices), `directions`, and
    /// when each is said (`start`, `end`); then the whole `transcript` (every
    /// line in time order, beats' own captions included) and the scene's
    /// `description`. Useful for voice synthesis and published transcripts.
    Narration { scene: PathBuf },
    /// Let an AI app work on scenes (a Model Context Protocol server).
    ///
    /// Speaks over stdio, so AI clients can author, render and export
    /// scenes. Files are limited to the root folder.
    Mcp {
        /// Folder the tools may read and write (default: the current folder).
        #[arg(long)]
        root: Option<PathBuf>,
        /// Path to the ffmpeg executable for the export tool.
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
    },
}

/// A failure, with the exit code it maps to.
enum Failure {
    Invalid(Problem),
    Io(Problem),
    /// Already reported (lint findings): exit 1 with nothing more to say.
    Reported,
}

impl From<Problem> for Failure {
    fn from(p: Problem) -> Self {
        Failure::Invalid(p)
    }
}

fn io_problem(what: &str, path: &Path, e: impl std::fmt::Display) -> Failure {
    Failure::Io(Problem::new(
        "io",
        format!("{what} {}: {e}", path.display()),
    ))
}

/// Write to stdout. A reader that stopped early (`sifr types | head`) has
/// what it wanted, so that ends the program quietly.
fn say(text: std::fmt::Arguments) {
    if let Err(e) = io::stdout().write_fmt(text) {
        if e.kind() == io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        eprintln!("cannot write the output: {e}");
        std::process::exit(2);
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(failure) => {
            let (problem, code) = match failure {
                Failure::Invalid(p) => (p, 1),
                Failure::Io(p) => (p, 2),
                Failure::Reported => return ExitCode::from(1),
            };
            if cli.json {
                println!("{}", json!({ "ok": false, "problem": problem }));
            } else {
                eprintln!("{problem}");
                if let Some(at) = &problem.at {
                    eprintln!("  at: {at}");
                }
            }
            ExitCode::from(code)
        }
    }
}

fn read(path: &Path) -> Result<String, Failure> {
    fs::read_to_string(path).map_err(|e| io_problem("cannot read", path, e))
}

/// Load a scene and hand it the files it draws, read from its folder.
fn load(path: &Path) -> Result<Session, Failure> {
    let mut session = Session::from_json(&read(path)?)?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    assets::load(&mut session, dir);
    Ok(session)
}

/// Write via a temporary file and rename, so watchers never see half a file.
fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), Failure> {
    let tmp = path.with_extension("tmp~");
    fs::write(&tmp, contents).map_err(|e| io_problem("cannot write", &tmp, e))?;
    fs::rename(&tmp, path).map_err(|e| io_problem("cannot replace", path, e))
}

/// The size given, or the scene's frame with its shorter side `short`.
fn size_or(size: &Option<String>, session: &Session, short: u32) -> Result<(u32, u32), Failure> {
    match size {
        Some(s) => parse_size(s),
        None => Ok(session.document().frame_size(short)),
    }
}

fn parse_size(s: &str) -> Result<(u32, u32), Failure> {
    let bad = || {
        Failure::Io(Problem::new(
            "usage",
            format!("size `{s}` is not WIDTHxHEIGHT"),
        ))
    };
    let (w, h) = s.split_once(['x', 'X']).ok_or_else(bad)?;
    let (w, h): (u32, u32) = (
        w.trim().parse().map_err(|_| bad())?,
        h.trim().parse().map_err(|_| bad())?,
    );
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(bad());
    }
    Ok((w, h))
}

fn sibling(scene: &Path, suffix: &str) -> PathBuf {
    let stem = scene
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scene");
    scene.with_file_name(format!("{stem}-{suffix}"))
}

fn print_json(value: &impl serde::Serialize) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).expect("serialisable")
    );
}

/// A path as it is typed in a shell.
fn shell_word(path: &Path) -> String {
    let shown = path.display().to_string();
    if shown.contains(' ') {
        format!("\"{shown}\"")
    } else {
        shown
    }
}

fn run(cli: &Cli) -> Result<ExitCode, Failure> {
    match &cli.command {
        Command::Studio(studio) => return studio.run(cli.json),
        Command::Demo(demo) => demo.run(cli.json)?,
        Command::Check { scene } => {
            let session = load(scene)?;
            // A file it draws that cannot be used is a problem too.
            if let Some(problem) = assets::problem(&session) {
                return Err(problem.into());
            }
            let info = session.info()?;
            if cli.json {
                print_json(&json!({ "ok": true, "info": info }));
            } else {
                println!(
                    "ok: {} ({} nodes, {} beats, {} frames = {:.2} s at {} fps)",
                    scene.display(),
                    info.nodes.len(),
                    info.beats.len(),
                    info.total_frames,
                    info.seconds,
                    info.fps
                );
            }
        }
        Command::Info { scene } => {
            let info = load(scene)?.info()?;
            if cli.json {
                print_json(&info);
            } else {
                print_info(scene, &info);
            }
        }
        Command::Eval { scene, frame, prop } => {
            let session = load(scene)?;
            let frame = session.resolve_frame(frame)?;
            match prop {
                Some(path) => {
                    let path: PropPath = path.parse().map_err(|e: String| {
                        Problem::new("usage", e)
                            .with_hint("use a param id like `a` or node.prop like `dot.pos`")
                    })?;
                    let compiled = session.compiled()?;
                    let value = compiled
                        .value_at(&path, frame)
                        .map_err(|e| Problem::from(&e))?;
                    if cli.json {
                        print_json(&json!({ "frame": frame, "path": path, "value": value }));
                    } else {
                        println!("{}", serde_json::to_string(&value).expect("serialisable"));
                    }
                }
                None => print_json(&session.evaluate(frame)?),
            }
        }
        Command::Render {
            scene,
            frame,
            out,
            size,
            world,
        } => {
            let mut session = load(scene)?;
            let (w, h) = size_or(size, &session, 720)?;
            let frame = session.resolve_frame(frame)?;
            let mut used = None;
            if let Some(world) = world {
                let world = if world.trim_start().starts_with('{') {
                    serde_json::from_str(world).map_err(|e| {
                        Problem::new("usage", format!("--world is not a viewpoint: {e}")).with_hint(
                            r#"give a view's id, or {"view": "v", "yaw": 30, "pitch": 25, "target": [0, 0, 0], "distance": 20, "scale": 0.5}"#,
                        )
                    })?
                } else {
                    session.world_start(world, frame, w, h)?
                };
                session.set_world(Some(world))?;
                used = session.world().cloned();
            }
            let out = out
                .clone()
                .unwrap_or_else(|| sibling(scene, &format!("{frame}.png")));
            if is_svg(&out) {
                let list = session.display_list(frame, w, h)?;
                let svg = sifr_core::svg::to_svg_with(&list, &|src| session.image_href(src));
                write_atomic(&out, svg.as_bytes())?;
            } else {
                // The same rasteriser as video export, so stills match.
                let list = session.display_list(frame, w, h)?;
                let images = assets::bitmaps(&session)?;
                let png =
                    sifr_raster::render_with(&list, sifr_raster::Backdrop::Transparent, &images)
                        .and_then(|p| sifr_raster::png(&p))
                        .map_err(|e| io_problem("cannot render", &out, e))?;
                write_atomic(&out, &png)?;
            }
            match used {
                // The viewpoint drawn, to draw again from it.
                Some(world) if cli.json => print_json(
                    &json!({ "ok": true, "written": out, "frames": [frame], "world": world }),
                ),
                _ => report_written(cli, &out, &[frame]),
            }
        }
        Command::Export {
            scene,
            out,
            size,
            from,
            to,
            crf,
            gif_fps,
            threads,
            ffmpeg,
            progress,
            no_audio,
            captions,
            burn_captions,
            watermark,
        } => {
            let session = load(scene)?;
            if let Some(problem) = assets::problem(&session) {
                return Err(problem.into());
            }
            let (width, height) = size_or(size, &session, 1080)?;
            let total = session.total_frames();
            let first = match from {
                Some(spec) => session.resolve_frame(spec)?,
                None => 0,
            };
            let end = match to {
                Some(spec) => session.resolve_frame(spec)?.saturating_add(1),
                None => total,
            }
            .min(total);
            let out = out.clone().unwrap_or_else(|| scene.with_extension("mp4"));
            let progress = match progress.as_deref() {
                Some("json") => export::Progress::Json,
                Some("none") => export::Progress::None,
                _ if cli.json => export::Progress::None,
                None if !io::stderr().is_terminal() => export::Progress::None,
                _ => export::Progress::Human,
            };
            let scene_dir = scene
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let report = export::export(
                &session,
                scene_dir,
                &export::Options {
                    out,
                    width,
                    height,
                    range: (first, end),
                    crf: *crf,
                    gif_fps: *gif_fps,
                    threads: *threads,
                    ffmpeg: ffmpeg.clone().unwrap_or_else(|| PathBuf::from("ffmpeg")),
                    progress,
                    audio: !no_audio,
                    captions: *captions,
                    burn_captions: *burn_captions,
                    watermark: *watermark,
                },
            )
            .map_err(|p| {
                // Exit 1 only when the scene itself is the problem (a frame
                // that fails to evaluate); usage, I/O and ffmpeg errors exit 2.
                if p.code == "eval" {
                    Failure::Invalid(p)
                } else {
                    Failure::Io(p)
                }
            })?;
            if cli.json {
                print_json(&json!({ "ok": true, "export": report }));
            } else {
                println!("{}", report.written.display());
                for note in &report.notes {
                    eprintln!("note: {note}");
                }
                eprintln!(
                    "{} frames ({:.2} s at {} fps, {}x{}) in {:.1} s: {:.0} frames/s on {} threads",
                    report.frames,
                    report.seconds,
                    report.fps,
                    report.width,
                    report.height,
                    report.elapsed_seconds,
                    report.render_fps,
                    report.threads
                );
            }
        }
        Command::Lint {
            scene,
            frames,
            size,
        } => {
            let session = load(scene)?;
            let (width, height) = size_or(size, &session, 1080)?;
            let frames = match frames {
                Some(list) => Some(
                    list.split(',')
                        .map(|spec| session.resolve_frame(spec.trim()))
                        .collect::<Result<Vec<u32>, Problem>>()
                        .map_err(Failure::Io)?,
                ),
                None => None,
            };
            let opts = sifr_core::lint::LintOptions {
                width,
                height,
                frames,
                ..Default::default()
            };
            let findings = sifr_core::lint::lint(&session, &opts)?;
            if cli.json {
                print_json(&json!({ "ok": findings.is_empty(), "findings": findings }));
            } else if findings.is_empty() {
                println!("ok: no layout problems");
            } else {
                for f in &findings {
                    let more = if f.frames > 1 {
                        format!(" (and {} more checked frames)", f.frames - 1)
                    } else {
                        String::new()
                    };
                    println!("{} at frame {}{more}: {}", f.code, f.frame, f.message);
                    println!("  hint: {}", f.hint);
                }
            }
            if !findings.is_empty() {
                return Err(Failure::Reported);
            }
        }
        Command::Storyboard {
            scene,
            out,
            frames,
            count,
            size,
            cols,
        } => {
            let session = load(scene)?;
            let (w, h) = size_or(size, &session, 270)?;
            let picks = storyboard_frames(&session, frames.as_deref(), *count)?;
            let out = out
                .clone()
                .unwrap_or_else(|| sibling(scene, "storyboard.png"));
            let svg = raster::storyboard(&session, &picks, w, h, (*cols).max(1))?;
            if is_svg(&out) {
                write_atomic(&out, svg.0.as_bytes())?;
            } else {
                let png = raster::png(&svg.0, svg.1, svg.2)
                    .map_err(|e| io_problem("cannot render", &out, e))?;
                write_atomic(&out, &png)?;
            }
            report_written(cli, &out, &picks);
        }
        Command::FitAudio {
            scene,
            pad,
            grow_only,
            stretch,
            write,
            ffmpeg,
        } => {
            let mut session = load(scene)?;
            let ffmpeg = ffmpeg.clone().unwrap_or_else(|| PathBuf::from("ffmpeg"));
            let seconds = export::measure_audio(&session, scene_dir_of(scene), &ffmpeg, false)
                .map_err(Failure::Io)?;
            let fit = sifr_core::captions::Fit {
                pad: *pad,
                grow_only: *grow_only,
                stretch: *stretch,
            };
            let tx = sifr_core::captions::fit_beats(session.document(), &seconds, fit);
            let inverse = session.apply(&tx)?;
            if *write {
                write_atomic(
                    scene,
                    (session.to_json()
                        + "
")
                    .as_bytes(),
                )?;
            }
            if cli.json {
                print_json(
                    &json!({ "ok": true, "written": write.then_some(scene), "seconds": seconds, "transaction": tx, "inverse": inverse }),
                );
            } else if *write {
                print_json(&inverse);
            } else {
                print_json(&tx);
            }
        }
        Command::Narration { scene } => {
            let session = load(scene)?;
            // When each line is said (the track's measured `seconds`, else to its beat's end).
            let lines = sifr_core::captions::transcript(&session.compiled()?, &Default::default());
            let said = |id: &str| lines.iter().find(|l| l.track.as_deref() == Some(id));
            let tracks: Vec<_> = session
                .document()
                .audio
                .iter()
                .filter_map(|t| {
                    let caption = t.caption.as_deref()?;
                    let line = said(t.id.as_str());
                    Some(json!({
                        "id": t.id,
                        "src": t.src,
                        "beat": t.beat,
                        "start": line.map(|l| l.start),
                        "end": line.map(|l| l.end),
                        "text": sifr_core::captions::spoken(caption),
                        // For an expressive voice: the directions as audio tags.
                        "directed": sifr_core::captions::directed(caption),
                        "directions": sifr_core::captions::directions(caption)
                            .into_iter()
                            .map(|d| d.text)
                            .collect::<Vec<_>>(),
                    }))
                })
                .collect();
            if cli.json {
                // The whole transcript too: every line in time order, beats' own captions included.
                let transcript: Vec<_> = lines
                    .iter()
                    .map(|l| json!({ "start": l.start, "end": l.end, "beat": l.beat, "track": l.track, "text": l.text }))
                    .collect();
                print_json(&json!({
                    "ok": true,
                    "tracks": tracks,
                    "transcript": transcript,
                    "description": session.document().description,
                }));
            } else {
                for t in &tracks {
                    println!(
                        "{}	{}	{}",
                        t["id"].as_str().unwrap_or(""),
                        t["src"].as_str().unwrap_or(""),
                        t["text"].as_str().unwrap_or("")
                    );
                }
            }
        }
        Command::Captions { scene, out, ffmpeg } => {
            let session = load(scene)?;
            let ffmpeg = ffmpeg.clone().unwrap_or_else(|| PathBuf::from("ffmpeg"));
            let seconds = export::measure_audio(&session, scene_dir_of(scene), &ffmpeg, true)
                .map_err(Failure::Io)?;
            let cues = sifr_core::captions::cues(&session.compiled()?, &seconds);
            let text = match out.extension().and_then(|e| e.to_str()) {
                Some(e) if e.eq_ignore_ascii_case("vtt") => sifr_core::captions::vtt(&cues),
                Some(e) if e.eq_ignore_ascii_case("srt") => sifr_core::captions::srt(&cues),
                _ => {
                    return Err(Failure::Io(
                        Problem::new(
                            "usage",
                            format!("cannot write captions to {}", out.display()),
                        )
                        .with_hint("use a .srt or .vtt output file"),
                    ));
                }
            };
            write_atomic(out, text.as_bytes())?;
            if cli.json {
                let cues: Vec<_> = cues
                    .iter()
                    .map(|c| json!({ "start": c.start, "end": c.end, "text": c.text }))
                    .collect();
                print_json(&json!({ "ok": true, "written": out, "cues": cues }));
            } else {
                println!("{}", out.display());
            }
        }
        Command::Apply {
            scene,
            transaction,
            write,
        } => {
            let mut session = load(scene)?;
            let tx = if transaction == "-" {
                let mut s = String::new();
                io::stdin().read_to_string(&mut s).map_err(|e| {
                    Failure::Io(Problem::new("io", format!("cannot read stdin: {e}")))
                })?;
                s
            } else if transaction.trim_start().starts_with(['{', '[']) {
                transaction.clone()
            } else {
                read(Path::new(transaction))?
            };
            let inverse = session.apply_json(&tx)?;
            let doc = session.to_json() + "\n";
            if *write {
                write_atomic(scene, doc.as_bytes())?;
                if cli.json {
                    print_json(&json!({ "ok": true, "written": scene, "inverse": inverse }));
                } else {
                    print_json(&inverse);
                }
            } else if cli.json {
                print_json(
                    &json!({ "ok": true, "document": session.document(), "inverse": inverse }),
                );
            } else {
                say(format_args!("{doc}"));
            }
        }
        Command::Set {
            scene,
            path,
            value,
            frame,
            write,
        } => {
            let mut session = load(scene)?;
            let frame = session.resolve_frame(frame)?;
            // JSON if it parses, else a bare string (`red`, `#ff0000`).
            // Text-like props (text, TeX, colours, node references) take the
            // argument as a string, so `sifr set s.json eq1.src 42` sets the
            // formula "42" rather than failing on the number 42.
            let text_like = match sifr_core::edit::parse_path(path)? {
                PropPath::NodeProp { node, prop } => session
                    .document()
                    .node(node.as_str())
                    .and_then(|n| session.registry().get(&n.ty))
                    .and_then(|t| t.prop_spec(&prop))
                    .is_some_and(|spec| {
                        matches!(
                            spec.ty,
                            sifr_core::ValueType::Text
                                | sifr_core::ValueType::Tex
                                | sifr_core::ValueType::Label
                                | sifr_core::ValueType::Choice(_)
                                | sifr_core::ValueType::Color
                                | sifr_core::ValueType::NodeRef(_)
                        )
                    }),
                PropPath::Param(_) => false,
            };
            let json: serde_json::Value = if text_like && !value.trim_start().starts_with('{') {
                serde_json::Value::String(value.clone())
            } else {
                serde_json::from_str(value)
                    .unwrap_or_else(|_| serde_json::Value::String(value.clone()))
            };
            let inverse = if json.get("expr").is_some() {
                let target: PropPath = sifr_core::edit::parse_path(path)?;
                let PropPath::NodeProp { node, prop } = target else {
                    return Err(Problem::new("usage", "params cannot be expressions").into());
                };
                let op = json!({ "op": "setProp", "node": node, "prop": prop, "value": json });
                session.apply_json(&op.to_string())?
            } else {
                let value: sifr_core::Value = serde_json::from_value(json).map_err(|e| {
                    Problem::new("usage", format!("cannot use `{value}` as a value: {e}"))
                        .with_hint("values are numbers, [x, y] vectors, strings or booleans")
                })?;
                session.set_value(path, frame, value)?
            };
            let doc = session.to_json() + "\n";
            if *write {
                write_atomic(scene, doc.as_bytes())?;
                if cli.json {
                    print_json(
                        &json!({ "ok": true, "written": scene, "frame": frame, "inverse": inverse }),
                    );
                } else {
                    print_json(&inverse);
                }
            } else if cli.json {
                print_json(
                    &json!({ "ok": true, "frame": frame, "document": session.document(), "inverse": inverse }),
                );
            } else {
                say(format_args!("{doc}"));
            }
        }
        Command::Mcp { root, ffmpeg } => {
            // stdout is the protocol from here on: nothing else prints to it.
            let root = root.clone().unwrap_or_else(|| PathBuf::from("."));
            mcp::serve(
                &root,
                ffmpeg.clone().unwrap_or_else(|| PathBuf::from("ffmpeg")),
            )
            .map_err(Failure::Io)?;
        }
        Command::Types { names, figures } => {
            let registry = sifr_core::Registry::builtin();
            let mut types = registry.describe();
            if !names.is_empty() {
                let all: Vec<_> = types.iter().map(|t| t.name.clone()).collect();
                let mut chosen = Vec::new();
                for name in names {
                    let Some(at) = all.iter().position(|n| n == name) else {
                        return Err(Failure::Io(
                            Problem::new(
                                "unknown-node-type",
                                format!("unknown node type `{name}`"),
                            )
                            .with_hint(format!("node types are: {}", all.join(", "))),
                        ));
                    };
                    chosen.push(types[at].clone());
                }
                types = chosen;
            }
            if let Some(folder) = figures {
                fs::create_dir_all(folder).map_err(|e| io_problem("cannot create", folder, e))?;
                for t in &types {
                    let path = folder.join(format!("{}.svg", t.name));
                    let svg = sifr_core::catalogue::figure_svg(&registry, &t.name)?;
                    fs::write(&path, svg).map_err(|e| io_problem("cannot write", &path, e))?;
                }
            }
            if cli.json {
                print_json(&types);
            } else {
                for t in &types {
                    let mut family = match &t.family {
                        Some(f) => format!(" [morphs with the {f} family]"),
                        None => String::new(),
                    };
                    if t.rigid {
                        family.push_str(" [rigid: keeps its shape when a group bends]");
                    }
                    if t.backdrop {
                        family.push_str(" [backdrop: layout checks pass over it]");
                    }
                    println!(
                        "{}{}{family}: {}",
                        t.name,
                        if t.drawn { "" } else { " (not drawn)" },
                        t.help
                    );
                    for p in &t.props {
                        let default = match &p.default {
                            Some(v) => {
                                format!(" = {}", serde_json::to_string(v).expect("serialisable"))
                            }
                            None if p.required => " (required)".into(),
                            None => " (optional)".into(),
                        };
                        let anim = if p.animatable { ", animatable" } else { "" };
                        let ty = match &p.options {
                            Some(options) => format!("{} ({})", p.ty, options.join("|")),
                            None => p.ty.clone(),
                        };
                        println!("  {:<10} {ty}{default}{anim}  {}", p.name, p.help);
                    }
                    for c in &t.computed {
                        println!(
                            "  {:<10} {} (computed, read-only)  {}",
                            c.name, c.ty, c.help
                        );
                    }
                    println!();
                }
            }
        }
        Command::New { path, force } => {
            if path.exists() && !force {
                return Err(Failure::Io(Problem::new(
                    "exists",
                    format!(
                        "{} already exists; pass --force to overwrite",
                        path.display()
                    ),
                )));
            }
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent).map_err(|e| io_problem("cannot create", parent, e))?;
            }
            write_atomic(path, STARTER_SCENE.as_bytes())?;
            if cli.json {
                print_json(&json!({ "ok": true, "written": path }));
            } else {
                println!("wrote {}", path.display());
                eprintln!("next: sifr export {}", shell_word(path));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

fn report_written(cli: &Cli, out: &Path, frames: &[u32]) {
    if cli.json {
        print_json(&json!({ "ok": true, "written": out, "frames": frames }));
    } else {
        println!("{}", out.display());
    }
}

fn storyboard_frames(
    session: &Session,
    frames: Option<&str>,
    count: Option<u32>,
) -> Result<Vec<u32>, Failure> {
    let total = session.total_frames();
    let last = total.saturating_sub(1);
    if let Some(list) = frames {
        return list
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|spec| session.resolve_frame(spec).map_err(Failure::from))
            .collect();
    }
    if let Some(n) = count {
        let n = n.clamp(1, 100);
        return Ok((0..n)
            .map(|i| {
                if n == 1 {
                    0
                } else {
                    (u64::from(last) * u64::from(i) / u64::from(n - 1)) as u32
                }
            })
            .collect());
    }
    // Start, middle and last frame of every beat.
    let info = session.info()?;
    let mut picks: Vec<u32> = info
        .beats
        .iter()
        .flat_map(|b| [b.start, b.start + b.frames / 2, b.end - 1])
        .collect();
    picks.dedup();
    if picks.is_empty() {
        picks.push(0);
    }
    Ok(picks)
}

fn print_info(scene: &Path, info: &Info) {
    println!(
        "{}: {} frames at {} fps ({:.2} s)",
        scene.display(),
        info.total_frames,
        info.fps,
        info.seconds
    );
    if !info.params.is_empty() {
        let params: Vec<String> = info
            .params
            .iter()
            .map(|p| {
                format!(
                    "{} = {}",
                    p.id,
                    serde_json::to_string(&p.value).expect("serialisable")
                )
            })
            .collect();
        println!("params: {}", params.join(", "));
    }
    let nodes: Vec<String> = info
        .nodes
        .iter()
        .map(|n| format!("{} ({})", n.id, n.ty))
        .collect();
    println!("nodes:  {}", nodes.join(", "));
    for a in &info.assets {
        let size = a.size.map(|[w, h]| format!(" {w}x{h}")).unwrap_or_default();
        let why = a
            .problem
            .as_deref()
            .map(|p| format!(": {p}"))
            .unwrap_or_default();
        println!(
            "file:   {} ({}, {}{size}){why}",
            a.src,
            a.nodes.join(", "),
            a.status
        );
    }
    println!("beats:");
    for b in &info.beats {
        let name = b
            .name
            .as_deref()
            .map(|n| format!("  \"{n}\""))
            .unwrap_or_default();
        println!(
            "  {:<8} frames {:>5}-{:<5} ({} frames, {:.2} s){name}",
            b.id.as_str(),
            b.start,
            b.end,
            b.frames,
            f64::from(b.frames) / f64::from(info.fps)
        );
        for c in &b.clips {
            let placed = match (&c.after, &c.with) {
                (Some(a), _) => format!("  [after {}]", a.as_str()),
                (None, Some(w)) => format!("  [with {}]", w.as_str()),
                _ => String::new(),
            };
            println!(
                "    {:<8} {:>5}-{:<5} {}{placed}",
                c.id.as_str(),
                c.start,
                c.end,
                c.summary
            );
        }
        // Tweens of one camera that run together, edited as one move.
        for m in &b.moves {
            let clips: Vec<&str> = m.clips.iter().map(|c| c.as_str()).collect();
            println!(
                "    {:<8} {:>5}-{:<5} camera move of {}: {} ({})",
                "move",
                m.start,
                m.end,
                m.camera.as_str(),
                m.props.join(", "),
                clips.join(", ")
            );
        }
    }
}

/// The folder a scene's relative paths (audio) are resolved in.
fn scene_dir_of(scene: &Path) -> &Path {
    scene
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn help_starts_with_everyday_commands_and_one_line_each() {
        let mut cli = Cli::command();
        cli.build();
        let names: Vec<_> = cli.get_subcommands().map(|c| c.get_name()).collect();
        assert_eq!(names[..4], ["demo", "new", "export", "studio"]);
        for command in cli.get_subcommands() {
            let about = command.get_about().expect("a description").to_string();
            assert!(about.len() <= 72, "{}: {about}", command.get_name());
        }
    }

    #[test]
    fn new_writes_scene_json_by_default() {
        let cli = Cli::try_parse_from(["sifr", "new"]).unwrap();
        assert!(
            matches!(cli.command, Command::New { path, .. } if path == Path::new("scene.json"))
        );
    }
}
