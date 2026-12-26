//! End-to-end export tests: run the real `sifr` binary and ffmpeg. Skipped
//! (with a message) when ffmpeg or ffprobe is not on PATH.

use std::path::{Path, PathBuf};
use std::process::Command;

const EXAMPLE: &str = include_str!("../../../examples/parabola.json");

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn tools() -> bool {
    let ok = have("ffmpeg") && have("ffprobe");
    if !ok {
        eprintln!("SKIPPED: ffmpeg/ffprobe not found on PATH");
    }
    ok
}

/// A fresh directory for one test's files.
fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sifr-export-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sifr(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sifr"))
        .args(args)
        .output()
        .unwrap()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn probe(file: &Path, entries: &str) -> String {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v:0",
            "-show_entries",
            entries,
            "-of",
            "default=nw=1",
        ])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

/// Frame `n` of a video as packed RGB.
fn frame_rgb(file: &Path, n: u32) -> Vec<u8> {
    // A GIF holds a still picture once, for as long as it shows.
    let gif = file.extension().is_some_and(|ext| ext == "gif");
    let by_frame = if gif { "fps=30," } else { "" };
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(file)
        .args([
            "-vf",
            &format!("{by_frame}select=eq(n\\,{n})"),
            "-vframes",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .unwrap();
    out.stdout
}

#[test]
fn mp4_has_every_frame_the_right_duration_and_bt709_tags() {
    if !tools() {
        return;
    }
    let dir = workdir("mp4");
    let scene = dir.join("scene.json");
    std::fs::write(&scene, EXAMPLE).unwrap();
    let out = dir.join("scene.mp4");
    let run = sifr(&[
        "--json",
        "export",
        s(&scene),
        "-o",
        s(&out),
        "-s",
        "320x180",
    ]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(report["export"]["frames"], 270);
    let info = probe(
        &out,
        "stream=nb_read_frames,r_frame_rate,pix_fmt,color_space,color_primaries,color_transfer,color_range:format=duration",
    );
    for want in [
        "nb_read_frames=270",
        "r_frame_rate=60/1",
        "pix_fmt=yuv420p",
        "color_space=bt709",
        "color_primaries=bt709",
        "color_transfer=bt709",
        "color_range=tv",
        "duration=4.500000",
    ] {
        assert!(info.contains(want), "missing {want} in\n{info}");
    }
}

#[test]
fn colours_survive_the_yuv_round_trip() {
    if !tools() {
        return;
    }
    let dir = workdir("colour");
    let scene = dir.join("scene.json");
    std::fs::write(&scene, EXAMPLE).unwrap();
    // Just frame 130, large enough that the dot's centre is a solid block.
    let out = dir.join("f130.mp4");
    let run = sifr(&[
        "export",
        s(&scene),
        "-o",
        s(&out),
        "-s",
        "1280x720",
        "--from",
        "130",
        "--to",
        "130",
        "--progress",
        "none",
    ]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let rgb = frame_rgb(&out, 0);
    assert_eq!(rgb.len(), 1280 * 720 * 3);
    let px = |x: usize, y: usize| {
        let i = (y * 1280 + x) * 3;
        [rgb[i], rgb[i + 1], rgb[i + 2]]
    };
    let near = |got: [u8; 3], want: [u8; 3], tol: u8| {
        got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= tol)
    };
    // Background #14161a.
    assert!(near(px(10, 10), [0x14, 0x16, 0x1a], 2), "{:?}", px(10, 10));
    // The dot's centre, #ffd75e (saturated: a BT.601/709 mix-up shifts it
    // well beyond this tolerance).
    let a = 107.0f64 / 216.0;
    let sx = -3.0 + ((a + 3.0) / 6.0 - 0.5) * 7.0;
    let sy = ((a * a + 1.0) / 10.0 - 0.5) * 7.0;
    let (cx, cy) = ((sx * 80.0 + 640.0) as usize, (360.0 - sy * 80.0) as usize);
    assert!(near(px(cx, cy), [0xff, 0xd7, 0x5e], 4), "{:?}", px(cx, cy));
}

#[test]
fn audio_starts_at_its_beat_and_offset() {
    if !tools() {
        return;
    }
    let dir = workdir("audio");
    let tone = dir.join("tone.wav");
    let made = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.5:sample_rate=48000",
        ])
        .arg(&tone)
        .status()
        .unwrap();
    assert!(made.success());
    let mut doc: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    doc["audio"] =
        serde_json::json!([{ "id": "beep", "src": "tone.wav", "beat": "b2", "offset": 30 }]);
    let scene = dir.join("scene.json");
    std::fs::write(&scene, doc.to_string()).unwrap();
    let out = dir.join("a.mp4");
    let run = sifr(&[
        "export",
        s(&scene),
        "-o",
        s(&out),
        "-s",
        "320x180",
        "--progress",
        "none",
    ]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    // b2 starts at frame 60; +30 frames = 90 frames = 1.5 s at 60 fps.
    let detect = Command::new("ffmpeg")
        .args(["-i"])
        .arg(&out)
        .args(["-af", "silencedetect=noise=-40dB:d=0.1", "-f", "null", "-"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&detect.stderr);
    let end: f64 = log
        .split("silence_end: ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("no silence_end in\n{log}"));
    assert!((end - 1.5).abs() < 0.02, "onset at {end}");
}

#[test]
fn a_frame_that_fails_is_named_before_encoding() {
    if !tools() {
        return;
    }
    let dir = workdir("preflight");
    let mut doc: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    // sqrt(a) fails while a < 0 (until the tween passes zero).
    doc["nodes"][2]["props"]["pos"] = serde_json::json!({ "expr": "[a, sqrt(a)]" });
    let scene = dir.join("scene.json");
    std::fs::write(&scene, doc.to_string()).unwrap();
    let out = dir.join("x.mp4");
    let run = sifr(&[
        "--json",
        "export",
        s(&scene),
        "-o",
        s(&out),
        "-s",
        "320x180",
    ]);
    assert!(!run.status.success());
    let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(report["problem"]["code"], "eval");
    assert!(
        report["problem"]["message"]
            .as_str()
            .unwrap()
            .starts_with("frame 0:")
    );
    assert!(!out.exists() && !dir.join("x.mp4.tmp~").exists());
}

#[test]
fn gif_keeps_the_duration() {
    if !tools() {
        return;
    }
    let dir = workdir("gif");
    let scene = dir.join("scene.json");
    std::fs::write(&scene, EXAMPLE).unwrap();
    let out = dir.join("a.gif");
    let run = sifr(&[
        "export",
        s(&scene),
        "-o",
        s(&out),
        "-s",
        "320x180",
        "--progress",
        "none",
    ]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let info = probe(&out, "format=duration");
    let duration: f64 = info.trim().trim_start_matches("duration=").parse().unwrap();
    // 4.5 s, within one 25 fps GIF frame.
    assert!((duration - 4.5).abs() <= 0.04 + 1e-9, "{duration}");
}

/// (event, time) pairs from ffmpeg's silence detector: "start" where
/// silence begins, "end" where sound begins.
fn silences(file: &Path) -> Vec<(String, f64)> {
    let out = Command::new("ffmpeg")
        .args(["-i"])
        .arg(file)
        .args(["-af", "silencedetect=noise=-40dB:d=0.1", "-f", "null", "-"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    let mut events = Vec::new();
    for word in ["silence_start: ", "silence_end: "] {
        for part in log.split(word).skip(1) {
            if let Some(t) = part
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
            {
                events.push((
                    word.trim_end_matches(": ")
                        .trim_start_matches("silence_")
                        .to_owned(),
                    t,
                ));
            }
        }
    }
    events.sort_by(|a, b| a.1.total_cmp(&b.1));
    events
}

fn tone(path: &Path, hz: u32) {
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency={hz}:duration=1:sample_rate=48000"),
        ])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

#[test]
fn several_tracks_mix_and_an_early_one_is_trimmed_in_webm_and_mov() {
    if !tools() {
        return;
    }
    let dir = workdir("mix");
    tone(&dir.join("low.wav"), 440);
    tone(&dir.join("high.wav"), 660);
    let mut doc: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    // "low" starts 30 frames (0.5 s) before the first frame, so only its
    // last 0.5 s plays; "high" starts at b2 + 30 = 1.5 s.
    doc["audio"] = serde_json::json!([
        { "id": "low", "src": "low.wav", "beat": "b1", "offset": -30, "gain": 0.7 },
        { "id": "high", "src": "high.wav", "beat": "b2", "offset": 30, "gain": 0.7 }
    ]);
    let scene = dir.join("scene.json");
    std::fs::write(&scene, doc.to_string()).unwrap();
    for ext in ["webm", "mov"] {
        let out = dir.join(format!("mix.{ext}"));
        let run = sifr(&[
            "export",
            s(&scene),
            "-o",
            s(&out),
            "-s",
            "320x180",
            "--progress",
            "none",
        ]);
        assert!(
            run.status.success(),
            "{ext}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        let events = silences(&out);
        // Sound 0..0.5 s (the early track's tail), silence 0.5..1.5 s, then
        // the second track 1.5..2.5 s, where the mix ends.
        let expect = [("start", 0.5), ("end", 1.5)];
        assert_eq!(events.len(), 2, "{ext}: {events:?}");
        for ((kind, t), (want_kind, want_t)) in events.iter().zip(expect) {
            assert_eq!(kind, want_kind, "{ext}: {events:?}");
            assert!(
                (t - want_t).abs() < 0.03,
                "{ext}: {kind} at {t}, want {want_t}; {events:?}"
            );
        }
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name:format=duration",
                "-of",
                "default=nw=1",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let info = String::from_utf8_lossy(&probe.stdout);
        let codec = if ext == "webm" {
            "codec_name=opus"
        } else {
            "codec_name=pcm_s16le"
        };
        assert!(info.contains(codec), "{ext}: {info}");
    }
}

#[test]
fn usage_and_ffmpeg_problems_exit_2_and_scene_problems_exit_1() {
    if !tools() {
        return;
    }
    let dir = workdir("exits");
    let scene = dir.join("scene.json");
    std::fs::write(&scene, EXAMPLE).unwrap();
    let code = |args: &[&str]| sifr(args).status.code();
    assert_eq!(
        code(&[
            "export",
            s(&scene),
            "-o",
            s(&dir.join("x.mp4")),
            "-s",
            "641x361"
        ]),
        Some(2)
    );
    assert_eq!(
        code(&["export", s(&scene), "-o", s(&dir.join("x.avi"))]),
        Some(2)
    );
    assert_eq!(
        code(&[
            "export",
            s(&scene),
            "-o",
            s(&dir.join("x.mp4")),
            "--ffmpeg",
            "no-such-ffmpeg-here"
        ]),
        Some(2)
    );
    let mut doc: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    doc["nodes"][2]["props"]["pos"] = serde_json::json!({ "expr": "[a, sqrt(a)]" });
    std::fs::write(&scene, doc.to_string()).unwrap();
    assert_eq!(
        code(&[
            "export",
            s(&scene),
            "-o",
            s(&dir.join("x.mp4")),
            "-s",
            "320x180"
        ]),
        Some(1)
    );
}

#[test]
fn voiceover_fits_beats_and_captions_are_written_and_burnt_in() {
    if !tools() {
        return;
    }
    let dir = workdir("voiceover");
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1.5",
        ])
        .arg(dir.join("vo.wav"))
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let scene = dir.join("scene.json");
    std::fs::write(
        &scene,
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [],
            "beats": [{"id": "a", "frames": 10, "clips": []},
                      {"id": "b", "frames": 30, "caption": "The end.", "clips": []}],
            "audio": [{"id": "vo", "src": "vo.wav", "beat": "a", "offset": 3, "caption": "Hello there."}]}"#,
    )
    .unwrap();

    // fit-audio: 0.1 s + 1.5 s + 0.3 s = 57 frames.
    let out = sifr(&["--json", "fit-audio", s(&scene), "--write"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!((report["seconds"]["vo"].as_f64().unwrap() - 1.5).abs() < 0.01);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(doc["beats"][0]["frames"], 57);

    // captions: the narration while it plays, then the beat's caption.
    let srt = dir.join("subs.srt");
    assert!(
        sifr(&["captions", s(&scene), "-o", s(&srt)])
            .status
            .success()
    );
    let text = std::fs::read_to_string(&srt).unwrap();
    assert!(
        text.starts_with("1\n00:00:00,100 --> 00:00:01,600\nHello there.\n"),
        "{text}"
    );
    assert!(
        text.contains("00:00:01,900 --> 00:00:02,900\nThe end."),
        "{text}"
    );

    // export: a sidecar .srt, and captions drawn into the frames.
    let plain = dir.join("plain.mp4");
    let burnt = dir.join("burnt.mp4");
    assert!(
        sifr(&[
            "export",
            s(&scene),
            "-o",
            s(&plain),
            "-s",
            "320x180",
            "--progress",
            "none"
        ])
        .status
        .success()
    );
    let out = sifr(&[
        "export",
        s(&scene),
        "-o",
        s(&burnt),
        "-s",
        "320x180",
        "--progress",
        "none",
        "--captions",
        "--burn-captions",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("burnt.srt").is_file());
    // Frame 70 (2.33 s) shows "The end." near the bottom: white text there,
    // where the plain export has only the dark background.
    let brightest = |file: &Path| -> u8 {
        let rgb = frame_rgb(file, 70);
        rgb[320 * 3 * 150..320 * 3 * 175]
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
    };
    assert!(brightest(&burnt) > 200, "{}", brightest(&burnt));
    assert!(brightest(&plain) < 80, "{}", brightest(&plain));
}

/// Frames are checked on several threads; the problem is still the first
/// frame that fails.
#[test]
fn the_first_failing_frame_is_named_whatever_thread_finds_it() {
    if !tools() {
        return;
    }
    let dir = workdir("preflight-order");
    // a runs from -1 to 1 over frames 0-100: sqrt(-a) fails from frame 51 on.
    let doc = serde_json::json!({
        "schema": 1, "fps": 30,
        "params": [{ "id": "a", "value": -1 }],
        "nodes": [{ "id": "dot", "type": "dot", "props": { "pos": { "expr": "[a, sqrt(-a)]" } } }],
        "beats": [
            { "id": "b1", "frames": 100, "clips": [{ "id": "c", "type": "tween", "target": "a", "to": 1, "ease": "linear" }] },
            { "id": "b2", "frames": 200, "clips": [] }
        ],
        "audio": []
    });
    let scene = dir.join("scene.json");
    std::fs::write(&scene, doc.to_string()).unwrap();
    let out = dir.join("x.mp4");
    for threads in ["1", "8"] {
        let run = sifr(&[
            "--json",
            "export",
            s(&scene),
            "-o",
            s(&out),
            "-s",
            "320x180",
            "--threads",
            threads,
        ]);
        assert!(!run.status.success());
        let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(report["problem"]["code"], "eval");
        let message = report["problem"]["message"].as_str().unwrap();
        assert!(
            message.starts_with("frame 51:"),
            "{threads} threads: {message}"
        );
        assert!(!out.exists());
    }
    // A range that ends before it exports.
    let run = sifr(&[
        "--json",
        "export",
        s(&scene),
        "-o",
        s(&out),
        "-s",
        "320x180",
        "--to",
        "50",
    ]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    assert!(probe(&out, "stream=nb_read_frames").contains("nb_read_frames=51"));
}

/// A hold (frames in which nothing moves) is drawn once and written for
/// every one of its frames; a caption burnt into it still changes on time.
#[test]
fn a_hold_keeps_its_frames_and_its_captions_change_on_time() {
    if !tools() {
        return;
    }
    let dir = workdir("holds");
    // Nothing ever moves: 90 frames, one picture, but three captions.
    let doc = serde_json::json!({
        "schema": 1, "fps": 30, "params": [],
        "nodes": [{ "id": "dot", "type": "dot", "props": { "pos": [0, 2], "color": "#ff0000", "radius": 1 } }],
        "beats": [
            { "id": "b1", "frames": 30, "caption": "First words.", "clips": [] },
            { "id": "b2", "frames": 30, "clips": [] },
            { "id": "b3", "frames": 30, "caption": "Last words.", "clips": [] }
        ],
        "audio": []
    });
    let scene = dir.join("scene.json");
    std::fs::write(&scene, doc.to_string()).unwrap();
    for ext in ["mp4", "webm", "mov", "gif"] {
        let out = dir.join(format!("held.{ext}"));
        let run = sifr(&[
            "--json",
            "export",
            s(&scene),
            "-o",
            s(&out),
            "-s",
            "320x180",
            "--burn-captions",
            "--gif-fps",
            "30",
        ]);
        assert!(
            run.status.success(),
            "{ext}: {}",
            String::from_utf8_lossy(&run.stdout)
        );
        let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(report["export"]["frames"], 90, "{ext}");
        if ext != "gif" {
            // (A GIF player repeats a frame by its delay; the others hold
            // every frame.)
            let info = probe(&out, "stream=nb_read_frames");
            assert!(info.contains("nb_read_frames=90"), "{ext}: {info}");
        }
        // The caption's white text near the bottom, and the red dot above.
        let look = |n: u32| -> (u8, [u8; 3]) {
            let rgb = frame_rgb(&out, n);
            assert_eq!(rgb.len(), 320 * 180 * 3, "{ext}: frame {n}");
            let caption = rgb[320 * 3 * 150..320 * 3 * 175]
                .iter()
                .copied()
                .max()
                .unwrap();
            let at = (50 * 320 + 160) * 3;
            (caption, [rgb[at], rgb[at + 1], rgb[at + 2]])
        };
        for (n, captioned) in [(2, true), (32, false), (58, false), (62, true)] {
            let (caption, dot) = look(n);
            // (Thin letters at this size: bright, not full white.)
            assert_eq!(
                caption > 150,
                captioned,
                "{ext}: frame {n}: brightest {caption}"
            );
            assert!(
                !(80..=150).contains(&caption),
                "{ext}: frame {n}: brightest {caption}"
            );
            assert!(
                dot[0] > 200 && dot[1] < 60 && dot[2] < 60,
                "{ext}: frame {n}: dot {dot:?}"
            );
        }
    }
}
