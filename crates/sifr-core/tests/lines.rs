//! Line styles: dashed and dotted outlines, drawing on, picking along the
//! gaps.

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session};

fn scene(node: &str, clips: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "ax", "type": "axes", "props": {{"size": [6, 4], "xRange": [-2, 2], "yRange": [-1, 3]}}}},
            {{"id": "p", "type": "plot", "props": {{"axes": "ax", "fn": {{"expr": "x^2 / 2"}}}}}},
            {node}
        ], "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn drawn(s: &Session, frame: u32, w: u32, h: u32) -> Vec<DisplayItem> {
    s.display_list(frame, w, h)
        .unwrap()
        .items
        .into_iter()
        .filter(|i| match i {
            DisplayItem::Fill { node, .. } | DisplayItem::Stroke { node, .. } => {
                node.as_str() == "n"
            }
            _ => false,
        })
        .collect()
}

const TYPES: [&str; 16] = [
    r#""type": "curve", "props": {"fn": {"expr": "[cos(t), sin(2 * t)]"}"#,
    r#""type": "polar", "props": {"fn": {"expr": "1 + cos(theta)"}"#,
    r#""type": "implicit", "props": {"axes": "ax", "fn": {"expr": "x^2 + y^2 - 2"}"#,
    r#""type": "angle", "props": {"from": [2, 0], "to": [0, 2], "radius": 1"#,
    r#""type": "line", "props": {"from": [-3, -1], "to": [3, 2]"#,
    r#""type": "plot", "props": {"axes": "ax", "fn": {"expr": "x"}"#,
    r#""type": "brace", "props": {"from": [-3, -2], "to": [3, -2]"#,
    r#""type": "box", "props": {"target": "p""#,
    r#""type": "circle", "props": {"radius": 1.5"#,
    r#""type": "ellipse", "props": {"size": [3, 2]"#,
    r#""type": "rect", "props": {"size": [3, 2]"#,
    r#""type": "polygon", "props": {"points": [0, 1, -1, -1, 1, -1]"#,
    r#""type": "regularPolygon", "props": {"sides": 5"#,
    r#""type": "arc", "props": {"radius": 1.5, "sweep": 200"#,
    r#""type": "tangent", "props": {"plot": "p", "x": 1, "length": 3"#,
    r#""type": "riemann", "props": {"plot": "p", "domain": [-1, 1]"#,
];

#[test]
fn every_dashable_type_draws_dashed_and_dotted() {
    for ty in TYPES {
        let node = |dash: &str| format!(r#"{{"id": "n", {ty}{dash}}}}}"#);
        let solid = drawn(&scene(&node(""), ""), 0, 1280, 720);
        let named_solid = drawn(&scene(&node(r#", "dash": "solid""#), ""), 0, 1280, 720);
        assert_eq!(solid, named_solid, "{ty}: solid is the default");
        let dashed = drawn(&scene(&node(r#", "dash": "dashed""#), ""), 0, 1280, 720);
        let dotted = drawn(&scene(&node(r#", "dash": "dotted""#), ""), 0, 1280, 720);
        assert_ne!(dashed, solid, "{ty}: dashed");
        assert_ne!(dotted, solid, "{ty}: dotted");
        // Dots are round fills, not tiny strokes.
        assert!(
            dotted
                .iter()
                .filter(|i| matches!(i, DisplayItem::Fill { .. }))
                .count()
                > 4,
            "{ty}: dots"
        );
    }
}

/// The start of every dash (each subpath's first point) of the node's
/// strokes.
fn dash_starts(items: &[DisplayItem]) -> Vec<[f64; 2]> {
    items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { path, .. } => Some(path),
            _ => None,
        })
        .flat_map(|p| {
            p.0.iter().filter_map(|c| match c {
                PathCmd::MoveTo(p) => Some(*p),
                _ => None,
            })
        })
        .collect()
}

#[test]
fn a_dashed_outline_draws_on_without_sliding() {
    for ty in [TYPES[0], TYPES[4], TYPES[1]] {
        let node = format!(r#"{{"id": "n", {ty}, "dash": "dashed"}}}}"#);
        let s = scene(&node, r#"{"id": "c", "type": "create", "node": "n"}"#);
        let (half, full) = (
            dash_starts(&drawn(&s, 10, 1280, 720)),
            dash_starts(&drawn(&s, 20, 1280, 720)),
        );
        assert!(!half.is_empty() && half.len() < full.len(), "{ty}");
        for (a, b) in half.iter().zip(&full) {
            assert!(
                (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
                "{ty}: {a:?} vs {b:?}"
            );
        }
    }
}

#[test]
fn a_closed_dotted_outline_has_no_doubled_dot() {
    let s = scene(
        r#"{"id": "n", "type": "circle", "props": {"radius": 1.5, "dash": "dotted"}}"#,
        "",
    );
    let dots: Vec<[f64; 2]> = drawn(&s, 0, 1280, 720)
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill { path, .. } => match path.0.first() {
                Some(PathCmd::MoveTo(p)) => Some(*p),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(dots.len() > 10);
    for (i, a) in dots.iter().enumerate() {
        for b in &dots[i + 1..] {
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) > 1.0, "two dots at {a:?}");
        }
    }
}

#[test]
fn lint_sees_dotted_and_dashed_lines_through_labels() {
    for dash in ["dotted", "dashed"] {
        let s = Session::from_json(&format!(
            r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
                {{"id": "eq", "type": "math", "props": {{"src": "x^2 + y^2 = r^2"}}}},
                {{"id": "ln", "type": "line", "props": {{"from": [-4, 0], "to": [4, 0.05], "dash": "{dash}"}}}}
            ], "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
        ))
        .unwrap();
        let findings = sifr_core::lint::lint(&s, &Default::default()).unwrap();
        assert!(
            findings.iter().any(|f| f.code == "crossing"),
            "{dash}: {findings:?}"
        );
    }
}

#[test]
fn gaps_stay_clickable() {
    // A long horizontal dashed line along y = 0 (x from -6 to 6).
    let s = scene(
        r#"{"id": "n", "type": "line", "props": {"from": [-6, 0], "to": [6, 0], "dash": "dotted", "width": 0.04}}"#,
        "",
    );
    for (w, h) in [(1280, 720), (1920, 1080)] {
        let y = f64::from(h) / 2.0;
        // Every pixel along the line picks it, gaps included.
        for k in 0..200 {
            let x = f64::from(w) * (0.2 + 0.6 * f64::from(k) / 200.0);
            assert_eq!(
                s.pick(0, w, h, [x, y], 3.0)
                    .unwrap()
                    .map(|i| i.to_string())
                    .as_deref(),
                Some("n"),
                "at {x} of {w}"
            );
        }
        // But not well away from it.
        let away = s
            .pick(0, w, h, [f64::from(w) / 2.0 + 7.0, y + 40.0], 3.0)
            .unwrap();
        assert_ne!(away.map(|i| i.to_string()).as_deref(), Some("n"));
    }
}

#[test]
fn a_dashed_shape_stays_dashed_through_a_morph() {
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "n", "type": "circle", "props": {"dash": "dashed"}},
            {"id": "m", "type": "rect", "props": {"size": [3, 2], "dash": "dashed"}}
        ], "beats": [{"id": "b", "frames": 20, "clips": [{"id": "k", "type": "morph", "from": "n", "to": "m"}]}], "audio": []}"#,
    )
    .unwrap();
    let mid = drawn(&s, 10, 1280, 720);
    assert!(dash_starts(&mid).len() > 6, "{}", dash_starts(&mid).len());
}

/// Every subpath start and the box around every point of these items.
fn outline(items: &[DisplayItem]) -> (usize, [f64; 4]) {
    let (mut n, mut lo, mut hi) = (0, [f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for item in items {
        let (DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. }) = item else {
            continue;
        };
        for cmd in &path.0 {
            let p = match cmd {
                PathCmd::MoveTo(p) => {
                    n += 1;
                    *p
                }
                PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => *p,
                PathCmd::Close => continue,
            };
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
    }
    (n, [lo[0], lo[1], hi[0], hi[1]])
}

#[test]
fn arrows_and_vectors_dash_their_shafts_and_keep_solid_heads() {
    for (ty, heads) in [
        (
            r#""type": "arrow", "props": {"from": [-3, -1], "to": [3, 1]"#,
            1,
        ),
        (
            r#""type": "arrow", "props": {"from": [-3, -1], "to": [3, 1], "tips": "both""#,
            2,
        ),
        (
            r#""type": "vector", "props": {"axes": "ax", "to": [2, 2]"#,
            1,
        ),
    ] {
        let node = |dash: &str| format!(r#"{{"id": "n", {ty}{dash}}}}}"#);
        let (one, solid) = outline(&drawn(&scene(&node(""), ""), 0, 1280, 720));
        assert_eq!(one, 1, "{ty}: a solid arrow is one outline");
        for dash in ["dashed", "dotted"] {
            let s = scene(&node(&format!(r#", "dash": "{dash}""#)), "");
            let (pieces, cut) = outline(&drawn(&s, 0, 1280, 720));
            assert!(pieces > heads + 4, "{ty} {dash}: {pieces} pieces");
            // The same extent: the heads still reach the tips.
            for (a, b) in cut.iter().zip(solid) {
                assert!((a - b).abs() < 1.5, "{ty} {dash}: {cut:?} vs {solid:?}");
            }
        }
    }
}
