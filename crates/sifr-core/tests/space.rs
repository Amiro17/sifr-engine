//! 3D views: projection, depth order, visibility through the view, refused
//! clips and orbiting.

use sifr_core::space::Camera3;
use sifr_core::{DisplayItem, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(nodes: &str, beats: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}], "beats": [{beats}], "audio": []}}"#
    ))
}

fn ok(nodes: &str, beats: &str) -> Session {
    scene(nodes, beats).unwrap_or_else(|p| panic!("{p:?}"))
}

fn camera(yaw: f64, pitch: f64) -> Camera3 {
    let s = ok(
        &format!(
            r#"{{"id": "v", "type": "view3d", "props": {{"pos": [1, -1], "scale": 2, "yaw": {yaw}, "pitch": {pitch}}}}}"#
        ),
        "",
    );
    Camera3::of(s.evaluate(0).unwrap().node("v").unwrap()).unwrap()
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

#[test]
fn points_project_where_the_camera_says() {
    // Yaw 0, pitch 0: the camera is out along +x looking back, so y runs
    // right and z up; scale 2 about the view's pos (1, -1).
    let c = camera(0.0, 0.0);
    let (p, nearness) = c.project([5.0, 1.0, 2.0]).unwrap();
    assert!(near(p, [1.0 + 2.0, -1.0 + 4.0]), "{p:?}");
    assert!((nearness - 5.0).abs() < 1e-9);
    // Yaw 90: the camera is out along +y, so x runs left.
    let (p, _) = camera(90.0, 0.0).project([1.0, 0.0, 0.0]).unwrap();
    assert!(near(p, [1.0 - 2.0, -1.0]), "{p:?}");
    // Pitch 90: looking straight down, with -x up the screen at yaw 0.
    let (p, _) = camera(0.0, 90.0).project([-1.0, 0.0, 0.0]).unwrap();
    assert!(near(p, [1.0, -1.0 + 2.0]), "{p:?}");
}

/// The index of the last display item drawn for each of two nodes.
fn last_drawn(s: &Session, a: &str, b: &str) -> (usize, usize) {
    let list = s.display_list(0, W, H).unwrap();
    let last = |id: &str| {
        list.items
            .iter()
            .rposition(|i| matches!(i, DisplayItem::Fill { node, .. } if node == id))
            .unwrap_or_else(|| panic!("{id} not drawn"))
    };
    (last(a), last(b))
}

#[test]
fn the_nearer_surface_is_drawn_last_whichever_way_the_camera_faces() {
    let nodes = |yaw: f64| {
        format!(
            r#"{{"id": "v", "type": "view3d", "props": {{"yaw": {yaw}, "pitch": 20}}}},
               {{"id": "front", "type": "surface", "props": {{"view": "v", "fn": {{"expr": "0"}}, "xRange": [1.5, 2.5], "resolution": [2, 2]}}}},
               {{"id": "back", "type": "surface", "props": {{"view": "v", "fn": {{"expr": "0"}}, "xRange": [-2.5, -1.5], "resolution": [2, 2]}}}}"#
        )
    };
    // From +x, the surface at x > 0 is in front.
    let (front, back) = last_drawn(&ok(&nodes(0.0), ""), "front", "back");
    assert!(front > back);
    // Turned half way round, the other one is.
    let (front, back) = last_drawn(&ok(&nodes(180.0), ""), "front", "back");
    assert!(back > front);
}

#[test]
fn every_coordinate_stays_finite_as_the_camera_turns() {
    for distance in [0.0, 6.0] {
        for yaw in [0.0, 45.0, 135.0, 270.0] {
            for pitch in [-90.0, -30.0, 0.0, 60.0, 90.0] {
                let s = ok(
                    &format!(
                        r#"{{"id": "v", "type": "view3d", "props": {{"yaw": {yaw}, "pitch": {pitch}, "distance": {distance}}}}},
                           {{"id": "ax", "type": "axes3d", "props": {{"view": "v"}}}},
                           {{"id": "s", "type": "surface", "props": {{"view": "v", "fn": {{"expr": "x * y / 2"}}, "resolution": [6, 6]}}}}"#
                    ),
                    "",
                );
                let svg = s.svg(0, W, H).unwrap();
                assert!(
                    !svg.contains("NaN") && !svg.contains("inf"),
                    "yaw {yaw} pitch {pitch} distance {distance}"
                );
                assert!(svg.matches("<path").count() > 10);
            }
        }
    }
}

#[test]
fn members_show_with_their_view_and_draw_on_with_it() {
    let s = ok(
        r#"
        {"id": "v", "type": "view3d", "props": {}},
        {"id": "s", "type": "surface", "props": {"view": "v", "fn": {"expr": "0"}}}"#,
        r#"{"id": "b0", "frames": 10, "clips": []},
           {"id": "b1", "frames": 10, "clips": [{"id": "k", "type": "create", "node": "v", "ease": "linear"}]},
           {"id": "b2", "frames": 10, "clips": [{"id": "x", "type": "exit", "node": "v"}]},
           {"id": "b3", "frames": 2, "clips": []}"#,
    );
    let state = |f: u32| {
        let scene = s.evaluate(f).unwrap();
        let n = scene.node("s").unwrap();
        (n.visible, n.created)
    };
    assert!(!state(5).0);
    assert_eq!(state(15), (true, 0.5));
    assert!(!state(30).0);
    // Drawn under its own id, so picking and checks name it.
    let list = s.display_list(19, W, H).unwrap();
    assert!(
        list.items
            .iter()
            .any(|i| matches!(i, DisplayItem::Fill { node, .. } if node == "s"))
    );
    assert!(
        !list
            .items
            .iter()
            .any(|i| matches!(i, DisplayItem::Fill { node, .. } if node == "v"))
    );
}

#[test]
fn members_refuse_clips_they_cannot_honour() {
    let nodes = r#"
        {"id": "v", "type": "view3d", "props": {}},
        {"id": "a", "type": "surface", "props": {"view": "v", "fn": {"expr": "0"}}},
        {"id": "b", "type": "surface", "props": {"view": "v", "fn": {"expr": "1"}}},
        {"id": "flat", "type": "circle", "props": {}}"#;
    for clip in [
        r#"{"id": "m", "type": "morph", "from": "a", "to": "flat"}"#,
        r#"{"id": "i", "type": "indicate", "node": "a", "style": "trace"}"#,
    ] {
        let err = scene(
            nodes,
            &format!(r#"{{"id": "b1", "frames": 10, "clips": [{clip}]}}"#),
        )
        .err()
        .expect("refused");
        assert_eq!(err.code, "invalid", "{clip}");
    }
    // Members belong to their view: they join a group3d of it, never a 2D
    // group.
    let err = scene(
        r#"{"id": "g", "type": "group", "props": {}}, {"id": "v", "type": "view3d", "props": {}},
           {"id": "a", "type": "surface", "props": {"view": "v", "fn": {"expr": "0"}, "group": "g"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "type-mismatch");
}

#[test]
fn dragging_a_member_orbits_its_view() {
    let mut s = ok(
        r#"
        {"id": "v", "type": "view3d", "props": {}},
        {"id": "s", "type": "surface", "props": {"view": "v", "fn": {"expr": "0"}}},
        {"id": "d", "type": "dot", "props": {}}"#,
        r#"{"id": "b1", "frames": 10, "clips": []},
           {"id": "b2", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "v.yaw", "to": 90}]}"#,
    );
    assert_eq!(
        s.orbit_target("s").map(|i| i.to_string()).as_deref(),
        Some("v")
    );
    assert_eq!(
        s.orbit_target("v").map(|i| i.to_string()).as_deref(),
        Some("v")
    );
    assert!(s.orbit_target("d").is_none());
    let tx = s.orbit_tx("v", 0, 50.0, 120.0).unwrap();
    s.apply(&tx).unwrap();
    let props = &s.document().node("v").unwrap().props;
    assert_eq!(props["yaw"], sifr_core::Prop::Const(Value::Number(50.0)));
    assert_eq!(props["pitch"], sifr_core::Prop::Const(Value::Number(90.0)));
    assert!(s.undo().unwrap());
    assert!(!s.document().node("v").unwrap().props.contains_key("yaw"));
    // Mid-tween, the yaw cannot be edited.
    assert_eq!(
        s.orbit_tx("v", 15, 10.0, 10.0).unwrap_err().code,
        "animating"
    );
}

#[test]
fn curves_draw_on_and_points_carry_labels() {
    let s = ok(
        r#"
        {"id": "g", "type": "group", "props": {"pos": [2, 1]}},
        {"id": "v", "type": "view3d", "props": {"group": "g", "pos": [0, 0]}},
        {"id": "c", "type": "curve3d", "props": {"view": "v", "fn": {"expr": "[t, 0, 0]"}, "domain": [0, 1], "samples": 10}},
        {"id": "p", "type": "point3d", "props": {"view": "v", "pos": [0, 0, 0]}},
        {"id": "l", "type": "text", "props": {"src": "P", "attach": "p", "offset": [0, 1]}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "k", "type": "create", "node": "c", "ease": "linear"}]},
           {"id": "b2", "frames": 2, "clips": []}"#,
    );
    let segments = |f: u32| {
        s.display_list(f, W, H)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Stroke { node, .. } if node == "c"))
            .count()
    };
    assert_eq!(segments(5), 5);
    assert_eq!(segments(10), 10);
    // The point projects to the view's pos, inside a group moved by (2, 1):
    // scene (2, 1); the label sits one unit above it.
    let handles = s.handles(10, W, H).unwrap();
    let l = handles.iter().find(|h| h.node == "l").unwrap();
    assert!(
        near(l.pos, [640.0 + 2.0 * 80.0, 360.0 - 2.0 * 80.0]),
        "{:?}",
        l.pos
    );
}

#[test]
fn vector_functions_are_typed() {
    let err = scene(
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "c", "type": "curve3d", "props": {"view": "v", "fn": {"expr": "[t, t]"}}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "type-mismatch");
    // A sphere: every quad finite, all drawn under the surface's id.
    let s = ok(
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "sp", "type": "parametricSurface", "props": {"view": "v", "fn": {"expr": "[cos(u) * sin(v), sin(u) * sin(v), cos(v)]"}, "resolution": [8, 4]}}"#,
        "",
    );
    let fills = s
        .display_list(0, W, H)
        .unwrap()
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node == "sp"))
        .count();
    assert_eq!(fills, 32);
}

/// The fill colours drawn for node `id`, in drawing order.
fn fills_of(s: &Session, id: &str) -> Vec<[f32; 4]> {
    s.display_list(0, W, H)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill { node, paint, .. } if node == id => Some(paint.rgba),
            _ => None,
        })
        .collect()
}

#[test]
fn roll_turns_the_picture_about_the_line_of_sight() {
    let rolled = |roll: f64| {
        let s = ok(
            &format!(
                r#"{{"id": "v", "type": "view3d", "props": {{"yaw": 0, "pitch": 0, "roll": {roll}}}}}"#
            ),
            "",
        );
        Camera3::of(s.evaluate(0).unwrap().node("v").unwrap()).unwrap()
    };
    // Level, z is up the screen; rolled a quarter turn counter-clockwise it
    // points left, and what was on the right is now up.
    assert!(near(
        rolled(0.0).project([0.0, 0.0, 1.0]).unwrap().0,
        [0.0, 1.0]
    ));
    assert!(near(
        rolled(90.0).project([0.0, 0.0, 1.0]).unwrap().0,
        [-1.0, 0.0]
    ));
    assert!(near(
        rolled(90.0).project([0.0, 1.0, 0.0]).unwrap().0,
        [0.0, 1.0]
    ));
    // Depth is untouched.
    let (_, depth) = rolled(37.0).project([2.0, 1.0, 1.0]).unwrap();
    assert!((depth - 2.0).abs() < 1e-9);
}

#[test]
fn a_surface_takes_a_list_of_colours_by_height_and_a_checker() {
    // Height runs with x over four cells: red at the bottom, green in the
    // middle, blue at the top.
    let s = ok(
        r##"{"id": "v", "type": "view3d", "props": {}},
           {"id": "s", "type": "surface", "props": {"view": "v", "fn": {"expr": "x"}, "resolution": [4, 1],
            "colors": "#ff0000, #00ff00, #0000ff", "color": "#ffffff", "colorHigh": "#ffffff", "shade": false, "mesh": false}}"##,
        "",
    );
    let mut fills = fills_of(&s, "s");
    assert_eq!(fills.len(), 4);
    fills.sort_by(|a, b| b[0].total_cmp(&a[0]));
    let (lowest, highest) = (fills[0], fills[3]);
    assert!(lowest[0] > 0.7 && lowest[2] < 0.01, "{lowest:?}");
    assert!(highest[2] > 0.7 && highest[0] < 0.01, "{highest:?}");
    assert!(
        fills.iter().all(|f| f[1] > 0.2),
        "green in every cell: {fills:?}"
    );
    // One colour alone is the whole surface.
    let s = ok(
        r##"{"id": "v", "type": "view3d", "props": {}},
           {"id": "s", "type": "surface", "props": {"view": "v", "fn": {"expr": "x"}, "resolution": [2, 1],
            "colors": "#ff0000", "shade": false, "mesh": false}}"##,
        "",
    );
    assert!(fills_of(&s, "s").iter().all(|f| *f == [1.0, 0.0, 0.0, 1.0]));
    // Every other cell is painted over by the checker; a see-through one
    // tints it.
    let checked = |checker: &str| {
        let s = ok(
            &format!(
                r##"{{"id": "v", "type": "view3d", "props": {{}}}},
                   {{"id": "s", "type": "surface", "props": {{"view": "v", "fn": {{"expr": "0"}}, "resolution": [2, 1],
                    "color": "#000000", "checker": "{checker}", "shade": false, "mesh": false}}}}"##
            ),
            "",
        );
        let mut fills = fills_of(&s, "s");
        fills.sort_by(|a, b| a[0].total_cmp(&b[0]));
        fills
    };
    assert_eq!(
        checked("#ffffff"),
        [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]]
    );
    let tinted = checked("#ffffff80")[1];
    assert!(
        (tinted[0] - 0.5).abs() < 0.01 && tinted[3] == 1.0,
        "{tinted:?}"
    );
    // A colour that does not read is refused, by name.
    let err = scene(
        r##"{"id": "v", "type": "view3d", "props": {}},
           {"id": "s", "type": "parametricSurface", "props": {"view": "v", "fn": {"expr": "[u, v, 0]"}, "colors": "red, nope"}}"##,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "invalid");
    assert!(err.message.contains("nope"), "{}", err.message);
}

#[test]
fn a_face_is_lit_by_the_normal_of_its_middle() {
    // One saddle-shaped quad: its corners are not in a plane, and its
    // middle faces straight up, at the light. So it keeps its full colour
    // (its first three corners alone would tilt it away).
    let s = ok(
        r##"{"id": "v", "type": "view3d", "props": {"light": [0, 0, 1]}},
           {"id": "s", "type": "parametricSurface", "props": {"view": "v", "fn": {"expr": "[u, v, u * v]"},
            "uRange": [-1, 1], "vRange": [-1, 1], "resolution": [1, 1], "color": "#808080", "mesh": false}}"##,
        "",
    );
    let fills = fills_of(&s, "s");
    assert_eq!(fills.len(), 1);
    let grey = 128.0 / 255.0;
    assert!((fills[0][0] - grey).abs() < 1e-4, "{:?}", fills[0]);
}

#[test]
fn cross_gives_the_normal_of_two_vectors() {
    let s = ok(
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "p", "type": "point3d", "props": {"view": "v", "pos": {"expr": "cross([1, 0, 0], [0, 2, 0])"}}}"#,
        "",
    );
    let state = s.evaluate(0).unwrap();
    assert_eq!(
        state.node("p").unwrap().prop("pos"),
        Some(&Value::Vector(vec![0.0, 0.0, 2.0]))
    );
    let err = scene(
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "p", "type": "point3d", "props": {"view": "v", "pos": {"expr": "cross([1, 0], [0, 1])"}}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("3D vectors"), "{}", err.message);
}
