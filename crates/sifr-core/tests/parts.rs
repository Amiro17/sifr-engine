//! Named parts of formulas: `\part{name}{...}` lays out exactly as its body
//! would, clips can create, exit and indicate one part, and morphs pair
//! parts with the same name.

use sifr_core::typeset::{self, Item};
use sifr_core::{Session, tex};

const W: u32 = 1280;
const H: u32 = 720;

fn items(src: &str) -> Vec<Item> {
    typeset::typeset(src)
        .unwrap_or_else(|e| panic!("{src}: {e}"))
        .items
}

#[test]
fn a_part_moves_nothing() {
    // Each pair lays out identically: a script base, a relation, a binary
    // operator, inside a fraction, an aligned cell, nested parts, the whole.
    for (plain, wrapped) in [
        ("x^2 + 1", r"\part{b}{x}^2 + 1"),
        ("a = b", r"a \part{r}{=} b"),
        ("a + b", r"a \part{p}{+} b"),
        ("a + b", r"\part{p}{a +} b"),
        (r"\frac{a+b}{c}", r"\frac{\part{n}{a+b}}{c}"),
        (r"x &= 1 \\ y &= 2", r"x &\part{r}{= 1} \\ y &= 2"),
        ("f(x) = x^2 + 2x", r"f(x) = \part{rhs}{\part{sq}{x^2} + 2x}"),
        (r"\sqrt{x}", r"\part{all}{\sqrt{x}}"),
        ("-x", r"\part{m}{-}x"),
    ] {
        assert_eq!(items(plain), items(wrapped), "{wrapped}");
    }
}

#[test]
fn parts_cover_their_items_outermost_first() {
    let f = typeset::typeset(r"f(x) = \part{rhs}{\part{sq}{x^2} + 2x}").unwrap();
    assert_eq!(f.part_names(), ["rhs", "sq"]);
    let rhs = f.part("rhs").unwrap();
    let sq = f.part("sq").unwrap();
    assert!(rhs.start <= sq.start && sq.end <= rhs.end);
    assert_eq!(sq.len(), 2, "x and the 2");
    assert_eq!(rhs.len(), 5, "x, 2, +, 2, x");
    assert_eq!(rhs.end, f.items.len());
    // A part on a script base covers the base, not its script.
    let g = typeset::typeset(r"\part{b}{x}^2").unwrap();
    assert_eq!(g.part("b").unwrap(), 0..1);
}

#[test]
fn part_names_are_checked() {
    let err = |src: &str| tex::parse(src).unwrap_err().message;
    assert!(err(r"\part{a}{x} + \part{a}{y}").contains("named twice"));
    assert!(err(r"\part{2x}{x}").contains("not a part name"));
    assert!(err(r"\part{}{x}").contains("not a part name"));
}

fn scene(src: &str, clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "eq", "type": "math", "props": {{"src": "{src}"}}}},
            {{"id": "c", "type": "circle", "props": {{"pos": [4, 0]}}}}
        ], "beats": [{{"id": "b", "frames": 40, "clips": [{clips}]}}], "audio": []}}"#
    ))
}

#[test]
fn clips_name_parts_the_formula_has() {
    let src = r"a = \\part{rhs}{b + c}";
    assert!(
        scene(
            src,
            r#"{"id": "k", "type": "create", "node": "eq", "part": "rhs"}"#
        )
        .is_ok()
    );
    let err = scene(
        src,
        r#"{"id": "k", "type": "indicate", "node": "eq", "part": "lhs"}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-part");
    assert_eq!(err.hint.as_deref(), Some("parts of `eq` are: rhs"));
    let err = scene(
        "a = b",
        r#"{"id": "k", "type": "create", "node": "eq", "part": "rhs"}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-part");
    assert!(err.hint.unwrap().contains(r"\part{name}"));
    let err = scene(
        src,
        r#"{"id": "k", "type": "create", "node": "c", "part": "rhs"}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "invalid");
    assert!(err.message.contains("only formulas"));
    let err = scene(
        src,
        r#"{"id": "k", "type": "create", "node": "eq", "part": "rhs", "frames": 10},
           {"id": "l", "type": "create", "node": "eq", "part": "rhs", "offset": 20}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("more than one create"));
    let err = scene(
        src,
        r#"{"id": "k", "type": "exit", "node": "eq", "part": "rhs", "frames": 10},
           {"id": "l", "type": "create", "node": "eq", "part": "rhs", "offset": 20}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("before it is created"));
    // Tweens and morphs have no part.
    let err = scene(
        src,
        r#"{"id": "k", "type": "tween", "target": "c.radius", "to": 2, "part": "rhs"}"#,
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("no `part` field"), "{}", err.message);
    // A part create and a whole-node create can both be there.
    assert!(
        scene(
            src,
            r#"{"id": "k", "type": "create", "node": "eq", "frames": 10},
               {"id": "l", "type": "create", "node": "eq", "part": "rhs", "offset": 20}"#,
        )
        .is_ok()
    );
}

/// The display items drawn for node `eq`.
fn drawn(s: &Session, frame: u32) -> Vec<sifr_core::DisplayItem> {
    s.display_list(frame, W, H)
        .unwrap()
        .items
        .into_iter()
        .filter(|i| matches!(i, sifr_core::DisplayItem::Fill { node, .. } if node.as_str() == "eq"))
        .collect()
}

#[test]
fn a_part_create_shows_the_rest_from_the_start() {
    let src = r"a = \\part{rhs}{b + c}";
    let plain = scene(src, "").unwrap();
    let s = scene(
        src,
        r#"{"id": "k", "type": "create", "node": "eq", "part": "rhs", "offset": 10, "frames": 10}"#,
    )
    .unwrap();
    // Before its clip only `a =` shows; after it, exactly the plain formula.
    assert_eq!(drawn(&s, 0).len(), 2);
    assert_eq!(drawn(&s, 15).len(), 5);
    assert_eq!(drawn(&s, 25), drawn(&plain, 25));
    // A hidden part is not clickable: the formula's box covers `a =` only.
    let bounds = |s: &Session, f: u32| {
        s.bounds(f, W, H)
            .unwrap()
            .into_iter()
            .find(|b| b.node.as_str() == "eq")
            .unwrap()
            .rect
    };
    assert!(bounds(&s, 0).w < bounds(&plain, 0).w * 0.6);
    // An exit on the part hides it again, and the node stays.
    let s = scene(
        src,
        r#"{"id": "k", "type": "exit", "node": "eq", "part": "rhs", "offset": 10, "frames": 10}"#,
    )
    .unwrap();
    assert_eq!(drawn(&s, 5), drawn(&plain, 5));
    assert_eq!(drawn(&s, 25).len(), 2);
}

#[test]
fn morphs_pair_parts_by_name() {
    let doc = |from: &str, to: &str| {
        Session::from_json(&format!(
            r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
                {{"id": "p", "type": "math", "props": {{"src": "{from}"}}}},
                {{"id": "q", "type": "math", "props": {{"src": "{to}"}}}}
            ], "beats": [{{"id": "b", "frames": 20, "clips": [
                {{"id": "m", "type": "morph", "from": "p", "to": "q"}}
            ]}}], "audio": []}}"#
        ))
        .unwrap()
    };
    let list = |s: &Session| s.display_list(10, W, H).unwrap();
    // Without parts, the x on the left stays on the left.
    let plain = doc("x + y", "x + y");
    let named = doc(r"\\part{a}{x} + y", r"\\part{a}{x} + y");
    assert_eq!(list(&plain), list(&named), "same names, same pairing");
    // Naming the left x and the right one alike makes them pair: x moves.
    let swapped = doc(r"\\part{a}{x} + y", r"y + \\part{a}{x}");
    let unnamed = doc("x + y", "y + x");
    assert_ne!(list(&swapped), list(&unnamed));
}

#[test]
fn info_lists_parts_and_files_stay_clean() {
    let s = scene(r"a = \\part{rhs}{b + \\part{c}{c}}", "").unwrap();
    let info = s.info().unwrap();
    assert_eq!(info.nodes[0].parts, ["rhs", "c"]);
    assert!(info.nodes[1].parts.is_empty());
    // A clip without a part writes no `part` key.
    for example in [
        include_str!("../../../examples/algebra.json"),
        include_str!("../../../examples/derivative/scene.json"),
        include_str!("../../../examples/groups.json"),
    ] {
        let json = Session::from_json(example).unwrap().to_json();
        assert!(!json.contains("\"part\""));
    }
}

#[test]
fn a_hidden_part_stays_out_of_a_morph() {
    // Part `x` of `p` comes in at `when`: done by frame 1, or after the
    // morph.
    let doc = |when: &str| {
        Session::from_json(&format!(
            r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
                {{"id": "p", "type": "math", "props": {{"src": "a + \\part{{x}}{{c d e}}"}}}},
                {{"id": "q", "type": "math", "props": {{"src": "a + b"}}}}
            ], "beats": [{{"id": "b", "frames": 20, "clips": [
                {{"id": "m", "type": "morph", "from": "p", "to": "q", "frames": 10}},
                {{"id": "k", "type": "create", "node": "p", "part": "x", {when}}}
            ]}}], "audio": []}}"#
        ))
        .unwrap()
    };
    // `p`'s part `x` has not come in yet, so the morph starts from `a +` alone.
    let fills = |s: &Session| {
        s.display_list(1, W, H)
            .unwrap()
            .items
            .iter()
            .filter(
                |i| matches!(i, sifr_core::DisplayItem::Fill { node, .. } if node.as_str() == "p"),
            )
            .count()
    };
    let hidden = doc(r#""offset": 15"#);
    let shown = doc(r#""frames": 1"#);
    assert!(fills(&hidden) < fills(&shown));
}
