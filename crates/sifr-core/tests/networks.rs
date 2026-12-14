//! Networks: parts per vertex and edge, refusals with reasons, and
//! highlights around edges.

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session};

fn scene(nodes: &str, clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}], "audio": []}}"#
    ))
}

#[test]
fn every_vertex_and_edge_is_a_part() {
    let s = scene(r#"{"id": "n", "type": "network", "props": {}}"#, "").unwrap();
    let info = s.info().unwrap();
    assert_eq!(info.nodes[0].parts, ["a", "b", "c", "a_b", "b_c", "c_a"]);
    // Clips address them; a part the network lacks is refused with the list.
    let err = scene(
        r#"{"id": "n", "type": "network", "props": {"edges": "x->y"}}"#,
        r#"{"id": "h", "type": "indicate", "node": "n", "part": "y_x"}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-part");
    assert!(err.hint.as_deref().unwrap_or("").contains("x_y"), "{err:?}");
}

#[test]
fn networks_and_charts_refuse_what_they_cannot_draw() {
    for (props, says) in [
        (r#"{"edges": "a--b"}"#, "not a vertex name"),
        (r#"{"edges": "a b"}"#, "no `-` or `->`"),
        (r#"{"edges": "a-b, a-b"}"#, "given twice"),
        (
            r#"{"vertices": "a, b", "edges": "a-c"}"#,
            "not one of the vertices",
        ),
        (r#"{"edges": "a-b", "root": "z"}"#, "root `z`"),
        (
            r#"{"edges": "a-b", "labels": "x"}"#,
            "1 labels for 2 vertices",
        ),
        (r#"{"edges": "a-b: \\frac{1}"}"#, "label of edge `a_b`"),
    ] {
        let err = scene(
            &format!(r#"{{"id": "n", "type": "network", "props": {props}}}"#),
            "",
        )
        .err()
        .unwrap_or_else(|| panic!("{props} accepted"));
        assert!(
            ["invalid", "tex"].contains(&err.code.as_str()) && err.message.contains(says),
            "{props}: {err:?}"
        );
    }
    for (props, says) in [
        (
            r#"{"values": [1, 2], "colors": "red, nope"}"#,
            "`nope` is not a colour",
        ),
        (
            r#"{"values": [1, 2], "labels": "a & b & c"}"#,
            "3 labels for 2 values",
        ),
    ] {
        let err = scene(
            &format!(r#"{{"id": "c", "type": "barChart", "props": {props}}}"#),
            "",
        )
        .err()
        .unwrap_or_else(|| panic!("{props} accepted"));
        assert!(
            err.code == "invalid" && err.message.contains(says),
            "{props}: {err:?}"
        );
    }
}

#[test]
fn new_nodes_start_valid() {
    let mut s = scene(
        r#"{"id": "c1", "type": "circle", "props": {}}, {"id": "c2", "type": "circle", "props": {"pos": [1, 0]}}"#,
        "",
    )
    .unwrap();
    for ty in ["network", "boolean", "barChart", "star", "ring", "sector"] {
        let tx = s.add_node_tx(ty, None).unwrap();
        s.apply(&tx).unwrap_or_else(|p| panic!("{ty}: {p:?}"));
    }
    // A boolean's two shapes are different ones.
    let doc = s.document();
    let b = doc.nodes.iter().find(|n| n.ty == "boolean").unwrap();
    assert_ne!(b.props.get("a"), b.props.get("b"));
}

#[test]
fn a_box_goes_around_a_level_edge() {
    let s = scene(
        r#"{"id": "n", "type": "network", "props": {"edges": "a-b", "layout": "grid", "width": 4, "height": 1}},
           {"id": "hl", "type": "box", "props": {"target": "n", "part": "a_b"}}"#,
        "",
    )
    .unwrap();
    let list = s.display_list(0, 1280, 720).unwrap();
    let points = |id: &str| -> Vec<[f64; 2]> {
        list.items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Stroke { node, path, .. } if node.as_str() == id => Some(path.clone()),
                _ => None,
            })
            .flat_map(|p| {
                p.0.into_iter().filter_map(|c| match c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => Some(p),
                    _ => None,
                })
            })
            .collect()
    };
    let around = points("hl");
    let (y0, y1) = around
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p[1]), b.max(p[1]))
        });
    // The edge runs level through the middle of the frame, inside the box.
    assert!(y1 - y0 > 4.0, "a box with height: {y0}..{y1}");
    assert!(y0 < 360.0 && y1 > 360.0);
}

#[test]
fn an_indicate_box_goes_around_a_level_edge() {
    // Indicate boxes measure the formula's marks, not drawn paths: a level
    // edge (a line mark with no height) still gets a box with height.
    let s = scene(
        r#"{"id": "n", "type": "network", "props": {"edges": "a-b", "layout": "grid", "width": 4, "height": 1}}"#,
        r#"{"id": "h", "type": "indicate", "node": "n", "part": "a_b", "style": "box", "frames": 20}"#,
    )
    .unwrap();
    let list = s.display_list(10, 1280, 720).unwrap();
    let ys: Vec<f64> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke {
                node, path, paint, ..
            } if node.as_str() == "n"
                && paint.rgba[0] > 0.9
                && paint.rgba[1] > 0.9
                && paint.rgba[2] < 0.1 =>
            {
                Some(path.clone())
            }
            _ => None,
        })
        .flat_map(|p| {
            p.0.into_iter().filter_map(|c| match c {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => Some(p[1]),
                _ => None,
            })
        })
        .collect();
    assert!(!ys.is_empty(), "a yellow box is drawn");
    let (y0, y1) = ys
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &y| {
            (a.min(y), b.max(y))
        });
    assert!(y1 - y0 > 4.0 && y0 < 360.0 && y1 > 360.0, "{y0}..{y1}");
}
