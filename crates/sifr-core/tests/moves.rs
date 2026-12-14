//! Camera moves: tweens of one camera's props that run together are one
//! move, which editors show as one bar and retime, remove and re-aim as
//! one.

use sifr_core::{Session, Value};

fn session(nodes: &str, clips: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [
                {{"id": "b1", "frames": 20, "clips": []}},
                {{"id": "b2", "frames": 60, "clips": [{clips}]}}
            ], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

const VIEW: &str = r#"{"id": "v", "type": "view3d", "props": {"yaw": 30, "pitch": 20, "distance": 9}},
    {"id": "p", "type": "point3d", "props": {"view": "v"}}"#;

/// The yaw, pitch and distance of `v` over frames 10 to 40 of b2, the
/// others placed with the first.
const MOVE: &str = r#"
    {"id": "m_yaw", "type": "tween", "target": "v.yaw", "to": -20, "offset": 10, "frames": 30, "ease": "easeInOut"},
    {"id": "m_pitch", "type": "tween", "target": "v.pitch", "to": 40, "with": "m_yaw", "frames": 30, "ease": "easeInOut"},
    {"id": "m_dist", "type": "tween", "target": "v.distance", "to": 12, "with": "m_yaw", "frames": 30, "ease": "easeInOut"}"#;

fn moves(s: &Session) -> Vec<(String, Vec<String>, u32, u32)> {
    s.info()
        .unwrap()
        .beats
        .iter()
        .flat_map(|b| &b.moves)
        .map(|m| {
            (
                m.id.to_string(),
                m.clips.iter().map(|c| c.to_string()).collect(),
                m.start,
                m.end,
            )
        })
        .collect()
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// A move as [`moves`] gives it.
fn mv(lead: &str, clips: &[&str], start: u32, end: u32) -> (String, Vec<String>, u32, u32) {
    (lead.to_string(), ids(clips), start, end)
}

/// Where clip `id` runs, in frames.
fn span(s: &Session, id: &str) -> (u32, u32) {
    s.info()
        .unwrap()
        .beats
        .iter()
        .flat_map(|b| &b.clips)
        .find(|c| c.id == id)
        .map(|c| (c.start, c.end))
        .unwrap()
}

#[test]
fn tweens_of_one_camera_that_run_together_are_one_move() {
    let s = session(VIEW, MOVE);
    assert_eq!(
        moves(&s),
        [mv("m_yaw", &["m_yaw", "m_pitch", "m_dist"], 30, 60)]
    );
    let info = s.info().unwrap();
    assert_eq!(info.beats[1].moves[0].props, ["yaw", "pitch", "distance"]);
    // The types say which props are a camera's.
    let types = s.registry().describe();
    let camera = |name: &str| {
        types
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .camera
            .clone()
    };
    assert_eq!(
        camera("view3d"),
        ["yaw", "pitch", "roll", "target", "distance", "scale"]
    );
    assert_eq!(camera("camera"), ["center", "width"]);
    assert!(camera("point3d").is_empty());
}

#[test]
fn only_what_runs_together_with_one_ease_is_a_move() {
    // Another ease, another span, a prop that is not the camera's (the
    // view's place in the frame), and a lone camera tween: none of them
    // joins, and a lone tween is no move.
    let clips = r#"
        {"id": "a", "type": "tween", "target": "v.yaw", "to": 0, "frames": 20},
        {"id": "b", "type": "tween", "target": "v.pitch", "to": 10, "frames": 20, "ease": "linear"},
        {"id": "c", "type": "tween", "target": "v.pos", "to": [1, 1], "frames": 20},
        {"id": "d", "type": "tween", "target": "v.distance", "to": 4, "offset": 5, "frames": 20},
        {"id": "e", "type": "tween", "target": "v.roll", "to": 4, "offset": 30, "frames": 20, "repeat": 2}"#;
    let s = session(VIEW, clips);
    assert!(moves(&s).is_empty(), "{:?}", moves(&s));
    // With the same ease, a and b move together.
    let clips = clips.replace(r#", "ease": "linear""#, "");
    let s = session(VIEW, &clips);
    assert_eq!(moves(&s), [mv("a", &["a", "b"], 20, 40)]);
}

#[test]
fn a_cameras_pan_and_zoom_are_a_move_too() {
    let nodes = r#"{"id": "cam", "type": "camera"}, {"id": "dot", "type": "dot"}"#;
    let clips = r#"
        {"id": "pan", "type": "tween", "target": "cam.center", "to": [2, 1], "frames": 30},
        {"id": "zoom", "type": "tween", "target": "cam.width", "to": 8, "frames": 30},
        {"id": "tint", "type": "tween", "target": "dot.radius", "to": 0.3, "frames": 30}"#;
    let s = session(nodes, clips);
    assert_eq!(moves(&s), [mv("pan", &["pan", "zoom"], 20, 50)]);
}

#[test]
fn a_move_is_retimed_as_one() {
    let mut s = session(VIEW, MOVE);
    let all = ["m_yaw", "m_pitch", "m_dist"];
    // Later and longer: every clip together, the others still with the first.
    let tx = s.retime_clips_tx(&all, 20, Some(36)).unwrap();
    s.apply(&tx).unwrap();
    for id in all {
        assert_eq!(span(&s, id), (40, 76), "{id}");
    }
    let doc = s.document();
    let pitch = doc.clip("m_pitch").unwrap();
    assert_eq!(
        (pitch.with.as_ref().map(|w| w.as_str()), pitch.offset),
        (Some("m_yaw"), 0)
    );
    assert_eq!(moves(&s), [mv("m_yaw", &all, 40, 76)]);
    // Clamped to the beat, as one clip is.
    let tx = s.retime_clips_tx(&all, 50, None).unwrap();
    s.apply(&tx).unwrap();
    for id in all {
        assert_eq!(span(&s, id), (44, 80), "{id}");
    }
    // In any order: an anchor is retimed before what it places.
    let tx = s
        .retime_clips_tx(&["m_dist", "m_pitch", "m_yaw"], 0, Some(10))
        .unwrap();
    s.apply(&tx).unwrap();
    for id in all {
        assert_eq!(span(&s, id), (20, 30), "{id}");
    }
    // One undo step.
    s.undo().unwrap();
    for id in all {
        assert_eq!(span(&s, id), (44, 80), "{id}");
    }
}

#[test]
fn removing_a_move_removes_its_clips_and_keeps_others_in_place() {
    let clips = format!(
        r#"{MOVE}, {{"id": "after", "type": "create", "node": "p", "after": "m_yaw", "frames": 10}}"#
    );
    let mut s = session(VIEW, &clips);
    assert_eq!(span(&s, "after"), (60, 70));
    let tx = s.remove_clips_tx(&["m_yaw", "m_pitch", "m_dist"]).unwrap();
    s.apply(&tx).unwrap();
    let doc = s.document();
    assert!(
        doc.clip("m_yaw").is_none()
            && doc.clip("m_pitch").is_none()
            && doc.clip("m_dist").is_none()
    );
    // Placed after the move, it stays where it was.
    assert_eq!(span(&s, "after"), (60, 70));
    assert!(moves(&s).is_empty());
    // An unknown clip is refused, and nothing is removed.
    let problem = s.remove_clips_tx(&["after", "nope"]).unwrap_err();
    assert_eq!(problem.code, "not-found");
}

#[test]
fn a_move_ends_where_the_world_looks() {
    let mut s = session(VIEW, MOVE);
    let mut world = s.world_start("v", 0, 1280, 720).unwrap();
    world.yaw = 75.0;
    world.pitch = 35.0;
    s.set_world(Some(world.clone())).unwrap();
    let tx = s.move_to_view_tx("m_pitch").unwrap();
    s.apply(&tx).unwrap();
    // The old clips gave way to a move over the same frames, with the same
    // ease, the others with its first.
    let doc = s.document();
    assert!(doc.clip("m_yaw").is_none());
    let found = moves(&s);
    assert_eq!(found.len(), 1, "{found:?}");
    let (lead, clips, start, end) = &found[0];
    assert_eq!((*start, *end), (30, 60));
    assert!(clips.len() >= 2);
    for id in clips {
        let clip = doc.clip(id).unwrap();
        let ease = serde_json::to_value(&clip.kind).unwrap()["ease"].clone();
        assert_eq!(ease, "easeInOut", "{id}");
        if id != lead {
            assert_eq!(
                clip.with.as_ref().map(|w| w.to_string()),
                Some(lead.clone())
            );
        }
    }
    // It starts from where the camera was, and ends where the world looks.
    let at = |frame: u32, prop: &str| {
        s.evaluate(frame)
            .unwrap()
            .node("v")
            .unwrap()
            .prop(prop)
            .cloned()
            .unwrap()
    };
    assert_eq!(at(30, "yaw"), Value::Number(30.0));
    let yaw = at(60, "yaw").as_number().unwrap();
    assert!((yaw - 75.0).abs() < 0.005, "{yaw}");
    let pitch = at(60, "pitch").as_number().unwrap();
    assert!((pitch - 35.0).abs() < 0.005, "{pitch}");
    // One undo step brings the old move back.
    s.undo().unwrap();
    assert_eq!(moves(&s)[0].1, ids(&["m_yaw", "m_pitch", "m_dist"]));
}

#[test]
fn a_move_ends_where_the_world_looks_only_from_its_own_view() {
    let nodes = format!(
        r#"{VIEW}, {{"id": "w", "type": "view3d", "props": {{"pos": [4, 0]}}}},
        {{"id": "q", "type": "point3d", "props": {{"view": "w"}}}}"#
    );
    let mut s = session(&nodes, MOVE);
    // Without a world view, and from another view's world: refused.
    assert_eq!(s.move_to_view_tx("m_yaw").unwrap_err().code, "invalid");
    let world = s.world_start("w", 0, 1280, 720).unwrap();
    s.set_world(Some(world)).unwrap();
    assert_eq!(s.move_to_view_tx("m_yaw").unwrap_err().code, "invalid");
    // A clip that is no camera move: not found.
    let world = s.world_start("v", 0, 1280, 720).unwrap();
    s.set_world(Some(world)).unwrap();
    let mut lone = session(
        VIEW,
        r#"{"id": "solo", "type": "tween", "target": "v.yaw", "to": 0, "frames": 10}"#,
    );
    let world = lone.world_start("v", 0, 1280, 720).unwrap();
    lone.set_world(Some(world)).unwrap();
    assert_eq!(lone.move_to_view_tx("solo").unwrap_err().code, "not-found");
}
