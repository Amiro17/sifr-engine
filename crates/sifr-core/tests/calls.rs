//! Calling another node's function in an expression: `parabola.fn(a)`.

use sifr_core::{Session, Value};

fn scene(params: &str, extra: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{params}], "nodes": [
            {{"id": "ax", "type": "axes", "props": {{"xRange": [-3, 3], "yRange": [-1, 9]}}}},
            {{"id": "p", "type": "plot", "props": {{"axes": "ax", "fn": {{"expr": "k * x^2"}}}}}}
            {extra}
        ], "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
}

const PARAMS: &str = r#"{"id": "a", "value": 1.5}, {"id": "k", "value": 0.5}"#;
const DOT: &str =
    r#", {"id": "d", "type": "dot", "props": {"axes": "ax", "pos": {"expr": "[a, p.fn(a)]"}}}"#;

#[test]
fn a_dot_rides_a_plot_by_calling_its_function() {
    let s = scene(PARAMS, DOT).unwrap();
    let state = s.evaluate(0).unwrap();
    assert_eq!(
        state.node("d").unwrap().prop("pos"),
        Some(&Value::Vector(vec![1.5, 0.5 * 1.5 * 1.5]))
    );
}

#[test]
fn dragging_it_solves_for_the_argument_only() {
    let mut s = scene(PARAMS, DOT).unwrap();
    let h = s
        .handles(0, 1280, 720)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == "d")
        .unwrap();
    assert!(h.expression);
    // Drag towards where x = 2 is drawn on the curve.
    let probe = scene(r#"{"id": "a", "value": 2}, {"id": "k", "value": 0.5}"#, DOT).unwrap();
    let target = probe
        .handles(0, 1280, 720)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == "d")
        .unwrap()
        .pos;
    let tx = s.drag_tx("d", "pos", 0, 1280, 720, target).unwrap();
    s.apply(&tx).unwrap();
    let params = &s.document().params;
    assert!(
        (params[0].value.as_number().unwrap() - 2.0).abs() < 1e-6,
        "a solved"
    );
    assert_eq!(params[1].value, Value::Number(0.5), "k untouched");
}

#[test]
fn loops_through_a_call_are_cycles() {
    let err = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "ax", "type": "axes", "props": {}},
            {"id": "p", "type": "plot", "props": {"axes": "ax", "fn": {"expr": "x + d.pos[0]"}}},
            {"id": "d", "type": "dot", "props": {"pos": {"expr": "[1, p.fn(1)]"}}}
        ], "beats": [{"id": "b", "frames": 10, "clips": []}], "audio": []}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "cycle");
}

#[test]
fn calls_are_checked() {
    let bad = |pos: &str| {
        scene(
            PARAMS,
            &format!(r#", {{"id": "d", "type": "dot", "props": {{"pos": {{"expr": "{pos}"}}}}}}"#),
        )
        .err()
        .expect("refused")
        .message
    };
    assert!(bad("[a, p.fn(a, 2)]").contains("takes 1 argument (x), found 2"));
    assert!(bad("[a, p.width(a)]").contains("not a function"));
    assert!(bad("[a, p.fn]").contains("is a function: call it, as in `p.fn(x)`"));
    assert!(bad("[a, p.fn([1, 2])]").contains("takes numbers"));
    // A function may not call another node's function.
    let err = scene(
        PARAMS,
        r#", {"id": "q", "type": "plot", "props": {"axes": "ax", "fn": {"expr": "p.fn(x) + 1"}}}"#,
    )
    .err()
    .expect("refused");
    assert!(
        err.message.contains("cannot call another node's function"),
        "{}",
        err.message
    );
}

#[test]
fn vector_functions_give_vectors() {
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [{"id": "s", "value": 2}], "nodes": [
            {"id": "v", "type": "view3d", "props": {}},
            {"id": "h", "type": "curve3d", "props": {"view": "v", "fn": {"expr": "[cos(t), sin(t), t / 4]"}}},
            {"id": "pt", "type": "point3d", "props": {"view": "v", "pos": {"expr": "h.fn(s)"}}}
        ], "beats": [{"id": "b", "frames": 10, "clips": []}], "audio": []}"#,
    )
    .unwrap();
    let pos = s
        .evaluate(0)
        .unwrap()
        .node("pt")
        .unwrap()
        .prop("pos")
        .cloned();
    assert_eq!(pos, Some(Value::Vector(vec![2f64.cos(), 2f64.sin(), 0.5])));
}
