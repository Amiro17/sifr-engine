//! Editing at a frame, drag solving, hit testing, adding and removing
//! nodes, on the running example.

use sifr_core::draw::{AxesMap, View};
use sifr_core::edit::EditTarget;
use sifr_core::{Op, PropPath, Session, Value};

const EXAMPLE: &str = include_str!("../../../examples/parabola.json");
const W: u32 = 1280;
const H: u32 = 720;

fn session() -> Session {
    Session::from_json(EXAMPLE).expect("example loads")
}

fn num(s: &Session, path: &str, frame: u32) -> f64 {
    let path: PropPath = path.parse().unwrap();
    s.compiled()
        .unwrap()
        .value_at(&path, frame)
        .unwrap()
        .as_number()
        .unwrap()
}

/// Pixel position of axes point `p` at `frame`.
fn axes_px(s: &Session, frame: u32, p: [f64; 2]) -> [f64; 2] {
    let scene = s.evaluate(frame).unwrap();
    let view = View::of(&scene, W, H);
    let axes = AxesMap::of(scene.node("axes").unwrap()).unwrap();
    view.to_px(axes.to_scene(p))
}

#[test]
fn edit_targets_at_the_tween_boundaries() {
    let s = session();
    let t = |f| s.edit_target("a", f).unwrap();
    assert_eq!(t(0), EditTarget::Base);
    // The tween's first frame still shows the incoming value.
    assert_eq!(t(60), EditTarget::Base);
    let animating = EditTarget::Animating {
        clip: "c2".into(),
        before: 60,
        after: Some(180),
    };
    assert_eq!(t(61), animating);
    assert_eq!(t(179), animating);
    assert_eq!(t(180), EditTarget::TweenEnd { clip: "c2".into() });
    assert_eq!(t(269), EditTarget::TweenEnd { clip: "c2".into() });
    assert_eq!(s.edit_target("dot.radius", 130).unwrap(), EditTarget::Base);
}

#[test]
fn set_value_lands_in_the_right_place() {
    let mut s = session();
    // Before the tween: the document value.
    s.set_value("a", 0, Value::Number(0.5)).unwrap();
    assert_eq!(s.document().param("a").unwrap().value, Value::Number(0.5));
    assert_eq!(num(&s, "a", 30), 0.5);
    // After the tween: the tween's end value; the base is untouched.
    s.set_value("a", 200, Value::Number(1.0)).unwrap();
    assert_eq!(num(&s, "a", 200), 1.0);
    assert_eq!(s.document().param("a").unwrap().value, Value::Number(0.5));
    // Mid-tween: refused, naming the frames where it can be edited.
    let err = s.set_value("a", 130, Value::Number(0.0)).unwrap_err();
    assert_eq!(err.code, "animating");
    let hint = err.hint.unwrap();
    assert!(
        hint.contains("60") && hint.contains("180") && hint.contains("c2"),
        "{hint}"
    );
    // Two undo steps back to the original.
    assert!(s.undo().unwrap() && s.undo().unwrap());
    assert_eq!(s.document(), session().document());
    // A defaulted node prop is set on the node.
    s.set_value("eq1.color", 0, Value::from("#ff0000")).unwrap();
    assert_eq!(
        s.evaluate(0).unwrap().node("eq1").unwrap().prop("color"),
        Some(&Value::from("#ff0000"))
    );
    // Expressions are not overwritten by value edits.
    assert_eq!(
        s.set_value("dot.pos", 0, Value::from([0.0, 0.0]))
            .unwrap_err()
            .code,
        "is-expression"
    );
}

#[test]
fn a_tween_running_to_the_end_is_edited_through_its_clip() {
    let mut s = session();
    s.apply_json(r#"{"op": "addClip", "beat": "b3", "clip": {"id": "grow", "type": "tween", "target": "dot.radius", "to": 0.3}}"#)
        .unwrap();
    // The clip ends at frame 270, which is never shown: no `after` frame.
    assert_eq!(
        s.edit_target("dot.radius", 269).unwrap(),
        EditTarget::Animating {
            clip: "grow".into(),
            before: 180,
            after: None
        }
    );
    let err = s
        .set_value("dot.radius", 269, Value::Number(0.2))
        .unwrap_err();
    assert!(err.hint.unwrap().contains("`to`"));
}

#[test]
fn dragging_a_constant_position() {
    let mut s = session();
    // eq1 is in scene units: pixel (960, 200) is scene (4, 2) at 80 px/unit.
    let tx = s.drag_tx("eq1", "pos", 0, W, H, [960.0, 200.0]).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(
        s.evaluate(0).unwrap().node("eq1").unwrap().prop("pos"),
        Some(&Value::from([4.0, 2.0]))
    );
    // Axes move in scene units too.
    let tx = s.drag_tx("axes", "pos", 0, W, H, [640.0, 360.0]).unwrap();
    assert!(matches!(&tx.ops[0], Op::SetProp { prop, .. } if prop == "pos"));
    // Plots have no handle.
    assert_eq!(
        s.drag_tx("parabola", "pos", 0, W, H, [0.0, 0.0])
            .unwrap_err()
            .code,
        "no-handle"
    );
}

#[test]
fn dragging_the_dot_solves_for_a() {
    let mut s = session();
    // At frame 0, a = -2 is the base value. Drag the dot to axes point (1, 1).
    let target = axes_px(&s, 0, [1.0, 1.0]);
    let tx = s.drag_tx("dot", "pos", 0, W, H, target).unwrap();
    assert!(matches!(&tx.ops[0], Op::SetParam { id, .. } if id == "a"));
    s.apply(&tx).unwrap();
    assert!(
        (num(&s, "a", 0) - 1.0).abs() < 1e-6,
        "a = {}",
        num(&s, "a", 0)
    );

    // Mid-tween the drag is refused; after the tween it edits c2's `to`.
    let err = s.drag_tx("dot", "pos", 130, W, H, target).unwrap_err();
    assert_eq!(err.code, "animating");
    let tx = s
        .drag_tx("dot", "pos", 200, W, H, axes_px(&s, 200, [1.5, 2.25]))
        .unwrap();
    assert!(matches!(&tx.ops[0], Op::SetClip { clip } if clip.id == "c2"));
    s.apply(&tx).unwrap();
    assert!((num(&s, "a", 200) - 1.5).abs() < 1e-6);
}

#[test]
fn one_drag_gesture_crosses_the_vertex() {
    // A gesture is a series of drags, each solved from the previous result.
    // Sweeping x from -2 to 2 along the parabola must end at a = 2. (Solving
    // the last point from a = -2 would settle in the local minimum near
    // a = -1.7 instead.)
    let mut s = session();
    for i in 0..=40 {
        let x = -2.0 + 4.0 * f64::from(i) / 40.0;
        let tx = s
            .drag_tx("dot", "pos", 0, W, H, axes_px(&s, 0, [x, x * x]))
            .unwrap();
        s.apply(&tx).unwrap();
    }
    assert!(
        (num(&s, "a", 0) - 2.0).abs() < 1e-6,
        "a = {}",
        num(&s, "a", 0)
    );

    let fresh = session();
    let jump = fresh
        .drag_tx("dot", "pos", 0, W, H, axes_px(&fresh, 0, [2.0, 4.0]))
        .unwrap();
    let Op::SetParam { value, .. } = &jump.ops[0] else {
        panic!()
    };
    assert!(
        (value.as_number().unwrap() + 1.707).abs() < 0.01,
        "{value:?}"
    );
}

#[test]
fn dragging_needs_exactly_one_param() {
    let mut s = session();
    s.apply_json(
        r#"[{"op": "addParam", "param": {"id": "b", "value": 1}},
            {"op": "setProp", "node": "dot", "prop": "pos", "value": {"expr": "[a, b]"}}]"#,
    )
    .unwrap();
    let err = s.drag_tx("dot", "pos", 0, W, H, [0.0, 0.0]).unwrap_err();
    assert_eq!(err.code, "not-draggable");
    assert!(err.message.contains("a, b"));
    // Params reached through another node's expression count too.
    s.apply_json(r#"[{"op": "setProp", "node": "dot", "prop": "pos", "value": {"expr": "eq1.pos * a"}},
                     {"op": "setProp", "node": "eq1", "prop": "pos", "value": {"expr": "[b, 1]"}}]"#)
        .unwrap();
    assert!(
        s.drag_tx("dot", "pos", 0, W, H, [0.0, 0.0])
            .unwrap_err()
            .message
            .contains("a, b")
    );
}

#[test]
fn picking_and_bounds() {
    let s = session();
    let pick = |frame, p| {
        s.pick(frame, W, H, p, 4.0)
            .unwrap()
            .map(|id| id.to_string())
    };
    assert_eq!(
        pick(
            130,
            axes_px(&s, 130, [107.0 / 216.0, (107.0f64 / 216.0).powi(2)])
        )
        .as_deref(),
        Some("dot")
    );
    // On the curve, away from the dot.
    assert_eq!(
        pick(60, axes_px(&s, 60, [-1.0, 1.0])).as_deref(),
        Some("parabola")
    );
    // Inside the bowl but away from every line: nothing.
    assert_eq!(pick(60, axes_px(&s, 60, [1.5, 6.0])), None);
    // Text, by its approximate box: eq1 is centred at scene (4.5, 2).
    assert_eq!(pick(0, [1000.0, 200.0]).as_deref(), Some("eq1"));
    // eq2 is hidden at frame 0, so its text is not there to pick.
    assert_eq!(pick(0, [1000.0, 200.0]).as_deref(), Some("eq1"));
    // Background is never picked.
    assert_eq!(pick(0, [5.0, 5.0]), None);

    let bounds = s.bounds(0, W, H).unwrap();
    let eq1 = bounds.iter().find(|b| b.node == "eq1").unwrap().rect;
    assert!(eq1.x < 1000.0 && eq1.x + eq1.w > 1000.0 && eq1.y < 200.0 && eq1.y + eq1.h > 200.0);
    assert!(bounds.iter().all(|b| b.node != "eq2"));
}

#[test]
fn handles_of_visible_nodes() {
    let s = session();
    let handles = s.handles(130, W, H).unwrap();
    let names: Vec<String> = handles
        .iter()
        .map(|h| format!("{}.{}", h.node, h.prop))
        .collect();
    assert_eq!(names, ["axes.pos", "dot.pos", "eq1.pos"]);
    let dot = &handles[1];
    assert!(dot.expression);
    let a = 107.0 / 216.0;
    let expected = axes_px(&s, 130, [a, a * a]);
    assert!((dot.pos[0] - expected[0]).abs() < 1e-9 && (dot.pos[1] - expected[1]).abs() < 1e-9);
    assert_eq!(handles[2].pos, [1000.0, 200.0]);
}

#[test]
fn adding_nodes() {
    let mut s = session();
    let tx = s.add_node_tx("dot", Some([1.0, 2.0])).unwrap();
    s.apply(&tx).unwrap();
    let dot = s.document().node("dot1").unwrap();
    assert_eq!(dot.props["pos"], sifr_core::Prop::from([1.0, 2.0]));

    // A plot goes on the scene's axes, with its starter's function.
    let tx = s.add_node_tx("plot", None).unwrap();
    s.apply(&tx).unwrap();
    let plot = s.document().node("plot1").unwrap();
    assert_eq!(plot.props["axes"], sifr_core::Prop::from("axes"));
    assert_eq!(plot.props["fn"], sifr_core::Prop::expr("sin(2*x)"));

    // With no axes in the scene, it brings its own.
    let mut empty = Session::from_json(r#"{"schema": 1, "fps": 30}"#).unwrap();
    let tx = empty.add_node_tx("plot", None).unwrap();
    empty.apply(&tx).unwrap();
    assert_eq!(
        empty.document().node("plot1").unwrap().props["axes"],
        sifr_core::Prop::from("axes1")
    );
    assert_eq!(
        empty.add_node_tx("teapot", None).unwrap_err().code,
        "unknown-node-type"
    );
}

#[test]
fn removing_nodes_takes_their_clips_along() {
    let mut s = session();
    let tx = s.remove_node_tx("eq2").unwrap();
    assert_eq!(tx.ops.len(), 2); // the morph c3, then the node
    s.apply(&tx).unwrap();
    assert!(s.document().node("eq2").is_none() && s.document().clip("c3").is_none());
    assert!(s.undo().unwrap());
    assert_eq!(s.document(), session().document());

    // Something still reads the axes, so removing them fails, naming it.
    let tx = s.remove_node_tx("axes").unwrap();
    let err = s.apply(&tx).unwrap_err();
    assert_eq!(err.code, "unknown-node");
}

#[test]
fn edits_never_write_negative_zero() {
    let mut s = session();
    let tx = s
        .set_value_tx("eq1.pos", 0, sifr_core::Value::Vector(vec![-0.0, 1.0]))
        .unwrap();
    s.apply(&tx).unwrap();
    assert!(!s.to_json().contains("-0.0"));
}
