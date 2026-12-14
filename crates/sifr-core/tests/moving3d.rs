//! Moving things in 3D views: handles that land under the pointer, locks,
//! snapping, expression points, lines moved as one, and panning and zooming
//! the camera.

use sifr_core::edit::Drag3;
use sifr_core::space::Lock;
use sifr_core::{Prop, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn ok(params: &str, nodes: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{params}], "nodes": [{nodes}], "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

/// Where handle `prop` of `node` is drawn, in frame pixels.
fn handle(s: &Session, node: &str, prop: &str) -> [f64; 2] {
    s.handles(0, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == node && h.prop == prop)
        .unwrap_or_else(|| panic!("no handle {node}.{prop}"))
        .pos
}

fn point(s: &Session, node: &str, prop: &str) -> [f64; 3] {
    match &s.document().node(node).unwrap().props[prop] {
        Prop::Const(Value::Vector(v)) => [v[0], v[1], v[2]],
        other => panic!("{node}.{prop} is {other:?}"),
    }
}

fn close(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
    (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol
}

/// Views to test in: turned cameras, perspective, and a view inside a
/// turned and scaled group.
const VIEWS: [&str; 4] = [
    r#"{"id": "v", "type": "view3d", "props": {}}"#,
    r#"{"id": "v", "type": "view3d", "props": {"yaw": -70, "pitch": 50, "scale": 1.3, "pos": [-1, 0.5]}}"#,
    r#"{"id": "v", "type": "view3d", "props": {"yaw": 120, "pitch": 10, "distance": 9, "target": [0.2, 0.1, 0.3]}}"#,
    r#"{"id": "g", "type": "group", "props": {"pos": [1, 0.5], "rotate": 20, "scale": 1.5}},
       {"id": "v", "type": "view3d", "props": {"group": "g", "yaw": 200, "pitch": 35, "distance": 7}}"#,
];

fn with_point(view: &str) -> Session {
    ok(
        "",
        &format!(
            r#"{view}, {{"id": "pt", "type": "point3d", "props": {{"view": "v", "pos": [0.5, -0.3, 0.7]}}}}"#
        ),
    )
}

#[test]
fn a_dragged_point_lands_under_the_pointer() {
    for view in VIEWS {
        let mut s = with_point(view);
        let start = handle(&s, "pt", "pos");
        let target = [start[0] + 37.0, start[1] - 23.0];
        let tx = s.drag_tx("pt", "pos", 0, W, H, target).unwrap();
        s.apply(&tx).unwrap();
        let now = handle(&s, "pt", "pos");
        assert!(close(now, target, 1e-6), "{view}: {now:?} vs {target:?}");
    }
}

#[test]
fn locks_keep_what_they_lock() {
    for view in VIEWS {
        let base = with_point(view);
        let before = point(&base, "pt", "pos");
        let start = handle(&base, "pt", "pos");
        let target = [start[0] + 40.0, start[1] + 25.0];
        for (lock, kept) in [
            (Lock::Axis(0), vec![1, 2]),
            (Lock::Axis(1), vec![0, 2]),
            (Lock::Axis(2), vec![0, 1]),
            (Lock::Plane(2), vec![2]),
            (Lock::Plane(0), vec![0]),
        ] {
            let mut s = with_point(view);
            let how = Drag3 {
                lock,
                ..Default::default()
            };
            let tx = s.drag3_tx("pt", "pos", 0, W, H, target, &how).unwrap();
            s.apply(&tx).unwrap();
            let after = point(&s, "pt", "pos");
            for i in kept {
                assert_eq!(after[i].to_bits(), before[i].to_bits(), "{view} {lock:?}");
            }
            assert_ne!(after, before, "{view} {lock:?} did not move");
            if let Lock::Plane(_) = lock {
                // A plane meets the ray under the pointer exactly.
                let now = handle(&s, "pt", "pos");
                assert!(close(now, target, 1e-6), "{view} {lock:?}: {now:?}");
            }
        }
    }
}

#[test]
fn a_lock_the_camera_looks_along_is_refused() {
    // Yaw 0, pitch 0: the camera looks along -x, so the x axis points at it
    // and the floor (xy) plane is seen edge-on.
    let s = with_point(r#"{"id": "v", "type": "view3d", "props": {"yaw": 0, "pitch": 0}}"#);
    let start = handle(&s, "pt", "pos");
    let target = [start[0] + 30.0, start[1] + 30.0];
    for lock in [Lock::Axis(0), Lock::Plane(2)] {
        let how = Drag3 {
            lock,
            ..Default::default()
        };
        let err = s.drag3_tx("pt", "pos", 0, W, H, target, &how).unwrap_err();
        assert_eq!(err.code, "not-draggable", "{lock:?}");
        assert!(err.hint.is_some());
    }
    // Along y it still works.
    let how = Drag3 {
        lock: Lock::Axis(1),
        ..Default::default()
    };
    assert!(s.drag3_tx("pt", "pos", 0, W, H, target, &how).is_ok());
}

#[test]
fn a_gesture_locks_through_where_it_began() {
    // The second update of a gesture runs against the first one's result:
    // with `from`, it lands as if it ran against the start.
    let mut s = with_point(VIEWS[1]);
    let begin = point(&s, "pt", "pos");
    let start = handle(&s, "pt", "pos");
    let first = s
        .drag_tx("pt", "pos", 0, W, H, [start[0] + 50.0, start[1]])
        .unwrap();
    s.apply(&first).unwrap();
    let how = Drag3 {
        lock: Lock::Axis(2),
        from: Some(begin),
        ..Default::default()
    };
    let tx = s
        .drag3_tx("pt", "pos", 0, W, H, [start[0], start[1] - 40.0], &how)
        .unwrap();
    s.apply(&tx).unwrap();
    let after = point(&s, "pt", "pos");
    assert_eq!(after[0].to_bits(), begin[0].to_bits());
    assert_eq!(after[1].to_bits(), begin[1].to_bits());
    assert!(after[2] > begin[2]);
}

#[test]
fn snapping_rounds_the_moved_coordinates() {
    let mut s = ok(
        "",
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "pt", "type": "point3d", "props": {"view": "v", "pos": [0, 0, 0.3]}}"#,
    );
    // Where [0.26, 0.49, 0.3] is drawn: a hundredth of a unit off the grid.
    let probe = ok(
        "",
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "pt", "type": "point3d", "props": {"view": "v", "pos": [0.26, 0.49, 0.3]}}"#,
    );
    let target = handle(&probe, "pt", "pos");
    let how = Drag3 {
        lock: Lock::Plane(2),
        snap: 6.0,
        from: None,
    };
    let tx = s.drag3_tx("pt", "pos", 0, W, H, target, &how).unwrap();
    s.apply(&tx).unwrap();
    // x and y snap; z was kept, so it stays off the grid.
    assert_eq!(point(&s, "pt", "pos"), [0.25, 0.5, 0.3]);
}

#[test]
fn an_expression_point_solves_for_its_param() {
    for view in VIEWS {
        let mut s = ok(
            r#"{"id": "s", "value": 1}"#,
            &format!(
                r#"{view}, {{"id": "pt", "type": "point3d", "props": {{"view": "v", "pos": {{"expr": "[cos(s), sin(s), s / 4]"}}}}}}"#
            ),
        );
        // Where the point is drawn at s = 1.4.
        let probe = ok(
            r#"{"id": "s", "value": 1.4}"#,
            &format!(
                r#"{view}, {{"id": "pt", "type": "point3d", "props": {{"view": "v", "pos": {{"expr": "[cos(s), sin(s), s / 4]"}}}}}}"#
            ),
        );
        let target = handle(&probe, "pt", "pos");
        let tx = s.drag_tx("pt", "pos", 0, W, H, target).unwrap();
        s.apply(&tx).unwrap();
        let v = s.document().params[0].value.as_number().unwrap();
        assert!((v - 1.4).abs() < 1e-6, "{view}: s = {v}");
    }
}

#[test]
fn a_line_moves_by_one_step_under_perspective() {
    let mut s = ok(
        "",
        r#"{"id": "v", "type": "view3d", "props": {"distance": 5, "yaw": 50}},
           {"id": "l", "type": "line3d", "props": {"view": "v", "from": [-1, 0.5, 0], "to": [1, 1, 1.5]}}"#,
    );
    let (a, b) = (point(&s, "l", "from"), point(&s, "l", "to"));
    let tx = s.move_by_tx(&["l"], 0, W, H, [60.0, -35.0]).unwrap();
    s.apply(&tx).unwrap();
    let (a2, b2) = (point(&s, "l", "from"), point(&s, "l", "to"));
    assert_ne!(a, a2);
    for i in 0..3 {
        assert!(
            ((b2[i] - a2[i]) - (b[i] - a[i])).abs() < 1e-12,
            "{a2:?} {b2:?}"
        );
    }
}

#[test]
fn panning_carries_the_target_with_the_pointer() {
    for view in VIEWS {
        // A point at the target follows the pointer exactly.
        let mut s = ok(
            "",
            &format!(
                r#"{view}, {{"id": "pt", "type": "point3d", "props": {{"view": "v", "pos": {{"expr": "v.target"}}}}}}"#
            ),
        );
        let before = handle(&s, "pt", "pos");
        // The point reads the target, so it now stays where the target is
        // drawn; pin it where the target starts instead.
        let target = match s.evaluate(0).unwrap().node("v").unwrap().prop("target") {
            Some(Value::Vector(v)) => v.clone(),
            other => panic!("{other:?}"),
        };
        let pin = sifr_core::Transaction::new(vec![sifr_core::Op::SetProp {
            node: "pt".into(),
            prop: "pos".into(),
            value: Some(Prop::Const(Value::Vector(target))),
        }]);
        s.apply(&pin).unwrap();
        let tx = s.pan_tx("pt", 0, W, H, [50.0, -20.0], None).unwrap();
        s.apply(&tx).unwrap();
        let after = handle(&s, "pt", "pos");
        assert!(
            close(after, [before[0] + 50.0, before[1] - 20.0], 1e-6),
            "{view}: {after:?}"
        );
    }
}

#[test]
fn panning_and_zooming_from_a_gesture_start() {
    let mut s = with_point(VIEWS[1]);
    let first = s.pan_tx("v", 0, W, H, [10.0, 0.0], None).unwrap();
    let direct = s.pan_tx("v", 0, W, H, [30.0, 5.0], None).unwrap();
    s.apply(&first).unwrap();
    let from = s
        .pan_tx("v", 0, W, H, [30.0, 5.0], Some([0.0, 0.0, 0.0]))
        .unwrap();
    assert_eq!(from.ops, direct.ops);

    let zoom = s.zoom_tx("pt", 0, 2.0, None).unwrap();
    s.apply(&zoom).unwrap();
    assert_eq!(
        s.document().node("v").unwrap().props["scale"],
        Prop::Const(Value::Number(2.6))
    );
    let again = s.zoom_tx("v", 0, 2.0, Some(1.5)).unwrap();
    s.apply(&again).unwrap();
    assert_eq!(
        s.document().node("v").unwrap().props["scale"],
        Prop::Const(Value::Number(3.0))
    );
    assert_eq!(s.zoom_tx("v", 0, 0.0, None).unwrap_err().code, "invalid");
}

#[test]
fn only_views_and_their_members_pan_and_zoom() {
    let s = ok(
        "",
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "c", "type": "circle", "props": {}}"#,
    );
    let err = s.zoom_tx("c", 0, 2.0, None).unwrap_err();
    assert_eq!(err.code, "invalid");
    assert_eq!(err.hint.as_deref(), Some("3D views: v"));
    assert_eq!(
        s.pan_tx("c", 0, W, H, [1.0, 1.0], None).unwrap_err().code,
        "invalid"
    );
}

#[test]
fn surfaces_curves_and_axes_move_by_pos() {
    let nodes = |pos: &str| {
        format!(
            r#"{{"id": "v", "type": "view3d", "props": {{}}}},
               {{"id": "ax", "type": "axes3d", "props": {{"view": "v"{pos}}}}},
               {{"id": "sf", "type": "surface", "props": {{"view": "v", "fn": {{"expr": "x * y / 4"}}{pos}}}}},
               {{"id": "cv", "type": "curve3d", "props": {{"view": "v", "fn": {{"expr": "[cos(t), sin(t), t / 8]"}}{pos}}}}}"#
        )
    };
    let plain = ok("", &nodes(""));
    let zero = ok("", &nodes(r#", "pos": [0, 0, 0]"#));
    let moved = ok("", &nodes(r#", "pos": [0.5, -1, 0.25]"#));
    let list = |s: &Session| s.display_list(0, W, H).unwrap();
    assert_eq!(list(&plain), list(&zero));
    assert_ne!(list(&plain), list(&moved));
    // Each has a pos handle where its origin is drawn, and dragging it moves
    // the whole thing.
    let mut s = ok("", &nodes(""));
    for id in ["ax", "sf", "cv"] {
        let h = s
            .handles(0, W, H)
            .unwrap()
            .into_iter()
            .find(|h| h.node.as_str() == id && h.prop == "pos")
            .unwrap();
        assert_eq!(h.view.as_ref().map(|v| v.as_str()), Some("v"));
        assert_eq!(h.point, Some([0.0, 0.0, 0.0]));
        let target = [h.pos[0] + 20.0, h.pos[1] - 10.0];
        let tx = s.drag_tx(id, "pos", 0, W, H, target).unwrap();
        s.apply(&tx).unwrap();
        assert!(close(handle(&s, id, "pos"), target, 1e-6), "{id}");
    }
}
