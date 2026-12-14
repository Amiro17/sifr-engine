//! Vector fields (`vectorField`) and stream lines (`streamLines`).

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn doc(params: &str, nodes: &str, clips: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{params}], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}, {{"id": "hold", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

/// Each drawn item of the node: its paint's colour and its points.
fn items(s: &Session, frame: u32, node: &str) -> Vec<([f32; 4], Vec<[f64; 2]>)> {
    s.display_list(frame, W, H)
        .unwrap()
        .items
        .into_iter()
        .filter_map(|i| match i {
            DisplayItem::Fill {
                node: n,
                path,
                paint,
                ..
            }
            | DisplayItem::Stroke {
                node: n,
                path,
                paint,
                ..
            } if n.as_str() == node => Some((
                paint.rgba,
                path.0
                    .iter()
                    .filter_map(|c| match *c {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p),
                        _ => None,
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

/// Frame px to scene units at 1280x720.
fn scene(p: [f64; 2]) -> [f64; 2] {
    [(p[0] - 640.0) / 80.0, (360.0 - p[1]) / 80.0]
}

/// An arrow's base (the middle of its two first and last points) and tip
/// (its fourth point), in scene units.
fn ends(points: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    let (a, b) = (scene(points[0]), scene(points[6]));
    ([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], scene(points[3]))
}

const ROTATION: &str = r#"{"id": "vf", "type": "vectorField", "props": {"fn": {"expr": "[-y, x]"}, "xRange": [-2, 2], "yRange": [-1, 1], "step": [1, 1], "colorHigh": "red"}}"#;

#[test]
fn arrows_follow_the_field_and_fit_their_cells() {
    let s = doc("", ROTATION, "");
    let arrows = items(&s, 0, "vf");
    // 5 x 3 grid points, less the zero vector at the origin.
    assert_eq!(arrows.len(), 14);
    let mut longest = 0.0f64;
    for (_, points) in &arrows {
        let (a, b) = ends(points);
        let v = [-a[1], a[0]];
        let d = [b[0] - a[0], b[1] - a[1]];
        // Along the field, and as long as it in proportion.
        let cross = v[0] * d[1] - v[1] * d[0];
        assert!(
            cross.abs() < 1e-9 && v[0] * d[0] + v[1] * d[1] > 0.0,
            "{a:?} -> {b:?}"
        );
        let ratio = d[0].hypot(d[1]) / v[0].hypot(v[1]);
        assert!((ratio - 0.85 / 5f64.sqrt()).abs() < 1e-9, "{ratio}");
        longest = longest.max(d[0].hypot(d[1]));
    }
    // The longest fills `length` (0.85) of a step.
    assert!((longest - 0.85).abs() < 1e-9);
    // Colour: the longest red, the shortest nearer the base colour.
    let red = arrows
        .iter()
        .find(|(_, p)| {
            let (a, b) = ends(p);
            ((b[0] - a[0]).hypot(b[1] - a[1]) - 0.85).abs() < 1e-9
        })
        .unwrap();
    assert_eq!(red.0, sifr_core::display::Paint::parse("red").unwrap().rgba);
}

#[test]
fn a_fixed_scale_grows_with_creation_and_axes_place_the_grid() {
    let s = doc(
        "",
        r#"{"id": "vf", "type": "vectorField", "props": {"fn": {"expr": "[1, 0]"}, "xRange": [0, 0], "yRange": [0, 0], "scale": 2}}"#,
        r#"{"id": "c", "type": "create", "node": "vf", "ease": "linear"}"#,
    );
    let (a, b) = ends(&items(&s, 20, "vf")[0].1);
    assert!((b[0] - a[0] - 2.0).abs() < 1e-9);
    let (a, b) = ends(&items(&s, 10, "vf")[0].1);
    assert!((b[0] - a[0] - 1.0).abs() < 1e-9, "half grown");
    // On axes, the grid and arrows are in the axes' coordinates.
    let s = doc(
        "",
        r#"{"id": "ax", "type": "axes", "props": {"pos": [1, 1], "size": [4, 4], "xRange": [0, 2], "yRange": [0, 2]}},
           {"id": "vf", "type": "vectorField", "props": {"axes": "ax", "fn": {"expr": "[1, 0]"}, "xRange": [1, 1], "yRange": [1, 1], "scale": 0.5}}"#,
        "",
    );
    let (a, b) = ends(&items(&s, 0, "vf")[0].1);
    assert!(
        (a[0] - 1.0).abs() < 1e-9 && (a[1] - 1.0).abs() < 1e-9,
        "{a:?}"
    );
    assert!(
        (b[0] - 2.0).abs() < 1e-9,
        "half an axes unit is one scene unit: {b:?}"
    );
}

#[test]
fn grids_are_capped() {
    let s = doc(
        "",
        r#"{"id": "vf", "type": "vectorField", "props": {"fn": {"expr": "[1, 1]"}, "xRange": [-7, 7], "yRange": [-4, 4], "step": [0.01, 0.01]}}"#,
        "",
    );
    let n = items(&s, 0, "vf").len();
    assert!(n > 1000 && n <= 4000, "{n}");
}

const STREAMS: &str = r#"{"id": "sl", "type": "streamLines", "props": {"fn": {"expr": "[-y, x]"}, "xRange": [-3, 3], "yRange": [-3, 3], "length": 3, "dt": 0.05, "window": {"expr": "w"}, "phase": {"expr": "ph"}}}"#;

fn streams(w: f64, ph: f64) -> Session {
    doc(
        &format!(r#"{{"id": "w", "value": {w}}}, {{"id": "ph", "value": {ph}}}"#),
        STREAMS,
        "",
    )
}

#[test]
fn stream_lines_follow_the_field_inside_their_ranges() {
    let s = streams(1.0, 0.0);
    let lines = items(&s, 0, "sl");
    assert!(lines.len() > 20);
    for (_, points) in &lines {
        // A rotation: each piece keeps its distance from the centre.
        let r: Vec<f64> = points
            .iter()
            .map(|p| scene(*p))
            .map(|p| p[0].hypot(p[1]))
            .collect();
        let (lo, hi) = r
            .iter()
            .fold((f64::INFINITY, 0.0f64), |(a, b), r| (a.min(*r), b.max(*r)));
        assert!(hi - lo < 1e-3, "{lo} to {hi}");
        for p in points {
            let q = scene(*p);
            assert!(q[0].abs() <= 3.0 + 1e-9 && q[1].abs() <= 3.0 + 1e-9);
        }
    }
    // The same every time: no randomness.
    assert_eq!(
        s.display_list(0, W, H).unwrap(),
        streams(1.0, 0.0).display_list(0, W, H).unwrap()
    );
}

#[test]
fn a_window_slides_with_the_phase_and_wraps() {
    let length = |s: &Session| -> f64 {
        items(s, 0, "sl")
            .iter()
            .flat_map(|(_, p)| {
                p.windows(2)
                    .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
            })
            .sum()
    };
    let (whole, part) = (length(&streams(1.0, 0.0)), length(&streams(0.3, 0.0)));
    assert!(part < whole * 0.4, "{part} of {whole}");
    let a = streams(0.3, 0.2).display_list(0, W, H).unwrap();
    assert_ne!(a, streams(0.3, 0.25).display_list(0, W, H).unwrap());
    let wrapped = streams(0.3, 1.2).display_list(0, W, H).unwrap();
    let close = |a: &sifr_core::DisplayList, b: &sifr_core::DisplayList| {
        a.items.len() == b.items.len()
            && a.items.iter().zip(&b.items).all(|(x, y)| match (x, y) {
                (DisplayItem::Stroke { path: p, .. }, DisplayItem::Stroke { path: q, .. }) => {
                    p.0.iter().zip(&q.0).all(|(c, d)| match (c, d) {
                        (
                            PathCmd::MoveTo(u) | PathCmd::LineTo(u),
                            PathCmd::MoveTo(v) | PathCmd::LineTo(v),
                        ) => (u[0] - v[0]).abs() < 1e-6 && (u[1] - v[1]).abs() < 1e-6,
                        _ => c == d,
                    })
                }
                _ => x == y,
            })
    };
    assert!(close(&a, &wrapped), "phase wraps around");
}
