//! Drawing and the session API on the running example.

use sifr_core::display::{DisplayItem, PathCmd};
use sifr_core::{Session, draw};

const EXAMPLE: &str = include_str!("../../../examples/parabola.json");

fn session() -> Session {
    Session::from_json(EXAMPLE).expect("example loads")
}

#[test]
fn dot_is_drawn_where_the_axes_put_it() {
    let s = session();
    let list = s.display_list(130, 1280, 720).unwrap();
    assert_eq!((list.width, list.height), (1280, 720));
    // Background first.
    // Background first; no camera node, so it belongs to no node.
    assert!(matches!(&list.items[0], DisplayItem::Fill { node, .. } if node == ""));

    // Independently map the dot's axes coordinates to pixels: axes centred at
    // (-3, 0), 7x7 units, x in [-3, 3], y in [-1, 9]; default camera is 16
    // units across 1280 px (80 px per unit), centred on the origin.
    let a = 107.0 / 216.0;
    let sx = -3.0 + ((a + 3.0) / 6.0 - 0.5) * 7.0;
    let sy = ((a * a + 1.0) / 10.0 - 0.5) * 7.0;
    let (cx, cy, r) = (sx * 80.0 + 640.0, 360.0 - sy * 80.0, 0.1 * 80.0);

    let dot = list
        .items
        .iter()
        .find_map(|item| match item {
            DisplayItem::Fill { node, path, .. } if node == "dot" => Some(path),
            _ => None,
        })
        .expect("dot is filled");
    let PathCmd::MoveTo([x, y]) = dot.0[0] else {
        panic!("circle starts with MoveTo");
    };
    assert!(
        (x - (cx + r)).abs() < 1e-9 && (y - cy).abs() < 1e-9,
        "dot at ({x}, {y})"
    );
}

#[test]
fn plot_draws_on_during_its_create_clip() {
    let s = session();
    let points = |frame| {
        s.display_list(frame, 1280, 720)
            .unwrap()
            .items
            .iter()
            .find_map(|item| match item {
                DisplayItem::Stroke { node, path, .. } if node == "parabola" => Some(path.0.len()),
                _ => None,
            })
            .unwrap_or(0)
    };
    assert_eq!(points(0), 0, "nothing drawn at progress 0");
    let half = points(30);
    let full = points(60);
    assert!(half > 10 && half < full, "half {half}, full {full}");
}

#[test]
fn morph_rule_crossfade_still_crossfades() {
    let mut s = session();
    s.apply_json(r#"{"op": "setClip", "clip": {"id": "c3", "type": "morph", "from": "eq1", "to": "eq2", "match": "crossfade"}}"#)
        .unwrap();
    let list = s.display_list(225, 1280, 720).unwrap();
    let layers: Vec<(&str, f64)> = list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::PushLayer { node, opacity, .. } => Some((node.as_str(), *opacity)),
            _ => None,
        })
        .collect();
    assert_eq!(layers, vec![("eq1", 0.5), ("eq2", 0.5)]);
}

#[test]
fn layers_balance_and_svg_is_well_formed() {
    let s = session();
    for frame in [0, 30, 130, 225, 269] {
        let list = s.display_list(frame, 640, 360).unwrap();
        let mut depth = 0i32;
        for item in &list.items {
            match item {
                DisplayItem::PushLayer { .. } => depth += 1,
                DisplayItem::PopLayer => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0);
        }
        assert_eq!(depth, 0, "frame {frame}");
        let svg = s.svg(frame, 640, 360).unwrap();
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        assert_eq!(svg.matches("<g").count(), svg.matches("</g>").count());
    }
}

#[test]
fn camera_node_pans_and_zooms() {
    let mut s = session();
    s.apply_json(r#"{"op": "addNode", "node": {"id": "cam", "type": "camera", "props": {"width": 8, "center": [1, 0]}}}"#)
        .unwrap();
    let scene = s.evaluate(0).unwrap();
    let view = draw::View::of(&scene, 1280, 720);
    assert_eq!(view.scale, 160.0);
    assert_eq!(view.to_px([1.0, 0.0]), [640.0, 360.0]);
}

#[test]
fn frame_specs() {
    let s = session();
    let f = |spec| s.resolve_frame(spec).unwrap();
    assert_eq!(f("130"), 130);
    assert_eq!(f("2.5s"), 150);
    assert_eq!(f("b2"), 60);
    assert_eq!(f("b2+10"), 70);
    assert_eq!(f("b2@0.5"), 120);
    assert_eq!(f("b3@1"), 269);
    assert_eq!(f("end"), 269);
    let err = s.resolve_frame("b9").unwrap_err();
    assert_eq!(err.code, "frame");
    assert!(err.hint.unwrap().contains("b1, b2, b3"));
}

#[test]
fn problems_carry_codes_and_hints() {
    let mut s = session();
    let err = s
        .apply_json(
            r#"{"op": "setProp", "node": "dot", "prop": "pos", "value": {"expr": "[a, ghost.y]"}}"#,
        )
        .unwrap_err();
    assert_eq!(err.code, "unknown-node");
    assert_eq!(err.at.as_deref(), Some("node `dot` prop `pos`"));
    assert!(err.hint.unwrap().contains("parabola"));

    let err = s
        .apply_json(r#"[{"op": "setProp", "node": "dot", "prop": "colour", "value": "red"}]"#)
        .unwrap_err();
    assert_eq!(err.code, "unknown-prop");
    assert!(err.hint.unwrap().contains("color"));

    let err = s
        .apply_json(r##"{"op": "setProp", "node": "dot", "prop": "color", "value": "chartreuse"}"##)
        .unwrap_err();
    assert_eq!(err.code, "invalid");

    let err = Session::from_json("{ \"schema\": 1, ").err().unwrap();
    assert_eq!(err.code, "json");
    assert!(err.at.unwrap().starts_with("line 1"));

    // The session is unchanged after errors, and undo works after a success.
    assert!(!s.can_undo());
    let inverse = s
        .apply_json(r##"{"op": "setProp", "node": "dot", "prop": "color", "value": "#ff0000"}"##)
        .unwrap();
    assert_eq!(inverse.ops.len(), 1);
    assert!(s.undo().unwrap());
    assert_eq!(s.document(), session().document());
    assert!(s.redo().unwrap());
}

#[test]
fn types_describe_themselves() {
    let types = sifr_core::Registry::builtin().describe();
    let names: Vec<&str> = types.iter().map(|t| t.name.as_str()).collect();
    for name in [
        "axes", "camera", "dot", "math", "plot", "text", "line", "arrow", "circle",
    ] {
        assert!(names.contains(&name), "missing type {name}");
    }
    let plot = types.iter().find(|t| t.name == "plot").unwrap();
    let f = plot.props.iter().find(|p| p.name == "fn").unwrap();
    assert_eq!(f.ty, "fn(x)");
    assert!(f.required && !f.animatable);

    // Shapes share a morph family; formulas and text share another.
    let family = |n: &str| types.iter().find(|t| t.name == n).unwrap().family.clone();
    assert_eq!(family("circle"), family("rect"));
    assert_eq!(family("plot"), family("circle"));
    assert_eq!(family("math"), family("text"));
    assert_ne!(family("math"), family("circle"));
    assert_eq!(family("axes"), None);

    // Choices list their options; points are animatable.
    let arrow = types.iter().find(|t| t.name == "arrow").unwrap();
    let tips = arrow.props.iter().find(|p| p.name == "tips").unwrap();
    assert_eq!(
        tips.options.as_deref(),
        Some(&["end", "start", "both"].map(String::from)[..])
    );
    let polygon = types.iter().find(|t| t.name == "polygon").unwrap();
    assert!(
        polygon
            .props
            .iter()
            .find(|p| p.name == "points")
            .unwrap()
            .animatable
    );
}

#[test]
fn props_naming_files_say_which_files() {
    let types = sifr_core::Registry::builtin().describe();
    let files = |ty: &str, prop: &str| {
        let t = types.iter().find(|t| t.name == ty).unwrap();
        t.props
            .iter()
            .find(|p| p.name == prop)
            .unwrap()
            .files
            .clone()
    };
    let list = |e: &[&str]| Some(e.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    assert_eq!(files("image", "src"), list(&["png", "jpg", "jpeg"]));
    assert_eq!(files("svg", "src"), list(&["svg"]));
    assert_eq!(files("text", "fontFile"), list(&["ttf", "otf", "ttc"]));
    // Other text props name no file.
    assert_eq!(files("text", "src"), None);
    assert_eq!(files("code", "src"), None);
}

#[test]
fn misspelt_fields_are_rejected() {
    let mut s = session();
    let cases = [
        // A typo in setProp's value, or no value at all, must not unset the prop.
        (
            r#"{"op": "setProp", "node": "eq1", "prop": "pos", "valeu": [0, 0]}"#,
            "valeu",
        ),
        (
            r#"{"op": "setProp", "node": "eq1", "prop": "pos"}"#,
            "value",
        ),
        // Unknown op fields.
        (
            r#"{"op": "resizeBeat", "id": "b2", "frames": 60, "length": 3}"#,
            "length",
        ),
        // Unknown clip fields, and fields from another clip type.
        (
            r#"{"op": "addClip", "beat": "b3", "clip": {"id": "g", "type": "tween", "target": "a", "to": 1, "easing": "linear"}}"#,
            "easing",
        ),
        (
            r#"{"op": "addClip", "beat": "b3", "clip": {"id": "g", "type": "tween", "target": "a", "to": 1, "duration": 30}}"#,
            "duration",
        ),
        (
            r#"{"op": "addClip", "beat": "b3", "clip": {"id": "g", "type": "tween", "node": "dot", "target": "a", "to": 1}}"#,
            "no `node` field",
        ),
        (
            r#"{"op": "addClip", "beat": "b3", "clip": {"id": "g", "type": "fade", "node": "dot"}}"#,
            "unknown clip type",
        ),
        (
            r#"{"op": "addClip", "beat": "b3", "clip": {"id": "g", "type": "create"}}"#,
            "needs `node`",
        ),
        (r#"{"ops": [], "lable": "x"}"#, "lable"),
    ];
    for (tx, expect) in cases {
        let err = s.apply_json(tx).expect_err(tx);
        assert_eq!(err.code, "json", "{tx}");
        assert!(err.message.contains(expect), "{tx}: {}", err.message);
    }
    assert_eq!(s.document(), session().document());

    // The strict reader still accepts every valid clip shape, and documents
    // round-trip through it.
    let ok = r#"[
        {"op": "setProp", "node": "eq1", "prop": "pos", "value": null},
        {"op": "addClip", "beat": "b3", "clip": {"id": "g", "type": "tween", "target": "dot.radius", "to": 0.2, "frames": 30, "offset": 5, "ease": "easeOut"}},
        {"op": "addClip", "beat": "b1", "clip": {"id": "h", "type": "create", "node": "dot", "ease": "linear"}}
    ]"#;
    s.apply_json(ok).unwrap();
    let json = s.to_json();
    assert_eq!(Session::from_json(&json).unwrap().document(), s.document());
}
