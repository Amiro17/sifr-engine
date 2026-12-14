//! Indicate styles: a pulse on one part of a formula, and the box, circle,
//! flash, trace and spotlight decorations.

use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn scene(clips: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "eq", "type": "math", "props": {{"src": "a = \\part{{rhs}}{{b + c}}", "pos": [-3, 0]}}}},
            {{"id": "sq", "type": "rect", "props": {{"pos": [3, 0]}}}}
        ], "beats": [{{"id": "b", "frames": 30, "clips": [{clips}]}}, {{"id": "hold", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn items_of(s: &Session, frame: u32, node: &str) -> Vec<DisplayItem> {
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

#[test]
fn a_pulse_on_a_part_moves_only_that_part() {
    let plain = scene("");
    let s = scene(r#"{"id": "i", "type": "indicate", "node": "eq", "part": "rhs"}"#);
    let (a, b) = (items_of(&plain, 15, "eq"), items_of(&s, 15, "eq"));
    assert_eq!(a.len(), b.len());
    // `a =` is untouched; `b + c` swells and turns yellow.
    assert_eq!(a[..2], b[..2]);
    assert!(a[2..].iter().zip(&b[2..]).all(|(x, y)| x != y));
    // Nothing is left over after the clip.
    assert_eq!(items_of(&plain, 31, "eq"), items_of(&s, 31, "eq"));
}

#[test]
fn decorations_draw_around_and_then_vanish() {
    let plain = scene("");
    for style in ["box", "circle", "flash", "trace"] {
        for (node, part) in [("sq", ""), ("eq", r#", "part": "rhs""#), ("eq", "")] {
            let s = scene(&format!(
                r#"{{"id": "i", "type": "indicate", "node": "{node}", "style": "{style}"{part}}}"#
            ));
            let extra = items_of(&s, 15, node).len() - items_of(&plain, 15, node).len();
            assert!(extra >= 1, "{style} on {node}{part}: nothing drawn");
            assert!(
                items_of(&s, 15, node)
                    .iter()
                    .skip(items_of(&plain, 15, node).len())
                    .all(|i| matches!(i, DisplayItem::Stroke { .. })),
                "{style}: decorations are strokes"
            );
            // The node itself is not touched, and nothing stays after.
            let n = items_of(&plain, 15, node).len();
            assert_eq!(items_of(&s, 15, node)[..n], items_of(&plain, 15, node)[..]);
            assert_eq!(
                s.display_list(31, W, H).unwrap(),
                plain.display_list(31, W, H).unwrap()
            );
        }
    }
}

#[test]
fn a_spotlight_dims_the_rest_and_is_not_clickable() {
    let s = scene(r#"{"id": "i", "type": "indicate", "node": "sq", "style": "spotlight"}"#);
    let list = s.display_list(15, W, H).unwrap();
    // The veil is drawn last, over everything, under no node.
    match list.items.last().unwrap() {
        DisplayItem::Fill { node, paint, .. } => {
            assert!(node.as_str().is_empty());
            assert!(paint.alpha() > 0.3);
        }
        other => panic!("{other:?}"),
    }
    // A click away from everything picks nothing, not the spotlit node.
    assert_eq!(s.pick(15, W, H, [40.0, 40.0], 4.0).unwrap(), None);
    // And the frame after the clip is as without it.
    let plain = scene("");
    assert_eq!(
        s.display_list(31, W, H).unwrap(),
        plain.display_list(31, W, H).unwrap()
    );
}

#[test]
fn styles_are_checked_and_written_only_when_set() {
    let err = Session::from_json(&scene("").to_json().replace(
        r#""clips": []"#,
        r#""clips": [{"id": "i", "type": "indicate", "node": "sq", "style": "glow"}]"#,
    ))
    .err()
    .expect("refused");
    assert!(
        err.message.contains("unknown indicate style `glow`"),
        "{}",
        err.message
    );
    assert!(
        err.message
            .contains("pulse, box, circle, flash, trace, spotlight")
    );
    let s = scene(
        r#"{"id": "i", "type": "indicate", "node": "sq"}, {"id": "j", "type": "indicate", "node": "eq", "style": "box", "offset": 10, "frames": 5}"#,
    );
    let json = s.to_json();
    assert_eq!(json.matches("\"style\"").count(), 1);
    assert!(json.contains("\"style\": \"box\""));
    // A style belongs to indicate clips only.
    let err = Session::from_json(&scene("").to_json().replace(
        r#""clips": []"#,
        r#""clips": [{"id": "i", "type": "tween", "target": "sq.radius", "to": 1, "style": "box"}]"#,
    ))
    .err()
    .expect("refused");
    assert!(err.message.contains("no `style` field"), "{}", err.message);
}

fn group_scene(style: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "g", "type": "group", "props": {{}}}},
            {{"id": "a", "type": "rect", "props": {{"group": "g", "pos": [-2, 0], "size": [1, 1]}}}},
            {{"id": "m", "type": "rect", "props": {{"group": "g", "pos": [2, 0], "size": [1, 1]}}}},
            {{"id": "far", "type": "circle", "props": {{"pos": [-6, 3], "radius": 0.3}}}}
        ], "beats": [{{"id": "b", "frames": 30, "clips": [
            {{"id": "i", "type": "indicate", "node": "g", "style": "{style}"}}
        ]}}], "audio": []}}"#
    ))
    .unwrap()
}

#[test]
fn decorations_go_around_a_group_as_one() {
    // One veil for the clip, with both members in its hole.
    let s = group_scene("spotlight");
    let list = s.display_list(15, W, H).unwrap();
    let veils: Vec<_> = list
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node.as_str().is_empty()))
        .collect();
    // The background (default camera) and the veil.
    assert_eq!(veils.len(), 2);
    // One box around both members, not one each.
    let s = group_scene("box");
    let plain_strokes = |s: &Session| {
        s.display_list(15, W, H)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Stroke { .. }))
            .count()
    };
    // A pulse adds nothing; a box adds one outline around both members.
    assert_eq!(plain_strokes(&s), plain_strokes(&group_scene("pulse")) + 1);
}
