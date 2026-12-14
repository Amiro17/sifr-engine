//! Groups, repeated nodes and staggered clips.

use sifr_core::document::stagger;
use sifr_core::{DisplayItem, DisplayList, Ease, Prop, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(nodes: &str, beats: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 60, "params": [], "nodes": [{nodes}], "beats": [{beats}], "audio": []}}"#
    ))
}

fn ok(nodes: &str, beats: &str) -> Session {
    scene(nodes, beats).unwrap_or_else(|p| panic!("{p:?}"))
}

fn refused(nodes: &str, beats: &str) -> sifr_core::Problem {
    scene(nodes, beats).err().expect("should be refused")
}

/// Every path point of one node's fills and strokes.
fn points_of(list: &DisplayList, id: &str) -> Vec<[f64; 2]> {
    use sifr_core::display::PathCmd;
    let mut out = Vec::new();
    for item in &list.items {
        let (DisplayItem::Fill { node, path, .. } | DisplayItem::Stroke { node, path, .. }) = item
        else {
            continue;
        };
        if node != id {
            continue;
        }
        for cmd in &path.0 {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => out.push(*p),
                PathCmd::QuadTo(c, p) => out.extend([*c, *p]),
                PathCmd::CubicTo(a, b, p) => out.extend([*a, *b, *p]),
                PathCmd::Close => {}
            }
        }
    }
    out
}

fn center(list: &DisplayList, id: &str) -> [f64; 2] {
    let pts = points_of(list, id);
    assert!(!pts.is_empty(), "{id} draws nothing");
    let [x0, y0, x1, y1] = pts.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[a, b, c, d], p| [a.min(p[0]), b.min(p[1]), c.max(p[0]), d.max(p[1])],
    );
    [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
}

/// Scene point to frame px with the default camera.
fn px(p: [f64; 2]) -> [f64; 2] {
    [640.0 + 80.0 * p[0], 360.0 - 80.0 * p[1]]
}

const MEMBERS: &str = r##"
    {"id": "c", "type": "circle", "props": {"pos": [-2, 1], "fill": "#ff000080", "group": "g"}},
    {"id": "m", "type": "math", "props": {"src": "x^2", "pos": [2, -1], "group": "g"}},
    {"id": "d", "type": "dot", "props": {"pos": [0, 0]}}"##;

#[test]
fn a_default_group_changes_nothing() {
    let beats =
        r#"{"id": "b1", "frames": 20, "clips": [{"id": "k", "type": "create", "node": "c"}]}"#;
    let grouped = ok(
        &format!(r#"{{"id": "g", "type": "group", "props": {{}}}}, {MEMBERS}"#),
        beats,
    );
    let plain = ok(&MEMBERS.replace(r#", "group": "g""#, ""), beats);
    for f in [0, 5, 10, 19] {
        assert_eq!(
            grouped.display_list(f, W, H).unwrap(),
            plain.display_list(f, W, H).unwrap(),
            "frame {f}"
        );
    }
}

#[test]
fn repeat_one_draws_exactly_what_no_repeat_draws() {
    let one = ok(
        r#"{"id": "r", "type": "rect", "props": {"pos": {"expr": "[i + 1, n]"}, "repeat": 1}}"#,
        "",
    );
    let none = ok(
        r#"{"id": "r", "type": "rect", "props": {"pos": [1, 1]}}"#,
        "",
    );
    assert_eq!(
        one.display_list(0, W, H).unwrap(),
        none.display_list(0, W, H).unwrap()
    );
}

#[test]
fn a_group_moves_turns_scales_and_fades_its_members() {
    let s = ok(
        r#"
        {"id": "outer", "type": "group", "props": {"pos": [1, 0]}},
        {"id": "g", "type": "group", "props": {"pos": [1, 1], "rotate": 90, "scale": 2, "opacity": 0.5, "group": "outer"}},
        {"id": "d", "type": "dot", "props": {"pos": [1, 0], "group": "g"}}"#,
        "",
    );
    // Local (1, 0) -> scaled 2, turned 90 -> (0, 2) -> + (1, 1) -> + (1, 0).
    let list = s.display_list(0, W, H).unwrap();
    assert!(
        near(center(&list, "d"), px([2.0, 3.0])),
        "{:?}",
        center(&list, "d")
    );
    // Opacity multiplies in: drawn inside a 0.5 layer.
    assert!(list.items.iter().any(
        |i| matches!(i, DisplayItem::PushLayer { node, opacity, .. } if node == "d" && (*opacity - 0.5).abs() < 1e-12)
    ));
    assert_eq!(
        s.evaluate(0)
            .unwrap()
            .node("d")
            .unwrap()
            .parent
            .as_ref()
            .map(|p| p.as_str()),
        Some("g")
    );
}

#[test]
fn dragging_inside_a_turned_scaled_group_lands_under_the_pointer() {
    let mut s = ok(
        r#"
        {"id": "g", "type": "group", "props": {"pos": [1, 1], "rotate": 30, "scale": 1.5}},
        {"id": "r", "type": "rect", "props": {"pos": [0.5, 0], "size": [1, 1], "group": "g"}},
        {"id": "lbl", "type": "text", "props": {"src": "r", "attach": "r", "offset": [0, 1], "group": "g"}}"#,
        "",
    );
    let target = [900.0, 250.0];
    let tx = s.drag_tx("r", "pos", 0, W, H, target).unwrap();
    s.apply(&tx).unwrap();
    let handles = s.handles(0, W, H).unwrap();
    let h = handles.iter().find(|h| h.node == "r").unwrap();
    assert!(near(h.pos, target), "{:?}", h.pos);
    // The group's own handle is at its origin.
    let g = handles.iter().find(|h| h.node == "g").unwrap();
    assert!(near(g.pos, px([1.0, 1.0])));
    // An attached label sits at the anchor plus offset in the scene, even
    // inside a turned group; its handle is there too.
    let anchor = h.pos;
    let l = handles.iter().find(|h| h.node == "lbl").unwrap();
    assert!(
        near(l.pos, [anchor[0], anchor[1] - 80.0]),
        "{:?} vs {anchor:?}",
        l.pos
    );
    let tx = s
        .drag_tx("lbl", "offset", 0, W, H, [anchor[0] + 80.0, anchor[1]])
        .unwrap();
    s.apply(&tx).unwrap();
    let offset = s.document().node("lbl").unwrap().props["offset"].clone();
    let Prop::Const(Value::Vector(v)) = offset else {
        panic!()
    };
    assert!((v[0] - 1.0).abs() < 1e-9 && v[1].abs() < 1e-9, "{v:?}");
}

#[test]
fn repeated_nodes_draw_copies_with_i_and_n() {
    let s = ok(
        r#"
        {"id": "d", "type": "dot", "props": {"pos": {"expr": "[i - (n - 1) / 2, 0]"}, "repeat": 5}},
        {"id": "e", "type": "dot", "props": {"pos": {"expr": "d.pos + [0, 1]"}}}"#,
        "",
    );
    let scene = s.evaluate(0).unwrap();
    let d = scene.node("d").unwrap();
    assert_eq!(d.copies.len(), 4);
    assert_eq!(d.prop("pos"), Some(&Value::Vector(vec![-2.0, 0.0])));
    assert_eq!(
        d.copies[3].prop("pos"),
        Some(&Value::Vector(vec![2.0, 0.0]))
    );
    // Other nodes read copy 0.
    assert_eq!(
        scene.node("e").unwrap().prop("pos"),
        Some(&Value::Vector(vec![-2.0, 1.0]))
    );
    // Five dots drawn, under one id.
    let list = s.display_list(0, W, H).unwrap();
    let fills = list
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node == "d"))
        .count();
    assert_eq!(fills, 5);
}

#[test]
fn copies_count_can_be_animated_and_is_capped() {
    let s = ok(
        r#"{"id": "b", "type": "rect", "props": {"pos": {"expr": "[i, 0]"}, "size": [0.5, 0.5], "repeat": 1}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "b.repeat", "to": 4, "ease": "linear"}]},
           {"id": "b2", "frames": 2, "clips": []}"#,
    );
    assert_eq!(s.evaluate(0).unwrap().node("b").unwrap().copies.len(), 0);
    assert_eq!(s.evaluate(5).unwrap().node("b").unwrap().copies.len(), 2); // 2.5 copies round to 3: the node and two more
    assert_eq!(s.evaluate(11).unwrap().node("b").unwrap().copies.len(), 3);
    let err = refused(
        r#"{"id": "b", "type": "rect", "props": {"repeat": 20000}}"#,
        "",
    );
    assert_eq!(err.code, "invalid");
}

#[test]
fn i_and_n_clash_only_with_a_param_used_in_a_repeated_node() {
    let doc = |param: &str, expr: &str| {
        Session::from_json(&format!(
            r#"{{"schema": 1, "fps": 60, "params": [{{"id": "{param}", "value": 3}}],
                "nodes": [{{"id": "d", "type": "dot", "props": {{"repeat": {{"expr": "{param}"}}, "pos": {{"expr": "{expr}"}}}}}}],
                "beats": [], "audio": []}}"#
        ))
    };
    // A param named n can drive the count when the node does not use n.
    assert!(doc("n", "[i, 0]").is_ok());
    let err = doc("n", "[i, n]").err().expect("clash");
    assert_eq!(err.code, "invalid");
    assert!(err.message.contains("ambiguous"), "{err:?}");
    // Outside a repeated node, i is just an unknown name.
    let err = refused(
        r#"{"id": "d", "type": "dot", "props": {"pos": {"expr": "[i, 0]"}}}"#,
        "",
    );
    assert_eq!(err.code, "unknown-param");
}

#[test]
fn lag_gives_each_part_its_turn() {
    assert_eq!(stagger(0.0, 0, 3, 1.0), 0.0);
    assert!((stagger(1.0 / 3.0, 0, 3, 1.0) - 1.0).abs() < 1e-12);
    assert_eq!(stagger(1.0 / 3.0, 1, 3, 1.0), 0.0);
    assert_eq!(stagger(1.0, 2, 3, 1.0), 1.0);
    assert_eq!(stagger(0.4, 2, 3, 0.0), 0.4);

    let s = ok(
        r#"
        {"id": "g", "type": "group", "props": {}},
        {"id": "a", "type": "circle", "props": {"pos": [-2, 0], "group": "g"}},
        {"id": "b", "type": "circle", "props": {"pos": [0, 0], "group": "g"}},
        {"id": "c", "type": "circle", "props": {"pos": [2, 0], "group": "g"}},
        {"id": "r", "type": "dot", "props": {"pos": {"expr": "[i, 2]"}, "repeat": 3}}"#,
        r#"{"id": "b1", "frames": 30, "clips": [
               {"id": "k1", "type": "create", "node": "g", "lag": 1, "ease": "linear"},
               {"id": "k2", "type": "create", "node": "r", "lag": 0.5, "ease": "linear"},
               {"id": "t", "type": "tween", "target": "r.radius", "to": 0.3, "lag": 1, "ease": "linear"}]},
           {"id": "b2", "frames": 5, "clips": []}"#,
    );
    let created = |f: u32, id: &str| s.evaluate(f).unwrap().node(id).unwrap().created;
    // First frame: the first part starts, the others wait.
    assert_eq!(created(0, "a"), 0.0);
    assert_eq!(created(0, "c"), 0.0);
    // Mid-way: a done, b half, c not started (lag 1: one after another).
    assert_eq!(created(10, "a"), 1.0);
    assert!((created(15, "b") - 0.5).abs() < 1e-12);
    assert_eq!(created(15, "c"), 0.0);
    // Copies of a repeated node take turns too.
    let r = s.evaluate(10).unwrap();
    let r = r.node("r").unwrap();
    let expected = |k| stagger(10.0 / 30.0, k, 3, 0.5);
    assert!((r.created - expected(0)).abs() < 1e-12);
    assert!((r.copies[1].created - expected(2)).abs() < 1e-12);
    // A tween with lag moves each copy's value in turn.
    let radius = |state: &sifr_core::NodeState| state.prop("radius").unwrap().as_number().unwrap();
    assert!(radius(&r.copies[1]) < radius(r));
    // The frame after the clip: everything complete.
    let done = s.evaluate(30).unwrap();
    for id in ["a", "b", "c", "r"] {
        assert_eq!(done.node(id).unwrap().created, 1.0, "{id}");
    }
    assert_eq!(radius(&done.node("r").unwrap().copies[1]), 0.3);
}

#[test]
fn group_morphs_pair_members_and_fade_the_rest() {
    let s = ok(
        r##"
        {"id": "ga", "type": "group", "props": {}},
        {"id": "c", "type": "circle", "props": {"group": "ga"}},
        {"id": "m1", "type": "math", "props": {"src": "a", "pos": [0, -2], "group": "ga"}},
        {"id": "gb", "type": "group", "props": {"pos": [3, 0]}},
        {"id": "r", "type": "rect", "props": {"group": "gb"}},
        {"id": "m2", "type": "math", "props": {"src": "a + b", "pos": [0, -2], "group": "gb"}},
        {"id": "x", "type": "dot", "props": {"pos": [0, 2], "group": "gb"}}"##,
        r#"{"id": "b1", "frames": 10, "clips": []},
           {"id": "b2", "frames": 20, "clips": [{"id": "mo", "type": "morph", "from": "ga", "to": "gb", "ease": "linear"}]},
           {"id": "b3", "frames": 5, "clips": []}"#,
    );
    let mid = s.evaluate(20).unwrap();
    let pairs: Vec<(&str, &str)> = mid
        .morphs
        .iter()
        .map(|m| (m.from.as_str(), m.to.as_str()))
        .collect();
    assert_eq!(pairs, [("c", "r"), ("m1", "m2")]);
    let x = mid.node("x").unwrap();
    assert!(x.visible && (x.alpha - 0.5).abs() < 1e-12);
    // Before: only group a; after: only group b, in place.
    let before = s.display_list(9, W, H).unwrap();
    assert!(points_of(&before, "r").is_empty() && !points_of(&before, "c").is_empty());
    let after = s.display_list(30, W, H).unwrap();
    assert!(points_of(&after, "c").is_empty());
    assert!(near(center(&after, "x"), px([3.0, 2.0])));
    // The first morph frame draws the circle where it was.
    let start = s.display_list(10, W, H).unwrap();
    assert_eq!(points_of(&start, "c"), points_of(&before, "c"));

    let err = refused(
        r#"{"id": "g", "type": "group", "props": {}}, {"id": "c", "type": "circle", "props": {}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "mo", "type": "morph", "from": "g", "to": "c"}]}"#,
    );
    assert_eq!(err.code, "type-mismatch");
}

#[test]
fn a_repeated_shape_morphs_as_a_whole() {
    let s = ok(
        r#"
        {"id": "bars", "type": "rect", "props": {"pos": {"expr": "[i - 1, 0]"}, "size": [0.8, 1], "repeat": 3}},
        {"id": "c", "type": "circle", "props": {"radius": 1.5}}"#,
        r#"{"id": "b1", "frames": 5, "clips": []},
           {"id": "b2", "frames": 10, "clips": [{"id": "mo", "type": "morph", "from": "bars", "to": "c"}]}"#,
    );
    let before = s.display_list(4, W, H).unwrap();
    let start = s.display_list(5, W, H).unwrap();
    let [b, a] = [&before, &start].map(|l| {
        let mut p = points_of(l, "bars");
        p.sort_by(|x, y| x.partial_cmp(y).unwrap());
        p
    });
    assert_eq!(b.len(), a.len());
    for (x, y) in b.iter().zip(&a) {
        assert!(near(*x, *y), "{x:?} {y:?}");
    }
}

#[test]
fn indicating_a_group_emphasises_each_member() {
    let s = ok(
        &format!(r#"{{"id": "g", "type": "group", "props": {{}}}}, {MEMBERS}"#),
        r#"{"id": "b1", "frames": 21, "clips": [{"id": "i", "type": "indicate", "node": "g", "frames": 20}]}"#,
    );
    let scene = s.evaluate(10).unwrap();
    let nodes: Vec<&str> = scene.emphasis.iter().map(|e| e.node.as_str()).collect();
    assert_eq!(nodes, ["c", "m"]);
}

#[test]
fn removing_groups_and_members_keeps_the_document_valid() {
    let mut s = ok(
        r#"
        {"id": "g", "type": "group", "props": {"pos": [1, 0]}},
        {"id": "a", "type": "dot", "props": {"group": "g"}},
        {"id": "l", "type": "text", "props": {"src": "a", "attach": "a"}},
        {"id": "r", "type": "dot", "props": {"pos": {"expr": "[i, 1]"}, "repeat": 3}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [
               {"id": "k", "type": "create", "node": "g", "lag": 0.5},
               {"id": "t", "type": "tween", "target": "r.radius", "to": 0.2, "lag": 0.5}]}"#,
    );
    let tx = s.remove_node_tx("g").unwrap();
    s.apply(&tx).unwrap();
    assert!(!s.document().node("a").unwrap().props.contains_key("group"));
    assert!(s.undo().unwrap());
    let tx = s.remove_node_tx("a").unwrap();
    s.apply(&tx).unwrap();
    assert!(!s.document().node("l").unwrap().props.contains_key("attach"));
    let tx = s.remove_node_tx("r").unwrap();
    s.apply(&tx).unwrap();
    assert!(s.document().beats[0].clips.iter().all(|c| c.id != "t"));
}

#[test]
fn group_membership_is_checked() {
    let err = refused(
        r#"
        {"id": "g1", "type": "group", "props": {"group": "g2"}},
        {"id": "g2", "type": "group", "props": {"group": "g1"}}"#,
        "",
    );
    assert_eq!(err.code, "cycle");
    let err = refused(
        r#"{"id": "c", "type": "circle", "props": {}}, {"id": "d", "type": "dot", "props": {"group": "c"}}"#,
        "",
    );
    assert_eq!(err.code, "type-mismatch");
    let err = refused(
        r#"{"id": "c", "type": "circle", "props": {}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "k", "type": "create", "node": "c", "lag": -1}]}"#,
    );
    assert_eq!(err.code, "invalid");
    let _ = Ease::Linear;
}

#[test]
fn a_crossfading_repeated_node_keeps_its_copies() {
    let s = ok(
        r#"
        {"id": "r", "type": "dot", "props": {"pos": {"expr": "[i, 0]"}, "repeat": 3}},
        {"id": "m", "type": "circle", "props": {}}"#,
        r#"{"id": "b1", "frames": 5, "clips": []},
           {"id": "b2", "frames": 10, "clips": [{"id": "mo", "type": "morph", "from": "r", "to": "m", "match": "crossfade"}]}"#,
    );
    let fills = |f: u32| {
        let list = s.display_list(f, W, H).unwrap();
        list.items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node == "r"))
            .count()
    };
    assert_eq!(fills(4), 3);
    assert_eq!(fills(5), 3);
}

#[test]
fn a_count_cannot_read_its_own_node() {
    let err = refused(
        r#"{"id": "r", "type": "regularPolygon", "props": {"sides": 5, "repeat": {"expr": "r.sides"}}}"#,
        "",
    );
    assert_eq!(err.code, "invalid");
    // Read through another node, it still evaluates.
    let s = ok(
        r#"
        {"id": "r", "type": "regularPolygon", "props": {"sides": 4, "repeat": {"expr": "k.radius"}}},
        {"id": "k", "type": "dot", "props": {"radius": {"expr": "r.sides - 1"}}}"#,
        "",
    );
    assert_eq!(s.evaluate(0).unwrap().node("r").unwrap().copies.len(), 2);
}

#[test]
fn exits_run_create_backwards_then_hide() {
    let s = ok(
        r#"
        {"id": "g", "type": "group", "props": {}},
        {"id": "a", "type": "circle", "props": {"group": "g"}},
        {"id": "b", "type": "circle", "props": {"pos": [3, 0], "group": "g"}},
        {"id": "t", "type": "text", "props": {"src": "bye", "pos": [0, 3]}}"#,
        r#"{"id": "b1", "frames": 10, "clips": []},
           {"id": "b2", "frames": 20, "clips": [
               {"id": "x1", "type": "exit", "node": "g", "lag": 1, "ease": "linear"},
               {"id": "x2", "type": "exit", "node": "t", "ease": "linear"}]},
           {"id": "b3", "frames": 5, "clips": []}"#,
    );
    let node = |f: u32, id: &str| {
        let scene = s.evaluate(f).unwrap();
        let n = scene.node(id).unwrap();
        (n.visible, n.created)
    };
    assert_eq!(node(9, "a"), (true, 1.0));
    // Members leave one after another: a during the first half, b the second.
    assert!((node(15, "a").1 - 0.5).abs() < 1e-12);
    assert!((node(20, "a").1 - 0.0).abs() < 1e-12);
    assert!((node(20, "b").1 - 1.0).abs() < 1e-12);
    assert!((node(20, "t").1 - 0.5).abs() < 1e-12);
    // Gone after the clip.
    assert!(!node(30, "a").0 && !node(30, "b").0 && !node(30, "t").0);

    let err = refused(
        r#"{"id": "c", "type": "circle", "props": {}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "x", "type": "exit", "node": "c"}]},
           {"id": "b2", "frames": 10, "clips": [{"id": "k", "type": "create", "node": "c"}]}"#,
    );
    assert!(err.message.contains("before it is created"), "{err:?}");
}

#[test]
fn a_duplicate_id_says_what_shares_it() {
    let err = refused(
        r#"{"id": "square", "type": "rect", "props": {}}"#,
        r#"{"id": "square", "frames": 10, "clips": []}"#,
    );
    assert_eq!(err.code, "duplicate-id");
    assert!(err.message.contains("a node and a beat"), "{err:?}");
    assert!(err.hint.unwrap().contains("share one set of ids"));
}
