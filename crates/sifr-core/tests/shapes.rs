//! Shapes, labels, attachment, transforms, path morphs, graph extras,
//! indicate clips and eases.

use sifr_core::draw::{self, DrawContext, Painter, View};
use sifr_core::{DisplayItem, DisplayList, Ease, Id, Op, Paint, Registry, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

/// A scene with these nodes and beats (JSON array bodies).
fn scene(nodes: &str, beats: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 60, "params": [], "nodes": [{nodes}], "beats": [{beats}], "audio": []}}"#
    ))
}

fn ok(nodes: &str, beats: &str) -> Session {
    scene(nodes, beats).unwrap_or_else(|p| panic!("{p:?}"))
}

fn node_of(item: &DisplayItem) -> Option<&Id> {
    match item {
        DisplayItem::Fill { node, .. }
        | DisplayItem::Stroke { node, .. }
        | DisplayItem::Image { node, .. }
        | DisplayItem::PushLayer { node, .. } => Some(node),
        DisplayItem::PopLayer => None,
    }
}

/// The fills and strokes of one node.
fn items_of(list: &DisplayList, id: &str) -> Vec<DisplayItem> {
    list.items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { .. } | DisplayItem::Stroke { .. }))
        .filter(|i| node_of(i).is_some_and(|n| n == id))
        .cloned()
        .collect()
}

/// Every path point (end points and control points) of one node.
fn points_of(list: &DisplayList, id: &str) -> Vec<[f64; 2]> {
    use sifr_core::display::PathCmd;
    let mut out = Vec::new();
    for item in items_of(list, id) {
        let (DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. }) = item else {
            continue;
        };
        for cmd in path.0 {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => out.push(p),
                PathCmd::QuadTo(c, p) => out.extend([c, p]),
                PathCmd::CubicTo(a, b, p) => out.extend([a, b, p]),
                PathCmd::Close => {}
            }
        }
    }
    out
}

fn bbox(points: &[[f64; 2]]) -> [f64; 4] {
    points.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], p| [x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])],
    )
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn every_type_can_be_added_validated_and_drawn() {
    let base = r#"
        {"id": "ax", "type": "axes", "props": {}},
        {"id": "f", "type": "plot", "props": {"axes": "ax", "fn": {"expr": "x^2/4"}}},
        {"id": "v3", "type": "view3d", "props": {}},
        {"id": "c0", "type": "circle", "props": {"pos": [-5, 2]}}"#;
    let registry = Registry::builtin();
    for ty in registry.types() {
        let mut s = ok(base, r#"{"id": "b1", "frames": 10, "clips": []}"#);
        let tx = s
            .add_node_tx(&ty.name, Some([1.0, 1.0]))
            .unwrap_or_else(|p| panic!("adding a {}: {p:?}", ty.name));
        let Op::AddNode { node, .. } = &tx.ops[0] else {
            panic!("expected addNode")
        };
        let id = node.id.clone();
        s.apply(&tx)
            .unwrap_or_else(|p| panic!("a new {} is invalid: {p:?}", ty.name));
        let list = s.display_list(0, W, H).unwrap();
        // A 3D view draws its members (under their ids), not itself; a
        // member is drawn by the view in the base scene.
        // A trail has no history on the first frame.
        let draws_itself =
            !ty.traces && (ty.geometry3d.is_some() || (ty.draw.is_some() && ty.name != "view3d"));
        if draws_itself {
            assert!(
                !items_of(&list, id.as_str()).is_empty(),
                "a new {} draws nothing",
                ty.name
            );
        }
        assert!(s.svg(0, W, H).unwrap().starts_with("<svg"));
        // Every drawn type can be created (drawn on) without failing.
        s.apply_json(&format!(
            r#"{{"op": "addClip", "beat": "b1", "clip": {{"id": "k", "type": "create", "node": "{id}"}}}}"#
        ))
        .unwrap();
        for f in 0..10 {
            s.display_list(f, W, H).unwrap();
        }
    }
}

#[test]
fn shapes_land_on_hand_computed_pixels() {
    // Default camera: 80 px per unit, origin at (640, 360), y up.
    let s = ok(
        r#"
        {"id": "a", "type": "arrow", "props": {"from": [-2, 0], "to": [2, 0]}},
        {"id": "r", "type": "rect", "props": {"pos": [1, 1], "size": [4, 2]}},
        {"id": "sq", "type": "rect", "props": {"size": [2, 2], "rotate": 45}},
        {"id": "c", "type": "circle", "props": {"pos": [-3, -1], "radius": 0.5}}"#,
        r#"{"id": "b1", "frames": 1, "clips": []}"#,
    );
    let list = s.display_list(0, W, H).unwrap();

    // The arrow is one filled outline: tail at x = -2, tip at x = 2, and a
    // head 0.35 long and 0.35 wide.
    let arrow = items_of(&list, "a");
    assert_eq!(arrow.len(), 1);
    assert!(matches!(arrow[0], DisplayItem::Fill { .. }));
    let [x0, y0, x1, y1] = bbox(&points_of(&list, "a"));
    assert!(close(x0, 480.0) && close(x1, 800.0), "{x0} {x1}");
    assert!(
        close(y0, 360.0 - 14.0) && close(y1, 360.0 + 14.0),
        "{y0} {y1}"
    );

    // A 4 x 2 rectangle centred on (1, 1): corners at x 560..880, y 200..360,
    // each one a path point.
    let rect = points_of(&list, "r");
    for corner in [
        [560.0, 200.0],
        [880.0, 200.0],
        [560.0, 360.0],
        [880.0, 360.0],
    ] {
        assert!(
            rect.iter()
                .any(|p| close(p[0], corner[0]) && close(p[1], corner[1])),
            "missing corner {corner:?} in {rect:?}"
        );
    }

    // A 2 x 2 square turned 45 degrees reaches sqrt(2) units out.
    let [x0, y0, x1, y1] = bbox(&points_of(&list, "sq"));
    let d = 80.0 * 2f64.sqrt();
    assert!(close(x0, 640.0 - d) && close(x1, 640.0 + d), "{x0} {x1}");
    assert!(close(y0, 360.0 - d) && close(y1, 360.0 + d), "{y0} {y1}");

    // A circle of radius 0.5 at (-3, -1).
    let [x0, y0, x1, y1] = bbox(&points_of(&list, "c"));
    assert!(
        close(x0, 400.0 - 40.0) && close(x1, 400.0 + 40.0),
        "{x0} {x1}"
    );
    assert!(
        close(y0, 440.0 - 40.0) && close(y1, 440.0 + 40.0),
        "{y0} {y1}"
    );
}

#[test]
fn a_path_morph_starts_and_ends_exactly_on_its_nodes() {
    let s = ok(
        r##"
        {"id": "c", "type": "circle", "props": {"fill": "#ff000080"}},
        {"id": "r", "type": "rect", "props": {"size": [3, 1], "color": "#00ff00", "rotate": 30}},
        {"id": "l", "type": "line", "props": {}},
        {"id": "p", "type": "polygon", "props": {"pos": [3, 0]}}"##,
        r#"{"id": "b1", "frames": 10, "clips": []},
           {"id": "b2", "frames": 30, "clips": [
               {"id": "m1", "type": "morph", "from": "c", "to": "r"},
               {"id": "m2", "type": "morph", "from": "l", "to": "p"}]},
           {"id": "b3", "frames": 10, "clips": []}"#,
    );
    // Progress 0 draws exactly what the frame before showed.
    let before = s.display_list(9, W, H).unwrap();
    let start = s.display_list(10, W, H).unwrap();
    assert_eq!(items_of(&before, "c"), items_of(&start, "c"));
    assert_eq!(items_of(&before, "l"), items_of(&start, "l"));
    assert!(items_of(&start, "r").is_empty());

    // Mid-morph: one blended shape per morph, between the two.
    let mid = s.display_list(25, W, H).unwrap();
    assert!(!items_of(&mid, "c").is_empty() && !items_of(&mid, "l").is_empty());

    // The morph function at progress 1 draws exactly the target (with the
    // target's rotation applied by the builder, as for a normal draw).
    let after = s.display_list(40, W, H).unwrap();
    let scene = s.evaluate(39).unwrap();
    let ctx = DrawContext {
        scene: &scene,
        view: View::of(&scene, W, H),
        registry: s.registry(),
    };
    let (mut items, mut regions) = (Vec::new(), Vec::new());
    draw::morph_shapes(
        &ctx,
        scene.node("l").unwrap(),
        scene.node("p").unwrap(),
        1.0,
        &mut Painter::new(Id::from("p"), &mut items, &mut regions),
    );
    let end = DisplayList {
        width: W,
        height: H,
        items,
    };
    assert_eq!(items_of(&end, "p"), items_of(&after, "p"));
}

#[test]
fn a_turned_shape_morphing_into_a_line_does_not_snap() {
    // The line has no `pos`: the blend must still start from the rect's
    // rotation and scale, and end with none.
    let s = ok(
        r#"
        {"id": "r", "type": "rect", "props": {"pos": [1, 1], "rotate": 45, "scale": 1.5}},
        {"id": "l", "type": "line", "props": {"from": [-3, -2], "to": [3, -2]}},
        {"id": "r2", "type": "rect", "props": {"pos": [1, 1], "rotate": 45, "scale": 1.5}}"#,
        r#"{"id": "b1", "frames": 10, "clips": []},
           {"id": "b2", "frames": 20, "clips": [{"id": "m", "type": "morph", "from": "r", "to": "l"}]},
           {"id": "b3", "frames": 10, "clips": [{"id": "m2", "type": "morph", "from": "l", "to": "r2"}]},
           {"id": "b4", "frames": 5, "clips": []}"#,
    );
    let before = s.display_list(9, W, H).unwrap();
    let start = s.display_list(10, W, H).unwrap();
    assert_eq!(items_of(&before, "r"), items_of(&start, "r"));
    // And back: near the end of the morph to the rect, the drawing is
    // nearly as wide as the turned, scaled rect (about 509 px), not the
    // unturned 4-unit rect (320 px).
    let width = |list: &DisplayList, id: &str| {
        let [x0, _, x1, _] = bbox(&points_of(list, id));
        x1 - x0
    };
    let target = width(&s.display_list(40, W, H).unwrap(), "r2");
    let near_end = width(&s.display_list(39, W, H).unwrap(), "l");
    assert!(
        (near_end - target).abs() < 0.05 * target,
        "{near_end} vs {target}"
    );
}

#[test]
fn morphs_stay_within_a_family() {
    let nodes = r#"
        {"id": "c", "type": "circle", "props": {}},
        {"id": "r", "type": "rect", "props": {}},
        {"id": "m", "type": "math", "props": {"src": "x"}},
        {"id": "t", "type": "text", "props": {"src": "x"}}"#;
    let morph = |from: &str, to: &str| {
        scene(
            nodes,
            &format!(
                r#"{{"id": "b1", "frames": 10, "clips": [{{"id": "k", "type": "morph", "from": "{from}", "to": "{to}"}}]}}"#
            ),
        )
    };
    assert!(morph("c", "r").is_ok());
    assert!(morph("m", "t").is_ok());
    let err = morph("c", "m").err().expect("should be refused");
    assert_eq!(err.code, "type-mismatch");
    assert!(
        err.message.contains("path") && err.message.contains("rect"),
        "{err:?}"
    );
}

#[test]
fn attached_nodes_follow_their_anchor_and_drag_by_offset() {
    let mut s = ok(
        r#"
        {"id": "d", "type": "dot", "props": {"pos": [0, 0]}},
        {"id": "lbl", "type": "text", "props": {"src": "P", "attach": "d", "offset": [0, 0.5]}},
        {"id": "seg", "type": "line", "props": {"from": [-1, -2], "to": [3, -2]}},
        {"id": "len", "type": "math", "props": {"src": "4", "attach": "seg", "offset": [0, -0.5]}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "d.pos", "to": [2, 1]}]},
           {"id": "b2", "frames": 5, "clips": []}"#,
    );
    let center = |s: &Session, f: u32, id: &str| {
        let [x0, y0, x1, y1] = bbox(&points_of(&s.display_list(f, W, H).unwrap(), id));
        [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
    };
    // The label moves with the dot: (0, 0.5) then (2, 1.5).
    let [x, _] = center(&s, 0, "lbl");
    assert!((x - 640.0).abs() < 1.0, "{x}");
    let [x, _] = center(&s, 12, "lbl");
    assert!((x - 800.0).abs() < 1.0, "{x}");
    // A line's anchor is its midpoint: (1, -2), so the label sits at x = 1.
    let [x, _] = center(&s, 0, "len");
    assert!((x - 720.0).abs() < 1.0, "{x}");

    // Its handle is `offset`, at the label's position, and dragging it sets
    // the offset from the anchor.
    let handles = s.handles(12, W, H).unwrap();
    let h = handles.iter().find(|h| h.node == "lbl").unwrap();
    assert_eq!(h.prop, "offset");
    assert!(close(h.pos[0], 800.0) && close(h.pos[1], 360.0 - 1.5 * 80.0));
    let tx = s
        .drag_tx("lbl", "offset", 12, W, H, [800.0 + 80.0, 360.0 - 80.0])
        .unwrap();
    s.apply(&tx).unwrap();
    let offset = s.document().node("lbl").unwrap().props["offset"].clone();
    assert_eq!(
        offset,
        sifr_core::Prop::Const(Value::Vector(vec![1.0, 0.0]))
    );
}

#[test]
fn attachment_is_checked() {
    let cycle = scene(
        r#"
        {"id": "a", "type": "text", "props": {"src": "a", "attach": "b"}},
        {"id": "b", "type": "text", "props": {"src": "b", "attach": "a"}}"#,
        "",
    )
    .err()
    .expect("should be refused");
    assert_eq!(cycle.code, "cycle");

    let to_plot = scene(
        r#"
        {"id": "ax", "type": "axes", "props": {}},
        {"id": "f", "type": "plot", "props": {"axes": "ax", "fn": {"expr": "x"}}},
        {"id": "a", "type": "text", "props": {"src": "a", "attach": "f"}}"#,
        "",
    )
    .err()
    .expect("should be refused");
    assert_eq!(to_plot.code, "invalid");
    assert!(to_plot.message.contains("no position"), "{to_plot:?}");
}

#[test]
fn choices_points_and_labels_are_validated() {
    let one = |node: &str| scene(node, "");

    let err = one(r#"{"id": "a", "type": "arrow", "props": {"tips": "middle"}}"#)
        .err()
        .expect("should be refused");
    assert_eq!(err.code, "invalid");
    assert!(err.message.contains("end, start, both"), "{err:?}");
    assert!(one(r#"{"id": "a", "type": "arrow", "props": {"tips": "both"}}"#).is_ok());

    let err = one(r#"{"id": "p", "type": "polygon", "props": {"points": [0, 0, 1]}}"#)
        .err()
        .expect("should be refused");
    assert_eq!(err.code, "invalid");
    assert!(err.message.contains("even"), "{err:?}");

    let err = one(r#"{"id": "t", "type": "text", "props": {"src": "a\u0001"}}"#)
        .err()
        .expect("should be refused");
    assert_eq!(err.code, "tex");

    // Points can be an expression of any even length, can be read when
    // constant, and tween to a list of the same length.
    let s = ok(
        r#"
        {"id": "d", "type": "dot", "props": {"pos": [2, 1]}},
        {"id": "p", "type": "polygon", "props": {"points": {"expr": "[0, 0, d.pos[0], d.pos[1], 1, 0]"}}},
        {"id": "q", "type": "polygon", "props": {"points": [0, 0, 1, 0, 0, 1, -1, 0]}},
        {"id": "r", "type": "dot", "props": {"pos": {"expr": "[q.points[2], q.points[3]]"}}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "q.points", "to": [0, 0, 2, 0, 0, 2, -2, 0]}]},
           {"id": "b2", "frames": 5, "clips": []}"#,
    );
    let scene_end = s.evaluate(12).unwrap();
    assert_eq!(
        scene_end.node("p").unwrap().prop("points"),
        Some(&Value::Vector(vec![0.0, 0.0, 2.0, 1.0, 1.0, 0.0]))
    );
    assert_eq!(
        scene_end.node("r").unwrap().prop("pos"),
        Some(&Value::Vector(vec![2.0, 0.0]))
    );
    let wrong_length = scene(
        r#"{"id": "q", "type": "polygon", "props": {"points": [0, 0, 1, 0, 0, 1]}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "q.points", "to": [0, 0, 2, 0]}]}"#,
    )
    .err().expect("should be refused");
    assert_eq!(wrong_length.code, "type-mismatch");
}

#[test]
fn graph_extras_follow_their_plot() {
    // Axes 8 x 6 units centred on the origin over x in [0, 4], y in [0, 3]:
    // 2 units per step, so axes (0, 0) is scene (-4, -3).
    let s = ok(
        r#"
        {"id": "ax", "type": "axes", "props": {"pos": [0, 0], "size": [8, 6], "xRange": [0, 4], "yRange": [0, 3]}},
        {"id": "f", "type": "plot", "props": {"axes": "ax", "fn": {"expr": "x/2"}}},
        {"id": "t", "type": "tangent", "props": {"plot": "f", "x": 2, "length": 2}},
        {"id": "ar", "type": "area", "props": {"plot": "f", "domain": [1, 3]}},
        {"id": "rs", "type": "riemann", "props": {"plot": "f", "domain": [0, 4], "count": 4, "sample": "right"}}"#,
        "",
    );
    let list = s.display_list(0, W, H).unwrap();
    let to_px = |x: f64, y: f64| {
        [
            640.0 + 80.0 * (-4.0 + 2.0 * x),
            360.0 - 80.0 * (-3.0 + 2.0 * y),
        ]
    };

    // The tangent to a line is the line itself, through (2, 1).
    let tangent = points_of(&list, "t");
    let mid = to_px(2.0, 1.0);
    let slope = |p: [f64; 2]| (p[1] - mid[1]) / (p[0] - mid[0]);
    for p in &tangent {
        assert!((slope(*p) - slope(to_px(4.0, 2.0))).abs() < 1e-6, "{p:?}");
    }

    // The area spans x 1..3 and reaches f(3) = 1.5 at the top.
    let [x0, y0, x1, y1] = bbox(&points_of(&list, "ar"));
    assert!(
        close(x0, to_px(1.0, 0.0)[0]) && close(x1, to_px(3.0, 0.0)[0]),
        "{x0} {x1}"
    );
    assert!(
        close(y1, to_px(0.0, 0.0)[1]) && close(y0, to_px(0.0, 1.5)[1]),
        "{y0} {y1}"
    );

    // Right-sampled rectangles: the last one is f(4) = 2 tall.
    let [_, y0, _, y1] = bbox(&points_of(&list, "rs"));
    assert!(
        close(y0, to_px(0.0, 2.0)[1]) && close(y1, to_px(0.0, 0.0)[1]),
        "{y0} {y1}"
    );
}

#[test]
fn indicate_swells_and_tints_then_leaves_no_trace() {
    let nodes = r##"{"id": "r", "type": "rect", "props": {"size": [2, 2], "fill": "#0000ff"}}"##;
    let plain = ok(nodes, r#"{"id": "b1", "frames": 61, "clips": []}"#);
    let s = ok(
        nodes,
        r#"{"id": "b1", "frames": 61, "clips": [{"id": "i", "type": "indicate", "node": "r", "frames": 60, "scale": 1.5}]}"#,
    );
    // Untouched at both ends of the clip.
    for f in [0, 60] {
        assert_eq!(
            s.display_list(f, W, H).unwrap(),
            plain.display_list(f, W, H).unwrap()
        );
    }
    // At the middle: 1.5 times the size, about the same centre, in yellow.
    let mid = s.display_list(30, W, H).unwrap();
    let [x0, y0, x1, y1] = bbox(&points_of(&mid, "r"));
    assert!(
        close(x0, 640.0 - 120.0) && close(x1, 640.0 + 120.0),
        "{x0} {x1}"
    );
    assert!(
        close(y0, 360.0 - 120.0) && close(y1, 360.0 + 120.0),
        "{y0} {y1}"
    );
    let yellow = Paint::parse("#ffff00").unwrap();
    for item in items_of(&mid, "r") {
        let (DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. }) = item else {
            continue;
        };
        assert_eq!(&paint.rgba[..3], &yellow.rgba[..3]);
    }
    // The scene reports it.
    let scene = s.evaluate(30).unwrap();
    assert_eq!(scene.emphasis.len(), 1);
    assert!(close(scene.emphasis[0].amount, 1.0));

    // Clip fields are checked.
    let err = scene_err(
        nodes,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "i", "type": "indicate", "node": "r", "scale": 0}]}"#,
    );
    assert_eq!(err.code, "invalid");
    let err = scene_err(
        nodes,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "i", "type": "create", "node": "r", "scale": 2}]}"#,
    );
    assert_eq!(err.code, "json");
}

fn scene_err(nodes: &str, beats: &str) -> sifr_core::Problem {
    scene(nodes, beats).err().expect("should be refused")
}

fn ease_name(ease: Ease) -> String {
    serde_json::to_value(ease)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// The lowest and highest an ease reaches, sampled finely.
fn ease_range(ease: Ease) -> (f64, f64) {
    (0..=2000)
        .map(|i| ease.apply(f64::from(i) / 2000.0))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        })
}

#[test]
fn eases_start_at_zero_and_end_at_one() {
    for ease in Ease::ALL {
        let name = ease_name(ease);
        assert_eq!(ease.apply(0.0), 0.0, "{name}(0)");
        assert_eq!(ease.apply(1.0), 1.0, "{name}(1)");
        // Outside [0, 1] progress is held at the ends.
        assert_eq!(ease.apply(-0.5), 0.0, "{name}(-0.5)");
        assert_eq!(ease.apply(1.5), 1.0, "{name}(1.5)");
        let (lo, hi) = ease_range(ease);
        assert!(lo.is_finite() && hi.is_finite(), "{name}");
        // Even the springiest stays near the two ends.
        assert!(lo > -0.4 && hi < 1.4, "{name}: {lo}..{hi}");
        // Each half is continuous: no step between neighbouring samples
        // (expo's tiny jump off 0 aside).
        for i in 1..2000 {
            let (a, b) = (
                ease.apply(f64::from(i) / 2000.0),
                ease.apply(f64::from(i + 1) / 2000.0),
            );
            assert!((b - a).abs() < 0.05, "{name} jumps at {i}: {a} -> {b}");
        }
    }
    assert!(close(Ease::DoubleSmooth.apply(0.5), 0.5));
    assert!(Ease::RushInto.apply(0.1) < 0.1 && Ease::RushInto.apply(0.9) < 0.9);
    assert!(Ease::RushFrom.apply(0.1) > 0.1 && Ease::RushFrom.apply(0.9) > 0.9);
    let (_, peak) = ease_range(Ease::Overshoot);
    assert!(peak > 1.05 && peak < 1.15, "{peak}");
}

#[test]
fn the_families_have_their_shapes() {
    // Ins start slowly, outs finish slowly, in-outs are symmetric about the
    // middle.
    let families = [
        (Ease::EaseInSine, Ease::EaseOutSine, Ease::EaseInOutSine),
        (Ease::EaseInQuad, Ease::EaseOutQuad, Ease::EaseInOutQuad),
        (Ease::EaseIn, Ease::EaseOut, Ease::EaseInOut),
        (Ease::EaseInQuart, Ease::EaseOutQuart, Ease::EaseInOutQuart),
        (Ease::EaseInQuint, Ease::EaseOutQuint, Ease::EaseInOutQuint),
        (Ease::EaseInExpo, Ease::EaseOutExpo, Ease::EaseInOutExpo),
        (Ease::EaseInCirc, Ease::EaseOutCirc, Ease::EaseInOutCirc),
        (Ease::EaseInBack, Ease::Overshoot, Ease::EaseInOutBack),
        (
            Ease::EaseInElastic,
            Ease::EaseOutElastic,
            Ease::EaseInOutElastic,
        ),
        (
            Ease::EaseInBounce,
            Ease::EaseOutBounce,
            Ease::EaseInOutBounce,
        ),
    ];
    for (ease_in, ease_out, in_out) in families {
        let name = ease_name(ease_in);
        assert!(ease_in.apply(0.25) < 0.25, "{name}");
        assert!(ease_out.apply(0.75) > 0.75, "{}", ease_name(ease_out));
        // An out is its in turned about the middle.
        for i in 0..=20 {
            let t = f64::from(i) / 20.0;
            assert!(
                (ease_out.apply(t) - (1.0 - ease_in.apply(1.0 - t))).abs() < 1e-9,
                "{name} at {t}"
            );
            assert!(
                (in_out.apply(t) + in_out.apply(1.0 - t) - 1.0).abs() < 1e-9,
                "{} at {t}",
                ease_name(in_out)
            );
        }
        assert!(close(in_out.apply(0.5), 0.5), "{}", ease_name(in_out));
    }
    // The springy ones pass the ends; the others stay between.
    assert!(ease_range(Ease::EaseInBack).0 < -0.05);
    assert!(ease_range(Ease::EaseOutElastic).1 > 1.3);
    assert!(ease_range(Ease::EaseInElastic).0 < -0.3);
    let (lo, hi) = ease_range(Ease::EaseOutBounce);
    assert!(lo >= 0.0 && hi <= 1.0 + 1e-12);
    // A bounce touches the end before it settles.
    assert!(close(Ease::EaseOutBounce.apply(1.0 / 2.75), 1.0));
    let smoother = Ease::Smoother.apply(0.1);
    assert!(smoother < Ease::Smooth.apply(0.1) && close(Ease::Smoother.apply(0.5), 0.5));
}

#[test]
fn ease_names_are_listed_and_family_names_are_read_as_their_twins() {
    let names: Vec<String> = Ease::ALL.into_iter().map(ease_name).collect();
    let unique: std::collections::BTreeSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
    for (name, ease) in names.iter().zip(Ease::ALL) {
        let back: Ease = serde_json::from_value(serde_json::json!(name)).unwrap();
        assert_eq!(back, ease);
    }
    // Ease::ALL is every ease: a wrong name is refused with the full list,
    // which is exactly ALL and the family names read as their twins.
    let aliases = [
        ("easeInCubic", Ease::EaseIn),
        ("easeOutCubic", Ease::EaseOut),
        ("easeInOutCubic", Ease::EaseInOut),
        ("easeOutBack", Ease::Overshoot),
    ];
    let err = scene_err(
        r#"{"id": "d", "type": "dot", "props": {}}"#,
        r#"{"id": "b", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "d.radius", "to": 1, "ease": "bounce"}]}"#,
    );
    let text = format!("{} {}", err.message, err.hint.clone().unwrap_or_default());
    let listed: std::collections::BTreeSet<&str> = text
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|w| *w != "bounce" && !w.contains(' '))
        .collect();
    let expected: std::collections::BTreeSet<&str> = names
        .iter()
        .map(String::as_str)
        .chain(aliases.iter().map(|(a, _)| *a))
        .collect();
    assert_eq!(listed, expected, "{text}");
    // The usual names of the cubic and back-out eases are read as Sifr's
    // and saved under them.
    for (alias, ease) in aliases {
        let read: Ease = serde_json::from_value(serde_json::json!(alias)).unwrap();
        assert_eq!(read, ease, "{alias}");
        let s = ok(
            r#"{"id": "d", "type": "dot", "props": {}}"#,
            &format!(
                r#"{{"id": "b", "frames": 10, "clips": [{{"id": "t", "type": "tween", "target": "d.radius", "to": 1, "ease": "{alias}"}}]}}"#
            ),
        );
        let saved = s.to_json();
        assert!(
            saved.contains(&format!("\"{}\"", ease_name(ease))),
            "{saved}"
        );
        assert!(!saved.contains(alias), "{saved}");
    }
}

#[test]
fn the_editor_offers_every_ease_in_order() {
    // The standalone engine ships without the editor. In a full checkout
    // a missing inspector is still an error.
    let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
    if !web.try_exists().unwrap() {
        return;
    }
    let ts = std::fs::read_to_string(web.join("src/editor/inspector.ts")).unwrap();
    let list = ts
        .split_once("const EASES = [")
        .and_then(|(_, rest)| rest.split_once("];"))
        .expect("EASES in inspector.ts")
        .0;
    let offered: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
    let all: Vec<String> = Ease::ALL.into_iter().map(ease_name).collect();
    assert_eq!(offered, all);
}

/// Every point of every item finite, every alpha and layer opacity within
/// 0 and 1.
fn assert_sane(list: &DisplayList, what: &str) {
    use sifr_core::display::PathCmd;
    let finite = |p: &[f64; 2]| p[0].is_finite() && p[1].is_finite();
    for item in &list.items {
        let path = match item {
            DisplayItem::Fill { path, paint, .. } => {
                assert!((0.0..=1.0).contains(&paint.alpha()), "{what}: {item:?}");
                path
            }
            DisplayItem::Stroke {
                path, paint, width, ..
            } => {
                assert!((0.0..=1.0).contains(&paint.alpha()), "{what}: {item:?}");
                assert!(width.is_finite() && *width >= 0.0, "{what}: {item:?}");
                path
            }
            DisplayItem::Image { path, opacity, .. } => {
                assert!((0.0..=1.0).contains(opacity), "{what}: {item:?}");
                path
            }
            DisplayItem::PushLayer { opacity, .. } => {
                assert!((0.0..=1.0).contains(opacity), "{what}: {item:?}");
                continue;
            }
            DisplayItem::PopLayer => continue,
        };
        for cmd in &path.0 {
            let ok = match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => finite(p),
                PathCmd::QuadTo(c, p) => finite(c) && finite(p),
                PathCmd::CubicTo(a, b, p) => finite(a) && finite(b) && finite(p),
                PathCmd::Close => true,
            };
            assert!(ok, "{what}: {item:?}");
        }
    }
}

#[test]
fn every_ease_draws_within_bounds_in_every_kind_of_clip() {
    let nodes = r##"
        {"id": "r", "type": "rect", "props": {"pos": [-4, 2], "fill": "#58c4dd"}},
        {"id": "eq", "type": "math", "props": {"src": "\\part{a}{x} + \\part{b}{y}", "pos": [0, 2]}},
        {"id": "c", "type": "circle", "props": {"pos": [4, 2]}},
        {"id": "m1", "type": "rect", "props": {"pos": [-4, -2]}},
        {"id": "m2", "type": "circle", "props": {"pos": [-3, -2]}},
        {"id": "g1", "type": "math", "props": {"src": "x^2", "pos": [0, -2]}},
        {"id": "g2", "type": "math", "props": {"src": "2x", "pos": [0.5, -2]}},
        {"id": "f1", "type": "rect", "props": {"pos": [3, -2]}},
        {"id": "f2", "type": "star", "props": {"pos": [3, -2]}},
        {"id": "d", "type": "dot", "props": {"pos": [0, 0], "radius": 0.2, "opacity": 0.5}},
        {"id": "t", "type": "text", "props": {"src": "look", "pos": [4, 0]}}"##;
    for ease in Ease::ALL {
        let e = ease_name(ease);
        let beats = format!(
            r#"{{"id": "b1", "frames": 12, "clips": [
                   {{"id": "k1", "type": "create", "node": "r", "ease": "{e}"}},
                   {{"id": "k2", "type": "create", "node": "eq", "style": "write", "ease": "{e}"}},
                   {{"id": "k3", "type": "create", "node": "eq", "part": "b", "style": "grow", "shift": [0, 1], "ease": "{e}"}},
                   {{"id": "k4", "type": "create", "node": "d", "style": "grow", "ease": "{e}"}}]}},
               {{"id": "b2", "frames": 12, "clips": [
                   {{"id": "x1", "type": "exit", "node": "c", "style": "fade", "shift": [1, 0], "ease": "{e}"}},
                   {{"id": "m", "type": "morph", "from": "m1", "to": "m2", "ease": "{e}"}},
                   {{"id": "mg", "type": "morph", "from": "g1", "to": "g2", "ease": "{e}"}},
                   {{"id": "mf", "type": "morph", "from": "f1", "to": "f2", "match": "crossfade", "ease": "{e}"}}]}},
               {{"id": "b3", "frames": 12, "clips": [
                   {{"id": "i1", "type": "indicate", "node": "t", "wiggle": 10, "ease": "{e}"}},
                   {{"id": "i2", "type": "indicate", "node": "eq", "part": "a", "style": "box", "ease": "{e}"}},
                   {{"id": "i3", "type": "indicate", "node": "r", "style": "spotlight", "ease": "{e}"}},
                   {{"id": "tw1", "type": "tween", "target": "d.pos", "to": [2, 1], "ease": "{e}"}},
                   {{"id": "tw2", "type": "tween", "target": "d.opacity", "to": 1, "ease": "{e}"}},
                   {{"id": "tw3", "type": "tween", "target": "d.radius", "to": 0.01, "ease": "{e}"}}]}},
               {{"id": "b4", "frames": 2, "clips": []}}"#
        );
        let s = ok(nodes, &beats);
        for f in 0..=37 {
            let list = s
                .display_list(f, W, H)
                .unwrap_or_else(|p| panic!("{e} at {f}: {p:?}"));
            assert_sane(&list, &format!("{e} at {f}"));
        }
        // A finished tween shows exactly its `to`.
        let state = s.evaluate(36).unwrap();
        let end = state.node("d").unwrap().prop("pos").cloned();
        assert_eq!(end, Some(Value::from([2.0, 1.0])), "{e}");
    }
}

const HEADS: [&str; 6] = ["triangle", "stealth", "open", "circle", "square", "bar"];

/// The box around where one node's paths actually run (curves sampled, not
/// their control points).
fn drawn_box(list: &DisplayList, id: &str) -> [f64; 4] {
    use sifr_core::display::PathCmd;
    let mut on = Vec::new();
    for item in items_of(list, id) {
        let (DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. }) = item else {
            continue;
        };
        let mut at = [0.0, 0.0];
        for cmd in path.0 {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                    on.push(p);
                    at = p;
                }
                PathCmd::QuadTo(c, p) => {
                    for k in 1..=16 {
                        let t = f64::from(k) / 16.0;
                        let m = |a: f64, b: f64, c: f64| {
                            (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * b + t * t * c
                        };
                        on.push([m(at[0], c[0], p[0]), m(at[1], c[1], p[1])]);
                    }
                    at = p;
                }
                PathCmd::CubicTo(a, b, p) => {
                    for k in 1..=16 {
                        let t = f64::from(k) / 16.0;
                        let s = 1.0 - t;
                        let m = |p0: f64, p1: f64, p2: f64, p3: f64| {
                            s * s * s * p0
                                + 3.0 * s * s * t * p1
                                + 3.0 * s * t * t * p2
                                + t * t * t * p3
                        };
                        on.push([m(at[0], a[0], b[0], p[0]), m(at[1], a[1], b[1], p[1])]);
                    }
                    at = p;
                }
                PathCmd::Close => {}
            }
        }
    }
    bbox(&on)
}

#[test]
fn every_head_draws_on_any_arrow() {
    // Bows of every size (none, too small to tell, past a half turn, past
    // the limit), tips of none, the default and longer than the arrow,
    // shafts thinner and far thicker than their heads.
    let arcs = [
        0.0, 1e-9, 0.5, 90.0, -90.0, 180.0, -180.0, 300.0, 340.0, 400.0, -1000.0,
    ];
    let mut nodes = Vec::new();
    let mut what = Vec::new();
    for head in HEADS {
        for dash in ["solid", "dashed", "dotted"] {
            for arc in arcs {
                for tips in ["end", "start", "both"] {
                    for tip in [None, Some(0.0), Some(5.0)] {
                        for width in [0.05, 1.0] {
                            let id = format!("n{}", nodes.len());
                            let tip = tip.map_or(String::new(), |t| format!(r#", "tip": {t}"#));
                            nodes.push(format!(
                                r#"{{"id": "{id}", "type": "arrow", "props": {{"from": [-1, 0.5], "to": [2, -0.5], "head": "{head}", "dash": "{dash}", "arc": {arc}, "tips": "{tips}", "width": {width}{tip}}}}}"#
                            ));
                            what.push(format!(
                                "{head} {dash} arc {arc} {tips} tip{tip} width {width}"
                            ));
                        }
                    }
                }
            }
        }
    }
    // Ends that meet draw nothing, whatever else is set.
    nodes.push(
        r#"{"id": "same", "type": "arrow", "props": {"from": [1, 1], "to": [1, 1], "arc": 90, "head": "circle"}}"#.into(),
    );
    let s = ok(&nodes.join(","), "");
    let list = s.display_list(0, W, H).unwrap();
    assert_sane(&list, "arrows");
    for (i, what) in what.iter().enumerate() {
        assert!(!points_of(&list, &format!("n{i}")).is_empty(), "{what}");
    }
    assert!(points_of(&list, "same").is_empty());
    // Vectors take heads too, and a line bows the same way.
    let s = ok(
        r#"{"id": "v", "type": "vector", "props": {"to": [2, 1], "head": "open"}},
           {"id": "l", "type": "line", "props": {"arc": 120, "dash": "dashed"}}"#,
        "",
    );
    let list = s.display_list(0, W, H).unwrap();
    assert_sane(&list, "vector and line");
    assert!(!points_of(&list, "v").is_empty() && !points_of(&list, "l").is_empty());
    // An unknown head is refused with the list.
    let err = scene_err(
        r#"{"id": "a", "type": "arrow", "props": {"head": "diamond"}}"#,
        "",
    );
    assert!(
        format!("{} {:?}", err.message, err.hint).contains("stealth"),
        "{err:?}"
    );
}

#[test]
fn a_positive_arc_turns_counter_clockwise_and_bows_to_the_right() {
    // Scene units are 80 px here, y down on the page.
    let px = |y: f64| 360.0 - 80.0 * y;
    for (ty, arc) in [
        ("line", 90.0),
        ("arrow", 90.0),
        ("line", -90.0),
        ("arrow", -90.0),
    ] {
        let s = ok(
            &format!(
                r#"{{"id": "a", "type": "{ty}", "props": {{"from": [-2, 0], "to": [2, 0], "arc": {arc}, "width": 0.02}}}}"#
            ),
            "",
        );
        let list = s.display_list(0, W, H).unwrap();
        let [x0, y0, x1, y1] = drawn_box(&list, "a");
        // A quarter turn over a chord of 4 bows out 2 (sqrt 2 - 1); the
        // arrow's head and width add a little.
        let sag = 2.0 * (2f64.sqrt() - 1.0);
        if arc > 0.0 {
            assert!(
                y0 > px(0.2) && (y1 - px(-sag)).abs() < 3.0,
                "{ty} {arc}: {y0}..{y1}"
            );
        } else {
            assert!(
                y1 < px(-0.2) && (y0 - px(sag)).abs() < 3.0,
                "{ty} {arc}: {y0}..{y1}"
            );
        }
        assert!(
            x0 > 640.0 - 80.0 * 2.2 && x1 < 640.0 + 80.0 * 2.2,
            "{ty} {arc}"
        );
    }
    // A straight `arc` of 0 is the plain segment.
    let s = ok(
        r#"{"id": "a", "type": "line", "props": {"from": [-2, 0], "to": [2, 0], "arc": 0}},
           {"id": "b", "type": "line", "props": {"from": [-2, 0], "to": [2, 0]}}"#,
        "",
    );
    let list = s.display_list(0, W, H).unwrap();
    assert_eq!(points_of(&list, "a"), points_of(&list, "b"));
}

#[test]
fn labels_sit_at_the_middle_of_a_bowed_line() {
    let s = ok(
        r#"{"id": "l", "type": "line", "props": {"from": [-2, 0], "to": [2, 0], "arc": 90}},
           {"id": "m", "type": "circle", "props": {"attach": "l", "radius": 0.1, "offset": [0, 0]}},
           {"id": "a", "type": "arrow", "props": {"from": [-2, 0], "to": [2, 0], "arc": -90}},
           {"id": "n", "type": "circle", "props": {"attach": "a", "radius": 0.1, "offset": [0, 0.5]}}"#,
        "",
    );
    let list = s.display_list(0, W, H).unwrap();
    let centre = |id: &str| {
        let [x0, y0, x1, y1] = bbox(&points_of(&list, id));
        [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
    };
    let sag = 2.0 * (2f64.sqrt() - 1.0);
    let [x, y] = centre("m");
    assert!(
        close(x, 640.0) && (y - (360.0 + 80.0 * sag)).abs() < 1e-6,
        "{x}, {y}"
    );
    let [x, y] = centre("n");
    assert!(
        close(x, 640.0) && (y - (360.0 - 80.0 * (sag + 0.5))).abs() < 1e-6,
        "{x}, {y}"
    );
}

#[test]
fn arrows_bend_and_change_heads_smoothly() {
    // Tweening the bow, and morphing a straight arrow into a bowed one with
    // another head.
    let s = ok(
        r#"{"id": "a", "type": "arrow", "props": {"from": [-3, 0], "to": [3, 0], "head": "stealth"}},
           {"id": "p", "type": "arrow", "props": {"from": [-3, 2], "to": [3, 2]}},
           {"id": "q", "type": "arrow", "props": {"from": [-3, 2], "to": [3, 2], "arc": -120, "head": "circle", "tips": "both"}}"#,
        r#"{"id": "b1", "frames": 50, "clips": [
               {"id": "t", "type": "tween", "target": "a.arc", "to": 250, "ease": "linear"},
               {"id": "m", "type": "morph", "from": "p", "to": "q"}]},
           {"id": "b2", "frames": 2, "clips": []}"#,
    );
    let mut last: Option<[f64; 4]> = None;
    for f in 0..=51 {
        let list = s.display_list(f, W, H).unwrap();
        assert_sane(&list, &format!("frame {f}"));
        let now = drawn_box(&list, "a");
        if let Some(prev) = last {
            // Five degrees a frame moves the arrow a little, never a jump,
            // even as the bow passes a half turn.
            let step = (0..4).map(|k| (now[k] - prev[k]).abs()).fold(0.0, f64::max);
            assert!(step < 40.0, "frame {f}: {prev:?} -> {now:?}");
        }
        last = Some(now);
        assert!(!points_of(&list, "p").is_empty() || !points_of(&list, "q").is_empty());
    }
}
