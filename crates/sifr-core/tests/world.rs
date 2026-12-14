//! The world view: a 3D view seen from the editor's own viewpoint, with the
//! video's camera standing in it. What it shows, what it leaves alone, the
//! camera's handles, and putting the camera where the world looks from.

use sifr_core::edit::Drag3;
use sifr_core::lint::{LintOptions, lint};
use sifr_core::world::{Move, World};
use sifr_core::{DisplayItem, DisplayList, Op, Prop, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(view: &str, beats: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {view},
            {{"id": "pt", "type": "point3d", "props": {{"view": "v", "pos": [0.5, -0.3, 0.7]}}}},
            {{"id": "tag", "type": "math", "props": {{"src": "P", "attach": "pt", "offset": [0.4, 0.3]}}}},
            {{"id": "title", "type": "text", "props": {{"src": "Title", "pos": [0, 3.5]}}}},
            {{"id": "v2", "type": "view3d", "props": {{"pos": [5, -2], "scale": 0.5}}}},
            {{"id": "other", "type": "point3d", "props": {{"view": "v2"}}}}
        ], "beats": [{beats}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

const BEATS: &str = r#"{"id": "b", "frames": 10, "clips": []}"#;

/// Cameras to test with: perspective, and none.
const PERSPECTIVE: &str = r#"{"id": "v", "type": "view3d", "props": {"yaw": -30, "pitch": 25, "distance": 9, "scale": 1.2, "target": [0.2, 0.1, 0.3]}}"#;
const ORTHOGRAPHIC: &str =
    r#"{"id": "v", "type": "view3d", "props": {"yaw": 40, "pitch": 30, "scale": 1.5}}"#;

fn into_world(s: &mut Session) -> World {
    let world = s.world_start("v", 0, W, H).unwrap();
    s.set_world(Some(world.clone())).unwrap();
    world
}

fn node_of(item: &DisplayItem) -> &str {
    match item {
        DisplayItem::Fill { node, .. }
        | DisplayItem::Stroke { node, .. }
        | DisplayItem::Image { node, .. } => node.as_str(),
        _ => "",
    }
}

fn nodes(list: &DisplayList) -> Vec<&str> {
    let mut ids: Vec<&str> = list
        .items
        .iter()
        .map(node_of)
        .filter(|n| !n.is_empty())
        .collect();
    ids.dedup();
    ids
}

/// Every number in the items of `node`, in order.
fn numbers(list: &DisplayList, node: &str) -> Vec<f64> {
    fn walk(v: &serde_json::Value, out: &mut Vec<f64>) {
        match v {
            serde_json::Value::Number(n) => out.push(n.as_f64().unwrap()),
            serde_json::Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            serde_json::Value::Object(o) => o.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for item in list.items.iter().filter(|i| node_of(i) == node) {
        walk(&serde_json::to_value(item).unwrap(), &mut out);
    }
    out
}

fn same_numbers(a: &[f64], b: &[f64], tol: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
}

/// Handle `prop` of `node` at frame 0: its pixel and its 3D point.
fn handle(s: &Session, node: &str, prop: &str) -> ([f64; 2], [f64; 3]) {
    let h = s
        .handles(0, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == node && h.prop == prop)
        .unwrap_or_else(|| panic!("no handle {node}.{prop}"));
    (h.pos, h.point.unwrap_or([f64::NAN; 3]))
}

fn number(s: &Session, prop: &str) -> f64 {
    match s.document().node("v").unwrap().props.get(prop) {
        Some(Prop::Const(Value::Number(x))) => *x,
        None => 0.0,
        other => panic!("v.{prop} is {other:?}"),
    }
}

fn close(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
    (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol
}

fn close3(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < tol)
}

#[test]
fn the_world_shows_the_views_own_things_and_its_camera() {
    let mut s = scene(PERSPECTIVE, BEATS);
    let plain = s.drawing(0, W, H).unwrap();
    assert!(nodes(&plain.list).contains(&"title"));
    into_world(&mut s);
    let seen = s.drawing(0, W, H).unwrap();
    let drawn = nodes(&seen.list);
    for id in ["pt", "tag", "v"] {
        assert!(drawn.contains(&id), "{id} is not drawn: {drawn:?}");
    }
    for id in ["title", "v2", "other"] {
        assert!(!drawn.contains(&id), "{id} is drawn: {drawn:?}");
    }
    // The camera is drawn last, over everything, and belongs to the view.
    assert_eq!(drawn.last(), Some(&"v"));
    // The point is seen from elsewhere.
    assert!(!same_numbers(
        &numbers(&plain.list, "pt"),
        &numbers(&seen.list, "pt"),
        1e-3
    ));
}

#[test]
fn the_world_leaves_the_video_alone() {
    let mut s = scene(PERSPECTIVE, BEATS);
    let doc = s.document().clone();
    let svg = s.svg(0, W, H).unwrap();
    let plain = s.drawing(0, W, H).unwrap().list.clone();
    let findings = lint(&s, &LintOptions::default()).unwrap();
    into_world(&mut s);
    assert_eq!(s.svg(0, W, H).unwrap(), svg);
    assert_eq!(s.preview(0, W, H).unwrap().list, plain);
    assert_eq!(lint(&s, &LintOptions::default()).unwrap(), findings);
    assert_eq!(s.document(), &doc);
    // Without a world the canvas is the frame again.
    s.set_world(None).unwrap();
    assert_eq!(s.drawing(0, W, H).unwrap().list, plain);
}

#[test]
fn the_camera_has_two_handles_and_the_view_none_of_its_own() {
    let mut s = scene(PERSPECTIVE, BEATS);
    into_world(&mut s);
    let handles = s.handles(0, W, H).unwrap();
    let of_v: Vec<&str> = handles
        .iter()
        .filter(|h| h.node == "v")
        .map(|h| h.prop.as_str())
        .collect();
    assert_eq!(of_v, ["eye", "target"]);
    let (_, target) = handle(&s, "v", "target");
    let (_, eye) = handle(&s, "v", "eye");
    assert!(close3(target, [0.2, 0.1, 0.3], 1e-9), "{target:?}");
    // Nine units back along the line of sight at yaw -30, pitch 25.
    let (y, p) = ((-30f64).to_radians(), 25f64.to_radians());
    let toward = [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()];
    let want = [
        0.2 + 9.0 * toward[0],
        0.1 + 9.0 * toward[1],
        0.3 + 9.0 * toward[2],
    ];
    assert!(close3(eye, want, 1e-9), "{eye:?} vs {want:?}");
    // Members keep theirs, through the world's viewpoint.
    let (pt, _) = handle(&s, "pt", "pos");
    assert_eq!(
        s.pick(0, W, H, pt, 4.0)
            .unwrap()
            .map(|id| id.to_string())
            .as_deref(),
        Some("pt")
    );
}

#[test]
fn moving_the_eye_keeps_the_lens_and_the_aim() {
    let mut s = scene(PERSPECTIVE, BEATS);
    into_world(&mut s);
    let lens = number(&s, "scale") * number(&s, "distance");
    let (start, _) = handle(&s, "v", "eye");
    let (_, aim) = handle(&s, "v", "target");
    let to = [start[0] + 60.0, start[1] - 25.0];
    let tx = s
        .drag3_tx("v", "eye", 0, W, H, to, &Drag3::default())
        .unwrap();
    assert_eq!(tx.label.as_deref(), Some("move camera v"));
    s.apply(&tx).unwrap();
    let (now, _) = handle(&s, "v", "eye");
    assert!(close(now, to, 1e-6), "{now:?} vs {to:?}");
    let (_, aim_now) = handle(&s, "v", "target");
    assert!(close3(aim_now, aim, 1e-9));
    let moved = number(&s, "scale") * number(&s, "distance");
    assert!((moved - lens).abs() < 1e-9, "{moved} vs {lens}");
    assert!((number(&s, "distance") - 9.0).abs() > 1e-3);
}

#[test]
fn pointing_the_camera_keeps_where_it_stands() {
    let mut s = scene(PERSPECTIVE, BEATS);
    into_world(&mut s);
    let (_, eye) = handle(&s, "v", "eye");
    let (start, _) = handle(&s, "v", "target");
    let to = [start[0] - 40.0, start[1] + 30.0];
    let tx = s
        .drag3_tx("v", "target", 0, W, H, to, &Drag3::default())
        .unwrap();
    assert_eq!(tx.label.as_deref(), Some("point camera v"));
    s.apply(&tx).unwrap();
    let (now, _) = handle(&s, "v", "target");
    assert!(close(now, to, 1e-6), "{now:?} vs {to:?}");
    let (_, eye_now) = handle(&s, "v", "eye");
    assert!(close3(eye_now, eye, 1e-9), "{eye_now:?} vs {eye:?}");
}

#[test]
fn a_camera_without_perspective_gains_it_when_moved() {
    let mut s = scene(ORTHOGRAPHIC, BEATS);
    into_world(&mut s);
    // Pointing it keeps it as it is.
    let (start, _) = handle(&s, "v", "target");
    let tx = s
        .drag3_tx(
            "v",
            "target",
            0,
            W,
            H,
            [start[0] + 20.0, start[1]],
            &Drag3::default(),
        )
        .unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(number(&s, "distance"), 0.0);
    // Moving it gives it a lens, and the eye lands under the pointer.
    let (start, _) = handle(&s, "v", "eye");
    let to = [start[0] - 30.0, start[1] + 10.0];
    let tx = s
        .drag3_tx("v", "eye", 0, W, H, to, &Drag3::default())
        .unwrap();
    s.apply(&tx).unwrap();
    assert!(number(&s, "distance") > 0.0);
    let (now, _) = handle(&s, "v", "eye");
    assert!(close(now, to, 1e-6), "{now:?} vs {to:?}");
}

#[test]
fn moved_as_a_body_the_camera_slides_with_what_moves_beside_it() {
    for view in [PERSPECTIVE, ORTHOGRAPHIC] {
        let mut s = scene(view, BEATS);
        into_world(&mut s);
        let turn = ["yaw", "pitch", "distance", "scale"].map(|p| number(&s, p));
        let (_, eye) = handle(&s, "v", "eye");
        let (_, aim) = handle(&s, "v", "target");
        let pt = match &s.document().node("pt").unwrap().props["pos"] {
            Prop::Const(Value::Vector(v)) => [v[0], v[1], v[2]],
            other => panic!("{other:?}"),
        };
        // Only the eye is the body's handle, as one end of a line is.
        let movable = s.movable_handles(&["v", "pt"], 0, W, H).unwrap();
        let props: Vec<(&str, &str)> = movable
            .iter()
            .map(|h| (h.node.as_str(), h.prop.as_str()))
            .collect();
        assert_eq!(props, [("pt", "pos"), ("v", "eye")]);
        let tx = s.move_by_tx(&["v", "pt"], 0, W, H, [45.0, 30.0]).unwrap();
        s.apply(&tx).unwrap();
        // It turned not at all, and kept its lens.
        assert_eq!(
            ["yaw", "pitch", "distance", "scale"].map(|p| number(&s, p)),
            turn
        );
        let (_, eye_now) = handle(&s, "v", "eye");
        let (_, aim_now) = handle(&s, "v", "target");
        let step = [
            eye_now[0] - eye[0],
            eye_now[1] - eye[1],
            eye_now[2] - eye[2],
        ];
        assert!(
            step.iter().any(|d| d.abs() > 1e-3),
            "{view}: it did not move"
        );
        let moved = [aim[0] + step[0], aim[1] + step[1], aim[2] + step[2]];
        assert!(
            close3(aim_now, moved, 1e-9),
            "{view}: {aim_now:?} vs {moved:?}"
        );
        // The point beside it took the same step.
        let pt_now = match &s.document().node("pt").unwrap().props["pos"] {
            Prop::Const(Value::Vector(v)) => [v[0], v[1], v[2]],
            other => panic!("{other:?}"),
        };
        let moved = [pt[0] + step[0], pt[1] + step[1], pt[2] + step[2]];
        assert!(
            close3(pt_now, moved, 1e-9),
            "{view}: {pt_now:?} vs {moved:?}"
        );
        // Alone, its body lands under the pointer.
        let (start_now, _) = handle(&s, "v", "eye");
        let tx = s.move_by_tx(&["v"], 0, W, H, [-20.0, 15.0]).unwrap();
        s.apply(&tx).unwrap();
        let (now, _) = handle(&s, "v", "eye");
        let to = [start_now[0] - 20.0, start_now[1] + 15.0];
        assert!(close(now, to, 1e-6), "{view}: {now:?} vs {to:?}");
    }
}

#[test]
fn only_the_eye_and_the_target_drag() {
    let mut s = scene(PERSPECTIVE, BEATS);
    into_world(&mut s);
    // Nothing else of the view is a handle in the world.
    let p = s.drag3_tx("v", "up", 0, W, H, [10.0, 10.0], &Drag3::default());
    assert!(p.is_err());
}

#[test]
fn camera_to_view_shows_what_the_world_shows() {
    for view in [PERSPECTIVE, ORTHOGRAPHIC] {
        let mut s = scene(view, BEATS);
        into_world(&mut s);
        let world_list = s.drawing(0, W, H).unwrap().list.clone();
        let tx = s.camera_to_view_tx(0, None).unwrap();
        s.apply(&tx).unwrap();
        s.set_world(None).unwrap();
        let video = s.drawing(0, W, H).unwrap().list.clone();
        // The camera is written rounded: within a quarter of a pixel.
        for id in ["pt", "tag"] {
            assert!(
                same_numbers(&numbers(&world_list, id), &numbers(&video, id), 0.25),
                "{view}: {id} differs"
            );
        }
    }
}

#[test]
fn camera_to_view_turns_the_short_way() {
    let mut s = scene(PERSPECTIVE, BEATS);
    let mut world = into_world(&mut s);
    // The world has gone round almost twice.
    world.yaw = -30.0 + 700.0;
    s.set_world(Some(world)).unwrap();
    let tx = s.camera_to_view_tx(0, None).unwrap();
    s.apply(&tx).unwrap();
    let yaw = number(&s, "yaw");
    assert!((yaw - -50.0).abs() < 1e-9, "{yaw}");
}

#[test]
fn camera_to_view_needs_a_world() {
    let s = scene(PERSPECTIVE, BEATS);
    let p = s.camera_to_view_tx(0, None).unwrap_err();
    assert_eq!(p.code, "invalid");
}

#[test]
fn a_camera_move_tweens_what_changes() {
    let beats =
        r#"{"id": "b1", "frames": 10, "clips": []}, {"id": "b2", "frames": 60, "clips": []}"#;
    let mut s = scene(PERSPECTIVE, beats);
    let world = into_world(&mut s);
    let mv = Move {
        beat: "b2".into(),
        offset: 6,
        frames: 30,
        ease: Some("easeInOut".into()),
    };
    let tx = s.camera_to_view_tx(0, Some(&mv)).unwrap();
    let ids: Vec<String> = tx
        .ops
        .iter()
        .map(|op| match op {
            Op::AddClip { beat, clip, .. } => {
                assert_eq!(beat.as_str(), "b2");
                clip.id.to_string()
            }
            other => panic!("{other:?}"),
        })
        .collect();
    // Roll is 0 already, so it does not move.
    assert_eq!(
        ids,
        ["v_yaw", "v_pitch", "v_target", "v_distance", "v_scale"]
    );
    // The first at the move's offset, the others with it: one camera move.
    for op in &tx.ops {
        let Op::AddClip { clip, .. } = op else {
            unreachable!()
        };
        if clip.id == "v_yaw" {
            assert_eq!((clip.offset, clip.with.as_ref()), (6, None));
        } else {
            assert_eq!(clip.offset, 0);
            assert_eq!(clip.with.as_ref().map(|w| w.as_str()), Some("v_yaw"));
        }
    }
    s.apply(&tx).unwrap();
    let info = s.info().unwrap();
    let moves = &info.beats[1].moves;
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert_eq!(moves[0].id.as_str(), "v_yaw");
    assert_eq!(moves[0].camera.as_str(), "v");
    assert_eq!(moves[0].clips.len(), 5);
    assert_eq!(
        moves[0].props,
        ["yaw", "pitch", "target", "distance", "scale"]
    );
    assert_eq!((moves[0].start, moves[0].end), (16, 46));
    // Before the move the video's camera is where it was; after it, where
    // the world looks from.
    let at = |s: &Session, frame: &str, prop: &str| {
        let f = s.resolve_frame(frame).unwrap();
        s.evaluate(f)
            .unwrap()
            .node("v")
            .unwrap()
            .prop(prop)
            .cloned()
            .unwrap()
    };
    assert_eq!(at(&s, "b2+6", "yaw"), Value::Number(-30.0));
    // Written rounded: angles to a hundredth of a degree, places to a
    // thousandth of a unit.
    let yaw = at(&s, "b2+36", "yaw").as_number().unwrap();
    assert!((yaw - world.yaw).abs() <= 0.005, "{yaw} vs {}", world.yaw);
    assert_eq!(yaw, (yaw * 100.0).round() / 100.0);
    let Value::Vector(target) = at(&s, "end", "target") else {
        panic!("a target")
    };
    assert!(same_numbers(&target, &world.target, 0.0005), "{target:?}");
    // Again in the same place overlaps those tweens: refused, as any clip.
    assert!(s.camera_to_view_tx(0, Some(&mv)).is_err());
    // Elsewhere, from another viewpoint: new ids beside the first.
    let mut other = world.clone();
    other.yaw += 10.0;
    s.set_world(Some(other)).unwrap();
    let early = Move {
        beat: "b1".into(),
        offset: 0,
        frames: 5,
        ease: None,
    };
    let tx = s.camera_to_view_tx(0, Some(&early)).unwrap();
    let Op::AddClip { clip, .. } = &tx.ops[0] else {
        panic!()
    };
    assert_eq!(clip.id.as_str(), "v_yaw2");
}

#[test]
fn a_camera_move_needs_a_beat_and_frames() {
    let mut s = scene(PERSPECTIVE, BEATS);
    into_world(&mut s);
    let mv = |beat: &str, frames| Move {
        beat: beat.into(),
        offset: 0,
        frames,
        ease: None,
    };
    let p = s.camera_to_view_tx(0, Some(&mv("nope", 5))).unwrap_err();
    assert_eq!(p.code, "unknown-beat");
    assert!(p.hint.unwrap().contains('b'));
    let p = s.camera_to_view_tx(0, Some(&mv("b", 0))).unwrap_err();
    assert_eq!(p.code, "invalid");
    // Past the beat's end: refused as such a clip is.
    assert!(s.camera_to_view_tx(0, Some(&mv("b", 40))).is_err());
}

#[test]
fn a_viewpoint_is_checked() {
    let mut s = scene(PERSPECTIVE, BEATS);
    let good = s.world_start("pt", 0, W, H).unwrap();
    assert_eq!(good.view.as_str(), "v", "a member starts its own view");
    let bad = |f: &dyn Fn(&mut World)| {
        let mut w = good.clone();
        f(&mut w);
        w
    };
    let cases: [(World, &str); 5] = [
        (bad(&|w| w.view = "ghost".into()), "not-found"),
        (bad(&|w| w.view = "pt".into()), "invalid"),
        (bad(&|w| w.scale = 0.0), "invalid"),
        (bad(&|w| w.distance = -1.0), "invalid"),
        (bad(&|w| w.yaw = f64::NAN), "non-finite"),
    ];
    for (world, code) in cases {
        let p = s.set_world(Some(world)).unwrap_err();
        assert_eq!(p.code, code);
        assert!(s.world().is_none());
    }
    let p = s.world_start("title", 0, W, H).unwrap_err();
    assert!(!p.code.is_empty());
}

#[test]
fn a_viewpoint_is_dropped_with_its_view() {
    let mut s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "v", "type": "view3d", "props": {}}
        ], "beats": [{"id": "b", "frames": 10, "clips": []}], "audio": []}"#,
    )
    .unwrap();
    into_world(&mut s);
    let tx = s.remove_node_tx("v").unwrap();
    s.apply(&tx).unwrap();
    assert!(s.world().is_none());
    s.drawing(0, W, H).unwrap();
}

#[test]
fn a_viewpoint_round_trips_as_json() {
    let s = scene(PERSPECTIVE, BEATS);
    let w = s.world_start("v", 0, W, H).unwrap();
    let text = serde_json::to_string(&w).unwrap();
    let back = serde_json::from_str::<World>(&text).unwrap();
    assert_eq!(back.view, w.view);
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-12 * a.abs().max(1.0);
    assert!(near(back.distance, w.distance) && near(back.scale, w.scale) && near(back.yaw, w.yaw));
    assert!(close3(back.target, w.target, 1e-12));
    let short: World =
        serde_json::from_str(r#"{"view": "v", "yaw": 10, "pitch": 20, "target": [0, 0, 0]}"#)
            .unwrap();
    assert_eq!((short.distance, short.scale), (0.0, 1.0));
    assert!(
        serde_json::from_str::<World>(
            r#"{"view": "v", "yaw": 1, "pitch": 2, "target": [0, 0, 0], "roll": 3}"#
        )
        .is_err()
    );
}

#[test]
fn panning_slides_what_is_under_the_pointer() {
    let mut s = scene(PERSPECTIVE, BEATS);
    let world = into_world(&mut s);
    let (before, _) = handle(&s, "v", "target");
    let moved = s.pan_world(0, W, H, [35.0, -20.0], &world).unwrap();
    s.set_world(Some(moved)).unwrap();
    let (after, _) = handle(&s, "v", "target");
    // The camera's aim sits at the world's own target depth only roughly,
    // so compare loosely: it went the way the pointer went.
    assert!(
        after[0] > before[0] + 20.0 && after[1] < before[1] - 10.0,
        "{before:?} → {after:?}"
    );
}

/// A view placed by a turned and scaled group, beside something else in
/// that group.
const GROUPED: &str = r#"{"id": "g", "type": "group", "props": {"pos": [1, 0.5], "rotate": 20, "scale": 1.5}},
    {"id": "sib", "type": "text", "props": {"src": "Side", "group": "g", "pos": [0, -3]}},
    {"id": "v", "type": "view3d", "props": {"group": "g", "yaw": 200, "pitch": 35, "distance": 7, "scale": 0.8}}"#;

#[test]
fn a_view_in_a_group_is_seen_where_its_group_puts_it() {
    let mut s = scene(GROUPED, BEATS);
    into_world(&mut s);
    let drawn = s.drawing(0, W, H).unwrap();
    let drawn = nodes(&drawn.list);
    assert!(drawn.contains(&"pt") && drawn.contains(&"v"), "{drawn:?}");
    assert!(!drawn.contains(&"sib"), "{drawn:?}");
    // The camera's handles land under the pointer through the group.
    let (start, _) = handle(&s, "v", "eye");
    let to = [start[0] + 30.0, start[1] + 20.0];
    let tx = s
        .drag3_tx("v", "eye", 0, W, H, to, &Drag3::default())
        .unwrap();
    s.apply(&tx).unwrap();
    let (now, _) = handle(&s, "v", "eye");
    assert!(close(now, to, 1e-6), "{now:?} vs {to:?}");
    // Panning slides what is under the pointer, through the group's turn.
    let world = s.world().unwrap().clone();
    let (before, _) = handle(&s, "pt", "pos");
    s.set_world(Some(s.pan_world(0, W, H, [25.0, -10.0], &world).unwrap()))
        .unwrap();
    let (after, _) = handle(&s, "pt", "pos");
    let moved = [after[0] - before[0], after[1] - before[1]];
    assert!(close(moved, [25.0, -10.0], 3.0), "{moved:?}");
    // And the video's camera taken there shows what the world shows.
    let world_list = s.drawing(0, W, H).unwrap().list.clone();
    let tx = s.camera_to_view_tx(0, None).unwrap();
    s.apply(&tx).unwrap();
    s.set_world(None).unwrap();
    let video = s.drawing(0, W, H).unwrap().list.clone();
    assert!(same_numbers(
        &numbers(&world_list, "pt"),
        &numbers(&video, "pt"),
        0.25
    ));
}

#[test]
fn a_point_given_by_an_expression_slides_to_the_pointer_in_the_world() {
    let with = |a: f64| {
        Session::from_json(&format!(
            r#"{{"schema": 1, "fps": 30, "params": [{{"id": "a", "value": {a}}}], "nodes": [
                {PERSPECTIVE},
                {{"id": "ep", "type": "point3d", "props": {{"view": "v", "pos": {{"expr": "[a, 0.5 * a, 1 - a]"}}}}}}
            ], "beats": [{BEATS}], "audio": []}}"#
        ))
        .unwrap()
    };
    let mut there = with(1.2);
    let world = into_world(&mut there);
    let (goal, _) = handle(&there, "ep", "pos");
    let mut s = with(0.3);
    s.set_world(Some(world)).unwrap();
    let tx = s
        .drag3_tx("ep", "pos", 0, W, H, goal, &Drag3::default())
        .unwrap();
    s.apply(&tx).unwrap();
    let a = s.document().params[0].value.as_number().unwrap();
    assert!((a - 1.2).abs() < 1e-4, "{a}");
}

#[test]
fn moving_a_tweened_camera_at_its_end_follows_the_edit_rule() {
    let beats = r#"{"id": "b1", "frames": 10, "clips": []},
        {"id": "b2", "frames": 30, "clips": [{"id": "turn", "type": "tween", "target": "v.yaw", "to": 20, "frames": 20}]}"#;
    let mut s = scene(PERSPECTIVE, beats);
    let end = s.resolve_frame("end").unwrap();
    let world = s.world_start("v", end, W, H).unwrap();
    s.set_world(Some(world)).unwrap();
    let opening = s.preview(0, W, H).unwrap().list.clone();
    let start = s
        .handles(end, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node == "v" && h.prop == "eye")
        .unwrap()
        .pos;
    let tx = s
        .drag3_tx(
            "v",
            "eye",
            end,
            W,
            H,
            [start[0] + 40.0, start[1] - 30.0],
            &Drag3::default(),
        )
        .unwrap();
    s.apply(&tx).unwrap();
    let doc = serde_json::to_value(s.document()).unwrap();
    // The yaw after its tween lands on the tween's end; the document's
    // yaw (the opening's) stays.
    assert_eq!(number(&s, "yaw"), -30.0);
    assert_ne!(doc["beats"][1]["clips"][0]["to"], serde_json::json!(20.0));
    // Props no tween moves (target, distance, scale) change in the
    // document, so the opening's framing moves too: the editor should
    // offer a camera move (tweens) for an animated camera.
    assert_ne!(number(&s, "scale"), 1.2);
    assert_ne!(s.preview(0, W, H).unwrap().list, opening);
}

#[test]
fn the_preview_follows_edits_while_the_world_shows() {
    let mut s = scene(PERSPECTIVE, BEATS);
    into_world(&mut s);
    let before = s.preview(0, W, H).unwrap().list.clone();
    let tx = s
        .apply_json(r#"{"op": "setProp", "node": "pt", "prop": "pos", "value": [-1, 1, 0.5]}"#)
        .unwrap();
    let _ = tx;
    let after = s.preview(0, W, H).unwrap().list.clone();
    assert_ne!(numbers(&before, "pt"), numbers(&after, "pt"));
    let mut fresh = Session::from_json(&serde_json::to_string(s.document()).unwrap()).unwrap();
    fresh.set_world(None).unwrap();
    assert_eq!(fresh.drawing(0, W, H).unwrap().list, after);
}

#[test]
fn the_axes_point_where_the_camera_sees_them() {
    use sifr_core::world::axes_on_screen;
    // Looking from +x (yaw 0, level): y goes right, z goes up, x comes at us.
    let [x, y, z] = axes_on_screen(0.0, 0.0, 0.0);
    assert!(close3(x, [0.0, 0.0, 1.0], 1e-12), "{x:?}");
    assert!(close3(y, [1.0, 0.0, 0.0], 1e-12), "{y:?}");
    assert!(close3(z, [0.0, 1.0, 0.0], 1e-12), "{z:?}");
    // From straight above, having turned to look from +y (yaw 90): x goes
    // left, the far side (-y) is up the picture, and z comes at us.
    let [x, y, z] = axes_on_screen(90.0, 90.0, 0.0);
    assert!(close3(x, [-1.0, 0.0, 0.0], 1e-12), "{x:?}");
    assert!(close3(y, [0.0, -1.0, 0.0], 1e-12), "{y:?}");
    assert!(close3(z, [0.0, 0.0, 1.0], 1e-12), "{z:?}");
}
