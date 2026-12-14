//! Stars, rings and pie slices; log axes; bar charts.

use sifr_core::display::PathCmd;
use sifr_core::typeset::Item;
use sifr_core::{DisplayItem, Session};

fn scene(nodes: &str, clips: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{{"id": "k", "value": 0}}], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}, {{"id": "z", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

/// The subpaths (as point lists) of node `id`'s first fill.
fn fill_subpaths(s: &Session, id: &str) -> Vec<Vec<[f64; 2]>> {
    let list = s.display_list(0, 1280, 720).unwrap();
    let path = list
        .items
        .iter()
        .find_map(|i| match i {
            DisplayItem::Fill { node, path, .. } if node.as_str() == id => Some(path.clone()),
            _ => None,
        })
        .expect("a fill");
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    for c in &path.0 {
        match *c {
            PathCmd::MoveTo(p) => out.push(vec![p]),
            PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => {
                out.last_mut().unwrap().push(p)
            }
            PathCmd::Close => {}
        }
    }
    out
}

/// Signed area (shoelace) of a polygon.
fn area(points: &[[f64; 2]]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

#[test]
fn stars_rings_and_slices() {
    let s = scene(
        r#"{"id": "st", "type": "star", "props": {"fill": "red", "points": 6}},
           {"id": "rg", "type": "ring", "props": {"fill": "red"}},
           {"id": "pie", "type": "sector", "props": {"fill": "red", "sweep": 90}}"#,
        "",
    );
    // A star: twice as many corners as tips.
    let star = fill_subpaths(&s, "st");
    assert_eq!(star.len(), 1);
    assert!(star[0].len() >= 12);
    // A ring: its hole wound the other way, so the nonzero fill leaves it.
    let ring = fill_subpaths(&s, "rg");
    assert_eq!(ring.len(), 2);
    assert!(area(&ring[0]) * area(&ring[1]) < 0.0, "opposite windings");
    // A pie slice reaches the centre.
    let pie = fill_subpaths(&s, "pie");
    assert!(
        pie[0]
            .iter()
            .any(|p| (p[0] - 640.0).abs() < 1e-6 && (p[1] - 360.0).abs() < 1e-6)
    );
}

#[test]
fn log_axes_map_and_mark_powers_of_ten() {
    let s = scene(
        r#"{"id": "ax", "type": "axes", "props": {"pos": [0, 0], "size": [6, 6], "xRange": [1, 1000], "yRange": [0.1, 1000], "xScale": "log", "yScale": "log"}},
           {"id": "p", "type": "plot", "props": {"axes": "ax", "fn": {"expr": "x"}}}"#,
        "",
    );
    let state = s.evaluate(0).unwrap();
    let axes = sifr_core::draw::AxesMap::of(state.node("ax").unwrap()).unwrap();
    assert_eq!(axes.log, [true, true]);
    // 10 is a third of the way along 1..1000.
    let p = axes.to_scene([10.0, 1.0]);
    assert!((p[0] - (-3.0 + 2.0)).abs() < 1e-9, "{p:?}");
    let back = axes.from_scene(p);
    assert!((back[0] - 10.0).abs() < 1e-9 && (back[1] - 1.0).abs() < 1e-9);
    let (major, minor) = axes.marks(0, 1.0);
    assert_eq!(major, [1.0, 10.0, 100.0, 1000.0]);
    assert_eq!(minor.len(), 24);
    // y = x on log-log is straight: every plotted point on one line.
    let pts: Vec<[f64; 2]> = s
        .display_list(0, 1280, 720)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { node, path, .. } if node.as_str() == "p" => Some(path.clone()),
            _ => None,
        })
        .flat_map(|p| {
            p.0.into_iter().filter_map(|c| match c {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => Some(p),
                _ => None,
            })
        })
        .collect();
    assert!(pts.len() > 10);
    let (a, b) = (pts[0], *pts.last().unwrap());
    for p in &pts {
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        assert!(cross.abs() < 1e-3 * 400.0 * 400.0, "{p:?} off the line");
    }
    // A log scale with a range that is not positive stays linear.
    let lin = scene(
        r#"{"id": "ax", "type": "axes", "props": {"xRange": [-1, 10], "xScale": "log"}}"#,
        "",
    );
    let state = lin.evaluate(0).unwrap();
    assert_eq!(
        sifr_core::draw::AxesMap::of(state.node("ax").unwrap())
            .unwrap()
            .log,
        [false, false]
    );
}

#[test]
fn bar_charts_are_laid_out_with_a_part_per_bar() {
    assert_eq!(sifr_core::charts::nice_step(9.0, 5.0), 2.0);
    assert_eq!(sifr_core::charts::nice_step(0.7, 5.0), 0.2);
    let s = scene(
        r#"{"id": "c", "type": "barChart", "props": {"values": {"expr": "[2, 4 + k, -1]"}, "labels": "a & b & c", "colors": "red, blue"}}"#,
        r#"{"id": "t", "type": "tween", "target": "k", "to": 4, "ease": "linear"}"#,
    );
    let height = |frame: u32| {
        let state = s.evaluate(frame).unwrap();
        let f = sifr_core::charts::bar_layout(state.node("c").unwrap()).unwrap();
        assert_eq!(f.part_names(), ["axis", "bar1", "bar2", "bar3"]);
        let bars: Vec<(f64, Option<sifr_core::display::Paint>)> = ["bar1", "bar2", "bar3"]
            .iter()
            .map(|p| match f.items[f.part(p).unwrap()][0] {
                Item::Rule { h, color, .. } => (h, color),
                _ => panic!("a bar first"),
            })
            .collect();
        // Colours repeat: red, blue, red.
        assert_eq!(bars[0].1, bars[2].1);
        assert_ne!(bars[0].1, bars[1].1);
        bars
    };
    let (start, end) = (height(0), height(24));
    // The second bar grows from twice the first to four times it.
    assert!((start[1].0 / start[0].0 - 2.0).abs() < 1e-9);
    assert!((end[1].0 / end[0].0 - 4.0).abs() < 1e-9);
    // The negative bar is half the first bar's size.
    assert!((start[2].0 / start[0].0 - 0.5).abs() < 1e-9);
    // Values must be a list of numbers.
    let err = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [{"id": "c", "type": "barChart", "props": {"values": []}}], "beats": [], "audio": []}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "type-mismatch");
}
