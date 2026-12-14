//! Tables of formulas (`table`) and code blocks (`code`): their layout,
//! parts and colours.

use sifr_core::code::{Kind, tokens};
use sifr_core::typeset::{self, Item};
use sifr_core::{DisplayItem, Session};

#[test]
fn cells_split_at_the_top_level_only() {
    let rows =
        typeset::table_cells(r"a & {b & c} \\ \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} & d");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].len(), 2);
    assert_eq!(rows[0][1].1.trim(), "{b & c}");
    assert_eq!(rows[1].len(), 2);
    assert!(rows[1][0].1.contains(r"\\ 3"));
    // Offsets point into the source.
    let src = r"x & y";
    let rows = typeset::table_cells(src);
    assert_eq!(&src[rows[0][1].0..], " y");
    // A trailing row break adds no row.
    assert_eq!(typeset::table_cells(r"a & b \\").len(), 1);
}

#[test]
fn tables_align_rule_and_name_their_parts() {
    let t = typeset::table(r"n & n^2 \\ 10 & 100 \\ 2 & 4", "lr", "header").unwrap();
    let names = t.part_names();
    assert_eq!(
        names,
        [
            "r1", "r1c1", "r1c2", "r2", "r2c1", "r2c2", "r3", "r3c1", "r3c2"
        ]
    );
    let rules = |lines| {
        typeset::table(r"a & b \\ c & d \\ e & f", "c", lines)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, Item::Rule { .. }))
            .count()
    };
    // header: one; rows: between rows; grid: 4 across and 3 down; none.
    assert_eq!(
        (rules("header"), rules("rows"), rules("grid"), rules("none")),
        (1, 2, 7, 0)
    );
    // Column 1 aligned left: its cells start at the same x; column 2
    // aligned right: its cells end at the same x.
    let first_x = |part: &str| {
        let r = t.part(part).unwrap();
        t.items[r]
            .iter()
            .filter_map(|i| match i {
                Item::Glyph { x, .. } => Some(*x),
                _ => None,
            })
            .fold(f64::INFINITY, f64::min)
    };
    assert!((first_x("r2c1") - first_x("r3c1")).abs() < 1e-9);
    assert!(first_x("r3c2") > first_x("r2c2"), "4 sits right of 100");
    // A cell's error points into the whole source.
    let err = typeset::table(r"a & \frac{1}", "c", "none").unwrap_err();
    assert!(err.offset.is_some_and(|o| o >= 4), "{err:?}");
}

fn scene(nodes: &str, clips: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 20, "clips": [{clips}]}}], "audio": []}}"#
    ))
}

const TABLE: &str = r#"{"id": "t", "type": "table", "props": {"rows": "x & y \\\\ 1 & 2"}}"#;

#[test]
fn clips_reach_rows_and_cells() {
    let s = scene(
        TABLE,
        r#"{"id": "c", "type": "create", "node": "t", "part": "r2", "offset": 10},
           {"id": "h", "type": "indicate", "node": "t", "part": "r1c2", "style": "box"}"#,
    )
    .unwrap();
    assert_eq!(s.info().unwrap().nodes[0].parts.len(), 6);
    // Before its create, row 2 is not drawn.
    let fills = |frame| {
        s.display_list(frame, 1280, 720)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { node, .. } if node.as_str() == "t"))
            .count()
    };
    assert!(fills(5) < fills(19));
    let err = scene(
        TABLE,
        r#"{"id": "h", "type": "indicate", "node": "t", "part": "r9"}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-part");
    assert!(err.hint.unwrap().contains("r2c1"));
}

#[test]
fn rust_is_coloured_by_kind() {
    let src = r#"// sum
fn add(a: u64, b: u64) -> u64 { let s = "a\"b"; a + 0x1F + Point::new(1.5) }"#;
    let kinds: Vec<(Kind, &str)> = tokens(src, "rust")
        .into_iter()
        .map(|(k, r)| (k, &src[r]))
        .collect();
    let kind = |text: &str| kinds.iter().find(|(_, t)| *t == text).map(|(k, _)| *k);
    assert_eq!(kind("// sum"), Some(Kind::Comment));
    assert_eq!(kind("fn"), Some(Kind::Keyword));
    assert_eq!(kind("add"), Some(Kind::Function));
    assert_eq!(kind("u64"), Some(Kind::Type));
    assert_eq!(kind(r#""a\"b""#), Some(Kind::String));
    assert_eq!(kind("0x1F"), Some(Kind::Number));
    assert_eq!(kind("Point"), Some(Kind::Type));
    assert_eq!(kind("new"), Some(Kind::Function));
    assert_eq!(kind("1.5"), Some(Kind::Number));
    assert_eq!(kind("s"), Some(Kind::Plain));
    assert_eq!(kind("{"), Some(Kind::Punct));
    // Python: comments with #, triple quotes; JSON keys.
    let py = "def f(x):  # doubles\n    return '''x''' * 2";
    let k: Vec<Kind> = tokens(py, "python").into_iter().map(|(k, _)| k).collect();
    assert!(k.contains(&Kind::Comment) && k.contains(&Kind::String) && k.contains(&Kind::Function));
    let json = r#"{"a": "b", "n": 1, "t": true}"#;
    let kinds: Vec<(Kind, &str)> = tokens(json, "json")
        .into_iter()
        .map(|(k, r)| (k, &json[r]))
        .collect();
    assert!(kinds.contains(&(Kind::Type, r#""a""#)) && kinds.contains(&(Kind::String, r#""b""#)));
    assert!(kinds.contains(&(Kind::Keyword, "true")) && kinds.contains(&(Kind::Number, "1")));
}

#[test]
fn code_is_monospaced_with_a_part_per_line() {
    let s = scene(
        r#"{"id": "c", "type": "code", "props": {"language": "python", "lineNumbers": true, "src": "x = 1\n\ty = x"}}"#,
        r#"{"id": "k", "type": "create", "node": "c", "part": "line2", "style": "write", "offset": 5}"#,
    )
    .unwrap();
    let state = s.evaluate(0).unwrap();
    let f = sifr_core::code::layout(state.node("c").unwrap()).unwrap();
    assert_eq!(f.part_names(), ["line1", "line2"]);
    // The panel comes first; every glyph is from the monospaced face, on
    // whole columns.
    assert!(matches!(f.items[0], Item::Rule { .. }));
    let advance = sifr_core::font::mono().advance();
    for item in &f.items[1..] {
        let Item::Glyph { glyph, x, .. } = item else {
            panic!()
        };
        assert!(*glyph >= sifr_core::font::MONO);
        let column = x / advance;
        assert!((column - column.round()).abs() < 1e-9);
    }
    // Line 2: its number, then `y` after the tab, at column 3 + 4.
    let line2 = &f.items[f.part("line2").unwrap()];
    let Item::Glyph { x, .. } = line2[1] else {
        panic!()
    };
    assert!((x / advance - 7.0).abs() < 1e-9, "{}", x / advance);
    // No panel when the background is transparent.
    let bare = scene(
        r#"{"id": "c", "type": "code", "props": {"src": "a", "background": "transparent"}}"#,
        "",
    )
    .unwrap();
    let state = bare.evaluate(0).unwrap();
    let f = sifr_core::code::layout(state.node("c").unwrap()).unwrap();
    assert!(f.items.iter().all(|i| matches!(i, Item::Glyph { .. })));
    // Writing line 2 leaves line 1 shown and line 2 hidden before it.
    let drawn = s.display_list(2, 1280, 720).unwrap();
    assert!(
        drawn
            .items
            .iter()
            .any(|i| matches!(i, DisplayItem::Fill { node, .. } if node.as_str() == "c"))
    );
}

#[test]
fn code_and_tables_are_checked_when_loaded() {
    // A character the code font lacks is refused, not dropped.
    let err = scene(
        r#"{"id": "c", "type": "code", "props": {"src": "x = 1 😀"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert!(
        err.message.contains("code font has no glyph"),
        "{}",
        err.message
    );
    // A cell's own part may not take a row or cell name.
    let err = scene(
        r#"{"id": "t", "type": "table", "props": {"rows": "\\part{r1}{x} & y"}}"#,
        "",
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("table's own names"), "{}", err.message);
    // Other part names are fine.
    assert!(
        scene(
            r#"{"id": "t", "type": "table", "props": {"rows": "\\part{rx}{x} & y"}}"#,
            ""
        )
        .is_ok()
    );
}
