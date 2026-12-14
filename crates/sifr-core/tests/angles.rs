//! Angle marks and the area between two plots.

use sifr_core::display::PathCmd;
use sifr_core::draw::{AxesMap, View};
use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(nodes: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

/// The end points of a node's paths, in scene units.
fn scene_points(s: &Session, node: &str, fills: bool) -> Vec<[f64; 2]> {
    let state = s.evaluate(0).unwrap();
    let view = View::of(&state, W, H);
    s.display_list(0, W, H)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { node: n, path, .. } if !fills && n.as_str() == node => Some(path),
            DisplayItem::Fill { node: n, path, .. } if fills && n.as_str() == node => Some(path),
            _ => None,
        })
        .flat_map(|p| p.0.clone())
        .filter_map(|c| match c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => {
                Some(view.from_px(p))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn an_arc_marks_the_smaller_angle_at_its_radius() {
    // Arms at 0 and 300 degrees: the mark spans the 60 degrees below.
    let s = scene(
        r#"{"id": "a", "type": "angle", "props": {"pos": [1, 1], "from": [3, 1], "to": [2, -0.732], "radius": 0.5}}"#,
    );
    let pts = scene_points(&s, "a", false);
    assert!(pts.len() > 1);
    for p in &pts {
        let (dx, dy) = (p[0] - 1.0, p[1] - 1.0);
        assert!((dx.hypot(dy) - 0.5).abs() < 1e-9, "{p:?}");
        assert!(dy <= 1e-9, "below the first arm: {p:?}");
    }
}

#[test]
fn marks_on_unequal_axes_are_measured_on_screen() {
    // x is squeezed: one x unit is a third of a y unit on screen.
    let s = scene(
        r#"{"id": "ax", "type": "axes", "props": {"size": [3, 6], "xRange": [0, 3], "yRange": [0, 2]}},
           {"id": "a", "type": "angle", "props": {"axes": "ax", "pos": [0, 0], "from": [1, 0], "to": [0, 1], "radius": 0.6}}"#,
    );
    let state = s.evaluate(0).unwrap();
    let axes = AxesMap::of(state.node("ax").unwrap()).unwrap();
    let v = axes.to_scene([0.0, 0.0]);
    for p in scene_points(&s, "a", false) {
        assert!(
            ((p[0] - v[0]).hypot(p[1] - v[1]) - 0.6).abs() < 1e-9,
            "{p:?}"
        );
    }
}

#[test]
fn squares_wedges_and_degenerate_arms() {
    let square = scene(
        r#"{"id": "a", "type": "angle", "props": {"from": [2, 0], "to": [0, 2], "mark": "square", "radius": 0.4}}"#,
    );
    // Three corners of the square (0.3 on a side), the vertex left open.
    let pts = scene_points(&square, "a", false);
    assert!(
        pts.iter()
            .any(|p| (p[0] - 0.3).abs() < 1e-9 && (p[1] - 0.3).abs() < 1e-9)
    );
    let wedge = scene(
        r#"{"id": "a", "type": "angle", "props": {"from": [2, 0], "to": [0, 2], "fill": "red"}}"#,
    );
    assert!(
        scene_points(&wedge, "a", true)
            .iter()
            .any(|p| p[0].abs() < 1e-9 && p[1].abs() < 1e-9)
    );
    let flat = scene(r#"{"id": "a", "type": "angle", "props": {"from": [0, 0]}}"#);
    assert!(scene_points(&flat, "a", false).is_empty());
}

#[test]
fn an_added_angle_opens_at_the_click() {
    let s = scene(r#"{"id": "c", "type": "circle", "props": {}}"#);
    // The vertex lands on the click, and its arms' ends move with it (the
    // starter's, one unit right and up a little left).
    let tx = s.add_node_tx("angle", Some([2.0, -1.0])).unwrap();
    let json = serde_json::to_string(&tx).unwrap();
    assert!(
        json.contains("\"pos\":[2.0,-1.0]")
            && json.contains("\"from\":[3.0,-1.0]")
            && json.contains("\"to\":[2.7,-0.2]"),
        "{json}"
    );
}

#[test]
fn an_area_can_lie_between_two_plots() {
    let nodes = |bound: &str| {
        format!(
            r#"{{"id": "ax", "type": "axes", "props": {{"xRange": [0, 3], "yRange": [-1, 3]}}}},
               {{"id": "f", "type": "plot", "props": {{"axes": "ax", "fn": {{"expr": "2.5 - (x - 1.5)^2"}}}}}},
               {{"id": "g", "type": "plot", "props": {{"axes": "ax", "fn": {{"expr": "0.6 * x"}}}}}},
               {{"id": "r", "type": "area", "props": {{"plot": "f", "domain": [0.5, 2.5]{bound}}}}}"#
        )
    };
    let lowest = |s: &Session| {
        let state = s.evaluate(0).unwrap();
        let axes = AxesMap::of(state.node("ax").unwrap()).unwrap();
        scene_points(s, "r", true)
            .into_iter()
            .map(|p| axes.from_scene(p)[1])
            .fold(f64::INFINITY, f64::min)
    };
    let down = scene(&nodes(""));
    let between = scene(&nodes(r#", "bound": "g""#));
    assert!(lowest(&down).abs() < 1e-9, "down to the x axis");
    assert!(
        (lowest(&between) - 0.3).abs() < 1e-6,
        "down to g at x = 0.5"
    );
}
