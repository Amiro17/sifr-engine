//! Number lines, vectors, readouts, axis labels and accents.

use sifr_core::typeset::{self, Item};
use sifr_core::{DisplayItem, DisplayList, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(nodes: &str, params: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 60, "params": [{params}], "nodes": [{nodes}], "beats": [], "audio": []}}"#
    ))
}

fn ok(nodes: &str) -> Session {
    scene(nodes, "").unwrap_or_else(|p| panic!("{p:?}"))
}

fn center(list: &DisplayList, id: &str) -> [f64; 2] {
    use sifr_core::display::PathCmd;
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for item in &list.items {
        let (DisplayItem::Fill { node, path, .. } | DisplayItem::Stroke { node, path, .. }) = item
        else {
            continue;
        };
        if node != id {
            continue;
        }
        for cmd in &path.0 {
            if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) = cmd {
                b = [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ];
            }
        }
    }
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

#[test]
fn nodes_can_sit_on_a_number_line() {
    // 8 units long over [-2, 2]: 2 units per step, centred at (1, -1).
    let s = ok(r#"
        {"id": "nl", "type": "numberLine", "props": {"pos": [1, -1], "length": 8, "range": [-2, 2]}},
        {"id": "d", "type": "dot", "props": {"axes": "nl", "pos": [1.5, 0.5]}}"#);
    let c = center(&s.display_list(0, W, H).unwrap(), "d");
    // x: 1 + 1.5 * 2 = 4; y: -1 + 0.5 * 2 = 0.
    assert!((c[0] - (640.0 + 4.0 * 80.0)).abs() < 1e-6, "{c:?}");
    assert!((c[1] - 360.0).abs() < 1e-6, "{c:?}");
    // Only axes and number lines are coordinate systems.
    let err = scene(
        r#"{"id": "c", "type": "circle", "props": {}}, {"id": "d", "type": "dot", "props": {"axes": "c"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "type-mismatch");
}

#[test]
fn a_vector_starts_at_the_origin_of_its_axes() {
    let s = ok(r#"
        {"id": "ax", "type": "axes", "props": {"pos": [0, 0], "size": [8, 8], "xRange": [-2, 2], "yRange": [-2, 2]}},
        {"id": "v", "type": "vector", "props": {"axes": "ax", "to": [2, 0]}}"#);
    let c = center(&s.display_list(0, W, H).unwrap(), "v");
    // From axes (0, 0) to (2, 0): scene x 0..4, centred at x = 2.
    assert!((c[0] - (640.0 + 2.0 * 80.0)).abs() < 1.0, "{c:?}");
    assert!((c[1] - 360.0).abs() < 1.0, "{c:?}");
}

#[test]
fn readouts_show_a_live_value() {
    let s = scene(
        r#"{"id": "r", "type": "readout", "props": {"value": {"expr": "a * 2"}, "prefix": "y = ", "decimals": 1}}"#,
        r#"{"id": "a", "value": 1.26}"#,
    )
    .unwrap();
    let scene_at = s.evaluate(0).unwrap();
    let r = scene_at.node("r").unwrap();
    assert_eq!(r.prop("value"), Some(&Value::Number(2.52)));
    let shown = sifr_core::figures::readout_layout(r).unwrap();
    let expected = typeset::typeset("y = {2.5}").unwrap();
    assert_eq!(shown, expected);
    // No negative zero.
    let tiny = scene(
        r#"{"id": "r", "type": "readout", "props": {"value": -0.001}}"#,
        "",
    )
    .unwrap();
    let tiny = tiny.evaluate(0).unwrap();
    assert_eq!(
        sifr_core::figures::readout_layout(tiny.node("r").unwrap()).unwrap(),
        typeset::typeset("{0.00}").unwrap()
    );
}

#[test]
fn axis_labels_are_formulas_and_are_checked() {
    let with = ok(
        r#"{"id": "ax", "type": "axes", "props": {"xLabel": "x", "yLabel": "f(x)", "grid": true, "tips": true}}"#,
    );
    let without = ok(r#"{"id": "ax", "type": "axes", "props": {}}"#);
    let count = |s: &Session| s.display_list(0, W, H).unwrap().items.len();
    assert!(count(&with) > count(&without));
    let err = scene(
        r#"{"id": "ax", "type": "axes", "props": {"xLabel": "\\nope"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "tex");
}

#[test]
fn accents_sit_above_their_base() {
    let f = typeset::typeset(r"\vec{v}").unwrap();
    let glyphs: Vec<(f64, f64)> = f
        .items
        .iter()
        .filter_map(|i| match *i {
            Item::Glyph { x, y, .. } => Some((x, y)),
            _ => None,
        })
        .collect();
    assert_eq!(glyphs.len(), 2);
    let plain = typeset::typeset("v").unwrap();
    assert_eq!(f.width, plain.width);
    assert!(f.height > plain.height);
    // Over a taller base, the accent rises.
    let tall = typeset::typeset(r"\hat{A}").unwrap();
    let low = typeset::typeset(r"\hat{a}").unwrap();
    let accent_y = |f: &typeset::Formula| match f.items[1] {
        Item::Glyph { y, .. } => y,
        _ => 0.0,
    };
    assert!(accent_y(&tall) > accent_y(&low));
    // \overline adds a rule.
    let over = typeset::typeset(r"\overline{z}").unwrap();
    assert!(over.items.iter().any(|i| matches!(i, Item::Rule { .. })));
}
