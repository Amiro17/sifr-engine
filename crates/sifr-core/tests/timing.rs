//! Clips placed by other clips (`after`, `with`) and clips that play more
//! than once (`repeat`, `alternate`).

use std::collections::HashMap;

use sifr_core::Session;
use sifr_core::captions::{self, Fit};
use sifr_core::edit::EditTarget;

fn scene(clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{{"id": "a", "value": 0}}], "nodes": [
            {{"id": "c", "type": "circle", "props": {{}}}},
            {{"id": "d", "type": "dot", "props": {{"pos": [3, 0]}}}},
            {{"id": "r", "type": "dot", "props": {{"repeat": 2, "pos": {{"expr": "[i, 1]"}}}}}}
        ], "beats": [
            {{"id": "b1", "frames": 120, "clips": [{clips}]}},
            {{"id": "b2", "frames": 60, "clips": [{{"id": "late", "type": "indicate", "node": "c", "frames": 10}}]}}
        ], "audio": []}}"#
    ))
}

fn span(s: &Session, clip: &str) -> (u32, u32) {
    let info = s.info().unwrap();
    let c = info
        .beats
        .iter()
        .flat_map(|b| &b.clips)
        .find(|c| c.id.as_str() == clip)
        .unwrap();
    (c.start, c.end)
}

fn param(s: &Session, frame: u32) -> f64 {
    s.evaluate(frame).unwrap().params[&sifr_core::Id::from("a")]
        .as_number()
        .unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// Listed out of order, so anchors are found wherever they are in the beat.
const CHAIN: &str = r#"
    {"id": "c4", "type": "tween", "target": "a", "to": 2, "after": "c2", "frames": 30},
    {"id": "c3", "type": "indicate", "node": "d", "with": "c2", "offset": 5, "frames": 10},
    {"id": "c2", "type": "tween", "target": "a", "to": 1, "after": "c1", "frames": 20},
    {"id": "c1", "type": "create", "node": "c", "offset": 10, "frames": 30},
    {"id": "c5", "type": "create", "node": "d", "after": "c3", "offset": -5}"#;

#[test]
fn anchors_place_clips_by_each_other() {
    let s = scene(CHAIN).unwrap();
    assert_eq!(span(&s, "c1"), (10, 40));
    assert_eq!(span(&s, "c2"), (40, 60), "after c1: from its end");
    assert_eq!(span(&s, "c3"), (45, 55), "with c2, 5 in: from its start");
    assert_eq!(span(&s, "c4"), (60, 90), "a chain of anchors");
    assert_eq!(
        span(&s, "c5"),
        (50, 120),
        "a negative offset overlaps the anchor's end; no frames runs to the beat's end"
    );
    let info = s.info().unwrap();
    let c2 = &info.beats[0].clips[2];
    assert_eq!(c2.after.as_ref().map(|i| i.as_str()), Some("c1"));
    assert!(c2.with.is_none());
}

#[test]
fn lengthening_an_anchor_moves_what_follows() {
    let mut s = scene(CHAIN).unwrap();
    s.apply_json(
        r#"{"op": "setClip", "clip": {"id": "c1", "type": "create", "node": "c", "offset": 10, "frames": 50}}"#,
    )
    .unwrap();
    assert_eq!(span(&s, "c2"), (60, 80));
    assert_eq!(span(&s, "c3"), (65, 75));
    assert_eq!(span(&s, "c4"), (80, 110));
}

#[test]
fn anchors_that_do_not_hold_are_refused() {
    let problem = |clips: &str| scene(clips).err().expect("refused");

    let p = problem(
        r#"{"id": "x", "type": "create", "node": "c", "after": "nope"}, {"id": "y", "type": "create", "node": "d"}"#,
    );
    assert_eq!(p.code, "unknown-clip");
    let hint = p.hint.as_deref().unwrap_or_default();
    assert!(
        hint.starts_with("start it by another clip of beat `b1` (y), or give it its own place"),
        "{hint}"
    );

    let p = problem(r#"{"id": "x", "type": "create", "node": "c", "after": "late"}"#);
    assert_eq!(p.code, "invalid");
    assert!(p.message.contains("in beat `b2`"), "{}", p.message);

    let p = problem(
        r#"{"id": "p", "type": "create", "node": "c", "after": "q", "frames": 5},
           {"id": "q", "type": "create", "node": "d", "with": "p", "frames": 5}"#,
    );
    assert_eq!(p.code, "cycle");
    assert!(
        p.message.contains("p.after -> q.with -> p.after"),
        "{}",
        p.message
    );
    assert!(p.hint.unwrap().contains("loop"));

    let p = problem(r#"{"id": "x", "type": "create", "node": "c", "offset": -3}"#);
    assert_eq!(p.code, "invalid");
    assert!(
        p.message.contains("negative offset counts back"),
        "{}",
        p.message
    );

    let p = problem(
        r#"{"id": "x", "type": "create", "node": "c"},
           {"id": "y", "type": "create", "node": "d", "after": "x"}"#,
    );
    assert_eq!(p.code, "invalid");
    assert!(p.message.contains("give it a length"), "{}", p.message);

    let p = problem(
        r#"{"id": "x", "type": "create", "node": "c", "offset": 10, "frames": 5},
           {"id": "y", "type": "create", "node": "d", "with": "x", "offset": -20}"#,
    );
    assert!(p.message.contains("before its beat"), "{}", p.message);

    let p = problem(
        r#"{"id": "x", "type": "create", "node": "c", "frames": 5},
           {"id": "y", "type": "create", "node": "d", "after": "x", "with": "x"}"#,
    );
    assert!(p.message.contains("not both"), "{}", p.message);
}

#[test]
fn retiming_an_anchored_clip_keeps_its_anchor() {
    let mut s = scene(CHAIN).unwrap();
    // The editor's drag gives the start in frames into the beat.
    let tx = s.retime_clip_tx("c2", 70, None).unwrap();
    s.apply(&tx).unwrap();
    let c2 = s.document().clip("c2").unwrap().clone();
    assert_eq!(c2.after.as_ref().map(|i| i.as_str()), Some("c1"));
    assert_eq!(c2.offset, 30, "70 is 30 after c1 ends");
    assert_eq!(span(&s, "c2"), (70, 90));
    assert_eq!(span(&s, "c4"), (90, 120), "what follows c2 moves with it");
    // Dragged to before its anchor's end: a negative offset.
    let tx = s.retime_clip_tx("c2", 35, Some(10)).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(s.document().clip("c2").unwrap().offset, -5);
    assert_eq!(span(&s, "c2"), (35, 45));
}

#[test]
fn removing_an_anchor_keeps_what_follows_in_place() {
    let mut s = scene(CHAIN).unwrap();
    let before = [span(&s, "c2"), span(&s, "c3"), span(&s, "c4")];
    let tx = s.remove_clip_tx("c1").unwrap();
    s.apply(&tx).unwrap();
    let c2 = s.document().clip("c2").unwrap();
    assert!(c2.after.is_none());
    assert_eq!(c2.offset, 40);
    assert_eq!(
        [span(&s, "c2"), span(&s, "c3"), span(&s, "c4")],
        before,
        "nothing moves"
    );
    assert!(s.undo().unwrap());
    assert_eq!(
        s.document()
            .clip("c2")
            .unwrap()
            .after
            .as_ref()
            .unwrap()
            .as_str(),
        "c1"
    );

    // Removing the node c1 creates removes c1 too, and re-pins c2.
    let tx = s.remove_node_tx("c").unwrap();
    s.apply(&tx).unwrap();
    assert!(s.document().clip("c1").is_none());
    assert_eq!(span(&s, "c2"), before[0]);
}

#[test]
fn a_repeated_tween_plays_again_from_its_start() {
    let s = scene(r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "ease": "linear", "repeat": 3, "frames": 90}"#)
        .unwrap();
    assert!(close(param(&s, 0), 0.0));
    assert!(close(param(&s, 15), 0.5));
    assert!(close(param(&s, 30), 0.0), "the second play starts over");
    assert!(close(param(&s, 45), 0.5));
    assert!(close(param(&s, 89), 29.0 / 30.0));
    assert!(close(param(&s, 90), 1.0), "ends at its `to`");
}

#[test]
fn an_alternating_tween_goes_there_and_back() {
    let s = scene(
        r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "ease": "linear", "repeat": 2, "alternate": true, "frames": 60},
           {"id": "u", "type": "tween", "target": "a", "to": 5, "ease": "linear", "after": "t", "frames": 30}"#,
    )
    .unwrap();
    assert!(close(param(&s, 15), 0.5));
    assert!(close(param(&s, 30), 1.0));
    assert!(close(param(&s, 45), 0.5));
    assert!(
        close(param(&s, 60), 0.0),
        "an even number of plays ends where it began"
    );
    assert!(
        close(param(&s, 75), 2.5),
        "the next tween starts from there"
    );

    let s = scene(r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "ease": "linear", "repeat": 3, "alternate": true, "frames": 90}"#)
        .unwrap();
    assert!(close(param(&s, 45), 0.5));
    assert!(close(param(&s, 100), 1.0), "an odd number ends at its `to`");
}

#[test]
fn edits_after_a_tween_that_returns_land_before_it() {
    let s = scene(r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "repeat": 2, "alternate": true, "frames": 60}"#)
        .unwrap();
    assert_eq!(s.edit_target("a", 100).unwrap(), EditTarget::Base);

    let mut s = scene(
        r#"{"id": "t0", "type": "tween", "target": "a", "to": 3, "frames": 30},
           {"id": "t1", "type": "tween", "target": "a", "to": 1, "repeat": 2, "alternate": true, "after": "t0", "frames": 60}"#,
    )
    .unwrap();
    assert_eq!(
        s.edit_target("a", 100).unwrap(),
        EditTarget::TweenEnd { clip: "t0".into() }
    );
    let tx = s
        .set_value_tx("a", 100, sifr_core::Value::Number(7.0))
        .unwrap();
    s.apply(&tx).unwrap();
    assert!(close(param(&s, 100), 7.0), "the frame shows the new value");
}

#[test]
fn each_staggered_copy_plays_in_its_own_turn() {
    // Two copies one after the other (lag 1): copy 0 in frames 0-30, copy 1
    // in 30-60, each playing twice.
    let s = scene(r#"{"id": "t", "type": "tween", "target": "r.radius", "to": 0.5, "ease": "linear", "repeat": 2, "lag": 1, "frames": 60}"#)
        .unwrap();
    let radius = |frame: u32, copy: usize| {
        let scene = s.evaluate(frame).unwrap();
        let r = scene.nodes.iter().find(|n| n.id.as_str() == "r").unwrap();
        let state = if copy == 0 { r } else { &r.copies[copy - 1] };
        state.props["radius"].as_number().unwrap()
    };
    let first = radius(7, 0);
    assert!(first > radius(0, 0));
    assert!(close(radius(22, 0), first), "its second play");
    assert!(close(radius(37, 1), first), "copy 1's first play");
    assert!(close(radius(22, 1), radius(0, 1)), "copy 1 waits its turn");
}

#[test]
fn a_repeated_highlight_pulses_each_play() {
    let s = scene(r#"{"id": "h", "type": "indicate", "node": "d", "repeat": 2, "frames": 40}"#)
        .unwrap();
    let amount = |frame: u32| {
        s.evaluate(frame)
            .unwrap()
            .emphasis
            .iter()
            .find(|e| e.clip.as_str() == "h")
            .map_or(0.0, |e| e.amount)
    };
    assert!(close(amount(10), 1.0), "the peak of the first play");
    assert!(close(amount(20), 0.0), "between plays");
    assert!(close(amount(30), 1.0), "the peak of the second");
    let info = s.info().unwrap();
    let h = &info.beats[0].clips[0];
    assert_eq!(h.plays, 2);
    assert!(h.summary.starts_with("indicate d ×2"), "{}", h.summary);
}

#[test]
fn plays_that_cannot_happen_are_refused() {
    for (clips, words) in [
        (
            r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "repeat": 0}"#,
            "at least 1",
        ),
        (
            r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "alternate": true}"#,
            "repeat` 2 or more",
        ),
        (
            r#"{"id": "t", "type": "create", "node": "c", "repeat": 2}"#,
            "has no `repeat`",
        ),
        (
            r#"{"id": "t", "type": "indicate", "node": "c", "repeat": 2, "alternate": true}"#,
            "has no `alternate`",
        ),
        (
            r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "repeat": 50, "frames": 30}"#,
            "each play needs at least a frame",
        ),
    ] {
        let p = scene(clips).err().expect(clips);
        assert!(p.message.contains(words), "{clips}: {}", p.message);
    }
}

#[test]
fn new_fields_are_written_only_when_set() {
    let s = scene(
        r#"{"id": "t", "type": "tween", "target": "a", "to": 1, "frames": 30},
           {"id": "u", "type": "tween", "target": "a", "to": 2, "after": "t", "repeat": 3, "alternate": true, "frames": 30}"#,
    )
    .unwrap();
    let json = s.to_json();
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    let clips = &doc["beats"][0]["clips"];
    let t = clips[0].as_object().unwrap();
    for absent in ["after", "with", "repeat", "alternate", "offset"] {
        assert!(!t.contains_key(absent), "{absent} in {json}");
    }
    assert_eq!(clips[1]["after"], "t");
    assert_eq!(clips[1]["repeat"], 3);
    assert_eq!(clips[1]["alternate"], true);
    // And it reads back the same.
    let again = Session::from_json(&json).unwrap();
    assert_eq!(again.document(), s.document());
}

#[test]
fn stretching_beats_keeps_anchored_clips_together() {
    let mut s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [{"id": "a", "value": 0}], "nodes": [
            {"id": "c", "type": "circle", "props": {}},
            {"id": "d", "type": "dot", "props": {}}
        ], "beats": [
            {"id": "b1", "frames": 60, "clips": [
                {"id": "x", "type": "create", "node": "c", "offset": 10, "frames": 20},
                {"id": "y", "type": "tween", "target": "a", "to": 1, "after": "x", "frames": 20},
                {"id": "z", "type": "create", "node": "d", "with": "y", "offset": 5, "frames": 10}
            ]}
        ], "audio": [
            {"id": "vo", "src": "vo.wav", "beat": "b1", "caption": "Hello there."}
        ]}"#,
    )
    .unwrap();
    let seconds = HashMap::from([("vo".to_owned(), 4.0)]);
    let tx = captions::fit_beats(
        s.document(),
        &seconds,
        Fit {
            pad: 0.3,
            grow_only: false,
            stretch: true,
        },
    );
    s.apply(&tx).unwrap();
    let (x, y, z) = (span(&s, "x"), span(&s, "y"), span(&s, "z"));
    assert_eq!(s.document().beats[0].frames, 129);
    assert_eq!(y.0, x.1, "y still starts as x ends");
    assert_eq!(z.0, y.0 + 11, "z keeps its distance from y, scaled");
    assert!(x.0 > 10 && y.1 > 50, "{x:?} {y:?}");
    assert_eq!(
        s.document()
            .clip("y")
            .unwrap()
            .after
            .as_ref()
            .unwrap()
            .as_str(),
        "x"
    );
}
