//! `box` nodes: a box around another node, a group or a part of a formula,
//! following it; checked targets; no layout complaints against the target.

use sifr_core::lint::{LintOptions, lint};
use sifr_core::{DisplayItem, Session};

const W: u32 = 1280;
const H: u32 = 720;

fn doc(nodes: &str, clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}], "audio": []}}"#
    ))
}

const EQ: &str = r#"{"id": "eq", "type": "math", "props": {"src": "\\part{l}{(a+b)^2} = \\part{r}{a^2 + 2ab + b^2}"}}"#;

/// The box around a node's drawn paths, in frame px.
fn bounds(s: &Session, frame: u32, node: &str) -> [f64; 4] {
    let r = s
        .bounds(frame, W, H)
        .unwrap()
        .into_iter()
        .filter(|b| b.node.as_str() == node)
        .map(|b| b.rect)
        .reduce(|a, b| sifr_core::hit::Rect {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            w: (a.x + a.w).max(b.x + b.w) - a.x.min(b.x),
            h: (a.y + a.h).max(b.y + b.h) - a.y.min(b.y),
        })
        .unwrap_or_else(|| panic!("{node} not drawn"));
    [r.x, r.y, r.x + r.w, r.y + r.h]
}

#[test]
fn a_box_goes_around_a_part_and_follows_it() {
    let s = doc(
        &format!(
            r#"{EQ}, {{"id": "hb", "type": "box", "props": {{"target": "eq", "part": "r"}}}}"#
        ),
        "",
    )
    .unwrap();
    let (eq, hb) = (bounds(&s, 0, "eq"), bounds(&s, 0, "hb"));
    // Around the right-hand side: it ends past the formula's right end and
    // starts well after its left end.
    assert!(hb[2] > eq[2] && hb[0] > eq[0] + (eq[2] - eq[0]) * 0.3);
    assert!(hb[1] < eq[1] + 5.0 && hb[3] > eq[3] - 5.0);
    // Moving the formula moves the box.
    let moved = doc(
        &format!(
            r#"{}, {{"id": "hb", "type": "box", "props": {{"target": "eq", "part": "r"}}}}"#,
            EQ.replace(r#""props": {"#, r#""props": {"pos": [1, 1], "#)
        ),
        "",
    )
    .unwrap();
    let m = bounds(&moved, 0, "hb");
    assert!((m[0] - hb[0] - 80.0).abs() < 1e-6 && (m[1] - hb[1] + 80.0).abs() < 1e-6);
    // The box is there before its target is created.
    let early = doc(
        &format!(r#"{EQ}, {{"id": "hb", "type": "box", "props": {{"target": "eq"}}}}"#),
        r#"{"id": "c", "type": "create", "node": "eq", "offset": 10, "frames": 5}"#,
    )
    .unwrap();
    let list = early.display_list(0, W, H).unwrap();
    assert!(
        list.items
            .iter()
            .any(|i| matches!(i, DisplayItem::Stroke { node, .. } if node.as_str() == "hb"))
    );
}

#[test]
fn a_box_around_a_group_covers_its_members() {
    let s = doc(
        r#"{"id": "g", "type": "group", "props": {"pos": [1, 0], "rotate": 20}},
           {"id": "a", "type": "circle", "props": {"group": "g", "radius": 0.5}},
           {"id": "c", "type": "circle", "props": {"group": "g", "pos": [2, 0], "radius": 0.5}},
           {"id": "gb", "type": "box", "props": {"target": "g"}}"#,
        "",
    )
    .unwrap();
    let gb = bounds(&s, 0, "gb");
    for m in ["a", "c"] {
        let b = bounds(&s, 0, m);
        assert!(
            gb[0] < b[0] && gb[1] < b[1] && gb[2] > b[2] && gb[3] > b[3],
            "{m}"
        );
    }
}

/// The box around what these nodes draw (their paths alone, without the
/// extra area a formula is picked by), in frame px.
fn drawn(s: &Session, frame: u32, nodes: &[&str]) -> [f64; 4] {
    let list = s.display_list(frame, W, H).unwrap();
    sifr_core::hit::bounds(&list, &[])
        .into_iter()
        .filter(|b| nodes.contains(&b.node.as_str()))
        .map(|b| [b.rect.x, b.rect.y, b.rect.x + b.rect.w, b.rect.y + b.rect.h])
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
        .unwrap_or_else(|| panic!("{nodes:?} not drawn"))
}

/// Whether `outer` holds `inner` (frame px), allowing for rounding.
fn holds(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0] + 1e-6
        && outer[1] <= inner[1] + 1e-6
        && outer[2] >= inner[2] - 1e-6
        && outer[3] >= inner[3] - 1e-6
}

fn width(r: [f64; 4]) -> f64 {
    r[2] - r[0]
}

#[test]
fn a_box_follows_a_pulse_on_its_target() {
    // The pulse runs over frames 0 to 10 of the 20-frame beat. Each case:
    // the box's own props, the clip, and what the box must hold.
    let cases = [
        // The whole formula.
        (r#""target": "eq""#, r#""node": "eq""#, "eq"),
        // A part of it, boxed alone, and the whole formula boxed while
        // only that part swells.
        (
            r#""target": "eq", "part": "r""#,
            r#""node": "eq", "part": "r""#,
            "",
        ),
        (r#""target": "eq""#, r#""node": "eq", "part": "r""#, "eq"),
        // A group, each member swelling about its own centre.
        (r#""target": "g""#, r#""node": "g""#, "g"),
        // With a wiggle, the box holds the turned formula.
        (r#""target": "eq""#, r#""node": "eq", "wiggle": 12"#, "eq"),
    ];
    let group = r#"{"id": "g", "type": "group", "props": {"pos": [0, -2]}},
        {"id": "a", "type": "text", "props": {"group": "g", "src": "one", "pos": [-1, 0]}},
        {"id": "c", "type": "text", "props": {"group": "g", "src": "two", "pos": [1, 0]}}"#;
    for (props, on, held) in cases {
        let nodes =
            format!(r#"{EQ}, {group}, {{"id": "hb", "type": "box", "props": {{{props}}}}}"#);
        let clip = format!(r#"{{"id": "p", "type": "indicate", {on}, "frames": 10}}"#);
        let s = doc(&nodes, &clip).unwrap_or_else(|p| panic!("{props}: {p:?}"));
        let still = doc(&nodes, "").unwrap();
        for frame in 0..20 {
            let (hb, rest) = (drawn(&s, frame, &["hb"]), drawn(&still, frame, &["hb"]));
            match held {
                "g" => assert!(
                    holds(hb, drawn(&s, frame, &["a", "c"])),
                    "{props} at {frame}"
                ),
                "eq" => {
                    let eq = drawn(&s, frame, &["eq"]);
                    assert!(holds(hb, eq), "{props} at {frame}: {hb:?} {eq:?}");
                }
                // The part alone: never smaller than at rest, and past the
                // swollen part's right end, which is the formula's.
                _ => {
                    let eq = drawn(&s, frame, &["eq"]);
                    assert!(holds(hb, rest), "{props} at {frame}");
                    assert!(hb[2] >= eq[2], "{props} at {frame}: {hb:?} {eq:?}");
                }
            }
            // Bigger mid-pulse, and exactly as at rest once it is over.
            if frame == 5 {
                assert!(width(hb) > width(rest) + 5.0, "{props}: {hb:?} {rest:?}");
            }
            if frame >= 10 {
                assert_eq!(hb, rest, "{props} at {frame}");
            }
        }
    }
}

#[test]
fn a_brace_follows_a_pulse_on_its_target() {
    let nodes = format!(r#"{EQ}, {{"id": "br", "type": "brace", "props": {{"target": "eq"}}}}"#);
    let s = doc(
        &nodes,
        r#"{"id": "p", "type": "indicate", "node": "eq", "frames": 10}"#,
    )
    .unwrap();
    let still = doc(&nodes, "").unwrap();
    for frame in 0..20 {
        let (br, rest, eq) = (
            drawn(&s, frame, &["br"]),
            drawn(&still, frame, &["br"]),
            drawn(&s, frame, &["eq"]),
        );
        // Below the formula as it swells, as wide as it grows.
        assert!(br[1] >= eq[3], "at {frame}: {br:?} {eq:?}");
        if frame == 5 {
            assert!(width(br) > width(rest) + 5.0, "{br:?} {rest:?}");
        }
        if frame >= 10 {
            assert_eq!(br, rest, "at {frame}");
        }
    }
}

#[test]
fn a_box_pulsed_with_its_target_swells_once() {
    // A group holding a formula and its box, pulsed as one: the box follows
    // the formula's swell and is tinted, but does not swell again.
    let nodes = format!(
        r#"{}, {{"id": "g", "type": "group", "props": {{}}}},
           {{"id": "hb", "type": "box", "props": {{"group": "g", "target": "eq", "color": "white"}}}}"#,
        EQ.replace(r#""props": {"#, r#""props": {"group": "g", "#)
    );
    let s = doc(
        &nodes,
        r#"{"id": "p", "type": "indicate", "node": "g", "frames": 10}"#,
    )
    .unwrap();
    let still = doc(&nodes, "").unwrap();
    let (eq, hb, rest) = (
        drawn(&s, 5, &["eq"]),
        drawn(&s, 5, &["hb"]),
        drawn(&still, 5, &["hb"]),
    );
    assert!(holds(hb, eq), "{hb:?} {eq:?}");
    // The formula swells by 1.2; its box by about as much, not 1.44 times.
    let grown = width(hb) / width(rest);
    assert!(grown > 1.1 && grown < 1.25, "{grown}");
    // Tinted with the formula: white turning yellow.
    let list = s.display_list(5, W, H).unwrap();
    assert!(list.items.iter().any(|i| {
        matches!(i, DisplayItem::Stroke { node, paint, .. }
            if node.as_str() == "hb" && paint.rgba[2] < 0.9)
    }));
}

#[test]
fn targets_are_checked() {
    let err = doc(
        &format!(
            r#"{EQ}, {{"id": "hb", "type": "box", "props": {{"target": "eq", "part": "mid"}}}}"#
        ),
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-part");
    assert_eq!(err.hint.as_deref(), Some("parts of `eq` are: l, r"));
    let err = doc(
        r#"{"id": "x", "type": "box", "props": {"target": "y"}}, {"id": "y", "type": "box", "props": {"target": "x"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "cycle");
    let err = doc(
        r#"{"id": "v", "type": "view3d", "props": {}}, {"id": "p", "type": "point3d", "props": {"view": "v"}},
           {"id": "pb", "type": "box", "props": {"target": "p"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert!(
        err.message.contains("go around the view"),
        "{}",
        err.message
    );
}

#[test]
fn layout_checks_pass_over_a_box_around_its_own_formula() {
    let s = doc(
        &format!(
            r#"{EQ}, {{"id": "hb", "type": "box", "props": {{"target": "eq", "part": "l"}}}}"#
        ),
        "",
    )
    .unwrap();
    let findings = lint(&s, &LintOptions::default()).unwrap();
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn boxes_morph_from_part_to_part() {
    let s = doc(
        &format!(
            r#"{EQ}, {{"id": "p", "type": "box", "props": {{"target": "eq", "part": "l"}}}},
               {{"id": "q", "type": "box", "props": {{"target": "eq", "part": "r"}}}}"#
        ),
        r#"{"id": "m", "type": "morph", "from": "p", "to": "q"}"#,
    )
    .unwrap();
    let (start, end) = (bounds(&s, 0, "p"), bounds(&s, 19, "p"));
    // Drawn under `p` as it travels from the left part to the right one.
    assert!(end[0] > start[2] - 20.0, "{start:?} -> {end:?}");
}

#[test]
fn a_brace_runs_along_a_side_of_a_part() {
    let around = r#"{"id": "hb", "type": "box", "props": {"target": "eq", "part": "r", "padding": 0, "width": 0.001}}"#;
    for side in ["below", "above", "left", "right"] {
        let s = doc(
            &format!(
                r#"{EQ}, {around},
                {{"id": "br", "type": "brace", "props": {{"target": "eq", "part": "r", "side": "{side}"}}}},
                {{"id": "lb", "type": "text", "props": {{"src": "n", "attach": "br", "offset": [0, 0]}}}}"#
            ),
            "",
        )
        .unwrap_or_else(|p| panic!("{p:?}"));
        let (part, br, lb) = (
            bounds(&s, 0, "hb"),
            bounds(&s, 0, "br"),
            bounds(&s, 0, "lb"),
        );
        let near = |a: f64, b: f64| (a - b).abs() < 4.0;
        match side {
            "below" | "above" => {
                assert!(
                    near(br[0], part[0]) && near(br[2], part[2]),
                    "{side}: {br:?} {part:?}"
                );
                if side == "below" {
                    assert!(br[1] >= part[3] - 1.0, "{side}: {br:?} {part:?}");
                } else {
                    assert!(br[3] <= part[1] + 1.0, "{side}: {br:?} {part:?}");
                }
            }
            _ => {
                assert!(
                    near(br[1], part[1]) && near(br[3], part[3]),
                    "{side}: {br:?} {part:?}"
                );
                if side == "left" {
                    assert!(br[2] <= part[0] + 1.0, "{side}: {br:?} {part:?}");
                } else {
                    assert!(br[0] >= part[2] - 1.0, "{side}: {br:?} {part:?}");
                }
            }
        }
        // A label attached to the brace sits at the middle of where it runs.
        let centre = |r: [f64; 4]| [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
        let (c, p) = (centre(lb), centre(part));
        if side == "below" || side == "above" {
            assert!(near(c[0], p[0]), "{side}: label at {c:?}, part at {p:?}");
        } else {
            assert!(near(c[1], p[1]), "{side}: label at {c:?}, part at {p:?}");
        }
        // Its ends are its target's, so it has no handles of its own.
        assert!(
            s.handles(0, W, H)
                .unwrap()
                .iter()
                .all(|h| h.node.as_str() != "br"),
            "{side}"
        );
    }
    // Without a target it runs from `from` to `to`, with handles.
    let s = doc(
        r#"{"id": "br", "type": "brace", "props": {"from": [-1, 0], "to": [1, 0]}}"#,
        "",
    )
    .unwrap();
    assert_eq!(
        s.handles(0, W, H)
            .unwrap()
            .iter()
            .filter(|h| h.node.as_str() == "br")
            .count(),
        2
    );
    // An unknown part is refused with the parts listed.
    let err = doc(
        &format!(
            r#"{EQ}, {{"id": "br", "type": "brace", "props": {{"target": "eq", "part": "mid"}}}}"#
        ),
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-part");
}
