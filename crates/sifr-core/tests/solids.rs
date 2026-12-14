//! Solids in 3D views: their geometry, culling, edges, and how they hide
//! what is inside them.

use sifr_core::display::PathCmd;
use sifr_core::solids::{self, POLYHEDRA};
use sifr_core::space::V3;
use sifr_core::{DisplayItem, Session};

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

#[test]
fn the_regular_polyhedra_are_regular() {
    for (kind, sides, faces) in [
        ("tetrahedron", 3, 4),
        ("cube", 4, 6),
        ("octahedron", 3, 8),
        ("dodecahedron", 5, 12),
        ("icosahedron", 3, 20),
    ] {
        assert!(POLYHEDRA.contains(&kind));
        let body = solids::polyhedron(kind);
        assert_eq!(body.faces.len(), faces, "{kind}");
        let mut vertices: Vec<V3> = Vec::new();
        for f in &body.faces {
            assert_eq!(f.len(), sides, "{kind}");
            for p in f {
                assert!((len(*p) - 1.0).abs() < 1e-9, "{kind}: radius");
                if !vertices.iter().any(|q| len(sub(*q, *p)) < 1e-9) {
                    vertices.push(*p);
                }
            }
            // Planar, and wound counter-clockwise from outside.
            let n = cross(sub(f[1], f[0]), sub(f[2], f[0]));
            let centre = f
                .iter()
                .fold([0.0; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
            assert!(dot(n, centre) > 0.0, "{kind}: outward");
            for p in f {
                assert!(dot(n, sub(*p, f[0])).abs() < 1e-9, "{kind}: planar");
            }
        }
        let edge = len(sub(body.edges[0].0, body.edges[0].1));
        assert!(
            body.edges
                .iter()
                .all(|(a, b)| (len(sub(*a, *b)) - edge).abs() < 1e-9),
            "{kind}: edges"
        );
        // Euler: V - E + F = 2.
        assert_eq!(
            vertices.len() as i64 - body.edges.len() as i64 + faces as i64,
            2,
            "{kind}"
        );
    }
}

#[test]
fn every_solid_faces_outward() {
    for body in [
        solids::cuboid([1.0, 2.0, 3.0]),
        solids::ring_solid(5, 1.0, 2.0, 1.0, false),
        solids::ring_solid(24, 1.0, 2.0, 0.0, true),
        solids::sphere(1.0, 6),
    ] {
        for f in &body.faces {
            let n = cross(sub(f[1], f[0]), sub(f[2], f[0]));
            assert!(len(n) > 1e-12, "a face with no normal");
            let centre = f
                .iter()
                .fold([0.0; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
            assert!(dot(n, centre) > 0.0, "inward face {f:?}");
        }
    }
}

#[test]
fn turns_go_about_x_then_y_then_z() {
    let p = solids::turn([1.0, 0.0, 0.0], [0.0, 90.0, 90.0]);
    // About y: x goes to -z; then about z: -z stays.
    assert!(len(sub(p, [0.0, 0.0, -1.0])) < 1e-12, "{p:?}");
}

fn scene(view: &str, members: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "v", "type": "view3d", "props": {{{view}}}}}, {members}
        ], "beats": [{{"id": "b", "frames": 20, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn items(s: &Session, node: &str) -> Vec<DisplayItem> {
    s.display_list(0, 1280, 720)
        .unwrap()
        .items
        .into_iter()
        .filter(|i| matches!(i, DisplayItem::Fill { node: n, .. } | DisplayItem::Stroke { node: n, .. } if n.as_str() == node))
        .collect()
}

#[test]
fn an_opaque_cube_shows_its_front_faces_and_their_edges() {
    let s = scene(
        "",
        r#"{"id": "c", "type": "cube", "props": {"view": "v", "edges": "white"}}"#,
    );
    let drawn = items(&s, "c");
    let fills = drawn
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { .. }))
        .count();
    assert_eq!(fills, 3, "three faces turn to the camera");
    // Each face's seam stroke, then the 9 edges that border a seen face.
    let thin = |i: &&DisplayItem| matches!(i, DisplayItem::Stroke { width, .. } if (*width - 1.0).abs() < 1e-9);
    let edges = drawn
        .iter()
        .filter(|i| matches!(i, DisplayItem::Stroke { .. }) && !thin(i))
        .count();
    assert_eq!(edges, 9);
    // Seen through, the far faces are drawn too.
    let glass = scene(
        "",
        r##"{"id": "c", "type": "cube", "props": {"view": "v", "color": "#58c4dd80"}}"##,
    );
    let fills = items(&glass, "c")
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { .. }))
        .count();
    assert_eq!(fills, 6);
}

#[test]
fn a_solid_hides_what_is_inside_it() {
    // Looking along -x from +x, z up: screen x is y.
    let s = scene(
        r#""yaw": 0, "pitch": 0"#,
        r#"{"id": "c", "type": "cube", "props": {"view": "v"}},
           {"id": "ln", "type": "line3d", "props": {"view": "v", "from": [0, -1.5, 0], "to": [0, 1.5, 0]}},
           {"id": "in", "type": "point3d", "props": {"view": "v", "pos": [0, 0.2, 0]}},
           {"id": "out", "type": "point3d", "props": {"view": "v", "pos": [0.8, 0.2, 0]}}"#,
    );
    let line = items(&s, "ln");
    assert!(!line.is_empty());
    for item in &line {
        let DisplayItem::Stroke { path, .. } = item else {
            continue;
        };
        for cmd in &path.0 {
            if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = cmd {
                assert!(
                    (p[0] - 640.0).abs() >= 40.0 - 1e-6,
                    "line drawn inside the cube at {p:?}"
                );
            }
        }
    }
    assert!(items(&s, "in").is_empty(), "a point inside is hidden");
    assert!(!items(&s, "out").is_empty(), "a point in front shows");
}

#[test]
fn solids_grow_while_created() {
    let s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "v", "type": "view3d", "props": {"yaw": 0, "pitch": 0}},
            {"id": "c", "type": "cube", "props": {"view": "v", "size": [2, 2, 2]}}
        ], "beats": [{"id": "b", "frames": 20, "clips": [{"id": "k", "type": "create", "node": "v", "ease": "linear"}]}, {"id": "z", "frames": 5, "clips": []}], "audio": []}"#,
    )
    .unwrap();
    let width = |frame| {
        let xs: Vec<f64> = s
            .display_list(frame, 1280, 720)
            .unwrap()
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Fill { node, path, .. } if node.as_str() == "c" => Some(path),
                _ => None,
            })
            .flat_map(|p| {
                p.0.iter().filter_map(|c| match c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p[0]),
                    _ => None,
                })
            })
            .collect();
        xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
            - xs.iter().cloned().fold(f64::INFINITY, f64::min)
    };
    assert!((width(20) - 160.0).abs() < 1e-6, "{}", width(20));
    assert!((width(10) - 80.0).abs() < 1e-6, "{}", width(10));
}

fn width_of(s: &Session, frame: u32, node: &str) -> f64 {
    let xs: Vec<f64> = s
        .display_list(frame, 1280, 720)
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill { node: n, path, .. } if n.as_str() == node => Some(path),
            _ => None,
        })
        .flat_map(|p| {
            p.0.iter().filter_map(|c| match c {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p[0]),
                _ => None,
            })
        })
        .collect();
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
        - xs.iter().cloned().fold(f64::INFINITY, f64::min)
}

fn indicated(clips: &str, members: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "v", "type": "view3d", "props": {{"yaw": 0, "pitch": 0}}}}, {members}
        ], "beats": [{{"id": "b", "frames": 40, "clips": [{clips}]}}, {{"id": "z", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
}

#[test]
fn members_of_a_3d_view_pulse_in_3d() {
    let s = indicated(
        r#"{"id": "p", "type": "indicate", "node": "c", "ease": "linear"}"#,
        r#"{"id": "c", "type": "cube", "props": {"view": "v"}}"#,
    )
    .unwrap();
    // At its peak the cube is 1.2 times as wide and yellow; then it is
    // itself again.
    assert!((width_of(&s, 20, "c") / width_of(&s, 44, "c") - 1.2).abs() < 1e-9);
    let fill = |frame| {
        s.display_list(frame, 1280, 720)
            .unwrap()
            .items
            .iter()
            .find_map(|i| match i {
                DisplayItem::Fill { node, paint, .. } if node.as_str() == "c" => Some(paint.rgba),
                _ => None,
            })
            .unwrap()
    };
    assert!(fill(20)[0] > 0.6 && fill(20)[2] < 0.1, "{:?}", fill(20));
    assert_eq!(
        width_of(&s, 44, "c"),
        width_of(
            &indicated("", r#"{"id": "c", "type": "cube", "props": {"view": "v"}}"#).unwrap(),
            0,
            "c"
        )
    );
    // Copies take turns with a lag.
    let s = indicated(
        r#"{"id": "p", "type": "indicate", "node": "c", "lag": 1, "ease": "linear"}"#,
        r#"{"id": "c", "type": "cube", "props": {"view": "v", "repeat": 2, "pos": {"expr": "[0, 3 * i - 1.5, 0]"}, "size": [0.5, 0.5, 0.5]}}"#,
    )
    .unwrap();
    // 40 frames, two copies one after the other: the first peaks at 10.
    let w = width_of(&s, 10, "c");
    let rest = width_of(&s, 44, "c");
    assert!(w > rest + 1.0, "{w} vs {rest}");
}

#[test]
fn boxes_and_circles_go_around_3d_members_and_traces_are_refused() {
    let s = indicated(
        r#"{"id": "x", "type": "indicate", "node": "s", "style": "box"}"#,
        r#"{"id": "s", "type": "sphere", "props": {"view": "v", "radius": 0.5}}"#,
    )
    .unwrap();
    let strokes = s
        .display_list(20, 1280, 720)
        .unwrap()
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Stroke { node, width, .. } if node.as_str() == "s" && *width > 1.0))
        .count();
    assert!(strokes > 0, "the box");
    let err = indicated(
        r#"{"id": "x", "type": "indicate", "node": "s", "style": "trace"}"#,
        r#"{"id": "s", "type": "sphere", "props": {"view": "v"}}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("cannot be traced"), "{}", err.message);
}

fn morphing(members: &str, from: &str, to: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "v", "type": "view3d", "props": {{}}}}, {members}
        ], "beats": [{{"id": "go", "frames": 20, "clips": [{{"id": "m", "type": "morph", "from": "{from}", "to": "{to}", "ease": "linear"}}]}}, {{"id": "z", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

/// The box around the fills drawn for `node` (frame px).
fn fill_box(s: &Session, frame: u32, node: &str) -> [f64; 4] {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for item in s.display_list(frame, 1280, 720).unwrap().items {
        if let DisplayItem::Fill { node: n, path, .. } = item
            && n.as_str() == node
        {
            for c in &path.0 {
                if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = c {
                    b = [
                        b[0].min(p[0]),
                        b[1].min(p[1]),
                        b[2].max(p[0]),
                        b[3].max(p[1]),
                    ];
                }
            }
        }
    }
    b
}

#[test]
fn a_cube_swells_into_a_sphere_and_each_end_is_itself() {
    let members = r#"{"id": "c", "type": "cube", "props": {"view": "v", "size": [1.6, 1.6, 1.6], "rotate": [0, 0, 15]}},
        {"id": "s", "type": "sphere", "props": {"view": "v", "radius": 1.1, "color": "red"}}"#;
    let s = morphing(members, "c", "s");
    let at_rest = scene(
        "",
        r#"{"id": "c", "type": "cube", "props": {"view": "v", "size": [1.6, 1.6, 1.6], "rotate": [0, 0, 15]}}"#,
    );
    let (start, rest) = (fill_box(&s, 0, "c"), fill_box(&at_rest, 0, "c"));
    for k in 0..4 {
        assert!((start[k] - rest[k]).abs() < 1e-6, "{start:?} vs {rest:?}");
    }
    // At the end the morph's shape is the sphere's own: compare the solids'
    // faces directly.
    let state = s.evaluate(0).unwrap();
    let ctx = sifr_core::draw::DrawContext {
        scene: &state,
        view: sifr_core::draw::View::of(&state, 1280, 720),
        registry: &sifr_core::Registry::builtin(),
    };
    let geometry = |id: &str| {
        let n = state.node(id).unwrap();
        (ctx.registry.get(&n.ty).unwrap().geometry3d.unwrap())(&ctx, n)
    };
    let end = sifr_core::morph3d::morph(&geometry("c"), &geometry("s"), 1.0).unwrap();
    let corners = |prims: &[sifr_core::space::Prim3]| {
        let sifr_core::space::Prim3::Solid { faces, .. } = &prims[0] else {
            panic!()
        };
        let mut all: Vec<[i64; 3]> = faces
            .iter()
            .flatten()
            .map(|p| p.map(|c| (c * 1e6).round() as i64))
            .collect();
        all.sort();
        all.dedup();
        all
    };
    assert_eq!(corners(&end), corners(&geometry("s")));
}

#[test]
fn meshes_curves_and_points_morph_and_the_rest_crossfade() {
    // Two flat surfaces of one resolution: halfway, everything at z = 0.5.
    let s = morphing(
        r#"{"id": "a", "type": "surface", "props": {"view": "v", "fn": {"expr": "0"}, "resolution": [4, 4]}},
           {"id": "b", "type": "surface", "props": {"view": "v", "fn": {"expr": "1"}, "resolution": [4, 4]}}"#,
        "a",
        "b",
    );
    let mid = fill_box(&s, 10, "a");
    let (lo, hi) = (fill_box(&s, 0, "a"), fill_box(&s, 24, "b"));
    assert!(
        (mid[1] - (lo[1] + hi[1]) / 2.0).abs() < 1e-6,
        "{mid:?} {lo:?} {hi:?}"
    );
    // A point moves.
    let s = morphing(
        r#"{"id": "p", "type": "point3d", "props": {"view": "v", "pos": [0, -2, 0]}},
           {"id": "q", "type": "point3d", "props": {"view": "v", "pos": [0, 2, 0]}}"#,
        "p",
        "q",
    );
    let (a, m, b) = (
        fill_box(&s, 0, "p"),
        fill_box(&s, 10, "p"),
        fill_box(&s, 24, "q"),
    );
    assert!(((a[0] + b[0]) / 2.0 - m[0]).abs() < 1e-6);
    // A cube into a line: they crossfade (both drawn halfway).
    let s = morphing(
        r#"{"id": "c", "type": "cube", "props": {"view": "v"}},
           {"id": "l", "type": "line3d", "props": {"view": "v", "from": [0, -2, 0], "to": [0, 2, 0]}}"#,
        "c",
        "l",
    );
    let drawn = s.display_list(10, 1280, 720).unwrap();
    let has = |id: &str| {
        drawn.items.iter().any(|i| matches!(i, DisplayItem::Fill { node, .. } | DisplayItem::Stroke { node, .. } if node.as_str() == id))
    };
    assert!(has("c") && has("l"));
}

#[test]
fn morphs_stay_inside_their_view() {
    let err = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "v", "type": "view3d", "props": {}}, {"id": "w", "type": "view3d", "props": {}},
            {"id": "a", "type": "cube", "props": {"view": "v"}}, {"id": "b", "type": "cube", "props": {"view": "w"}}
        ], "beats": [{"id": "b1", "frames": 10, "clips": [{"id": "m", "type": "morph", "from": "a", "to": "b"}]}], "audio": []}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("same view"), "{}", err.message);
}
