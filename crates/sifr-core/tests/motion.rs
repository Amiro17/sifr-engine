//! Differential equations (`ode`, `ode3d`, their computed `path(t)`) and
//! trails that follow a node back in time.

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn doc(params: &str, nodes: &str, clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{params}], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 60, "clips": [{clips}]}}], "audio": []}}"#
    ))
}

fn vector(s: &Session, frame: u32, node: &str, prop: &str) -> Vec<f64> {
    match s.evaluate(frame).unwrap().node(node).unwrap().prop(prop) {
        Some(Value::Vector(v)) => v.clone(),
        other => panic!("{node}.{prop} = {other:?}"),
    }
}

/// Every path point the node draws, in order.
fn points(s: &Session, frame: u32, node: &str) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for item in s.display_list(frame, W, H).unwrap().items {
        let (DisplayItem::Fill { path, node: n, .. } | DisplayItem::Stroke { path, node: n, .. }) =
            item
        else {
            continue;
        };
        if n.as_str() != node {
            continue;
        }
        for cmd in path.0 {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => out.push(p),
                PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => out.push(p),
                PathCmd::Close => {}
            }
        }
    }
    out
}

#[test]
fn solutions_match_known_answers() {
    // x' = x, y' = -y from (1, 1): x = e^t, y = e^-t.
    let s = doc(
        "",
        r#"{"id": "sol", "type": "ode", "props": {"fn": {"expr": "[x, -y]"}, "start": [1, 1]}},
           {"id": "d", "type": "dot", "props": {"pos": {"expr": "sol.path(1)"}}},
           {"id": "e", "type": "dot", "props": {"pos": {"expr": "sol.path(0.123)"}}}"#,
        "",
    )
    .unwrap();
    let p = vector(&s, 0, "d", "pos");
    assert!(
        (p[0] - 1f64.exp()).abs() < 1e-9 && (p[1] - (-1f64).exp()).abs() < 1e-9,
        "{p:?}"
    );
    // Between time steps too.
    let p = vector(&s, 0, "e", "pos");
    assert!((p[0] - 0.123f64.exp()).abs() < 1e-9, "{p:?}");
    // An oscillator comes back after 2 pi.
    let s = doc(
        "",
        r#"{"id": "sol", "type": "ode", "props": {"fn": {"expr": "[y, -x]"}, "start": [1, 0], "dt": 0.001}},
           {"id": "d", "type": "dot", "props": {"pos": {"expr": "sol.path(tau)"}}}"#,
        "",
    )
    .unwrap();
    let p = vector(&s, 0, "d", "pos");
    assert!((p[0] - 1.0).abs() < 1e-9 && p[1].abs() < 1e-9, "{p:?}");
}

const LORENZ: &str = r#"{"id": "v", "type": "view3d", "props": {"scale": 0.1, "target": [0, 0, 25]}},
    {"id": "lor", "type": "ode3d", "props": {"view": "v", "fn": {"expr": "[10 * (y - x), x * (28 - z) - y, x * y - 8 / 3 * z]"}, "domain": {"expr": "[0, T]"}, "dt": 0.005}},
    {"id": "head", "type": "point3d", "props": {"view": "v", "pos": {"expr": "lor.path(T)"}}}"#;

#[test]
fn a_growing_domain_keeps_the_points_it_has() {
    // A chaotic system: any change of step would move the whole curve.
    let states = |t: f64| {
        let s = doc(&format!(r#"{{"id": "T", "value": {t}}}"#), LORENZ, "").unwrap();
        let state = s.evaluate(0).unwrap();
        sifr_core::ode::solution(state.node("lor").unwrap())
            .unwrap()
            .until(t)
    };
    let (short, long) = (states(5.0), states(6.0));
    assert!(long.len() > short.len() + 100);
    // The same time steps (all but the short curve's last, part-way state).
    let n = short.len() - 1;
    assert_eq!(&short[..n], &long[..n]);
}

#[test]
fn a_point_riding_path_sits_on_the_curve() {
    let s = doc(r#"{"id": "T", "value": 30}"#, LORENZ, "").unwrap();
    let state = s.evaluate(0).unwrap();
    let solution = sifr_core::ode::solution(state.node("lor").unwrap()).unwrap();
    let curve = solution.until(30.0);
    assert_eq!(
        vector(&s, 0, "head", "pos"),
        *curve.last().unwrap(),
        "path(T) is where the curve ends"
    );
    // And between steps, on the curve to within its piece's bow.
    let mid = solution.at(12.3456).unwrap();
    let near = curve
        .iter()
        .map(|p| (0..3).map(|i| (p[i] - mid[i]).powi(2)).sum::<f64>().sqrt())
        .fold(f64::INFINITY, f64::min);
    assert!(near < 0.5, "{near}");
}

#[test]
fn a_solution_that_leaves_the_numbers_stops() {
    // x' = x^2 from 1 blows up at t = 1.
    let s = doc(
        "",
        r#"{"id": "sol", "type": "ode", "props": {"fn": {"expr": "[x^2, 0]"}, "start": [1, 0], "domain": [0, 3]}},
           {"id": "d", "type": "dot", "props": {"pos": {"expr": "sol.path(0.5)"}}}"#,
        "",
    )
    .unwrap();
    let p = vector(&s, 0, "d", "pos");
    assert!((p[0] - 2.0).abs() < 1e-6, "{p:?}");
    // The curve is drawn up to where it stops.
    assert!(!points(&s, 0, "sol").is_empty());
    let late = doc(
        "",
        r#"{"id": "sol", "type": "ode", "props": {"fn": {"expr": "[x^2, 0]"}, "start": [1, 0]}},
           {"id": "d", "type": "dot", "props": {"pos": {"expr": "sol.path(2)"}}}"#,
        "",
    )
    .unwrap();
    let err = late.evaluate(0).unwrap_err();
    assert_eq!(err.code, "eval");
    assert!(err.message.contains("stops"), "{}", err.message);
}

#[test]
fn paths_are_checked_like_functions() {
    let ode = r#"{"id": "sol", "type": "ode", "props": {"fn": {"expr": "[y, -x]"}}}"#;
    for (extra, says) in [
        (
            r#", {"id": "d", "type": "dot", "props": {"pos": {"expr": "sol.path(1, 2)"}}}"#,
            "takes 1 argument",
        ),
        (
            r#", {"id": "d", "type": "dot", "props": {"pos": {"expr": "sol.path(1)[0]"}}}"#,
            "vec2",
        ),
        (
            r#", {"id": "s2", "type": "ode", "props": {"fn": {"expr": "[y, -x]"}, "start": {"expr": "s2.path(1)"}}}"#,
            "cycle",
        ),
    ] {
        let err = doc("", &format!("{ode}{extra}"), "")
            .err()
            .expect("refused");
        assert!(
            err.message.contains(says) || err.code == says,
            "{extra}: {} {}",
            err.code,
            err.message
        );
    }
    // Read-only: there is no `path` prop to set.
    let err = doc(
        "",
        r#"{"id": "sol", "type": "ode", "props": {"fn": {"expr": "[y, -x]"}, "path": [1, 2]}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-prop");
    let types = sifr_core::Registry::builtin().describe();
    let ode = types.iter().find(|t| t.name == "ode").unwrap();
    assert_eq!(ode.computed[0].ty, "path(t) -> vec2");
}

#[test]
fn a_trail_follows_a_node_through_its_turning_group() {
    // A dot one unit from the centre of a group that turns 3 degrees a
    // frame, traced from outside the group: a circle.
    let s = doc(
        r#"{"id": "spin", "value": 0}"#,
        r#"{"id": "g", "type": "group", "props": {"pos": [2, -1], "rotate": {"expr": "spin"}}},
           {"id": "rim", "type": "dot", "props": {"group": "g", "pos": [1, 0]}},
           {"id": "tr", "type": "trail", "props": {"target": "rim", "length": 30, "fade": false}}"#,
        r#"{"id": "k", "type": "tween", "target": "spin", "to": 180, "ease": "linear"}"#,
    )
    .unwrap();
    let state = s.evaluate(40).unwrap();
    let trace = &state.node("tr").unwrap().trace;
    assert_eq!(trace.len(), 31, "the last 30 frames and this one");
    for (k, p) in trace.iter().enumerate() {
        let [x, y] = p.unwrap();
        assert!(((x - 2.0).hypot(y + 1.0) - 1.0).abs() < 1e-9, "{x}, {y}");
        // Frame 10 + k, at 3 degrees a frame.
        let angle = (3.0 * (10 + k) as f64).to_radians();
        assert!((x - 2.0 - angle.cos()).abs() < 1e-9, "sample {k}");
    }
    // Drawn as one line through every sample, in frame px.
    assert_eq!(points(&s, 40, "tr").len(), 31);
}

#[test]
fn a_trail_starts_when_it_is_created_and_fades() {
    let s = doc(
        r#"{"id": "x", "value": 0}"#,
        r#"{"id": "d", "type": "dot", "props": {"pos": {"expr": "[x, 0]"}}},
           {"id": "tr", "type": "trail", "props": {"target": "d", "length": 100}}"#,
        r#"{"id": "k", "type": "tween", "target": "x", "to": 6, "ease": "linear"},
           {"id": "c", "type": "create", "node": "tr", "offset": 20, "frames": 1}"#,
    )
    .unwrap();
    // Before its create it is hidden; after, it reaches back to frame 20.
    assert!(s.evaluate(10).unwrap().node("tr").unwrap().trace.is_empty());
    let state = s.evaluate(50).unwrap();
    let trace = &state.node("tr").unwrap().trace;
    assert_eq!(trace.len(), 31);
    assert!((trace[0].unwrap()[0] - 6.0 * 20.0 / 60.0).abs() < 1e-9);
    // Faded in pieces, the tail least opaque.
    let strokes: Vec<f64> = s
        .display_list(50, W, H)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { node, paint, .. } if node.as_str() == "tr" => {
                Some(f64::from(paint.rgba[3]))
            }
            _ => None,
        })
        .collect();
    assert!(strokes.len() > 10);
    assert!(strokes.windows(2).all(|w| w[0] <= w[1]), "{strokes:?}");
}

#[test]
fn a_trail_breaks_where_its_target_cannot_be_placed() {
    // The dot fails to evaluate until x passes 1.
    let s = doc(
        r#"{"id": "x", "value": 0}"#,
        r#"{"id": "d", "type": "dot", "props": {"pos": {"expr": "[sqrt(x - 1), 0]"}}},
           {"id": "tr", "type": "trail", "props": {"target": "d", "length": 60}}"#,
        r#"{"id": "k", "type": "tween", "target": "x", "to": 3, "ease": "linear"}"#,
    )
    .unwrap();
    // The scene itself fails while x < 1; at frame 50 (x = 2.5) the trail
    // has a gap, then points.
    let state = s.evaluate(50).unwrap();
    let trace = &state.node("tr").unwrap().trace;
    assert!(trace[0].is_none() && trace.last().unwrap().is_some());
}

#[test]
fn a_3d_view_scales_once() {
    // A view's `scale` is scene units per 3D unit; the point at z = 1 sits
    // `scale` units above the view's position, where its handle is.
    let s = doc(
        "",
        r#"{"id": "v", "type": "view3d", "props": {"pos": [0, 0], "scale": 2, "pitch": 0}},
           {"id": "p", "type": "point3d", "props": {"view": "v", "pos": [0, 0, 1]}}"#,
        "",
    )
    .unwrap();
    let pts = points(&s, 0, "p");
    let span = |k: usize| {
        let lo = pts.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
        let hi = pts.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max);
        (lo + hi) / 2.0
    };
    let (cx, cy) = (span(0), span(1));
    assert!(
        (cx - 640.0).abs() < 1.0 && (cy - (360.0 - 160.0)).abs() < 1.0,
        "{cx}, {cy}"
    );
    let h = s
        .handles(0, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == "p")
        .unwrap();
    assert!((h.pos[0] - cx).abs() < 1.0 && (h.pos[1] - cy).abs() < 1.0);
}
