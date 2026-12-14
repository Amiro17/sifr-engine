//! Captions from beats and audio tracks, SubRip/WebVTT text, burnt-in
//! captions, fitting beats to audio, and the setBeat/setAudio ops.

use std::collections::HashMap;

use sifr_core::captions::{self, Cue};
use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session};

fn session(beats: &str, audio: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [], "beats": [{beats}], "audio": [{audio}]}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

const BEATS: &str = r#"
    {"id": "a", "frames": 60, "clips": []},
    {"id": "b", "frames": 30, "caption": "Second beat.", "clips": []}"#;

#[test]
fn cues_come_from_beats_and_audio_and_split_evenly() {
    let s = session(
        BEATS,
        r#"{"id": "vo", "src": "vo.wav", "beat": "a", "offset": 15,
            "caption": "This narration is long enough to be split into two caption cues, timed by their length."}"#,
    );
    let seconds = HashMap::from([("vo".to_owned(), 1.2)]);
    let cues = captions::cues(&s.compiled().unwrap(), &seconds);
    assert_eq!(cues.len(), 3);
    // The narration: from 0.5 s for 1.2 s, in two cues of about equal
    // length that share it exactly; at most two lines each.
    assert!((cues[0].start - 0.5).abs() < 1e-9);
    assert!((cues[1].end - 1.7).abs() < 1e-9);
    assert!((cues[0].end - cues[1].start).abs() < 1e-12);
    for cue in &cues[..2] {
        assert!(cue.text.lines().count() <= 2, "{:?}", cue.text);
        assert!(
            cue.text
                .lines()
                .all(|l| l.chars().count() <= captions::LINE),
            "{:?}",
            cue.text
        );
    }
    // The beat caption: the whole of beat b (2 s to 3 s).
    assert_eq!(
        cues[2],
        Cue {
            start: 2.0,
            end: 3.0,
            text: "Second beat.".into()
        }
    );
    assert_eq!(captions::at(&cues, 2.5).unwrap().text, "Second beat.");
    assert!(captions::at(&cues, 1.9).is_none());

    // Unmeasured audio is shown to the end of its beat.
    let cues = captions::cues(&s.compiled().unwrap(), &HashMap::new());
    assert!((cues[1].end - 2.0).abs() < 1e-9);
}

#[test]
fn subrip_and_webvtt_text() {
    let cues = [
        Cue {
            start: 0.5,
            end: 1.25,
            text: "One\ntwo".into(),
        },
        Cue {
            start: 3661.0,
            end: 3662.001,
            text: "Later".into(),
        },
    ];
    assert_eq!(
        captions::srt(&cues),
        "1\n00:00:00,500 --> 00:00:01,250\nOne\ntwo\n\n2\n01:01:01,000 --> 01:01:02,001\nLater\n\n"
    );
    assert!(
        captions::vtt(&cues).starts_with("WEBVTT\n\n00:00:00.500 --> 00:00:01.250\nOne\ntwo\n\n")
    );
}

fn fit(grow_only: bool, stretch: bool) -> captions::Fit {
    captions::Fit {
        pad: 0.3,
        grow_only,
        stretch,
    }
}

#[test]
fn fitting_never_cuts_a_clip_and_can_stretch_clips() {
    // Beat a: 60 frames with a tween from 20 for 30 frames; its audio needs
    // only 27 frames (0.6 s + 0.3 s pad at 30 fps).
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [{"id": "dx", "value": 0}], "nodes": [],
            "beats": [{"id": "a", "frames": 60, "clips": [
                {"id": "t", "type": "tween", "target": "dx", "to": 1, "offset": 20, "frames": 30}]}],
            "audio": [{"id": "vo", "src": "vo.wav", "beat": "a"}]}"#,
    )
    .unwrap();
    let seconds = HashMap::from([("vo".to_owned(), 0.6)]);
    let doc = s.document().clone();
    // Without stretching, the beat keeps room for the tween: 50 frames.
    let tx = captions::fit_beats(&doc, &seconds, fit(false, false));
    assert_eq!(
        resizes(&tx),
        serde_json::json!([{"op": "resizeBeat", "id": "a", "frames": 50}])
    );
    // Stretching scales the tween with the beat: 27/60 of each.
    let tx = captions::fit_beats(&doc, &seconds, fit(false, true));
    let ops = resizes(&tx);
    assert_eq!(ops[0]["frames"], 27);
    assert_eq!(ops[1]["clip"]["offset"], 9);
    assert_eq!(ops[1]["clip"]["frames"], 14);
}

#[test]
fn stretching_keeps_back_to_back_clips_apart() {
    // Two tweens on one param, one after the other; scaling each clip's
    // offset and length separately would round them into an overlap.
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [{"id": "dx", "value": 0}], "nodes": [],
            "beats": [{"id": "a", "frames": 60, "clips": [
                {"id": "t1", "type": "tween", "target": "dx", "to": 1, "offset": 10, "frames": 10},
                {"id": "t2", "type": "tween", "target": "dx", "to": 2, "offset": 20, "frames": 10}]}],
            "audio": [{"id": "vo", "src": "vo.wav", "beat": "a"}]}"#,
    )
    .unwrap();
    for len in [0.6, 1.7] {
        let seconds = HashMap::from([("vo".to_owned(), len)]);
        let tx = captions::fit_beats(s.document(), &seconds, fit(false, true));
        let mut fitted = Session::from_json(&s.to_json()).unwrap();
        fitted
            .apply(&tx)
            .unwrap_or_else(|p| panic!("{len} s: {p:?}"));
    }
}

/// The ops of a fit other than recording track lengths.
fn resizes(tx: &sifr_core::Transaction) -> serde_json::Value {
    serde_json::Value::Array(
        serde_json::to_value(&tx.ops)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| op["op"] != "setAudio")
            .cloned()
            .collect(),
    )
}

#[test]
fn beats_fit_their_audio() {
    let s = session(
        BEATS,
        r#"{"id": "vo", "src": "vo.wav", "beat": "a", "offset": 3},
           {"id": "fx", "src": "fx.wav", "beat": "b"}"#,
    );
    // 0.1 s offset + 1.5 s + 0.3 s pad = 1.9 s = 57 frames exactly.
    let seconds = HashMap::from([("vo".to_owned(), 1.5)]);
    let tx = captions::fit_beats(s.document(), &seconds, fit(false, false));
    assert_eq!(
        resizes(&tx),
        serde_json::json!([{"op": "resizeBeat", "id": "a", "frames": 57}])
    );
    // The measured length is recorded on the track.
    let recorded = serde_json::to_value(&tx.ops).unwrap();
    assert!(
        recorded
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["op"] == "setAudio" && op["track"]["seconds"] == 1.5)
    );
    // Only growing leaves the longer beat alone; unmeasured tracks are
    // ignored.
    assert_eq!(
        resizes(&captions::fit_beats(
            s.document(),
            &seconds,
            fit(true, false)
        )),
        serde_json::json!([])
    );
}

#[test]
fn beat_and_track_captions_are_edited_by_invertible_ops() {
    let mut s = session(BEATS, r#"{"id": "vo", "src": "vo.wav", "beat": "a"}"#);
    s.apply_json(r#"{"op": "setBeat", "id": "a", "caption": "Hello"}"#)
        .unwrap();
    assert_eq!(s.document().beats[0].caption.as_deref(), Some("Hello"));
    // A missing field is left alone; null clears.
    s.apply_json(r#"{"op": "setBeat", "id": "a", "name": "Intro"}"#)
        .unwrap();
    assert_eq!(s.document().beats[0].caption.as_deref(), Some("Hello"));
    s.apply_json(r#"{"op": "setBeat", "id": "a", "caption": null}"#)
        .unwrap();
    assert_eq!(s.document().beats[0].caption, None);
    assert!(s.undo().unwrap());
    assert_eq!(s.document().beats[0].caption.as_deref(), Some("Hello"));
    s.apply_json(
        r#"{"op": "setAudio", "track": {"id": "vo", "src": "vo.wav", "beat": "b", "caption": "Hi"}}"#,
    )
    .unwrap();
    assert_eq!(s.document().audio[0].caption.as_deref(), Some("Hi"));
}

#[test]
fn burnt_in_captions_draw_a_box_and_text() {
    let items = sifr_core::draw::caption_items("Two\nlines", 1280, 720);
    let fills = items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node.as_str().is_empty()))
        .count();
    assert!(fills > 8, "{fills}"); // the box and the eight glyphs
    assert!(sifr_core::draw::caption_items("", 1280, 720).is_empty());
}

#[test]
fn the_watermark_sits_in_the_bottom_right_corner() {
    // The wordmark's four glyphs and the saffron dot, inside the frame's
    // bottom-right corner at 16:9 and at 9:16.
    for (w, h) in [(1280u32, 720u32), (720, 1280)] {
        let items = sifr_core::draw::watermark_items(w, h);
        assert_eq!(items.len(), 5, "s, ı, f, r and the dot");
        let mut pts = Vec::new();
        for item in &items {
            if let DisplayItem::Fill { path, node, .. } = item {
                assert!(node.as_str().is_empty());
                for c in &path.0 {
                    if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) = c {
                        pts.push(*p);
                    }
                }
            }
        }
        let (fw, fh) = (f64::from(w), f64::from(h));
        assert!(
            pts.iter()
                .all(|p| p[0] > fw * 0.7 && p[0] < fw && p[1] > fh * 0.8 && p[1] < fh),
            "{w}x{h}"
        );
        let saffron = items.iter().any(|i| {
            matches!(i, DisplayItem::Fill { paint, .. } if paint.rgba[0] > 0.8 && paint.rgba[2] < 0.4)
        });
        assert!(saffron, "the ı's dot is saffron");
    }
}
