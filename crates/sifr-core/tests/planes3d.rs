//! 2D nodes on a plane of a 3D view: a node whose group is a `group3d`
//! stands on that group's xy plane and is drawn by the view.

use sifr_core::display::PathCmd;
use sifr_core::space::Camera3;
use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(nodes: &str, beats: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}], "beats": [{beats}], "audio": []}}"#
    ))
}

fn ok(nodes: &str, beats: &str) -> Session {
    scene(nodes, beats).unwrap_or_else(|p| panic!("{p:?}"))
}

const VIEW: &str = r#"{"id": "v", "type": "view3d", "props": {"yaw": 40, "pitch": 25}}"#;
const DEEP: &str = r#"{"id": "v", "type": "view3d", "props": {"yaw": -50, "pitch": 30, "distance": 8, "pos": [1, -0.5], "scale": 1.2}}"#;

fn camera(s: &Session) -> Camera3 {
    Camera3::of(s.evaluate(0).unwrap().node("v").unwrap()).unwrap()
}

/// Where the camera draws a 3D point, in frame pixels.
fn pixel(s: &Session, p: [f64; 3]) -> [f64; 2] {
    let (q, _) = camera(s).project(p).expect("in front");
    [(q[0] + 8.0) * 80.0, (4.5 - q[1]) * 80.0]
}

/// The points the paths drawn for `id` pass through (the ends of their
/// lines and curves).
fn points(s: &Session, id: &str, frame: u32) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for item in &s.display_list(frame, W, H).unwrap().items {
        if let DisplayItem::Fill { node, path, .. } | DisplayItem::Stroke { node, path, .. } = item
            && node == id
        {
            for cmd in &path.0 {
                match cmd {
                    PathCmd::MoveTo(p)
                    | PathCmd::LineTo(p)
                    | PathCmd::QuadTo(_, p)
                    | PathCmd::CubicTo(_, _, p) => out.push(*p),
                    PathCmd::Close => {}
                }
            }
        }
    }
    out
}

fn has(points: &[[f64; 2]], p: [f64; 2]) -> bool {
    points
        .iter()
        .any(|q| (q[0] - p[0]).abs() < 1e-6 && (q[1] - p[1]).abs() < 1e-6)
}

/// The box around what is drawn for `id`: (left, top, width, height).
fn bounds(s: &Session, id: &str, frame: u32) -> [f64; 4] {
    let pts = points(s, id, frame);
    assert!(!pts.is_empty(), "`{id}` is not drawn");
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    [lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1]]
}

/// Where the first and the last items of `id` are in the display list.
fn drawn_at(s: &Session, id: &str) -> (usize, usize) {
    let list = s.display_list(0, W, H).unwrap();
    let is = |i: &DisplayItem| matches!(i, DisplayItem::Fill { node, .. } | DisplayItem::Stroke { node, .. } if node == id);
    (
        list.items
            .iter()
            .position(is)
            .unwrap_or_else(|| panic!("{id} not drawn")),
        list.items.iter().rposition(is).unwrap(),
    )
}

fn handle(s: &Session, node: &str, prop: &str) -> [f64; 2] {
    s.handles(0, W, H)
        .unwrap()
        .into_iter()
        .find(|h| h.node.as_str() == node && h.prop == prop)
        .unwrap_or_else(|| panic!("no handle {node}.{prop}"))
        .pos
}

fn close(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
    (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol
}

#[test]
fn a_shape_in_a_group3d_lies_on_its_plane() {
    for view in [VIEW, DEEP] {
        // A triangle on the default plane, z = 0: its corners are drawn
        // where the camera sees those 3D points.
        let s = ok(
            &format!(
                r#"{view},
                   {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}},
                   {{"id": "t", "type": "polygon", "props": {{"group": "g", "pos": [0.5, 0], "points": [0, 0, 2, 0, 2, 1]}}}}"#
            ),
            "",
        );
        let drawn = points(&s, "t", 0);
        for corner in [[0.5, 0.0, 0.0], [2.5, 0.0, 0.0], [2.5, 1.0, 0.0]] {
            assert!(
                has(&drawn, pixel(&s, corner)),
                "{view}: {corner:?} in {drawn:?}"
            );
        }
        // The group turned up on edge and moved: x stays, y goes up z.
        let s = ok(
            &format!(
                r#"{view},
                   {{"id": "g", "type": "group3d", "props": {{"view": "v", "rotate": [90, 0, 0], "pos": [0, 1, 0.5]}}}},
                   {{"id": "t", "type": "polygon", "props": {{"group": "g", "points": [0, 0, 2, 0, 2, 1]}}}}"#
            ),
            "",
        );
        let drawn = points(&s, "t", 0);
        for corner in [[0.0, 1.0, 0.5], [2.0, 1.0, 0.5], [2.0, 1.0, 1.5]] {
            assert!(
                has(&drawn, pixel(&s, corner)),
                "{view}: {corner:?} in {drawn:?}"
            );
        }
        // A 2D group in between places it on the plane first.
        let s = ok(
            &format!(
                r#"{view},
                   {{"id": "g", "type": "group3d", "props": {{"view": "v", "pos": [0, 0, 1]}}}},
                   {{"id": "flat", "type": "group", "props": {{"group": "g", "pos": [1, 1], "rotate": 90, "scale": 2}}}},
                   {{"id": "t", "type": "polygon", "props": {{"group": "flat", "points": [0, 0, 1, 0, 1, 0.5]}}}}"#
            ),
            "",
        );
        let drawn = points(&s, "t", 0);
        for corner in [[1.0, 1.0, 1.0], [1.0, 3.0, 1.0], [0.0, 3.0, 1.0]] {
            assert!(
                has(&drawn, pixel(&s, corner)),
                "{view}: {corner:?} in {drawn:?}"
            );
        }
    }
}

#[test]
fn text_lies_in_the_plane_or_faces_the_camera() {
    let text = |group: &str| {
        ok(
            &format!(
                r#"{{"id": "v", "type": "view3d", "props": {{"yaw": 70, "pitch": 15}}}},
                   {{"id": "g", "type": "group3d", "props": {{"view": "v", "pos": [0, 1, 0.5]{group}}}}},
                   {{"id": "word", "type": "text", "props": {{"src": "plane", "group": "g", "size": 0.8}}}},
                   {{"id": "plain", "type": "text", "props": {{"src": "plane", "size": 0.8, "pos": [0, -3]}}}}"#
            ),
            "",
        )
    };
    // Lying on the floor seen from low down and from the side, it is
    // squashed; upright towards the camera it is as wide and as tall as in
    // the frame, about the group's origin.
    let lying = text("");
    let upright = text(r#", "face": "camera""#);
    let [_, _, plain_w, plain_h] = bounds(&lying, "plain", 0);
    let [_, _, w, h] = bounds(&lying, "word", 0);
    assert!(h < plain_h * 0.6, "{h} against {plain_h}");
    assert!(w < plain_w * 1.01);
    let [x, y, w, h] = bounds(&upright, "word", 0);
    assert!(
        (w - plain_w).abs() < 1e-6 && (h - plain_h).abs() < 1e-6,
        "{w} x {h}"
    );
    let origin = pixel(&upright, [0.0, 1.0, 0.5]);
    assert!(
        (x + w / 2.0 - origin[0]).abs() < 1.0,
        "{x} {w} against {origin:?}"
    );
    assert!((y - origin[1]).abs() < h && (y + h - origin[1]).abs() < h);
}

#[test]
fn the_view_sorts_it_by_depth_with_everything_else() {
    // Two discs on planes one behind the other, and a surface between.
    let nodes = |yaw: f64| {
        format!(
            r##"{{"id": "v", "type": "view3d", "props": {{"yaw": {yaw}, "pitch": 10}}}},
               {{"id": "front", "type": "group3d", "props": {{"view": "v", "pos": [2, 0, 0], "rotate": [90, 0, 90]}}}},
               {{"id": "back", "type": "group3d", "props": {{"view": "v", "pos": [-2, 0, 0], "rotate": [90, 0, 90]}}}},
               {{"id": "b", "type": "circle", "props": {{"group": "back", "fill": "#ff0000"}}}},
               {{"id": "wall", "type": "parametricSurface", "props": {{"view": "v", "fn": {{"expr": "[0, u, v]"}}, "uRange": [-1, 1], "vRange": [-1, 1], "resolution": [2, 2]}}}},
               {{"id": "f", "type": "circle", "props": {{"group": "front", "fill": "#00ff00"}}}}"##
        )
    };
    // From +x: back, wall, front. From behind: the other way.
    let s = ok(&nodes(0.0), "");
    assert!(drawn_at(&s, "b").1 < drawn_at(&s, "wall").0);
    assert!(drawn_at(&s, "wall").1 < drawn_at(&s, "f").0);
    let s = ok(&nodes(180.0), "");
    assert!(drawn_at(&s, "f").1 < drawn_at(&s, "wall").0);
    assert!(drawn_at(&s, "wall").1 < drawn_at(&s, "b").0);
    // Behind an opaque solid it is drawn first, so the solid covers it; on
    // the solid's near face it is drawn after.
    let s = ok(
        r##"{"id": "v", "type": "view3d", "props": {"yaw": 0, "pitch": 0}},
           {"id": "behind", "type": "group3d", "props": {"view": "v", "pos": [-2, 0, 0], "rotate": [90, 0, 90]}},
           {"id": "on", "type": "group3d", "props": {"view": "v", "pos": [0.5, 0, 0], "rotate": [90, 0, 90]}},
           {"id": "hidden", "type": "circle", "props": {"group": "behind", "radius": 0.3, "fill": "#ff0000"}},
           {"id": "c", "type": "cube", "props": {"view": "v"}},
           {"id": "label", "type": "math", "props": {"src": "x^2", "group": "on", "size": 0.4}}"##,
        "",
    );
    assert!(drawn_at(&s, "hidden").1 < drawn_at(&s, "c").0);
    assert!(drawn_at(&s, "c").1 < drawn_at(&s, "label").0);
    // Picking finds the formula on the face, and the cube beside it.
    let at = pixel(&s, [0.5, 0.0, 0.0]);
    assert_eq!(s.pick(0, W, H, at, 2.0).unwrap().unwrap().as_str(), "label");
    let beside = pixel(&s, [0.5, 0.4, 0.4]);
    assert_eq!(s.pick(0, W, H, beside, 0.0).unwrap().unwrap().as_str(), "c");
}

#[test]
fn handles_and_drags_follow_the_plane() {
    for view in [VIEW, DEEP] {
        for group in [
            r#""pos": [0.5, -1, 0.3]"#,
            r#""rotate": [70, 20, -30], "scale": 1.3"#,
            r#""matrix": [1, 0.4, 0, 0, 1, 0, 0.3, 0, 1], "rotate": [0, 40, 0]"#,
        ] {
            let build = || {
                ok(
                    &format!(
                        r#"{view},
                           {{"id": "g", "type": "group3d", "props": {{"view": "v", {group}}}}},
                           {{"id": "inner", "type": "group", "props": {{"group": "g", "pos": [0.3, 0.2], "rotate": 25}}}},
                           {{"id": "d", "type": "dot", "props": {{"group": "inner", "pos": [0.6, -0.4]}}}},
                           {{"id": "tag", "type": "text", "props": {{"src": "d", "attach": "d", "offset": [0, 0.5]}}}}"#
                    ),
                    r#"{"id": "b", "frames": 10, "clips": []}"#,
                )
            };
            let mut s = build();
            // The handle sits on the dot as drawn.
            let start = handle(&s, "d", "pos");
            let [x, y, w, h] = bounds(&s, "d", 0);
            assert!(
                close(start, [x + w / 2.0, y + h / 2.0], 1.5),
                "{view} {group}"
            );
            // A label attached to it sits above it in the frame.
            let [tx, ty, tw, th] = bounds(&s, "tag", 0);
            assert!(close(
                [tx + tw / 2.0, ty + th / 2.0],
                [start[0], start[1] - 40.0],
                12.0
            ));
            // Dragged, it lands under the pointer, still on the plane.
            let target = [start[0] + 45.0, start[1] - 28.0];
            let tx = s.drag_tx("d", "pos", 0, W, H, target).unwrap();
            s.apply(&tx).unwrap();
            assert!(
                close(handle(&s, "d", "pos"), target, 1e-6),
                "{view} {group}"
            );
        }
    }
    // A plane seen edge-on has no point under the pointer.
    let s = ok(
        r#"{"id": "v", "type": "view3d", "props": {"yaw": 0, "pitch": 0}},
           {"id": "g", "type": "group3d", "props": {"view": "v"}},
           {"id": "d", "type": "dot", "props": {"group": "g"}}"#,
        r#"{"id": "b", "frames": 10, "clips": []}"#,
    );
    let err = s.drag_tx("d", "pos", 0, W, H, [700.0, 300.0]).unwrap_err();
    assert_eq!(err.code, "not-draggable");
}

#[test]
fn clips_copies_and_morphs_work_on_a_plane() {
    let s = ok(
        &format!(
            r##"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v", "rotate": [60, 0, 20]}}}},
               {{"id": "row", "type": "circle", "props": {{"group": "g", "radius": 0.2, "fill": "#ff0000", "repeat": 4, "pos": {{"expr": "[i - 1.5, 1]"}}}}}},
               {{"id": "a", "type": "rect", "props": {{"group": "g", "pos": [-1, -1], "size": [1, 1]}}}},
               {{"id": "b", "type": "circle", "props": {{"group": "g", "pos": [1, -1], "radius": 0.6}}}},
               {{"id": "word", "type": "text", "props": {{"src": "abc", "group": "g", "pos": [0, 0]}}}}"##
        ),
        r#"{"id": "in", "frames": 10, "clips": [
               {"id": "c1", "type": "create", "node": "word", "style": "fade", "ease": "linear"}]},
           {"id": "turn", "frames": 10, "clips": [{"id": "m", "type": "morph", "from": "a", "to": "b", "ease": "linear"}]}"#,
    );
    // Four copies, each filled.
    let fills = |frame: u32, id: &str| {
        s.display_list(frame, W, H)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node == id))
            .count()
    };
    assert_eq!(fills(9, "row"), 4);
    // Half way through its fade the word is half see-through.
    let fading = s.display_list(5, W, H).unwrap().items.iter().any(|i| {
        matches!(i, DisplayItem::Fill { node, paint, .. } if node == "word" && (paint.rgba[3] - 0.5).abs() < 0.1)
    });
    assert!(fading);
    // Half way through the morph the square is on its way to the circle,
    // between the two on the plane, under its own id; the circle is not
    // drawn on its own.
    let [x, _, w, _] = bounds(&s, "a", 15);
    let (from, to) = (pixel(&s, [-1.0, 0.0, 0.0]), pixel(&s, [1.0, 0.0, 0.0]));
    let middle = x + w / 2.0;
    assert!(
        middle > from[0].min(to[0]) && middle < from[0].max(to[0]),
        "{middle}"
    );
    assert!(points(&s, "b", 15).is_empty());
    assert!(!points(&s, "b", 19).is_empty() || !points(&s, "a", 19).is_empty());
    // A create on the group3d brings its 2D nodes in, in turn.
    let s = ok(
        &format!(
            r#"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}},
               {{"id": "one", "type": "circle", "props": {{"group": "g", "pos": [-1, 0]}}}},
               {{"id": "two", "type": "circle", "props": {{"group": "g", "pos": [1, 0]}}}}"#
        ),
        r#"{"id": "in", "frames": 20, "clips": [{"id": "c", "type": "create", "node": "g", "lag": 1, "ease": "linear"}]}"#,
    );
    assert!(points(&s, "one", 0).is_empty());
    assert!(!points(&s, "one", 5).is_empty() && points(&s, "two", 5).is_empty());
    assert!(!points(&s, "two", 19).is_empty());
}

#[test]
fn what_does_not_project_whole_is_left_out() {
    // The camera is 3 units from the target; a long line on the floor
    // runs past it, a short one stays in front.
    let s = ok(
        r##"{"id": "v", "type": "view3d", "props": {"yaw": 0, "pitch": 20, "distance": 3}},
           {"id": "g", "type": "group3d", "props": {"view": "v"}},
           {"id": "long", "type": "line", "props": {"group": "g", "from": [-1, 0], "to": [12, 0]}},
           {"id": "short", "type": "line", "props": {"group": "g", "from": [-1, 0.5], "to": [1, 0.5]}},
           {"id": "disc", "type": "circle", "props": {"group": "g", "pos": [8, 0], "radius": 0.5, "fill": "#ff0000"}}"##,
        "",
    );
    // A filled shape is one piece: with part of it behind the camera it is
    // left out. A line is drawn piece by piece, as far as the camera sees.
    assert!(points(&s, "disc", 0).is_empty());
    for id in ["short", "long"] {
        let drawn = points(&s, id, 0);
        assert!(!drawn.is_empty(), "{id}");
        assert!(
            drawn.iter().all(|p| p[0].is_finite() && p[1].is_finite()),
            "{id}"
        );
    }
    assert!(points(&s, "long", 0).len() > points(&s, "short", 0).len());
}

#[test]
fn a_grid_on_a_plane_is_hidden_like_any_line() {
    // A floor grid under a block: its lines are cut where the block
    // covers them, and drawn after the faces of what they lie on.
    let s = ok(
        r##"{"id": "v", "type": "view3d", "props": {"yaw": 30, "pitch": 30}},
           {"id": "g", "type": "group3d", "props": {"view": "v"}},
           {"id": "floor", "type": "plane", "props": {"group": "g", "xRange": [-2, 2], "yRange": [-2, 2]}},
           {"id": "block", "type": "cube", "props": {"view": "v", "pos": [0, 0, 0.5]}}"##,
        "",
    );
    // Under the middle of the block's top there is only the block.
    let top = pixel(&s, [0.0, 0.0, 1.0]);
    assert_eq!(
        s.pick(0, W, H, top, 0.0).unwrap().unwrap().as_str(),
        "block"
    );
    // A grid line in front of the block, on the floor, is seen.
    let line = pixel(&s, [1.5, 1.0, 0.0]);
    assert_eq!(
        s.pick(0, W, H, line, 1.0).unwrap().unwrap().as_str(),
        "floor"
    );
    // No piece of the grid is drawn inside the block's outline on screen
    // where the block is in front: the pieces under it are gone.
    let under = pixel(&s, [0.0, 0.0, 0.0]);
    let near_centre = points(&s, "floor", 0)
        .iter()
        .filter(|p| (p[0] - under[0]).abs() < 8.0 && (p[1] - under[1]).abs() < 8.0)
        .count();
    assert_eq!(near_centre, 0);
}

#[test]
fn what_cannot_stand_on_a_plane_is_refused() {
    let refused = |nodes: &str, beats: &str, word: &str| {
        let err = scene(
            &format!(
                r#"{VIEW}, {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}}, {nodes}"#
            ),
            beats,
        )
        .err()
        .unwrap_or_else(|| panic!("accepted: {nodes} {beats}"));
        assert_eq!(err.code, "invalid", "{}", err.message);
        assert!(err.message.contains(word), "{}", err.message);
    };
    // A view, an inset and a trail are drawn in the frame only.
    refused(
        r#"{"id": "w", "type": "view3d", "props": {"group": "g"}}"#,
        "",
        "view3d",
    );
    refused(
        r#"{"id": "m", "type": "magnifier", "props": {"group": "g"}}"#,
        "",
        "magnifier",
    );
    refused(
        r#"{"id": "d", "type": "dot", "props": {}}, {"id": "t", "type": "trail", "props": {"target": "d", "group": "g"}}"#,
        "",
        "trail",
    );
    // So is whatever another node places, in a group inside the group3d
    // too.
    refused(
        r#"{"id": "d", "type": "dot", "props": {}},
           {"id": "inner", "type": "group", "props": {"group": "g"}},
           {"id": "l", "type": "text", "props": {"src": "x", "attach": "d", "group": "inner"}}"#,
        "",
        "placed by another node",
    );
    // Nothing goes around a node on a plane, or around a part of one.
    refused(
        r#"{"id": "f", "type": "math", "props": {"src": "a + \\part{b}{b}", "group": "g"}},
           {"id": "bx", "type": "box", "props": {"target": "f"}}"#,
        "",
        "3D view",
    );
    refused(
        r#"{"id": "f", "type": "math", "props": {"src": "a + \\part{b}{b}", "group": "g"}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "i", "type": "indicate", "node": "f", "part": "b", "style": "box"}]}"#,
        "part",
    );
    // A morph stays on one plane.
    refused(
        r#"{"id": "h", "type": "group3d", "props": {"view": "v", "pos": [0, 0, 1]}},
           {"id": "a", "type": "circle", "props": {"group": "g"}},
           {"id": "b", "type": "circle", "props": {"group": "h"}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "m", "type": "morph", "from": "a", "to": "b"}]}"#,
        "same plane",
    );
    refused(
        r#"{"id": "a", "type": "circle", "props": {"group": "g"}}, {"id": "b", "type": "circle", "props": {}}"#,
        r#"{"id": "b1", "frames": 10, "clips": [{"id": "m", "type": "morph", "from": "a", "to": "b"}]}"#,
        "same plane",
    );
    // A pulse or a trace of a part, and a box around the whole node, are
    // fine.
    ok(
        &format!(
            r#"{VIEW}, {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}},
               {{"id": "f", "type": "math", "props": {{"src": "a + \\part{{b}}{{b}}", "group": "g"}}}}"#
        ),
        r#"{"id": "b1", "frames": 10, "clips": [
            {"id": "i", "type": "indicate", "node": "f", "part": "b"},
            {"id": "j", "type": "indicate", "node": "f", "style": "box"}]}"#,
    );
}

#[test]
fn two_group3ds_morph_with_each_2d_node_staying_on_its_own_plane() {
    // Each group holds a disc on its plane and a solid; the groups are two
    // units apart.
    let s = ok(
        &format!(
            r##"{VIEW},
               {{"id": "g", "type": "group3d", "props": {{"view": "v"}}}},
               {{"id": "h", "type": "group3d", "props": {{"view": "v", "pos": [0, 0, 2]}}}},
               {{"id": "a", "type": "circle", "props": {{"group": "g", "pos": [-1, 0], "radius": 0.4, "fill": "#ff0000"}}}},
               {{"id": "m", "type": "cube", "props": {{"view": "v", "group": "g", "pos": [1, 0, 0.5]}}}},
               {{"id": "b", "type": "circle", "props": {{"group": "h", "pos": [-1, 0], "radius": 0.4, "fill": "#00ff00"}}}},
               {{"id": "n", "type": "sphere", "props": {{"view": "v", "group": "h", "pos": [1, 0, 0.5], "resolution": 12}}}}"##
        ),
        r#"{"id": "turn", "frames": 10, "clips": [{"id": "k", "type": "morph", "from": "g", "to": "h", "ease": "linear"}]},
           {"id": "after", "frames": 10, "clips": []}"#,
    );
    let middle = |id: &str, frame: u32| {
        let [x, y, w, h] = bounds(&s, id, frame);
        [x + w / 2.0, y + h / 2.0]
    };
    let alpha = |id: &str, frame: u32| {
        s.display_list(frame, W, H)
            .unwrap()
            .items
            .iter()
            .find_map(|i| match i {
                DisplayItem::Fill { node, paint, .. } if node == id => Some(paint.rgba[3]),
                DisplayItem::PushLayer { node, opacity, .. } if node == id => Some(*opacity as f32),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{id} is not drawn at {frame}"))
    };
    // Half way: the discs cannot turn into each other across planes, so
    // each fades where it stands, on its own plane.
    assert!(
        close(middle("a", 5), pixel(&s, [-1.0, 0.0, 0.0]), 1.5),
        "{:?}",
        middle("a", 5)
    );
    assert!(
        close(middle("b", 5), pixel(&s, [-1.0, 0.0, 2.0]), 1.5),
        "{:?}",
        middle("b", 5)
    );
    assert!(alpha("a", 5) < 0.9 && alpha("b", 5) < 0.9);
    // The solids are members of the view: the cube is on its way to the
    // sphere, as one body.
    assert!(points(&s, "n", 5).is_empty());
    assert!(!points(&s, "m", 5).is_empty());
    // Afterwards only the second group is there.
    assert!(points(&s, "a", 15).is_empty());
    assert!(close(middle("b", 15), pixel(&s, [-1.0, 0.0, 2.0]), 1.5));
    assert!((alpha("b", 15) - 1.0).abs() < 1e-6);
}
