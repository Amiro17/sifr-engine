//! Boolean shapes: Venn overlaps that follow their shapes as drawn.

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session};

fn scene(nodes: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
}

/// The area (in square scene units, at 80 px per unit) of node `id`'s
/// fill, or 0 if it draws none.
fn filled_area(s: &Session, id: &str) -> f64 {
    filled_area_at(s, id, 0)
}

/// The same, at a frame.
fn filled_area_at(s: &Session, id: &str, frame: u32) -> f64 {
    let list = s.display_list(frame, 1280, 720).unwrap();
    let Some(path) = list.items.iter().find_map(|i| match i {
        DisplayItem::Fill { node, path, .. } if node.as_str() == id => Some(path.clone()),
        _ => None,
    }) else {
        return 0.0;
    };
    let mut loops: Vec<Vec<[f64; 2]>> = Vec::new();
    for c in &path.0 {
        match *c {
            PathCmd::MoveTo(p) => loops.push(vec![p]),
            PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => {
                loops.last_mut().unwrap().push(p)
            }
            PathCmd::Close => {}
        }
    }
    let signed: f64 = loops
        .iter()
        .map(|l| {
            (0..l.len())
                .map(|i| {
                    let (a, b) = (l[i], l[(i + 1) % l.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum::<f64>()
                / 2.0
        })
        .sum();
    signed.abs() / (80.0 * 80.0)
}

#[test]
fn venn_overlap_is_a_lens() {
    let s = scene(
        r#"{"id": "l", "type": "circle", "props": {"pos": [-0.5, 0]}},
           {"id": "r", "type": "circle", "props": {"pos": [0.5, 0]}},
           {"id": "both", "type": "boolean", "props": {"a": "l", "b": "r"}},
           {"id": "either", "type": "boolean", "props": {"a": "l", "b": "r", "op": "union"}},
           {"id": "only", "type": "boolean", "props": {"a": "l", "b": "r", "op": "difference"}},
           {"id": "one", "type": "boolean", "props": {"a": "l", "b": "r", "op": "xor"}},
           {"id": "all3", "type": "boolean", "props": {"a": "both", "b": "r"}},
           {"id": "hl", "type": "box", "props": {"target": "both"}}"#,
    )
    .unwrap();
    let lens = 2.0 * (0.5f64).acos() - 0.5 * 3f64.sqrt();
    let pi = std::f64::consts::PI;
    let close = |id: &str, want: f64| {
        let got = filled_area(&s, id);
        assert!((got - want).abs() < 0.01 * want, "{id}: {got} vs {want}");
    };
    close("both", lens);
    close("either", 2.0 * pi - lens);
    close("only", pi - lens);
    close("one", 2.0 * pi - 2.0 * lens);
    // A boolean of a boolean.
    close("all3", lens);
    // A box goes around the overlap: a lens is narrower than it is tall.
    let list = s.display_list(0, 1280, 720).unwrap();
    assert!(
        list.items
            .iter()
            .any(|i| matches!(i, DisplayItem::Stroke { node, .. } if node.as_str() == "hl"))
    );
}

#[test]
fn operands_are_taken_as_drawn() {
    // A bar turned upright reaches the circle above it; lying down it
    // would miss it.
    let s = scene(
        r#"{"id": "bar", "type": "rect", "props": {"size": [4, 0.5], "rotate": 90}},
           {"id": "c", "type": "circle", "props": {"pos": [0, 1.5]}},
           {"id": "cut", "type": "boolean", "props": {"a": "bar", "b": "c"}}"#,
    )
    .unwrap();
    assert!(filled_area(&s, "cut") > 0.5);
    // A circle placed by its group meets a circle at the group's place.
    let s = scene(
        r#"{"id": "g", "type": "group", "props": {"pos": [3, 0]}},
           {"id": "inner", "type": "circle", "props": {"group": "g"}},
           {"id": "there", "type": "circle", "props": {"pos": [3, 0]}},
           {"id": "same", "type": "boolean", "props": {"a": "inner", "b": "there"}}"#,
    )
    .unwrap();
    let got = filled_area(&s, "same");
    assert!((got - std::f64::consts::PI).abs() < 0.01, "{got}");
}

#[test]
fn operands_may_not_loop_or_be_other_things() {
    let err = scene(
        r#"{"id": "c", "type": "circle", "props": {}},
           {"id": "u", "type": "boolean", "props": {"a": "v", "b": "c"}},
           {"id": "v", "type": "boolean", "props": {"a": "c", "b": "u"}}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "cycle", "{err:?}");
    let err = scene(
        r#"{"id": "d", "type": "dot", "props": {}},
           {"id": "c", "type": "circle", "props": {}},
           {"id": "u", "type": "boolean", "props": {"a": "d", "b": "c"}}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "type-mismatch", "{err:?}");
    // Disjoint shapes have no overlap: nothing is drawn, nothing fails.
    let s = scene(
        r#"{"id": "a1", "type": "circle", "props": {"pos": [-3, 0]}},
           {"id": "a2", "type": "circle", "props": {"pos": [3, 0]}},
           {"id": "none", "type": "boolean", "props": {"a": "a1", "b": "a2"}}"#,
    )
    .unwrap();
    assert_eq!(filled_area(&s, "none"), 0.0);
}

#[test]
fn degenerate_overlaps_never_fail() {
    // A circle swept through tangency with another, and a sector cut
    // against its own circle: every frame draws (or draws nothing) without
    // failing, and the overlap shrinks to nothing as they part.
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [{"id": "d", "value": 0}], "nodes": [
            {"id": "a", "type": "circle", "props": {}},
            {"id": "b", "type": "circle", "props": {"pos": {"expr": "[d, 0]"}}},
            {"id": "both", "type": "boolean", "props": {"a": "a", "b": "b"}},
            {"id": "either", "type": "boolean", "props": {"a": "a", "b": "b", "op": "union"}},
            {"id": "pie", "type": "sector", "props": {"sweep": 120}},
            {"id": "cut", "type": "boolean", "props": {"a": "a", "b": "pie", "op": "difference"}},
            {"id": "same", "type": "boolean", "props": {"a": "pie", "b": "a"}}],
            "beats": [{"id": "go", "frames": 60, "clips": [
                {"id": "t", "type": "tween", "target": "d", "to": 2.4, "ease": "linear"}]},
                {"id": "hold", "frames": 2, "clips": []}],
            "audio": []}"#,
    )
    .unwrap();
    let mut last = f64::INFINITY;
    for frame in 0..61 {
        let both = filled_area_at(&s, "both", frame);
        let _ = filled_area_at(&s, "either", frame);
        assert!(both <= last + 1e-6, "frame {frame}: the overlap grows");
        last = both;
    }
    assert_eq!(last, 0.0, "apart, no overlap");
    // A sector within its own circle: the cut leaves the rest of the disc,
    // the overlap is the sector.
    let pi = std::f64::consts::PI;
    let cut = filled_area(&s, "cut");
    let same = filled_area(&s, "same");
    assert!((cut - pi * 2.0 / 3.0).abs() < 0.03, "{cut}");
    assert!((same - pi / 3.0).abs() < 0.03, "{same}");
}
