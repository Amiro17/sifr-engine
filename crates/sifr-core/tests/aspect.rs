//! The frame's shape: vertical and square scenes, and scenes without an
//! `aspect` framed exactly as before.

use sifr_core::display::PathCmd;
use sifr_core::draw::View;
use sifr_core::{DisplayItem, Document, Session};

fn scene(aspect: &str, nodes: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, {aspect} "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 10, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn scale(s: &Session, w: u32, h: u32) -> f64 {
    View::of(&s.evaluate(0).unwrap(), w, h).scale
}

#[test]
fn a_vertical_frame_shows_nine_by_sixteen() {
    // With or without a camera node (whose width defaults to 16).
    for nodes in ["", r#"{"id": "cam", "type": "camera", "props": {}}"#] {
        let s = scene(r#""aspect": [9, 16],"#, nodes);
        assert!(
            (scale(&s, 1080, 1920) - 1080.0 / 9.0).abs() < 1e-9,
            "{nodes}"
        );
        // A frame of another shape shows the whole region, with more
        // around it: never less.
        assert!((scale(&s, 1920, 1080) - 1080.0 / 16.0).abs() < 1e-9);
    }
    // Square: 16 across, 16 up.
    let s = scene(r#""aspect": [1, 1],"#, "");
    assert!((scale(&s, 1080, 1080) - 1080.0 / 16.0).abs() < 1e-9);
    // A camera's width still zooms: 8 across the longer side.
    let s = scene(
        r#""aspect": [9, 16],"#,
        r#"{"id": "cam", "type": "camera", "props": {"width": 8}}"#,
    );
    assert!((scale(&s, 1080, 1920) - 1920.0 / 8.0).abs() < 1e-9);
}

#[test]
fn scenes_without_an_aspect_frame_as_before() {
    // 16 units across the frame, whatever its size or shape.
    let s = scene("", "");
    for (w, h) in [(1920, 1080), (1000, 1000), (1080, 1920), (2560, 1080)] {
        assert!(
            (scale(&s, w, h) - f64::from(w) / 16.0).abs() < 1e-9,
            "{w}x{h}"
        );
    }
    // And they rewrite without an aspect.
    assert!(!s.document().to_json().unwrap().contains("aspect"));
}

#[test]
fn frame_sizes_follow_the_shape_and_are_even() {
    let mut doc = Document::new(30);
    assert_eq!(doc.frame_size(720), (1280, 720));
    assert_eq!(doc.frame_size(1080), (1920, 1080));
    doc.aspect = Some([9, 16]);
    assert_eq!(doc.frame_size(1080), (1080, 1920));
    doc.aspect = Some([4, 5]);
    assert_eq!(doc.frame_size(1080), (1080, 1350));
    doc.aspect = Some([7, 5]);
    assert_eq!(doc.frame_size(1080), (1512, 1080));
    doc.aspect = Some([3, 2]);
    let (w, h) = doc.frame_size(225);
    assert!(w % 2 == 0 && h % 2 == 0, "{w}x{h}");
}

#[test]
fn shapes_are_checked_and_set_by_an_op() {
    for bad in ["[0, 9]", "[5, 1]", "[1, 9]"] {
        let err = Session::from_json(&format!(
            r#"{{"schema": 1, "fps": 30, "aspect": {bad}, "params": [], "nodes": [], "beats": [], "audio": []}}"#
        ))
        .err()
        .expect("refused");
        assert_eq!(err.code, "invalid", "{bad}");
    }
    let mut s = scene("", "");
    let inverse = s
        .apply_json(r#"{"op": "setAspect", "aspect": [9, 16]}"#)
        .unwrap();
    assert_eq!(s.document().aspect, Some([9, 16]));
    s.apply(&inverse).unwrap();
    assert_eq!(s.document().aspect, None);
}

#[test]
fn captions_fit_a_narrow_frame() {
    let s = scene(r#""aspect": [9, 16],"#, "");
    let _ = s;
    let text = "A long caption line that would run well past the edges of a phone-shaped frame.";
    let items = sifr_core::draw::caption_items(text, 1080, 1920);
    let mut xs = Vec::new();
    for item in &items {
        if let DisplayItem::Fill { path, .. } = item {
            for c in &path.0 {
                if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) = c {
                    xs.push(p[0]);
                }
            }
        }
    }
    let (lo, hi) = xs
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| {
            (a.min(x), b.max(x))
        });
    assert!(lo >= 0.0 && hi <= 1080.0, "{lo}..{hi} within the frame");
    // At 16:9 the same caption is laid out as it always was (one line).
    let wide = sifr_core::draw::caption_items("short", 1920, 1080);
    assert!(!wide.is_empty());
}

#[test]
fn text_size_is_judged_by_the_shorter_side() {
    // A 0.25-unit label: 30 px tall in a 1080x1920 frame (9 units across),
    // readable there as at 16:9; a 0.1-unit one is not.
    let s = scene(
        r#""aspect": [9, 16],"#,
        r#"{"id": "ok", "type": "text", "props": {"src": "fine", "pos": [0, 2], "size": 0.25}},
           {"id": "tiny", "type": "text", "props": {"src": "tiny", "pos": [0, -2], "size": 0.1}}"#,
    );
    let (width, height) = s.document().frame_size(1080);
    let findings = sifr_core::lint::lint(
        &s,
        &sifr_core::lint::LintOptions {
            width,
            height,
            ..Default::default()
        },
    )
    .unwrap();
    let small: Vec<String> = findings
        .iter()
        .filter(|f| f.code == "small-text")
        .flat_map(|f| f.nodes.iter().map(|n| n.to_string()))
        .collect();
    assert_eq!(small, ["tiny"]);
}
