//! `group3d`: members of a 3D view moved, turned, scaled and sheared as
//! one; what follows them; clips on the group; editing inside it.

use sifr_core::edit::Drag3;
use sifr_core::space::Lock;
use sifr_core::{DisplayItem, Prop, Session, Value};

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

const VIEW: &str = r#"{"id": "v", "type": "view3d", "props": {"yaw": 40, "pitch": 20}}"#;

/// Everything drawn for node `id` at `frame`, as text.
fn drawn(s: &Session, id: &str, frame: u32) -> Vec<String> {
    s.display_list(frame, W, H)
        .unwrap()
        .items
        .iter()
        .filter(|i| {
            matches!(i, DisplayItem::Fill { node, .. } | DisplayItem::Stroke { node, .. } if node == id)
        })
        .map(|i| format!("{i:?}"))
        .collect()
}

/// The numbers in what is drawn for `id`, to compare within a tolerance.
fn numbers(s: &Session, id: &str, frame: u32) -> Vec<f64> {
    let mut out = Vec::new();
    for item in &s.display_list(frame, W, H).unwrap().items {
        if let DisplayItem::Fill { node, path, .. } | DisplayItem::Stroke { node, path, .. } = item
            && node == id
        {
            // Every number its path holds, read from how it prints.
            let text = format!("{path:?}");
            out.extend(
                text.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | 'e' | '+')))
                    .filter_map(|word| word.parse::<f64>().ok()),
            );
        }
    }
    out
}

fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && !a.is_empty() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

/// A scene with `member` (JSON) in the group `g` with these props, and the
/// same scene with `alone` (JSON) in no group: what is drawn for `m`.
fn grouped_and_alone(group: &str, member: &str, alone: &str) -> (Vec<f64>, Vec<f64>) {
    let a = ok(
        &format!(
            r#"{VIEW}, {{"id": "g", "type": "group3d", "props": {{"view": "v", {group}}}}}, {member}"#
        ),
        "",
    );
    let b = ok(&format!("{VIEW}, {alone}"), "");
    (numbers(&a, "m", 0), numbers(&b, "m", 0))
}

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

#[test]
fn a_default_group_changes_nothing() {
    let cube = |group: &str| {
        format!(
            r##"{{"id": "m", "type": "cube", "props": {{"view": "v", "pos": [0.5, 0, 0.2], "rotate": [10, 20, 30], "edges": "#ffffff"{group}}}}}"##
        )
    };
    let a = ok(
        &format!(
            r#"{VIEW}, {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}}, {}"#,
            cube(r#", "group": "g""#)
        ),
        "",
    );
    let b = ok(&format!("{VIEW}, {}", cube("")), "");
    assert_eq!(drawn(&a, "m", 0), drawn(&b, "m", 0));
    assert!(!drawn(&a, "m", 0).is_empty());
    // The group itself draws nothing.
    assert!(drawn(&a, "g", 0).is_empty());
}

#[test]
fn a_group_moves_turns_scales_and_shears_its_members() {
    let line = |from: &str, to: &str, group: &str| {
        format!(
            r#"{{"id": "m", "type": "line3d", "props": {{"view": "v", "from": {from}, "to": {to}{group}}}}}"#
        )
    };
    let in_g = r#", "group": "g""#;
    // Moved.
    let (a, b) = grouped_and_alone(
        r#""pos": [1, -2, 0.5]"#,
        &line("[0, 0, 0]", "[1, 0, 0]", in_g),
        &line("[1, -2, 0.5]", "[2, -2, 0.5]", ""),
    );
    assert!(same(&a, &b));
    // Turned a quarter about z: x goes to y.
    let (a, b) = grouped_and_alone(
        r#""rotate": [0, 0, 90]"#,
        &line("[0, 0, 0]", "[1, 0, 0.5]", in_g),
        &line("[0, 0, 0]", "[0, 1, 0.5]", ""),
    );
    assert!(same(&a, &b));
    // About x first, then z: z goes to -y, then to x.
    let (a, b) = grouped_and_alone(
        r#""rotate": [90, 0, 90]"#,
        &line("[0, 0, 0]", "[0, 0, 1]", in_g),
        &line("[0, 0, 0]", "[1, 0, 0]", ""),
    );
    assert!(same(&a, &b));
    // Scaled about the group's origin, then moved.
    let (a, b) = grouped_and_alone(
        r#""scale": 2, "pos": [0, 0, 1]"#,
        &line("[1, 0, 0]", "[1, 1, 0]", in_g),
        &line("[2, 0, 1]", "[2, 2, 1]", ""),
    );
    assert!(same(&a, &b));
    // Sheared: x' = x + z. The matrix comes first, then the turn.
    let (a, b) = grouped_and_alone(
        r#""matrix": [1, 0, 1, 0, 1, 0, 0, 0, 1], "rotate": [0, 0, 90]"#,
        &line("[0, 0, 0]", "[0, 0, 1]", in_g),
        &line("[0, 0, 0]", "[0, 1, 1]", ""),
    );
    assert!(same(&a, &b));
    // A group in a group: the inner one first.
    let nested = ok(
        &format!(
            r#"{VIEW},
               {{"id": "outer", "type": "group3d", "props": {{"view": "v", "pos": [0, 0, 2]}}}},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", "group": "outer", "rotate": [0, 0, 90], "scale": 2}}}},
               {}"#,
            line("[0, 0, 0]", "[1, 0, 0]", in_g)
        ),
        "",
    );
    let flat = ok(
        &format!("{VIEW}, {}", line("[0, 0, 2]", "[0, 2, 2]", "")),
        "",
    );
    assert!(same(&numbers(&nested, "m", 0), &numbers(&flat, "m", 0)));
}

#[test]
fn solids_stay_solids_in_a_group() {
    let cube = r##"{"id": "m", "type": "cube", "props": {"view": "v", "group": "g", "edges": "#ffffff", "edgeWidth": 0.04}}"##;
    let line = r#"{"id": "l", "type": "line3d", "props": {"view": "v", "from": [-3, 0, 0], "to": [3, 0, 0]}}"#;
    let faces = |s: &Session| {
        s.display_list(0, W, H)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node == "m"))
            .count()
    };
    let edges = |s: &Session| {
        s.display_list(0, W, H)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Stroke { node, width, .. } if node == "m" && *width > 2.0))
            .count()
    };
    for group in [
        // Sheared, mirrored, mirrored and turned, stretched unevenly.
        r#""matrix": [1, 0.6, 0, 0, 1, 0.4, 0, 0, 1]"#,
        r#""matrix": [-1, 0, 0, 0, 1, 0, 0, 0, 1]"#,
        r#""matrix": [1, 0, 0, 0, 1, 0, 0, 0, -1], "rotate": [20, 30, 40]"#,
        r#""matrix": [2, 0, 0, 0, 0.5, 0, 0, 0, 1], "pos": [0.2, 0, 0]"#,
    ] {
        let s = ok(
            &format!(
                r#"{VIEW}, {{"id": "g", "type": "group3d", "props": {{"view": "v", {group}}}}}, {cube}, {line}"#
            ),
            "",
        );
        // Opaque: only the three faces towards the camera, with their nine
        // edges; the line through it loses what is inside.
        assert_eq!(faces(&s), 3, "{group}");
        assert_eq!(edges(&s), 9, "{group}");
        let pieces = drawn(&s, "l", 0).len();
        assert!(
            pieces < 12 && pieces > 0,
            "{group}: {pieces} pieces of the line"
        );
    }
    // A sphere stays a ball only while the group keeps it round: scaled
    // evenly it draws as the larger sphere would.
    let (a, b) = grouped_and_alone(
        r#""scale": 1.5"#,
        r#"{"id": "m", "type": "sphere", "props": {"view": "v", "group": "g", "resolution": 16}}"#,
        r#"{"id": "m", "type": "sphere", "props": {"view": "v", "radius": 1.5, "resolution": 16}}"#,
    );
    assert!(same(&a, &b));
}

#[test]
fn opacity_and_clips_on_the_group_reach_its_members() {
    let nodes = format!(
        r##"{VIEW},
           {{"id": "g", "type": "group3d", "props": {{"view": "v", "opacity": 0.5}}}},
           {{"id": "a", "type": "cube", "props": {{"view": "v", "group": "g", "pos": [0, -1.5, 0]}}}},
           {{"id": "b", "type": "sphere", "props": {{"view": "v", "group": "g", "pos": [0, 1.5, 0], "resolution": 12}}}}"##
    );
    let s = ok(
        &nodes,
        r##"{"id": "in", "frames": 20, "clips": [{"id": "c", "type": "create", "node": "g", "lag": 1, "ease": "linear"}]},
           {"id": "look", "frames": 20, "clips": [{"id": "i", "type": "indicate", "node": "g", "color": "#ff0000"}]}"##,
    );
    // Half see-through, so all six faces of the cube show.
    let fills = |frame: u32, id: &str| {
        s.display_list(frame, W, H)
            .unwrap()
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Fill { node, paint, .. } if node == id => Some(paint.rgba),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let cube = fills(19, "a");
    assert_eq!(cube.len(), 6);
    assert!(cube.iter().all(|c| (c[3] - 0.5).abs() < 1e-6));
    // With a lag of 1 the members come one after the other.
    assert!(!fills(5, "a").is_empty() && fills(5, "b").is_empty());
    assert!(!fills(15, "b").is_empty());
    // An indicate on the group pulses each member: redder in the middle.
    let red = |frame: u32| {
        fills(frame, "a")
            .iter()
            .map(|c| c[0])
            .fold(0.0f32, f32::max)
    };
    assert!(red(30) > red(19) + 0.1, "{} against {}", red(30), red(19));
}

#[test]
fn a_matrix_tweens_and_two_groups_morph_member_by_member() {
    let s = ok(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}},
               {{"id": "m", "type": "cube", "props": {{"view": "v", "group": "g"}}}},
               {{"id": "h", "type": "group3d", "props": {{"view": "v", "pos": [0, 2, 0]}}}},
               {{"id": "n", "type": "sphere", "props": {{"view": "v", "group": "h", "resolution": 12}}}}"#
        ),
        r#"{"id": "shear", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "g.matrix", "to": [1, 0, 1, 0, 1, 0, 0, 0, 1], "ease": "linear"}]},
           {"id": "turn", "frames": 10, "clips": [{"id": "k", "type": "morph", "from": "g", "to": "h", "ease": "linear"}]}"#,
    );
    assert_ne!(numbers(&s, "m", 0), numbers(&s, "m", 5));
    assert_ne!(numbers(&s, "m", 5), numbers(&s, "m", 9));
    // Half way through the morph the cube is on its way to the sphere:
    // one body, drawn under the cube's id, neither end shown on its own.
    let mid = s.display_list(15, W, H).unwrap();
    let count = |id: &str| {
        mid.items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node == id))
            .count()
    };
    assert!(count("m") > 6, "{} faces", count("m"));
    assert_eq!(count("n"), 0);
}

#[test]
fn what_follows_a_member_follows_it_through_the_group() {
    let nodes = |group: &str| {
        format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", {group}}}}},
               {{"id": "p", "type": "point3d", "props": {{"view": "v", "group": "g", "pos": [1, 0, 0]}}}},
               {{"id": "l", "type": "line3d", "props": {{"view": "v", "group": "g", "from": [0, 0, 0], "to": [0, 0, 1]}}}},
               {{"id": "on_p", "type": "text", "props": {{"src": "p", "attach": "p", "offset": [0, 0.4]}}}},
               {{"id": "on_l", "type": "text", "props": {{"src": "l", "attach": "l"}}}}"#
        )
    };
    let s = ok(&nodes(r#""rotate": [0, 0, 90], "pos": [0, 0, 1]"#), "");
    // The same things placed by hand.
    let by_hand = ok(
        &format!(
            r#"{VIEW},
               {{"id": "p", "type": "point3d", "props": {{"view": "v", "pos": [0, 1, 1]}}}},
               {{"id": "l", "type": "line3d", "props": {{"view": "v", "from": [0, 0, 1], "to": [0, 0, 2]}}}},
               {{"id": "on_p", "type": "text", "props": {{"src": "p", "attach": "p", "offset": [0, 0.4]}}}},
               {{"id": "on_l", "type": "text", "props": {{"src": "l", "attach": "l"}}}}"#
        ),
        "",
    );
    for id in ["p", "on_p", "on_l"] {
        assert!(same(&numbers(&s, id, 0), &numbers(&by_hand, id, 0)), "{id}");
    }
    // Handles sit where the members are drawn.
    assert!(close(
        handle(&s, "p", "pos"),
        handle(&by_hand, "p", "pos"),
        1e-6
    ));
    assert!(close(
        handle(&s, "l", "to"),
        handle(&by_hand, "l", "to"),
        1e-6
    ));
}

#[test]
fn a_member_is_dragged_in_its_groups_own_coordinates() {
    for group in [
        r#""pos": [0.5, -1, 0.3]"#,
        r#""rotate": [20, -35, 70], "scale": 1.4"#,
        r#""matrix": [1, 0.5, 0, 0, 1, 0.3, 0.2, 0, 1], "rotate": [0, 0, 45], "pos": [0, 1, 0]"#,
        r#""matrix": [-1, 0, 0, 0, 1, 0, 0, 0, 1]"#,
    ] {
        for view in [
            r#"{"id": "v", "type": "view3d", "props": {"yaw": 40, "pitch": 20}}"#,
            r#"{"id": "v", "type": "view3d", "props": {"yaw": -60, "pitch": 35, "distance": 9, "roll": 15}}"#,
        ] {
            let build = || {
                ok(
                    &format!(
                        r#"{view},
                           {{"id": "g", "type": "group3d", "props": {{"view": "v", {group}}}}},
                           {{"id": "pt", "type": "point3d", "props": {{"view": "v", "group": "g", "pos": [0.5, -0.3, 0.7]}}}}"#
                    ),
                    r#"{"id": "b", "frames": 10, "clips": []}"#,
                )
            };
            let base = build();
            let start = handle(&base, "pt", "pos");
            let target = [start[0] + 41.0, start[1] - 17.0];
            // Free: it lands under the pointer.
            let mut s = build();
            let tx = s.drag_tx("pt", "pos", 0, W, H, target).unwrap();
            s.apply(&tx).unwrap();
            assert!(
                close(handle(&s, "pt", "pos"), target, 1e-6),
                "{group} in {view}"
            );
            // Locked to the group's own x axis: only x changes.
            let mut s = build();
            let how = Drag3 {
                lock: Lock::Axis(0),
                snap: 0.0,
                from: None,
            };
            let tx = s.drag3_tx("pt", "pos", 0, W, H, target, &how).unwrap();
            s.apply(&tx).unwrap();
            let p = point(&s, "pt", "pos");
            assert!(
                p[0] != 0.5 && p[1] == -0.3 && p[2] == 0.7,
                "{group} in {view}: {p:?}"
            );
            // Locked to the group's own xy plane: z stays.
            let mut s = build();
            let how = Drag3 {
                lock: Lock::Plane(2),
                snap: 0.0,
                from: None,
            };
            let tx = s.drag3_tx("pt", "pos", 0, W, H, target, &how).unwrap();
            s.apply(&tx).unwrap();
            assert_eq!(point(&s, "pt", "pos")[2], 0.7, "{group} in {view}");
            assert!(
                close(handle(&s, "pt", "pos"), target, 1e-6),
                "{group} in {view}"
            );
        }
    }
    // The group's own handle moves the whole group.
    let mut s = ok(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", "pos": [0, 0, 0]}}}},
               {{"id": "pt", "type": "point3d", "props": {{"view": "v", "group": "g", "pos": [1, 0, 0]}}}}"#
        ),
        r#"{"id": "b", "frames": 10, "clips": []}"#,
    );
    let (g0, p0) = (handle(&s, "g", "pos"), handle(&s, "pt", "pos"));
    let tx = s
        .drag_tx("g", "pos", 0, W, H, [g0[0] + 50.0, g0[1] + 30.0])
        .unwrap();
    s.apply(&tx).unwrap();
    assert!(close(
        handle(&s, "pt", "pos"),
        [p0[0] + 50.0, p0[1] + 30.0],
        1e-6
    ));
    assert_eq!(point(&s, "pt", "pos"), [1.0, 0.0, 0.0]);
    // A group that flattens space cannot place a drag.
    let s = ok(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", "matrix": [1, 0, 0, 0, 1, 0, 0, 0, 0]}}}},
               {{"id": "pt", "type": "point3d", "props": {{"view": "v", "group": "g", "pos": [1, 0, 0]}}}}"#
        ),
        r#"{"id": "b", "frames": 10, "clips": []}"#,
    );
    let err = s.drag_tx("pt", "pos", 0, W, H, [600.0, 300.0]).unwrap_err();
    assert_eq!(err.code, "not-draggable");
    assert!(err.message.contains("flattens"), "{}", err.message);
}

#[test]
fn moving_several_members_moves_them_by_one_step_in_the_view() {
    // One point in a turned and stretched group, one outside it.
    let mut s = ok(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", "rotate": [0, 30, 60], "matrix": [2, 0, 0, 0, 1, 0, 0, 0, 1]}}}},
               {{"id": "a", "type": "point3d", "props": {{"view": "v", "group": "g", "pos": [0.5, 0, 0]}}}},
               {{"id": "b", "type": "point3d", "props": {{"view": "v", "pos": [0, 1, 0.5]}}}}"#
        ),
        r#"{"id": "beat", "frames": 10, "clips": []}"#,
    );
    let (a0, b0) = (handle(&s, "a", "pos"), handle(&s, "b", "pos"));
    let tx = s
        .move_by3_tx(&["a", "b"], 0, W, H, [35.0, -20.0], Lock::View)
        .unwrap();
    s.apply(&tx).unwrap();
    let (a1, b1) = (handle(&s, "a", "pos"), handle(&s, "b", "pos"));
    assert!(close(a1, [a0[0] + 35.0, a0[1] - 20.0], 1e-6), "{a1:?}");
    assert!(close(b1, [b0[0] + 35.0, b0[1] - 20.0], 1e-6), "{b1:?}");
    // Moving the group carries its member, which keeps its own position.
    let tx = s
        .move_by3_tx(&["g", "a"], 0, W, H, [10.0, 10.0], Lock::View)
        .unwrap();
    let before = point(&s, "a", "pos");
    s.apply(&tx).unwrap();
    assert_eq!(point(&s, "a", "pos"), before);
    assert!(close(
        handle(&s, "a", "pos"),
        [a1[0] + 10.0, a1[1] + 10.0],
        1e-6
    ));
}

#[test]
fn grouping_members_of_a_view_makes_a_group3d_and_moves_nothing() {
    let mut s = ok(
        &format!(
            r#"{VIEW},
               {{"id": "w", "type": "view3d", "props": {{"pos": [4, 0]}}}},
               {{"id": "a", "type": "cube", "props": {{"view": "v", "pos": [0, -1, 0]}}}},
               {{"id": "b", "type": "sphere", "props": {{"view": "v", "pos": [0, 1, 0], "resolution": 12}}}},
               {{"id": "c", "type": "cube", "props": {{"view": "w"}}}},
               {{"id": "d", "type": "circle", "props": {{"pos": [-4, 0]}}}}"#
        ),
        "",
    );
    let before = (drawn(&s, "a", 0), drawn(&s, "b", 0));
    let tx = s.group_tx(&["a", "b"]).unwrap();
    s.apply(&tx).unwrap();
    let doc = s.document();
    let group = match &doc.node("a").unwrap().props["group"] {
        Prop::Const(Value::Text(g)) => g.clone(),
        other => panic!("{other:?}"),
    };
    let g = doc.node(&group).unwrap();
    assert_eq!(g.ty, "group3d");
    assert_eq!(g.props["view"], Prop::Const(Value::Text("v".into())));
    assert_eq!((drawn(&s, "a", 0), drawn(&s, "b", 0)), before);
    // Members of two views, or a member and a 2D node, cannot share one.
    for ids in [["a", "c"], ["a", "d"]] {
        let err = s.group_tx(&ids).unwrap_err();
        assert_eq!(err.code, "invalid", "{ids:?}");
    }
    // 2D nodes still go into a plain group.
    let tx = s.group_tx(&["d"]).unwrap();
    s.apply(&tx).unwrap();
    let Prop::Const(Value::Text(plain)) = &s.document().node("d").unwrap().props["group"] else {
        panic!("not grouped");
    };
    assert_eq!(s.document().node(plain).unwrap().ty, "group");
}

#[test]
fn groups_are_checked() {
    let refused = |nodes: &str, code: &str| {
        let err = scene(nodes, "")
            .err()
            .unwrap_or_else(|| panic!("accepted: {nodes}"));
        assert_eq!(err.code, code, "{}", err.message);
        err.message
    };
    // A member of one view in a group of another.
    let message = refused(
        &format!(
            r#"{VIEW},
               {{"id": "w", "type": "view3d", "props": {{}}}},
               {{"id": "g", "type": "group3d", "props": {{"view": "w"}}}},
               {{"id": "m", "type": "cube", "props": {{"view": "v", "group": "g"}}}}"#
        ),
        "invalid",
    );
    assert!(
        message.contains("view `v`") && message.contains("view `w`"),
        "{message}"
    );
    // A member of a view cannot join a 2D group, nor a 2D node a group3d.
    refused(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group", "props": {{}}}},
               {{"id": "m", "type": "cube", "props": {{"view": "v", "group": "g"}}}}"#
        ),
        "type-mismatch",
    );
    // Groups may not hold each other in a ring.
    refused(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", "group": "h"}}}},
               {{"id": "h", "type": "group3d", "props": {{"view": "v", "group": "g"}}}}"#
        ),
        "cycle",
    );
    // Its create takes no style, as its members' do not; nothing goes
    // around it.
    let err = scene(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}},
               {{"id": "m", "type": "cube", "props": {{"view": "v", "group": "g"}}}}"#
        ),
        r#"{"id": "b", "frames": 10, "clips": [{"id": "c", "type": "create", "node": "g", "style": "fade"}]}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "invalid");
}
