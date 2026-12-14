//! Groups that bend their members (`matrix`, `warp`, `bend`), the `plane`
//! grid, and complex numbers in expressions.

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session, Value};

const W: u32 = 1280;
const H: u32 = 720;

fn doc(group: &str, members: &str, clips: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "g", "type": "group", "props": {{{group}}}}},
            {members}
        ], "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}, {{"id": "hold", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

const MEMBERS: &str = r#"
    {"id": "d", "type": "dot", "props": {"group": "g", "pos": [2, 1]}},
    {"id": "v", "type": "vector", "props": {"group": "g", "to": [1, 2]}},
    {"id": "c", "type": "circle", "props": {"group": "g", "pos": [3, -2], "radius": 1}},
    {"id": "eq", "type": "math", "props": {"group": "g", "src": "x^2", "pos": [-4, 2]}},
    {"id": "lb", "type": "text", "props": {"src": "v", "attach": "v", "offset": [0.3, 0.3]}}"#;

/// Scene point to frame px at 1280x720 (80 px a unit).
fn px(p: [f64; 2]) -> [f64; 2] {
    [640.0 + 80.0 * p[0], 360.0 - 80.0 * p[1]]
}

fn items(s: &Session, frame: u32, node: &str) -> Vec<DisplayItem> {
    s.display_list(frame, W, H)
        .unwrap()
        .items
        .into_iter()
        .filter(|i| match i {
            DisplayItem::Fill { node: n, .. } | DisplayItem::Stroke { node: n, .. } => {
                n.as_str() == node
            }
            _ => false,
        })
        .collect()
}

fn points(items: &[DisplayItem]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for item in items {
        let (DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. }) = item else {
            continue;
        };
        for cmd in &path.0 {
            match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => out.push(p),
                PathCmd::QuadTo(c, p) => out.extend([c, p]),
                PathCmd::CubicTo(a, b, p) => out.extend([a, b, p]),
                PathCmd::Close => {}
            }
        }
    }
    out
}

fn bounds(s: &Session, frame: u32, node: &str) -> [f64; 4] {
    let pts = points(&items(s, frame, node));
    assert!(!pts.is_empty(), "{node} draws nothing");
    pts.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    )
}

fn centre(b: [f64; 4]) -> [f64; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

fn near(a: [f64; 2], b: [f64; 2], tolerance: f64) -> bool {
    (a[0] - b[0]).abs() < tolerance && (a[1] - b[1]).abs() < tolerance
}

#[test]
fn a_matrix_moves_rigid_nodes_and_bends_the_rest() {
    // A shear: x' = x + y, y' = y (the order of [a, b, c, d] matters).
    let s = doc(r#""matrix": [1, 1, 0, 1]"#, MEMBERS, "");
    let plain = doc("", MEMBERS, "");
    // The dot moves from (2, 1) to (3, 1) and stays round.
    let (d, d0) = (bounds(&s, 0, "d"), bounds(&plain, 0, "d"));
    assert!(near(centre(d), px([3.0, 1.0]), 1e-6), "{d:?}");
    assert!((d[2] - d[0] - (d0[2] - d0[0])).abs() < 1e-9);
    // The vector's tip goes to (3, 2); its head keeps its size.
    let v = bounds(&s, 0, "v");
    assert!((v[2] - px([3.0, 2.0])[0]).abs() < 1.0 && (v[1] - px([3.0, 2.0])[1]).abs() < 1.0);
    // The formula moves to (-2, 2), upright and the same size.
    let (eq, eq0) = (bounds(&s, 0, "eq"), bounds(&plain, 0, "eq"));
    assert!(near([eq[0] - eq0[0], eq[1] - eq0[1]], [160.0, 0.0], 1e-6));
    assert!((eq[2] - eq[0] - (eq0[2] - eq0[0])).abs() < 1e-9);
    // The circle bends into a slanted ellipse around (1, -2), wider than
    // the circle and as tall.
    let (c, c0) = (bounds(&s, 0, "c"), bounds(&plain, 0, "c"));
    assert!(near(centre(c), px([1.0, -2.0]), 1.0), "{c:?}");
    assert!(c[2] - c[0] > (c0[2] - c0[0]) * 1.3);
    assert!(((c[3] - c[1]) - (c0[3] - c0[1])).abs() < 1.0);
    // The label follows the vector's bent middle, (0.5, 1) -> (1.5, 1),
    // plus its offset, unbent.
    let lb = centre(bounds(&s, 0, "lb"));
    let lb0 = centre(bounds(&plain, 0, "lb"));
    assert!(
        near([lb[0] - lb0[0], lb[1] - lb0[1]], [80.0, 0.0], 1e-6),
        "{lb:?}"
    );
}

#[test]
fn bend_runs_a_matrix_from_none_to_all() {
    let none = doc(r#""matrix": [1, 1, 0, 1], "bend": 0"#, MEMBERS, "");
    assert_eq!(
        none.display_list(0, W, H).unwrap(),
        doc("", MEMBERS, "").display_list(0, W, H).unwrap()
    );
    let half = doc(r#""matrix": [1, 1, 0, 1], "bend": 0.5"#, MEMBERS, "");
    assert!(near(centre(bounds(&half, 0, "d")), px([2.5, 1.0]), 1e-6));
    // Tweening the bend animates it.
    let tween = doc(
        r#""matrix": [1, 1, 0, 1], "bend": 0"#,
        MEMBERS,
        r#"{"id": "k", "type": "tween", "target": "g.bend", "to": 1, "ease": "linear"}"#,
    );
    assert!(near(centre(bounds(&tween, 10, "d")), px([2.5, 1.0]), 1e-6));
    assert!(near(centre(bounds(&tween, 20, "d")), px([3.0, 1.0]), 1e-6));
    // So does tweening the matrix itself.
    let tween = doc(
        "",
        MEMBERS,
        r#"{"id": "k", "type": "tween", "target": "g.matrix", "to": [1, 0, 0, 3], "ease": "linear"}"#,
    );
    assert!(near(centre(bounds(&tween, 10, "d")), px([2.0, 2.0]), 1e-6));
}

#[test]
fn the_group_frame_applies_after_the_bend() {
    // Matrix first, then the group's move and scale.
    let s = doc(
        r#""matrix": [1, 1, 0, 1], "pos": [-1, 0], "scale": 2"#,
        MEMBERS,
        "",
    );
    assert!(near(centre(bounds(&s, 0, "d")), px([5.0, 2.0]), 1e-6));
}

const WARP: &str = r#""warp": {"expr": "cmul([x, y], [x, y]) / 2"}"#;

#[test]
fn a_warp_bends_lines_into_curves() {
    let s = doc(
        WARP,
        r#"{"id": "d", "type": "dot", "props": {"group": "g", "pos": [1, 1]}},
           {"id": "ln", "type": "line", "props": {"group": "g", "from": [-2, 1], "to": [2, 1]}}"#,
        "",
    );
    // (1 + i)^2 / 2 = i.
    assert!(near(centre(bounds(&s, 0, "d")), px([0.0, 1.0]), 1e-6));
    // The line y = 1 becomes the parabola x = (t^2 - 1) / 2, y = t: it
    // passes through (-1/2, 0)... at its middle and ends at (3/2, +-2).
    let pts = points(&items(&s, 0, "ln"));
    assert!(pts.len() > 20, "split into pieces: {}", pts.len());
    for t in [-2.0f64, -0.5, 0.0, 1.0, 2.0] {
        let want = px([(t * t - 1.0) / 2.0, t]);
        let closest = pts
            .iter()
            .map(|p| (p[0] - want[0]).hypot(p[1] - want[1]))
            .fold(f64::INFINITY, f64::min);
        assert!(closest < 2.0, "t = {t}: {closest} px away");
    }
}

#[test]
fn a_warp_breaks_at_its_poles() {
    let s = doc(
        r#""warp": {"expr": "cdiv([1, 0], [x, y])"}"#,
        r#"{"id": "pl", "type": "plane", "props": {"group": "g", "xRange": [-3, 3], "yRange": [-3, 3], "faint": 0}}"#,
        "",
    );
    let pts = points(&items(&s, 0, "pl"));
    assert!(pts.len() > 100);
    assert!(
        pts.iter()
            .all(|p| p[0].is_finite() && p[1].is_finite() && p[0].abs() < 1e6)
    );
}

#[test]
fn handles_sit_where_bent_nodes_are_drawn_and_drag_back_through_the_bend() {
    let s = doc(r#""matrix": [1, 1, 0, 1]"#, MEMBERS, "");
    let h = s
        .handles(0, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == "d")
        .unwrap();
    assert!(near(h.pos, px([3.0, 1.0]), 1e-9));
    // Dropped where (4, 1) is drawn, the dot's own position becomes (3, 1).
    let mut s2 = doc(r#""matrix": [1, 1, 0, 1]"#, MEMBERS, "");
    let tx = s2.drag_tx("d", "pos", 0, W, H, px([4.0, 1.0])).unwrap();
    s2.apply(&tx).unwrap();
    assert_eq!(
        s2.document().node("d").unwrap().props.get("pos"),
        Some(&sifr_core::document::Prop::Const(Value::Vector(vec![
            3.0, 1.0
        ])))
    );
    // Through a warp, by solving for the point that lands there.
    let warp = r#""warp": {"expr": "[x + 0.2 * sin(y), y + 0.2 * sin(x)]"}"#;
    let mut s3 = doc(warp, MEMBERS, "");
    let tx = s3.drag_tx("d", "pos", 0, W, H, px([1.0, 1.0])).unwrap();
    s3.apply(&tx).unwrap();
    let state = s3.evaluate(0).unwrap();
    let Some(Value::Vector(p)) = state.node("d").unwrap().prop("pos") else {
        panic!()
    };
    let landed = [p[0] + 0.2 * p[1].sin(), p[1] + 0.2 * p[0].sin()];
    assert!(near(landed, [1.0, 1.0], 0.13), "{p:?} lands at {landed:?}");
    // A matrix that flattens the plane cannot be dragged through.
    let flat = doc(r#""matrix": [1, 1, 1, 1]"#, MEMBERS, "");
    let err = flat
        .drag_tx("d", "pos", 0, W, H, px([1.0, 0.0]))
        .unwrap_err();
    assert_eq!(err.code, "not-draggable");
}

#[test]
fn boxes_go_around_bent_nodes_and_morphs_between_them_crossfade() {
    let s = doc(
        r#""matrix": [1, 1, 0, 1]"#,
        r#"{"id": "c", "type": "circle", "props": {"group": "g", "pos": [3, -2], "radius": 1}},
           {"id": "r", "type": "rect", "props": {"group": "g", "pos": [-2, -2]}},
           {"id": "bx", "type": "box", "props": {"target": "c", "padding": 0}}"#,
        r#"{"id": "m", "type": "morph", "from": "c", "to": "r"}"#,
    );
    // At the start the morph shows the bent circle, and the box is around it.
    let (c, bx) = (bounds(&s, 1, "c"), bounds(&s, 1, "bx"));
    assert!(
        bx[0] <= c[0] + 3.0 && bx[2] >= c[2] - 3.0,
        "{bx:?} around {c:?}"
    );
    // Halfway, both ends are drawn (faded).
    assert!(!items(&s, 10, "c").is_empty() && !items(&s, 10, "r").is_empty());
}

#[test]
fn the_plane_draws_on_and_layout_checks_pass_over_it() {
    let s = doc(
        "",
        r#"{"id": "pl", "type": "plane", "props": {}},
           {"id": "eq", "type": "math", "props": {"src": "x = 1"}}"#,
        r#"{"id": "k", "type": "create", "node": "pl"}"#,
    );
    // Every line draws on from its start: halfway, half the length shows.
    let length = |frame| -> f64 {
        items(&s, frame, "pl")
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Stroke { path, .. } => Some(path),
                _ => None,
            })
            .flat_map(|p| p.0.windows(2))
            .map(|w| match (w[0], w[1]) {
                (PathCmd::MoveTo(a) | PathCmd::LineTo(a), PathCmd::LineTo(b)) => {
                    (b[0] - a[0]).hypot(b[1] - a[1])
                }
                _ => 0.0,
            })
            .sum()
    };
    let (half, full) = (length(10), length(20));
    assert!((half / full - 0.5).abs() < 0.01, "{half} of {full}");
    // Three strokes: faint lines, grid lines and the axes.
    assert_eq!(items(&s, 20, "pl").len(), 3);
    let findings = sifr_core::lint::lint(&s, &Default::default()).unwrap();
    assert!(findings.is_empty(), "{findings:?}");
    let types = sifr_core::Registry::builtin().describe();
    let ty = |name: &str| types.iter().find(|t| t.name == name).unwrap();
    assert!(ty("plane").backdrop && ty("dot").rigid && !ty("circle").rigid);
}

fn value(expr: &str) -> Value {
    let s = Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "d", "type": "dot", "props": {{"pos": {{"expr": "{expr}"}}}}}}
        ], "beats": [{{"id": "b", "frames": 1, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{expr}: {p:?}"));
    s.evaluate(0)
        .unwrap()
        .node("d")
        .unwrap()
        .prop("pos")
        .unwrap()
        .clone()
}

#[test]
fn complex_numbers_in_expressions() {
    let close = |expr: &str, want: [f64; 2]| {
        let Value::Vector(v) = value(expr) else {
            panic!("{expr}")
        };
        assert!(near([v[0], v[1]], want, 1e-12), "{expr} = {v:?}");
    };
    close("cmul([1, 2], [3, 4])", [-5.0, 10.0]);
    close("cdiv([-5, 10], [3, 4])", [1.0, 2.0]);
    close("conj([1, 2])", [1.0, -2.0]);
    close("cexp([0, pi])", [-1.0, 0.0]);
    close("cln([-1, 0])", [0.0, std::f64::consts::PI]);
    close("csqrt([-4, 0])", [0.0, 2.0]);
    close("cpow([0, 1], 2)", [-1.0, 0.0]);
    close("cpow([0, 0], 3)", [0.0, 0.0]);
    close("cpow([2, 0], [0, 0])", [1.0, 0.0]);
    close("csin([pi / 2, 0])", [1.0, 0.0]);
    close("ccos([0, 0])", [1.0, 0.0]);
    close("[carg([0, 2]), 0]", [std::f64::consts::FRAC_PI_2, 0.0]);
    let err = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "d", "type": "dot", "props": {"pos": {"expr": "cmul(1, [1, 2])"}}}
        ], "beats": [], "audio": []}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("[re, im]"), "{}", err.message);
}

#[test]
fn a_plane_under_captions_is_not_a_layout_problem() {
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "pl", "type": "plane", "props": {}}
        ], "beats": [{"id": "b", "frames": 30, "caption": "A grid behind the words.", "clips": []}], "audio": []}"#,
    )
    .unwrap();
    let findings = sifr_core::lint::lint(&s, &Default::default()).unwrap();
    assert!(findings.is_empty(), "{findings:?}");
}
