//! Create and exit styles: write, fade, grow and shift, on nodes, formula
//! parts and through groups; each ends exactly as the static drawing.

use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn doc(nodes: &str, clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}, {{"id": "hold", "frames": 20, "clips": []}}], "audio": []}}"#
    ))
}

const NODES: &str = r#"{"id": "eq", "type": "math", "props": {"src": "x^2 + \\part{r}{\\frac{1}{2}}"}},
    {"id": "sq", "type": "rect", "props": {"pos": [3, 0], "fill": "teal"}}"#;

fn ok(clips: &str) -> Session {
    doc(NODES, clips).unwrap_or_else(|p| panic!("{p:?}"))
}

fn node_items(s: &Session, frame: u32, node: &str) -> Vec<DisplayItem> {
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

fn bounds(items: &[DisplayItem]) -> [f64; 4] {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for item in items {
        let (DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. }) = item else {
            continue;
        };
        for cmd in &path.0 {
            use sifr_core::display::PathCmd::*;
            let pts: Vec<[f64; 2]> = match cmd {
                MoveTo(p) | LineTo(p) => vec![*p],
                QuadTo(a, b) => vec![*a, *b],
                CubicTo(a, b, c) => vec![*a, *b, *c],
                Close => vec![],
            };
            for p in pts {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
    }
    [lo[0], lo[1], hi[0], hi[1]]
}

#[test]
fn every_style_ends_as_the_static_drawing() {
    let plain = ok("");
    for (style, shift) in [
        ("write", ""),
        ("fade", ""),
        ("grow", ""),
        ("auto", r#", "shift": [0, -1]"#),
        ("fade", r#", "shift": [2, 0]"#),
    ] {
        for node in ["eq", "sq"] {
            let s = ok(&format!(
                r#"{{"id": "c", "type": "create", "node": "{node}", "style": "{style}"{shift}}}"#
            ));
            assert_eq!(
                s.display_list(25, W, H).unwrap(),
                plain.display_list(25, W, H).unwrap(),
                "create {style}{shift} on {node}"
            );
            // An exit starts from the static drawing and runs backwards.
            let e = ok(&format!(
                r#"{{"id": "c", "type": "exit", "node": "{node}", "style": "{style}"{shift}, "offset": 10, "frames": 10}}"#
            ));
            assert_eq!(
                e.display_list(5, W, H).unwrap(),
                plain.display_list(5, W, H).unwrap(),
                "exit {style}{shift} on {node}"
            );
            assert!(node_items(&e, 25, node).is_empty(), "gone after the exit");
        }
    }
}

#[test]
fn styles_look_different_on_the_way() {
    let plain = ok("");
    let mid = |clip: &str, node: &str| node_items(&ok(clip), 8, node);
    // Writing draws outlines (strokes) of a formula, which is otherwise
    // only fills.
    let written = mid(
        r#"{"id": "c", "type": "create", "node": "eq", "style": "write"}"#,
        "eq",
    );
    assert!(
        written
            .iter()
            .any(|i| matches!(i, DisplayItem::Stroke { .. }))
    );
    assert!(
        node_items(&plain, 8, "eq")
            .iter()
            .all(|i| matches!(i, DisplayItem::Fill { .. }))
    );
    // Fading keeps the shape and lowers the alpha.
    let faded = mid(
        r#"{"id": "c", "type": "create", "node": "sq", "style": "fade"}"#,
        "sq",
    );
    let whole = node_items(&plain, 8, "sq");
    assert_eq!(bounds(&faded), bounds(&whole));
    let alpha = |items: &[DisplayItem]| match &items[0] {
        DisplayItem::Fill { paint, .. } => paint.alpha(),
        _ => 1.0,
    };
    assert!(alpha(&faded) < alpha(&whole));
    // Growing keeps the centre and shrinks the box.
    let grown = mid(
        r#"{"id": "c", "type": "create", "node": "sq", "style": "grow"}"#,
        "sq",
    );
    let (g, b) = (bounds(&grown), bounds(&whole));
    assert!(g[2] - g[0] < b[2] - b[0]);
    assert!(((g[0] + g[2]) - (b[0] + b[2])).abs() < 1e-6);
    // A shift down (scene y) puts it lower on screen (pixel y) on its way.
    let slid = mid(
        r#"{"id": "c", "type": "create", "node": "sq", "style": "fade", "shift": [0, -1]}"#,
        "sq",
    );
    assert!(bounds(&slid)[1] > b[1] + 10.0);
}

#[test]
fn a_part_can_be_written_or_grown_alone() {
    let plain = ok("");
    let s = ok(r#"{"id": "c", "type": "create", "node": "eq", "part": "r", "style": "write"}"#);
    let items = node_items(&s, 8, "eq");
    // x^2 + is drawn as ever; the fraction is being written.
    let n = 3;
    assert_eq!(items[..n], node_items(&plain, 8, "eq")[..n]);
    assert!(
        items[n..]
            .iter()
            .any(|i| matches!(i, DisplayItem::Stroke { .. }))
    );
    let g = ok(
        r#"{"id": "c", "type": "create", "node": "eq", "part": "r", "style": "grow", "shift": [0, 1]}"#,
    );
    let items = node_items(&g, 8, "eq");
    assert_eq!(items[..n], node_items(&plain, 8, "eq")[..n]);
    assert_ne!(items[n..], node_items(&plain, 8, "eq")[n..]);
    assert_eq!(
        g.display_list(25, W, H).unwrap(),
        plain.display_list(25, W, H).unwrap()
    );
}

#[test]
fn a_group_brings_its_members_in_its_way() {
    let nodes = r#"{"id": "g", "type": "group", "props": {}},
        {"id": "a", "type": "rect", "props": {"group": "g", "fill": "white"}},
        {"id": "m2", "type": "circle", "props": {"group": "g", "pos": [3, 0], "fill": "white"}}"#;
    let s = doc(
        nodes,
        r#"{"id": "c", "type": "create", "node": "g", "style": "fade"}"#,
    )
    .unwrap();
    let plain = doc(nodes, "").unwrap();
    for m in ["a", "m2"] {
        let (x, y) = (node_items(&s, 8, m), node_items(&plain, 8, m));
        assert_eq!(bounds(&x), bounds(&y), "{m} drawn whole");
        assert_ne!(x, y, "{m} faded");
    }
}

#[test]
fn styles_are_checked_and_written_only_when_set() {
    let err = doc(
        NODES,
        r#"{"id": "c", "type": "create", "node": "sq", "style": "spin"}"#,
    )
    .err()
    .expect("refused");
    assert!(
        err.message.contains("auto, write, fade, grow"),
        "{}",
        err.message
    );
    let err = doc(
        NODES,
        r#"{"id": "c", "type": "tween", "target": "sq.radius", "to": 1, "shift": [1, 0]}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("no `shift` field"), "{}", err.message);
    // 3D members come in with their view.
    let err = doc(
        r#"{"id": "v", "type": "view3d", "props": {}}, {"id": "p", "type": "point3d", "props": {"view": "v"}}"#,
        r#"{"id": "c", "type": "create", "node": "p", "style": "fade"}"#,
    )
    .err()
    .expect("refused");
    assert!(
        err.message.contains("give them to the view"),
        "{}",
        err.message
    );
    let s = ok(
        r#"{"id": "c", "type": "create", "node": "sq"}, {"id": "d", "type": "exit", "node": "eq", "style": "write", "shift": [0, 1], "offset": 5, "frames": 5}"#,
    );
    let json = s.to_json();
    assert_eq!(json.matches("\"style\"").count(), 1);
    assert_eq!(json.matches("\"shift\"").count(), 1);
}

#[test]
fn nothing_shows_on_the_first_frame_of_any_style() {
    for style in ["auto", "write", "fade", "grow"] {
        let s = ok(&format!(
            r#"{{"id": "c", "type": "create", "node": "sq", "style": "{style}", "shift": [1, 0], "offset": 5}}"#
        ));
        assert!(
            node_items(&s, 5, "sq").is_empty(),
            "{style} at its first frame"
        );
        assert!(!node_items(&s, 6, "sq").is_empty(), "{style} right after");
    }
}

#[test]
fn grow_starts_from_an_edge_or_a_point() {
    let end = bounds(&node_items(&ok(""), 0, "sq"));
    for (origin, fixed) in [
        (r#""left""#, [end[0], (end[1] + end[3]) / 2.0]),
        (r#""right""#, [end[2], (end[1] + end[3]) / 2.0]),
        (r#""top""#, [(end[0] + end[2]) / 2.0, end[1]]),
        (r#""bottom""#, [(end[0] + end[2]) / 2.0, end[3]]),
        (
            r#""center""#,
            [(end[0] + end[2]) / 2.0, (end[1] + end[3]) / 2.0],
        ),
        // The scene's origin, in px at 1280x720.
        ("[0, 0]", [640.0, 360.0]),
    ] {
        let s = ok(&format!(
            r#"{{"id": "c", "type": "create", "node": "sq", "style": "grow", "origin": {origin}, "ease": "linear"}}"#
        ));
        let mid = bounds(&node_items(&s, 10, "sq"));
        // Halfway, every point is halfway between the fixed point and where
        // it ends.
        for (i, (m, e)) in mid.iter().zip(end).enumerate() {
            let o = fixed[i % 2];
            assert!(
                (m - (o + (e - o) / 2.0)).abs() < 1e-6,
                "{origin}: {mid:?} from {fixed:?} to {end:?}"
            );
        }
        assert_eq!(node_items(&s, 20, "sq"), node_items(&ok(""), 0, "sq"));
        // An exit shrinks back to the same point.
        let s = ok(&format!(
            r#"{{"id": "c", "type": "exit", "node": "sq", "style": "grow", "origin": {origin}, "ease": "linear"}}"#
        ));
        let mid = bounds(&node_items(&s, 10, "sq"));
        assert!(
            (mid[0] - (fixed[0] + (end[0] - fixed[0]) / 2.0)).abs() < 1e-6,
            "{origin} exit"
        );
    }
}

#[test]
fn origins_are_checked_and_written_only_when_set() {
    for (clip, says) in [
        (
            r#"{"id": "c", "type": "create", "node": "sq", "origin": "left"}"#,
            "set \"style\": \"grow\"",
        ),
        (
            r#"{"id": "c", "type": "create", "node": "sq", "style": "grow", "origin": "middle"}"#,
            "center, left, right, top, bottom or an [x, y] point",
        ),
        (
            r#"{"id": "c", "type": "indicate", "node": "sq", "origin": [0, 0]}"#,
            "no `origin` field",
        ),
    ] {
        let err = doc(NODES, clip).err().expect("refused");
        assert!(err.message.contains(says), "{clip}: {}", err.message);
    }
    let s =
        ok(r#"{"id": "c", "type": "create", "node": "sq", "style": "grow", "origin": [1, -2]}"#);
    let again = sifr_core::Session::from_json(&s.to_json()).unwrap();
    assert_eq!(again.to_json(), s.to_json());
    assert!(s.to_json().contains("\"origin\""));
    assert!(
        !ok(r#"{"id": "c", "type": "create", "node": "sq"}"#)
            .to_json()
            .contains("origin")
    );
}
