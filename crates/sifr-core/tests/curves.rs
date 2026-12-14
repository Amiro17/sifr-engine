//! Curves: parametric `curve`, `polar` and `implicit` (fn(x, y) = 0).

use sifr_core::display::PathCmd;
use sifr_core::draw::{AxesMap, View};
use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(node: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "ax", "type": "axes", "props": {{"size": [6, 6], "xRange": [-3, 3], "yRange": [-3, 3]}}}},
            {node}
        ], "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

/// Every point of the node's strokes, in axes coordinates.
fn axes_points(s: &Session, node: &str) -> Vec<[f64; 2]> {
    let state = s.evaluate(0).unwrap();
    let view = View::of(&state, W, H);
    let axes = AxesMap::of(state.node("ax").unwrap()).unwrap();
    s.display_list(0, W, H)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { node: n, path, .. } if n.as_str() == node => Some(path),
            _ => None,
        })
        .flat_map(|p| {
            p.0.iter()
                .filter_map(|c| match c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(*p),
                    PathCmd::CubicTo(_, _, p) => Some(*p),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .map(|p| axes.from_scene(view.from_px(p)))
        .collect()
}

#[test]
fn an_implicit_circle_lies_on_the_circle() {
    let s = scene(
        r#"{"id": "c", "type": "implicit", "props": {"axes": "ax", "fn": {"expr": "x^2 + y^2 - 4"}}}"#,
    );
    let pts = axes_points(&s, "c");
    assert!(pts.len() > 50);
    for [x, y] in &pts {
        assert!(((x * x + y * y).sqrt() - 2.0).abs() < 0.02, "({x}, {y})");
    }
    // One closed loop, the same every time.
    assert_eq!(
        s.display_list(0, W, H).unwrap(),
        s.display_list(0, W, H).unwrap()
    );
}

#[test]
fn implicit_curves_handle_crossings_and_gaps() {
    // A lemniscate crosses itself at the origin; ln fails for x <= 0, so
    // only the right half of a circle shows there.
    let lem = scene(
        r#"{"id": "c", "type": "implicit", "props": {"axes": "ax", "fn": {"expr": "(x^2 + y^2)^2 - 4 * (x^2 - y^2)"}}}"#,
    );
    assert!(axes_points(&lem, "c").iter().any(|p| p[0] < -1.9));
    assert!(axes_points(&lem, "c").iter().any(|p| p[0] > 1.9));
    let half = scene(
        r#"{"id": "c", "type": "implicit", "props": {"axes": "ax", "fn": {"expr": "x^2 + y^2 - 4 + 0 * ln(x)"}}}"#,
    );
    assert!(axes_points(&half, "c").iter().all(|p| p[0] > -0.2));
    // No zero anywhere draws nothing.
    let none = scene(
        r#"{"id": "c", "type": "implicit", "props": {"axes": "ax", "fn": {"expr": "x^2 + y^2 + 1"}}}"#,
    );
    assert!(axes_points(&none, "c").is_empty());
}

#[test]
fn curves_and_polar_curves_follow_their_formulas() {
    // A circle of radius 1.5 around pos (1, 0), in scene units.
    let c = scene(
        r#"{"id": "c", "type": "curve", "props": {"pos": [1, 0], "fn": {"expr": "[1.5 * cos(t), 1.5 * sin(t)]"}}}"#,
    );
    let state = c.evaluate(0).unwrap();
    let view = View::of(&state, W, H);
    let scene_pts: Vec<[f64; 2]> = c
        .display_list(0, W, H)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { node, path, .. } if node.as_str() == "c" => Some(path.clone()),
            _ => None,
        })
        .flat_map(|p| p.0)
        .filter_map(|c| match c {
            PathCmd::MoveTo(p) | PathCmd::CubicTo(_, _, p) => Some(view.from_px(p)),
            _ => None,
        })
        .collect();
    assert!(scene_pts.len() > 100);
    for p in &scene_pts {
        assert!(((p[0] - 1.0).hypot(p[1]) - 1.5).abs() < 1e-6, "{p:?}");
    }
    // A cardioid on axes: r(0) = 2 puts its first point at (2, 0).
    let card = scene(
        r#"{"id": "c", "type": "polar", "props": {"axes": "ax", "fn": {"expr": "1 + cos(theta)"}}}"#,
    );
    let first = axes_points(&card, "c")[0];
    assert!(
        (first[0] - 2.0).abs() < 1e-9 && first[1].abs() < 1e-9,
        "{first:?}"
    );
}

#[test]
fn a_curve_breaks_where_its_formula_fails() {
    // sqrt(t - 1) fails for t < 1: only t from 1 to 2 is drawn.
    let s = scene(
        r#"{"id": "c", "type": "curve", "props": {"axes": "ax", "fn": {"expr": "[t, sqrt(t - 1)]"}, "domain": [0, 2]}}"#,
    );
    let pts = axes_points(&s, "c");
    assert!(!pts.is_empty());
    assert!(pts.iter().all(|p| p[0] >= 1.0 - 1e-9), "{:?}", pts[0]);
}

#[test]
fn curves_can_be_called_and_moved() {
    let mut s = scene(
        r#"{"id": "c", "type": "curve", "props": {"axes": "ax", "fn": {"expr": "[cos(t), sin(t)]"}}},
           {"id": "d", "type": "dot", "props": {"axes": "ax", "pos": {"expr": "c.fn(0.5)"}}}"#,
    );
    let pos = s
        .evaluate(0)
        .unwrap()
        .node("d")
        .unwrap()
        .prop("pos")
        .cloned();
    assert_eq!(
        pos,
        Some(sifr_core::Value::Vector(vec![0.5f64.cos(), 0.5f64.sin()]))
    );
    // A curve's pos is a handle.
    let h = s
        .handles(0, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == "c" && h.prop == "pos")
        .unwrap();
    let tx = s
        .drag_tx("c", "pos", 0, W, H, [h.pos[0] + 80.0, h.pos[1]])
        .unwrap();
    s.apply(&tx).unwrap();
    assert!(s.to_json().contains("\"pos\""));
}
