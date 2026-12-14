//! Meshes: hulls wherever the points are, listed faces, flat and open
//! bodies, refusals, moving corners and morphs.

use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(nodes: &str, beats: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [{{"id": "a", "value": 1}}], "nodes": [{nodes}], "beats": [{beats}], "audio": []}}"#
    ))
}

fn ok(nodes: &str, beats: &str) -> Session {
    scene(nodes, beats).unwrap_or_else(|p| panic!("{p:?}"))
}

/// A view and one mesh `m` with these props (JSON, without the braces).
fn mesh(view: &str, props: &str) -> Session {
    ok(
        &format!(
            r##"{{"id": "v", "type": "view3d", "props": {{{view}}}}},
               {{"id": "m", "type": "mesh", "props": {{"view": "v", {props}}}}}"##
        ),
        "",
    )
}

/// What is drawn for node `id` at `frame`: its fills and its strokes.
fn drawn(s: &Session, id: &str, frame: u32) -> (Vec<String>, Vec<f64>) {
    let list = s.display_list(frame, W, H).unwrap();
    let mut fills = Vec::new();
    let mut strokes = Vec::new();
    for item in &list.items {
        match item {
            DisplayItem::Fill { node, path, .. } if node == id => fills.push(format!("{path:?}")),
            DisplayItem::Stroke { node, width, .. } if node == id => strokes.push(*width),
            _ => {}
        }
    }
    (fills, strokes)
}

fn fills(s: &Session, id: &str) -> usize {
    drawn(s, id, 0).0.len()
}

/// A box from the origin to (2, 1, 1): the origin is one of its corners.
const BOX: &str = "0,0,0, 2,0,0, 2,1,0, 0,1,0, 0,0,1, 2,0,1, 2,1,1, 0,1,1";

#[test]
fn a_hull_wraps_points_wherever_the_origin_is() {
    // Seen through, all six faces are drawn; opaque, the three that face
    // the camera.
    let through = mesh(
        "",
        &format!(r##""vertices": [{BOX}], "color": "#58c4dd80""##),
    );
    assert_eq!(fills(&through, "m"), 6);
    let opaque = mesh("", &format!(r#""vertices": [{BOX}]"#));
    assert_eq!(fills(&opaque, "m"), 3);
    // Far from the origin, and around it: the same body.
    for shift in [-20.0, -1.0, 7.5] {
        let moved: Vec<String> = BOX
            .split(',')
            .map(|c| (c.trim().parse::<f64>().unwrap() + shift).to_string())
            .collect();
        let s = mesh(
            "",
            &format!(
                r##""vertices": [{}], "color": "#58c4dd80", "pos": [{}, {}, {}]"##,
                moved.join(","),
                -shift,
                -shift,
                -shift
            ),
        );
        assert_eq!(fills(&s, "m"), 6, "shifted by {shift}");
    }
    // Each face of the box has four corners: a move, three lines, a close.
    let (paths, _) = drawn(&through, "m", 0);
    assert!(
        paths.iter().all(|p| p.matches("LineTo").count() == 3),
        "{paths:?}"
    );
}

#[test]
fn points_inside_on_a_face_or_repeated_take_no_part() {
    let plain = mesh(
        "",
        &format!(r##""vertices": [{BOX}], "color": "#58c4dd80""##),
    );
    // Inside the body, in the middle of the bottom face, half way along an
    // edge, and a corner given twice.
    let extra = mesh(
        "",
        &format!(
            r##""vertices": [{BOX}, 1,0.5,0.5, 1,0.5,0, 1,0,0, 2,1,1], "color": "#58c4dd80""##
        ),
    );
    let (mut a, _) = drawn(&plain, "m", 0);
    let (mut b, _) = drawn(&extra, "m", 0);
    a.sort();
    b.sort();
    assert_eq!(a, b);
}

#[test]
fn flat_points_make_one_outline_that_hides_nothing() {
    let nodes = |pitch: f64| {
        format!(
            r##"{{"id": "v", "type": "view3d", "props": {{"pitch": {pitch}}}}},
               {{"id": "m", "type": "mesh", "props": {{"view": "v", "vertices": [-1,-1,0, 1,-1,0, 1,1,0, -1,1,0, 0,0,0]}}}},
               {{"id": "l", "type": "line3d", "props": {{"view": "v", "from": [0, 0, -2], "to": [0, 0, 2]}}}}"##
        )
    };
    // Seen from above and from below, the one square; the line through it
    // keeps all twelve of its pieces.
    for pitch in [35.0, -35.0] {
        let s = ok(&nodes(pitch), "");
        let (paths, _) = drawn(&s, "m", 0);
        assert_eq!(paths.len(), 1, "pitch {pitch}");
        assert_eq!(paths[0].matches("LineTo").count(), 3);
        assert_eq!(drawn(&s, "l", 0).1.len(), 12, "pitch {pitch}");
    }
    // Along a line there is nothing to draw, and that is not an error.
    let s = mesh("", r#""vertices": [0,0,0, 1,1,1, 2,2,2, 3,3,3]"#);
    assert_eq!(fills(&s, "m"), 0);
}

#[test]
fn listed_faces_that_close_up_convex_act_as_a_solid() {
    let with = |faces: &str| {
        ok(
            &format!(
                r##"{{"id": "v", "type": "view3d", "props": {{}}}},
                   {{"id": "m", "type": "mesh", "props": {{"view": "v", "faces": "{faces}"}}}},
                   {{"id": "l", "type": "line3d", "props": {{"view": "v", "from": [-3, 0.1, 0.05], "to": [3, 0.1, 0.05]}}}}"##
            ),
            "",
        )
    };
    // The default tetrahedron, its faces wound either way round.
    let solid = with("0 1 2, 0 3 1, 0 2 3, 1 3 2");
    let shown = fills(&solid, "m");
    assert!((1..=3).contains(&shown), "{shown} faces face the camera");
    // The line through it loses what is inside.
    assert!(drawn(&solid, "l", 0).1.len() < 12);
    // One face short it is open: every face is drawn, from both sides, and
    // it hides nothing.
    let open = with("0 1 2, 0 3 1, 0 2 3");
    assert_eq!(fills(&open, "m"), 3);
    assert_eq!(drawn(&open, "l", 0).1.len(), 12);
}

#[test]
fn edges_are_drawn_in_their_colour_for_solid_and_open_bodies() {
    // A seam between opaque faces is a hairline; an edge is 0.04 units.
    let edge = |s: &Session| drawn(s, "m", 0).1.iter().filter(|w| **w > 2.0).count();
    let solid = mesh(
        "",
        &format!(r##""vertices": [{BOX}], "edges": "#ffffff", "edgeWidth": 0.04"##),
    );
    assert_eq!(edge(&solid), 9, "the nine edges of the three faces seen");
    let open = mesh(
        "",
        r##""vertices": [0,0,0, 1,0,0, 1,1,0, 0,1,0, 0.5,0.5,1], "faces": "0 1 4, 1 2 4", "edges": "#ffffff", "edgeWidth": 0.04"##,
    );
    assert_eq!(edge(&open), 5, "two triangles sharing an edge");
    assert_eq!(edge(&mesh("", &format!(r#""vertices": [{BOX}]"#))), 0);
}

#[test]
fn what_cannot_be_a_mesh_is_refused_by_name() {
    let refused = |props: &str, word: &str| {
        let err = scene(
            &format!(
                r##"{{"id": "v", "type": "view3d", "props": {{}}}},
                   {{"id": "m", "type": "mesh", "props": {{"view": "v", {props}}}}}"##
            ),
            "",
        )
        .err()
        .unwrap_or_else(|| panic!("{props} was accepted"));
        assert_eq!(err.code, "invalid", "{props}: {}", err.message);
        assert!(err.message.contains(word), "{props}: {}", err.message);
    };
    refused(r#""vertices": [0,0,0, 1,0,0, 1,1,0, 2]"#, "threes");
    refused(r#""vertices": [0,0,0, 1,0,0]"#, "at least 3");
    refused(r#""faces": "0 1 9""#, "corner 9 does not exist");
    refused(r#""faces": "0 1""#, "at least 3");
    refused(r#""faces": "0 1 x""#, "`x`");
    refused(r#""faces": "0 1 1""#, "twice");
    refused(r#""faces": " , ""#, "no faces");
    // A hull tries every three points, so it takes at most 64.
    let many: Vec<String> = (0..65)
        .map(|k| {
            let t = f64::from(k);
            format!("{},{},{}", t.cos(), t.sin(), (t * 0.7).sin())
        })
        .collect();
    refused(
        &format!(r#""vertices": [{}]"#, many.join(",")),
        "at most 64",
    );
}

#[test]
fn corners_follow_an_expression_and_a_tween() {
    // A box sheared by the param `a`.
    let sheared = r#"{"id": "v", "type": "view3d", "props": {}},
        {"id": "m", "type": "mesh", "props": {"view": "v",
         "vertices": {"expr": "[0,0,0, 1,0,0, 1,1,0, 0,1,0, a,0,1, 1+a,0,1, 1+a,1,1, a,1,1]"}}}"#;
    let s = ok(
        sheared,
        r#"{"id": "b", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "a", "to": 0, "ease": "linear"}]}"#,
    );
    assert_eq!(drawn(&s, "m", 0).0.len(), 3);
    assert_ne!(drawn(&s, "m", 0).0, drawn(&s, "m", 9).0);
    // Constant corners tween to as many numbers.
    let s = ok(
        r#"{"id": "v", "type": "view3d", "props": {}},
           {"id": "m", "type": "mesh", "props": {"view": "v", "vertices": [0,0,0, 1,0,0, 0,1,0, 0,0,1]}}"#,
        r#"{"id": "b", "frames": 10, "clips": [{"id": "t", "type": "tween", "target": "m.vertices", "to": [0,0,0, 2,0,0, 0,2,0, 0,0,2]}]}"#,
    );
    assert_ne!(drawn(&s, "m", 0).0, drawn(&s, "m", 9).0);
}

#[test]
fn a_mesh_morphs_into_a_sphere_and_grows_from_its_middle() {
    let s = ok(
        &format!(
            r##"{{"id": "v", "type": "view3d", "props": {{}}}},
               {{"id": "m", "type": "mesh", "props": {{"view": "v", "vertices": [{BOX}]}}}},
               {{"id": "ball", "type": "sphere", "props": {{"view": "v", "resolution": 16}}}}"##
        ),
        r#"{"id": "in", "frames": 10, "clips": [{"id": "c", "type": "create", "node": "m", "ease": "linear"}]},
           {"id": "turn", "frames": 10, "clips": [{"id": "k", "type": "morph", "from": "m", "to": "ball", "ease": "linear"}]}"#,
    );
    // Half grown, it is drawn smaller about the same middle.
    let (half, whole) = (
        s.display_list(5, W, H).unwrap(),
        s.display_list(9, W, H).unwrap(),
    );
    let extent = |list: &sifr_core::DisplayList| {
        let b = sifr_core::hit::bounds(list, &[])
            .into_iter()
            .find(|b| b.node == "m")
            .expect("drawn")
            .rect;
        (b.x + b.w / 2.0, b.y + b.h / 2.0, b.w)
    };
    let ((hx, hy, hw), (wx, wy, ww)) = (extent(&half), extent(&whole));
    assert!(hw < ww * 0.75, "{hw} against {ww}");
    assert!(
        (hx - wx).abs() < 3.0 && (hy - wy).abs() < 3.0,
        "({hx}, {hy}) against ({wx}, {wy})"
    );
    // Half way into the sphere it is one body with many small faces, drawn
    // under the mesh's id.
    assert!(drawn(&s, "m", 15).0.len() > 20);
    assert_eq!(drawn(&s, "ball", 15).0.len(), 0);
}
