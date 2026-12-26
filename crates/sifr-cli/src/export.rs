//! Video export: render every frame in parallel and pipe them, in order, to
//! ffmpeg as raw pixels, or write them as a GIF here (see `gif`).
//!
//! Frames are pure functions of the document, so workers render them
//! independently. A writer takes them strictly in frame order, and
//! workers never run more than a few pictures ahead of it, so memory stays
//! bounded.
//!
//! A run of frames in which nothing moves is one picture: it is evaluated,
//! drawn and converted once, and written as many times as it has frames
//! (see `Prepared::still`). In an explanation most frames are such holds.
//!
//! Each render thread keeps its canvas from picture to picture
//! (`video::Painter`), so a picture costs what it shows, not the size of
//! the frame: what matters at 4K.
//!
//! Every picture is evaluated once before ffmpeg starts (on all threads),
//! so a frame that fails (say `sqrt(-1)`) is reported by number instead of
//! halfway through an encode.
//!
//! Colour: RGB is converted to Y'CbCr with the BT.709 matrix at TV range,
//! and the file is tagged to match, so players show the colours the
//! renderer drew. For MP4 and WebM the render threads convert (4:2:0, a
//! third of the bytes to pipe); ffmpeg converts for ProRes. Frames are
//! composited over black (video has no alpha).

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use serde::Serialize;
use sifr_core::captions::{self, Cue};
use sifr_core::compile::Compiled;
use sifr_core::{Problem, Session};
use sifr_raster::video::{self, Overlay, Painter};

use crate::gif;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp4,
    Webm,
    Mov,
    Gif,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Format> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" => Some(Format::Mp4),
            "webm" => Some(Format::Webm),
            "mov" => Some(Format::Mov),
            "gif" => Some(Format::Gif),
            _ => None,
        }
    }

    /// Whether the render threads hand ffmpeg `yuv420p` frames (already
    /// converted with BT.709) instead of RGBA ones.
    fn takes_yuv(self) -> bool {
        matches!(self, Format::Mp4 | Format::Webm)
    }

    /// Whether ffmpeg makes the file.
    fn takes_ffmpeg(self) -> bool {
        self != Format::Gif
    }

    fn muxer(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::Webm => "webm",
            Format::Mov => "mov",
            Format::Gif => "gif",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// A single updating line on stderr.
    Human,
    /// JSON lines on stderr: `{"progress": {"done": n, "total": m}}`.
    Json,
    None,
}

pub struct Options {
    pub out: PathBuf,
    pub width: u32,
    pub height: u32,
    /// First frame (inclusive) and end frame (exclusive).
    pub range: (u32, u32),
    /// Quality: lower is better. Defaults per format.
    pub crf: Option<u32>,
    /// GIF frame rate (GIF delays are in 1/100 s, so 60 fps is not exact).
    pub gif_fps: u32,
    pub threads: usize,
    pub ffmpeg: PathBuf,
    pub progress: Progress,
    pub audio: bool,
    /// Write the captions next to the output as `.srt`.
    pub captions: bool,
    /// Draw the captions into the frames.
    pub burn_captions: bool,
    /// Draw Sifr's mark into a corner of every frame.
    pub watermark: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub written: PathBuf,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub first_frame: u32,
    pub frames: u32,
    /// How many pictures were drawn: a run of frames in which nothing
    /// moves is drawn once and written for each of its frames.
    pub pictures: usize,
    pub seconds: f64,
    pub audio_tracks: usize,
    pub threads: usize,
    pub elapsed_seconds: f64,
    pub render_fps: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn problem(code: &str, message: impl Into<String>) -> Problem {
    Problem::new(code, message)
}

/// The length of an audio file in seconds, by decoding it with ffmpeg
/// (8 kHz mono, 16-bit) and counting the samples.
pub fn audio_seconds(ffmpeg: &Path, path: &Path) -> Result<f64, Problem> {
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            problem(
                "ffmpeg-missing",
                format!("cannot run ffmpeg ({}): {e}", ffmpeg.display()),
            )
            .with_hint(FFMPEG_HINT)
        })?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(problem(
            "ffmpeg",
            format!("cannot read {}: {}", path.display(), message.trim()),
        ));
    }
    Ok(output.stdout.len() as f64 / 2.0 / 8000.0)
}

/// Measured lengths (seconds) of the scene's audio tracks by id: all of
/// them, or only those with a caption. For captions a missing file is left
/// out (its caption then runs to the end of its beat); for fitting it is an
/// error.
pub fn measure_audio(
    session: &Session,
    scene_dir: &Path,
    ffmpeg: &Path,
    only_captioned: bool,
) -> Result<HashMap<String, f64>, Problem> {
    let mut out = HashMap::new();
    for t in &session.document().audio {
        if only_captioned && t.caption.is_none() {
            continue;
        }
        let path = scene_dir.join(&t.src);
        if !path.is_file() {
            if only_captioned {
                continue;
            }
            return Err(problem(
                "io",
                format!("audio track `{}`: no file at {}", t.id, path.display()),
            )
            .with_hint("audio `src` is a path relative to the scene file"));
        }
        out.insert(t.id.to_string(), audio_seconds(ffmpeg, &path)?);
    }
    Ok(out)
}

/// An audio track resolved for ffmpeg.
struct Track {
    path: PathBuf,
    /// Start in seconds relative to the first exported frame (may be < 0).
    start: f64,
    gain: f64,
}

fn audio_tracks(session: &Session, scene_dir: &Path, first: u32) -> Result<Vec<Track>, Problem> {
    let compiled = session.compiled()?;
    let fps = f64::from(session.document().fps);
    session
        .document()
        .audio
        .iter()
        .map(|t| {
            let path = scene_dir.join(&t.src);
            if !path.is_file() {
                return Err(problem(
                    "io",
                    format!("audio track `{}`: no file at {}", t.id, path.display()),
                )
                .with_hint("audio `src` is a path relative to the scene file"));
            }
            let beat = compiled.beat_start(t.beat.as_str()).unwrap_or(0);
            let start_frame = i64::from(beat) + i64::from(t.offset) - i64::from(first);
            Ok(Track {
                path,
                start: start_frame as f64 / fps,
                gain: t.gain,
            })
        })
        .collect()
}

fn ffmpeg_args(
    opts: &Options,
    format: Format,
    fps: u32,
    tracks: &[Track],
    tmp: &Path,
) -> Vec<String> {
    let s = |v: &str| v.to_owned();
    let (w, h) = (opts.width, opts.height);
    let frames = opts.range.1 - opts.range.0;
    let mut args = vec![
        s("-hide_banner"),
        s("-loglevel"),
        s("error"),
        s("-y"),
        s("-f"),
        s("rawvideo"),
        s("-pix_fmt"),
        s(if format.takes_yuv() {
            "yuv420p"
        } else {
            "rgba"
        }),
    ];
    args.extend([
        s("-s"),
        format!("{w}x{h}"),
        s("-framerate"),
        fps.to_string(),
        s("-i"),
        s("-"),
    ]);
    for t in tracks {
        args.extend([s("-i"), t.path.display().to_string()]);
    }
    // Tag the frames (ffmpeg takes the stream's colour tags from the frames,
    // not only from the options). Frames that arrive as Y'CbCr are BT.709
    // already and pass through untouched; where ffmpeg converts, it uses
    // the BT.709 matrix.
    let bt709 = "scale=out_color_matrix=bt709:out_range=tv";
    let tag_frames = "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv";
    let tags = [
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_range",
        "tv",
    ];
    match format {
        Format::Mp4 => {
            args.extend([s("-vf"), s(tag_frames)]);
            // No forced profile: x264 picks High for 8-bit 4:2:0, and lossless
            // (--crf 0) needs High 4:4:4 Predictive.
            args.extend([s("-c:v"), s("libx264"), s("-preset"), s("medium")]);
            args.extend([
                s("-crf"),
                opts.crf.unwrap_or(18).to_string(),
                s("-movflags"),
                s("+faststart"),
            ]);
            args.extend(tags.map(s));
        }
        Format::Webm => {
            args.extend([s("-vf"), s(tag_frames)]);
            args.extend([
                s("-c:v"),
                s("libvpx-vp9"),
                s("-b:v"),
                s("0"),
                s("-row-mt"),
                s("1"),
            ]);
            args.extend([s("-crf"), opts.crf.unwrap_or(30).to_string()]);
            args.extend(tags.map(s));
        }
        Format::Mov => {
            args.extend([s("-vf"), format!("{bt709},format=yuv422p10le,{tag_frames}")]);
            args.extend([s("-c:v"), s("prores_ks"), s("-profile:v"), s("3")]);
            args.extend(tags.map(s));
        }
        Format::Gif => unreachable!("GIF is written without ffmpeg"),
    }
    if !tracks.is_empty() {
        let mut graph = String::new();
        for (i, t) in tracks.iter().enumerate() {
            let input = i + 1;
            let trim = (-t.start).max(0.0);
            let delay_ms = (t.start.max(0.0) * 1000.0).round() as u64;
            graph.push_str(&format!(
                "[{input}:a]atrim=start={trim:.6},asetpts=PTS-STARTPTS,adelay={delay_ms}:all=1,volume={:.6}[a{i}];",
                t.gain
            ));
        }
        if tracks.len() == 1 {
            graph.push_str("[a0]anull[aout]");
        } else {
            for i in 0..tracks.len() {
                graph.push_str(&format!("[a{i}]"));
            }
            graph.push_str(&format!(
                "amix=inputs={}:normalize=0:duration=longest[aout]",
                tracks.len()
            ));
        }
        args.extend([
            s("-filter_complex"),
            graph,
            s("-map"),
            s("0:v"),
            s("-map"),
            s("[aout]"),
        ]);
        match format {
            Format::Mp4 => args.extend([s("-c:a"), s("aac"), s("-b:a"), s("192k")]),
            Format::Webm => args.extend([s("-c:a"), s("libopus"), s("-b:a"), s("160k")]),
            Format::Mov => args.extend([s("-c:a"), s("pcm_s16le")]),
            Format::Gif => {}
        }
    }
    // An explicit duration: the piped video defines it, audio is cut to it.
    args.extend([
        s("-t"),
        format!("{:.6}", f64::from(frames) / f64::from(fps)),
    ]);
    args.extend([s("-f"), s(format.muxer()), tmp.display().to_string()]);
    args
}

/// How to get ffmpeg on this system.
const FFMPEG_HINT: &str = if cfg!(windows) {
    "install it with `winget install Gyan.FFmpeg` and open a new terminal, pass --ffmpeg <path>, or export a .gif, which needs none"
} else if cfg!(target_os = "macos") {
    "install it with `brew install ffmpeg`, pass --ffmpeg <path>, or export a .gif, which needs none"
} else {
    "install it with your package manager (`sudo apt install ffmpeg`), pass --ffmpeg <path>, or export a .gif, which needs none"
};

/// Keep the last lines ffmpeg printed, read on a thread of their own so a
/// chatty ffmpeg can never block on a full pipe.
fn drain(child: &mut Child) -> std::thread::JoinHandle<Vec<String>> {
    let stderr = child.stderr.take().expect("stderr is piped");
    std::thread::spawn(move || {
        let mut tail: Vec<String> = Vec::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            tail.push(line);
            if tail.len() > 40 {
                tail.remove(0);
            }
        }
        tail
    })
}

/// Where the render threads and the writer are, in pictures (indices into
/// the list of pictures to draw).
struct Window {
    next: usize,
    written: usize,
}

/// Evaluate every picture's frame on `threads` threads, before anything is
/// encoded. The problem is the lowest frame that fails, as when they were
/// checked one after another.
fn preflight(session: &Session, shots: &[(u32, u32)], threads: usize) -> Result<(), Problem> {
    let next = AtomicUsize::new(0);
    let lowest = AtomicU32::new(u32::MAX);
    let failed: Mutex<Option<(u32, Problem)>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(shots.len()).max(1) {
            scope.spawn(|| {
                let Ok(compiled) = session.compiled() else {
                    return;
                };
                loop {
                    let Some(&(f, _)) = shots.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        return;
                    };
                    // Frames are handed out in order: past a failure, no
                    // lower frame is left to hand out.
                    if f > lowest.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Err(e) = compiled.evaluate(f) {
                        lowest.fetch_min(f, Ordering::Relaxed);
                        let mut slot = failed.lock().expect("failure lock");
                        if slot.as_ref().is_none_or(|(g, _)| f < *g) {
                            *slot = Some((f, Problem::from(&e)));
                        }
                    }
                }
            });
        }
    });
    match failed.into_inner().expect("failure lock") {
        None => Ok(()),
        Some((f, mut p)) => {
            p.message = format!("frame {f}: {}", p.message);
            Err(p.with_hint(
                "fix the expression, or export a frame range that avoids it with --from/--to",
            ))
        }
    }
}

/// The colours of a GIF, from up to 32 pictures spread over it.
fn gif_palette(
    session: &Session,
    draw: &(dyn Fn(&mut Painter, &Compiled<'_>, u32) -> Result<(), Problem> + Sync),
    (width, height): (u32, u32),
    shots: &[(u32, u32)],
    threads: usize,
) -> Result<gif::Palette, Problem> {
    let samples = shots.len().min(32);
    let next = AtomicUsize::new(0);
    let colours = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(samples))
            .map(|_| {
                scope.spawn(|| -> Result<gif::Colours, Problem> {
                    let compiled = session.compiled()?;
                    let mut painter = Painter::new(width, height)?;
                    let mut colours = gif::Colours::default();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= samples {
                            return Ok(colours);
                        }
                        draw(&mut painter, &compiled, shots[i * shots.len() / samples].0)?;
                        colours.add(painter.rgba());
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().expect("a palette thread"))
            .try_fold(gif::Colours::default(), |all, one| {
                Ok::<_, Problem>(all.with(one?))
            })
    })?;
    Ok(colours.palette())
}

/// What takes the pictures, in order, and makes the file.
enum Sink {
    Ffmpeg {
        child: Child,
        stdin: ChildStdin,
        tail: std::thread::JoinHandle<Vec<String>>,
    },
    Gif(gif::Writer<BufWriter<File>>),
}

impl Sink {
    /// Show a picture for one more frame (or tick of a GIF).
    fn write(&mut self, bytes: &[u8]) -> Result<(), Problem> {
        match self {
            Sink::Ffmpeg { stdin, .. } => stdin
                .write_all(bytes)
                .map_err(|e| problem("ffmpeg", format!("ffmpeg stopped reading frames: {e}"))),
            Sink::Gif(writer) => writer.picture(bytes, 1).map_err(gif_problem),
        }
    }

    /// The pictures are all there (or `failed`): complete the file.
    fn finish(self, failed: Option<Problem>) -> Result<(), Problem> {
        match self {
            Sink::Ffmpeg {
                mut child,
                stdin,
                tail,
            } => {
                drop(stdin); // end of input: ffmpeg finishes the file
                if let Some(p) = failed {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(with_tail(p, &tail.join().unwrap_or_default()));
                }
                let status = child
                    .wait()
                    .map_err(|e| problem("ffmpeg", format!("waiting for ffmpeg: {e}")))?;
                let tail = tail.join().unwrap_or_default();
                if status.success() {
                    Ok(())
                } else {
                    let p = problem("ffmpeg", format!("ffmpeg failed ({status})"));
                    Err(with_tail(p, &tail))
                }
            }
            Sink::Gif(writer) => match failed {
                Some(p) => Err(p),
                None => writer.finish().map_err(gif_problem),
            },
        }
    }
}

fn gif_problem(e: ::gif::EncodingError) -> Problem {
    problem("io", format!("cannot write the GIF: {e}"))
}

/// Export the session's document. `scene_dir` resolves audio paths.
pub fn export(session: &Session, scene_dir: &Path, opts: &Options) -> Result<Report, Problem> {
    let started = Instant::now();
    let format = Format::from_path(&opts.out).ok_or_else(|| {
        problem("usage", format!("cannot export to {}", opts.out.display()))
            .with_hint("use a .mp4, .webm, .mov or .gif output file")
    })?;
    let (w, h) = (opts.width, opts.height);
    if format != Format::Gif && (w % 2 != 0 || h % 2 != 0) {
        return Err(problem(
            "usage",
            format!("video size {w}x{h} must have even width and height"),
        )
        .with_hint("try 1920x1080, 1280x720 or 3840x2160"));
    }
    let (first, end) = opts.range;
    if end <= first {
        return Err(problem(
            "usage",
            format!("empty frame range {first}..{end}"),
        ));
    }
    let fps = session.document().fps;
    let total = end - first;

    let threads = if opts.threads == 0 {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    } else {
        opts.threads
    }
    .clamp(1, 64);

    // Captions, timed against the measured length of captioned tracks.
    let fps_f = f64::from(fps);
    let cues = if opts.captions || opts.burn_captions {
        let seconds = measure_audio(session, scene_dir, &opts.ffmpeg, true)?;
        captions::cues(&session.compiled()?, &seconds)
    } else {
        Vec::new()
    };
    let cue_list = &cues;

    // The pictures to draw: a run of frames in which nothing moves is one
    // picture, shown for all its frames. A caption drawn into the frames
    // starts a new picture where it changes.
    let shots = video::shots(
        session.prepared(),
        first,
        end,
        opts.burn_captions.then_some(cue_list.as_slice()),
        fps,
    );

    // Pre-flight: every picture must evaluate.
    preflight(session, &shots, threads)?;

    // A GIF shows only the pictures at its own ticks.
    let shots = if format == Format::Gif {
        gif::shots(&shots, fps, opts.gif_fps)
    } else {
        shots
    };
    let shots = &shots;
    let to_write: u32 = shots.iter().map(|shot| shot.1).sum();

    let mut notes = Vec::new();
    let tracks = if !opts.audio || session.document().audio.is_empty() {
        Vec::new()
    } else if format == Format::Gif {
        notes.push("GIF has no audio: the audio tracks were left out".into());
        Vec::new()
    } else {
        audio_tracks(session, scene_dir, first)?
    };
    if format == Format::Gif && opts.gif_fps != fps {
        notes.push(format!(
            "GIF is written at {} fps (delays are whole 1/100 s); the scene is {fps} fps",
            opts.gif_fps
        ));
    }

    let tmp = opts.out.with_file_name(format!(
        "{}.tmp~",
        opts.out
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("export")
    ));
    // Bitmaps decoded once, shared by every render thread.
    let images = &video::bitmaps(session)?;
    let registry = session.registry();
    let draw = |painter: &mut Painter, compiled: &Compiled<'_>, f: u32| {
        let overlay = Overlay {
            caption: if opts.burn_captions {
                video::caption_at(cue_list, f, fps)
            } else {
                None
            },
            watermark: opts.watermark,
        };
        painter.draw(compiled, registry, f, overlay, images)
    };

    let mut palette = None;
    let mut sink = if format.takes_ffmpeg() {
        let args = ffmpeg_args(opts, format, fps, &tracks, &tmp);
        let mut child = Command::new(&opts.ffmpeg)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                problem(
                    "ffmpeg-missing",
                    format!("cannot run ffmpeg ({}): {e}", opts.ffmpeg.display()),
                )
                .with_hint(FFMPEG_HINT)
            })?;
        Sink::Ffmpeg {
            tail: drain(&mut child),
            stdin: child.stdin.take().expect("stdin is piped"),
            child,
        }
    } else {
        let (Ok(width), Ok(height)) = (u16::try_from(w), u16::try_from(h)) else {
            return Err(problem("usage", format!("{w}x{h} is too large for a GIF")));
        };
        let colours = gif_palette(session, &draw, (w, h), shots, threads)?;
        let file = File::create(&tmp)
            .map_err(|e| problem("io", format!("cannot write {}: {e}", opts.out.display())))?;
        let writer = gif::Writer::new(
            BufWriter::new(file),
            (width, height),
            opts.gif_fps,
            &colours,
        )
        .map_err(gif_problem)?;
        palette = Some(colours);
        Sink::Gif(writer)
    };
    let (draw, palette) = (&draw, palette.as_ref());

    // Workers run at most this many pictures ahead of the writer.
    let window_size = threads * 2;
    let window = Arc::new((
        Mutex::new(Window {
            next: 0,
            written: 0,
        }),
        Condvar::new(),
    ));
    let cancel = AtomicBool::new(false);
    let (tx, rx) = sync_channel::<(usize, Result<Vec<u8>, Problem>)>(window_size);

    let mut write_error: Option<Problem> = None;
    let mut last_report = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let tx = tx.clone();
            let window = Arc::clone(&window);
            let cancel = &cancel;
            scope.spawn(move || {
                let compiled = match session.compiled() {
                    Ok(c) => c,
                    Err(p) => {
                        let _ = tx.send((0, Err(p)));
                        return;
                    }
                };
                // This thread's canvas, kept from picture to picture.
                let mut painter = match Painter::new(w, h) {
                    Ok(painter) => painter,
                    Err(p) => {
                        let _ = tx.send((0, Err(p)));
                        return;
                    }
                };
                loop {
                    let index = {
                        let (lock, cvar) = &*window;
                        let mut state = lock.lock().expect("window lock");
                        while state.next < shots.len()
                            && state.next >= state.written + window_size
                            && !cancel.load(Ordering::Relaxed)
                        {
                            state = cvar.wait(state).expect("window lock");
                        }
                        if state.next >= shots.len() || cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        state.next += 1;
                        state.next - 1
                    };
                    let result =
                        draw(&mut painter, &compiled, shots[index].0).map(|()| match palette {
                            Some(palette) => palette.indexed(painter.rgba()),
                            None if format.takes_yuv() => painter.yuv420().to_vec(),
                            None => painter.rgba().to_vec(),
                        });
                    if tx.send((index, result)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx);

        // The writer: pictures strictly in order, each for as
        // many frames as it shows.
        let mut pending: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        let mut next_to_write = 0;
        let mut done = 0u32;
        'pictures: for (index, result) in rx.iter() {
            match result {
                Ok(bytes) => {
                    pending.insert(index, bytes);
                }
                Err(mut p) => {
                    let f = shots.get(index).map_or(first, |shot| shot.0);
                    p.message = format!("frame {f}: {}", p.message);
                    write_error = Some(p);
                    break;
                }
            }
            while let Some(bytes) = pending.remove(&next_to_write) {
                for _ in 0..shots[next_to_write].1 {
                    if let Err(p) = sink.write(&bytes) {
                        write_error = Some(p);
                        break 'pictures;
                    }
                    done += 1;
                    match opts.progress {
                        Progress::Json if done.is_multiple_of(10) || done == to_write => {
                            eprintln!("{{\"progress\":{{\"done\":{done},\"total\":{to_write}}}}}");
                        }
                        Progress::Human
                            if last_report.elapsed().as_millis() >= 150 || done == to_write =>
                        {
                            let rate = f64::from(done) / started.elapsed().as_secs_f64().max(1e-9);
                            eprint!("\rexporting frame {done}/{to_write} ({rate:.0} frames/s)   ");
                            last_report = Instant::now();
                        }
                        _ => {}
                    }
                }
                next_to_write += 1;
                let (lock, cvar) = &*window;
                lock.lock().expect("window lock").written = next_to_write;
                cvar.notify_all();
            }
        }
        if write_error.is_some() {
            {
                // Under the lock, so a worker cannot check the flag, miss
                // this store and then wait for a wake-up that never comes.
                let _held = window.0.lock().expect("window lock");
                cancel.store(true, Ordering::Relaxed);
            }
            window.1.notify_all();
            // Drain so blocked workers can finish.
            for _ in rx.iter() {}
        }
    });
    if opts.progress == Progress::Human {
        eprintln!();
    }

    if let Err(p) = sink.finish(write_error) {
        let _ = std::fs::remove_file(&tmp);
        return Err(p);
    }
    std::fs::rename(&tmp, &opts.out)
        .map_err(|e| problem("io", format!("cannot write {}: {e}", opts.out.display())))?;
    if opts.captions {
        // Timed from the first exported frame.
        let (offset, len) = (f64::from(first) / fps_f, f64::from(total) / fps_f);
        let shifted: Vec<Cue> = cues
            .iter()
            .filter_map(|c| {
                let (start, end) = ((c.start - offset).max(0.0), (c.end - offset).min(len));
                (end > start).then(|| Cue {
                    start,
                    end,
                    text: c.text.clone(),
                })
            })
            .collect();
        let path = opts.out.with_extension("srt");
        std::fs::write(&path, captions::srt(&shifted))
            .map_err(|e| problem("io", format!("cannot write {}: {e}", path.display())))?;
        notes.push(format!("captions written to {}", path.display()));
    }

    let elapsed = started.elapsed().as_secs_f64();
    Ok(Report {
        written: opts.out.clone(),
        format,
        width: w,
        height: h,
        fps,
        first_frame: first,
        frames: total,
        pictures: shots.len(),
        seconds: f64::from(total) / f64::from(fps),
        audio_tracks: tracks.len(),
        threads,
        elapsed_seconds: elapsed,
        render_fps: f64::from(total) / elapsed.max(1e-9),
        notes,
    })
}

fn with_tail(mut p: Problem, tail: &[String]) -> Problem {
    if !tail.is_empty() {
        p.message = format!("{}\n{}", p.message, tail.join("\n"));
    }
    p
}
