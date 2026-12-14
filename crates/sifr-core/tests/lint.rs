//! Layout checks: each finding on a scene built to have it, and none on
//! the examples.

use sifr_core::Session;
use sifr_core::lint::{LintOptions, lint};

/// An example with the files it draws handed over (from the examples
/// folder), as a host would.
fn with_files(json: &str) -> Session {
    let mut s = Session::from_json(json).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for asset in s.assets() {
        let path = dir.join(&asset.src);
        match asset.kind {
            sifr_core::assets::AssetKind::Vector => s
                .set_svg(&asset.src, &std::fs::read_to_string(&path).unwrap())
                .unwrap(),
            sifr_core::assets::AssetKind::Image => s
                .set_image(&asset.src, std::fs::read(&path).unwrap())
                .unwrap(),
            sifr_core::assets::AssetKind::Font => s
                .set_font(&asset.src, &std::fs::read(&path).unwrap())
                .unwrap(),
        }
    }
    s
}

fn codes(json: &str) -> Vec<(String, Vec<String>)> {
    let s = with_files(json);
    lint(&s, &LintOptions::default())
        .unwrap()
        .into_iter()
        .map(|f| (f.code, f.nodes.iter().map(|n| n.to_string()).collect()))
        .collect()
}

#[test]
fn every_check_finds_its_problem() {
    let found = codes(include_str!("bad-layout.json"));
    let has = |code: &str, nodes: &[&str]| found.iter().any(|(c, n)| c == code && n == nodes);
    assert!(has("offscreen", &["far"]), "{found:?}");
    assert!(has("clipped", &["edge"]), "{found:?}");
    assert!(has("overlap", &["a", "b"]), "{found:?}");
    // The y axis runs through the sum formula.
    assert!(has("crossing", &["ax", "sum"]), "{found:?}");
    assert!(has("small-text", &["tiny"]), "{found:?}");
    assert!(has("orphan", &["lbl", "d"]), "{found:?}");
    assert_eq!(found.len(), 6, "{found:?}");
}

#[test]
fn the_examples_are_clean() {
    for (name, json) in [
        ("parabola", include_str!("../../../examples/parabola.json")),
        ("shapes", include_str!("../../../examples/shapes.json")),
        ("riemann", include_str!("../../../examples/riemann.json")),
        ("groups", include_str!("../../../examples/groups.json")),
        ("algebra", include_str!("../../../examples/algebra.json")),
        ("graphs", include_str!("../../../examples/graphs.json")),
        // With captions, so the caption band is checked too.
        (
            "derivative",
            include_str!("../../../examples/derivative/scene.json"),
        ),
        (
            "surface3d",
            include_str!("../../../examples/surface3d.json"),
        ),
        ("space3d", include_str!("../../../examples/space3d.json")),
        ("emphasis", include_str!("../../../examples/emphasis.json")),
        ("curves", include_str!("../../../examples/curves.json")),
        (
            "transform",
            include_str!("../../../examples/transform.json"),
        ),
        ("motion", include_str!("../../../examples/motion.json")),
        ("fields", include_str!("../../../examples/fields.json")),
        ("files", include_str!("../../../examples/files.json")),
        ("tables", include_str!("../../../examples/tables.json")),
        ("solids", include_str!("../../../examples/solids.json")),
        ("charts", include_str!("../../../examples/charts.json")),
        ("venn", include_str!("../../../examples/venn.json")),
        ("networks", include_str!("../../../examples/networks.json")),
        ("text", include_str!("../../../examples/text.json")),
        ("vertical", include_str!("../../../examples/vertical.json")),
        (
            "magnifier",
            include_str!("../../../examples/magnifier.json"),
        ),
        ("arrows", include_str!("../../../examples/arrows.json")),
        ("mesh", include_str!("../../../examples/mesh.json")),
        ("linear3d", include_str!("../../../examples/linear3d.json")),
        ("planes3d", include_str!("../../../examples/planes3d.json")),
    ] {
        assert_eq!(codes(json), [], "{name}");
    }
}

#[test]
fn captions_must_not_cover_anything() {
    let json = r#"{"schema": 1, "fps": 30, "params": [], "audio": [],
        "nodes": [{"id": "low", "type": "text", "props": {"src": "down here", "pos": [0, -3.6]}},
                  {"id": "high", "type": "text", "props": {"src": "up here", "pos": [0, 1]}}],
        "beats": [{"id": "b", "frames": 30, "caption": "A caption along the bottom.", "clips": []}]}"#;
    let found = codes(json);
    assert_eq!(
        found,
        [("under-caption".to_owned(), vec!["low".to_owned()])]
    );
}

#[test]
fn text_size_is_judged_at_the_export_size() {
    let json = r#"{"schema": 1, "fps": 30, "params": [], "beats": [], "audio": [],
        "nodes": [{"id": "t", "type": "text", "props": {"src": "hi", "size": 0.25}}]}"#;
    let s = Session::from_json(json).unwrap();
    // 0.25 units at 1080p is 30 px; at 480p it is 13 px, below 0.018 * 480.
    assert!(lint(&s, &LintOptions::default()).unwrap().is_empty());
    let small = LintOptions {
        width: 854,
        height: 480,
        ..Default::default()
    };
    assert_eq!(lint(&s, &small).unwrap()[0].code, "small-text");
}
