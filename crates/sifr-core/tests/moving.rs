//! Moving nodes by their bodies, snapping, grouping, removing several nodes
//! and retiming clips: the editing logic behind the editor's gestures.

use sifr_core::{Prop, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn session(nodes: &str, beats: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 60, "params": [], "nodes": [{nodes}], "beats": [{beats}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn vec_prop(s: &Session, node: &str, prop: &str) -> Vec<f64> {
    match &s.document().node(node).unwrap().props[prop] {
        Prop::Const(Value::Vector(v)) => v.clone(),
        other => panic!("{other:?}"),
    }
}

fn near(a: &[f64], b: &[f64]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn a_body_move_moves_every_handle_once() {
    let mut s = session(
        r#"
        {"id": "l", "type": "line", "props": {"from": [-1, 0], "to": [1, 0]}},
        {"id": "g", "type": "group", "props": {"pos": [0, 2]}},
        {"id": "m", "type": "circle", "props": {"pos": [1, 0], "group": "g"}},
        {"id": "c", "type": "circle", "props": {"pos": [-3, -2]}},
        {"id": "lbl", "type": "text", "props": {"src": "c", "attach": "c"}}"#,
        "",
    );
    // A line moves both ends: 80 px is one unit.
    let tx = s.move_by_tx(&["l"], 0, W, H, [80.0, -160.0]).unwrap();
    s.apply(&tx).unwrap();
    assert!(near(&vec_prop(&s, "l", "from"), &[0.0, 2.0]));
    assert!(near(&vec_prop(&s, "l", "to"), &[2.0, 2.0]));

    // A group with one of its members selected too: only the group moves.
    let handles = s.movable_handles(&["g", "m"], 0, W, H).unwrap();
    assert_eq!(handles.len(), 1);
    assert_eq!(handles[0].node, "g");
    // A node with a label attached: the label rides along.
    let handles = s.movable_handles(&["c", "lbl"], 0, W, H).unwrap();
    assert!(handles.iter().all(|h| h.node == "c"));
    let tx = s
        .move_by_tx(&["g", "m", "c", "lbl"], 0, W, H, [160.0, 0.0])
        .unwrap();
    s.apply(&tx).unwrap();
    assert!(near(&vec_prop(&s, "g", "pos"), &[2.0, 2.0]));
    assert!(near(&vec_prop(&s, "m", "pos"), &[1.0, 0.0]));
    assert!(near(&vec_prop(&s, "c", "pos"), &[-1.0, -2.0]));

    // One undo step for the whole move.
    assert!(s.undo().unwrap());
    assert!(near(&vec_prop(&s, "g", "pos"), &[0.0, 2.0]));
    assert!(near(&vec_prop(&s, "c", "pos"), &[-3.0, -2.0]));

    // Nothing to move.
    let err = s.drag_many_tx(&[], 0, W, H).unwrap_err();
    assert_eq!(err.code, "not-draggable");
}

#[test]
fn points_snap_to_handles_then_to_the_grid() {
    let s = session(
        r#"{"id": "c", "type": "circle", "props": {"pos": [1, 1]}}"#,
        "",
    );
    // Near the circle's handle at (720, 280).
    assert_eq!(
        s.snap(0, W, H, [724.0, 276.0], &[], 8.0).unwrap(),
        [720.0, 280.0]
    );
    // Unless the circle is the thing being moved: then the quarter grid
    // (20 px) snaps each axis on its own.
    assert_eq!(
        s.snap(0, W, H, [724.0, 276.0], &["c"], 8.0).unwrap(),
        [720.0, 280.0]
    );
    assert_eq!(
        s.snap(0, W, H, [731.0, 289.0], &["c"], 8.0).unwrap(),
        [731.0, 289.0]
    );
    assert_eq!(
        s.snap(0, W, H, [737.0, 289.0], &["c"], 8.0).unwrap(),
        [740.0, 289.0]
    );
}

#[test]
fn grouping_keeps_everything_in_place() {
    let mut s = session(
        r#"
        {"id": "outer", "type": "group", "props": {"pos": [1, 0], "rotate": 30}},
        {"id": "a", "type": "circle", "props": {"pos": [1, 1], "group": "outer"}},
        {"id": "b", "type": "rect", "props": {"pos": [-1, 0], "group": "outer"}},
        {"id": "c", "type": "dot", "props": {}}"#,
        "",
    );
    let before = s.display_list(0, W, H).unwrap();
    let tx = s.group_tx(&["a", "b"]).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(s.display_list(0, W, H).unwrap(), before);
    // The new group sits inside the members' shared group.
    let group = s
        .document()
        .nodes
        .iter()
        .find(|n| n.ty == "group" && n.id != "outer")
        .unwrap();
    assert_eq!(
        group.props.get("group"),
        Some(&Prop::Const(Value::Text("outer".into())))
    );
    // Mixed parents: the new group is top-level.
    let tx = s.group_tx(&["a", "c"]).unwrap();
    let sifr_core::Op::AddNode { node, .. } = &tx.ops[0] else {
        panic!()
    };
    assert!(!node.props.contains_key("group"));
}

#[test]
fn several_nodes_go_in_one_step() {
    let mut s = session(
        r#"
        {"id": "g", "type": "group", "props": {}},
        {"id": "a", "type": "dot", "props": {"group": "g"}},
        {"id": "b", "type": "dot", "props": {"group": "g"}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "k", "type": "create", "node": "a"}]}"#,
    );
    let tx = s.remove_nodes_tx(&["g", "a"]).unwrap();
    s.apply(&tx).unwrap();
    let ids: Vec<&str> = s.document().nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["b"]);
    assert!(s.document().beats[0].clips.is_empty());
    assert!(s.undo().unwrap());
    assert_eq!(s.document().nodes.len(), 3);
}

#[test]
fn clips_move_and_resize_inside_their_beat() {
    let mut s = session(
        r#"{"id": "d", "type": "dot", "props": {}}"#,
        r#"{"id": "b1", "frames": 60, "clips": [
               {"id": "k", "type": "create", "node": "d"},
               {"id": "t", "type": "tween", "target": "d.radius", "to": 0.2, "offset": 10, "frames": 20}]}"#,
    );
    let clip = |s: &Session, id: &str| {
        s.document().beats[0]
            .clips
            .iter()
            .find(|c| c.id == id)
            .map(|c| (c.offset, c.frames))
            .unwrap()
    };
    // Moving keeps the length; it stops at the end of the beat.
    let tx = s.retime_clip_tx("t", 50, None).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(clip(&s, "t"), (40, Some(20)));
    // Resizing; at least one frame.
    let tx = s.retime_clip_tx("t", 40, Some(-5)).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(clip(&s, "t"), (40, Some(1)));
    // A clip that runs to the end of its beat keeps following it when it
    // still ends there.
    let tx = s.retime_clip_tx("k", 0, None).unwrap();
    s.apply(&tx).unwrap_or_default();
    assert_eq!(clip(&s, "k"), (0, None));
    let tx = s.retime_clip_tx("k", 15, None).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(clip(&s, "k"), (0, None));
    let tx = s.retime_clip_tx("k", 15, Some(20)).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(clip(&s, "k"), (15, Some(20)));
}
