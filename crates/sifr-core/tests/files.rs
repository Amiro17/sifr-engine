//! Files a scene draws: SVG files parsed into paths (`svg` nodes), handed
//! over by the host.

use sifr_core::display::{FillRule, Paint, PathCmd};
use sifr_core::svgfile::{self, SvgPaint};
use sifr_core::{DisplayItem, Session};

const BULB: &str = include_str!("../../../examples/files/bulb.svg");

#[test]
fn shapes_styles_and_transforms_are_read() {
    let image = svgfile::parse(BULB).unwrap();
    assert_eq!(
        [image.x, image.y, image.width, image.height],
        [0.0, 0.0, 64.0, 64.0]
    );
    // Five rays, the glass, two rims and the filament ring.
    assert_eq!(image.items.len(), 9);
    // Rays: stroked in currentColor, not filled (lines have no inside).
    assert!(image.items[..5].iter().all(|i| i.fill.is_none()
        && matches!(i.stroke, Some((SvgPaint::Current { .. }, w, ..)) if (w - 2.5).abs() < 1e-9)));
    // The glass: filled, no stroke.
    assert!(image.items[5].stroke.is_none());
    // The ring: style attribute, even-odd rule, opacity in the alpha.
    let (paint, rule) = image.items[8].fill.unwrap();
    assert_eq!(rule, FillRule::EvenOdd);
    let SvgPaint::Color(c) = paint else { panic!() };
    assert!((c.rgba[3] - 0.55).abs() < 1e-6);

    // Transforms compose down the tree; the default fill is black.
    let image = svgfile::parse(
        r#"<svg viewBox="0 0 10 10"><g transform="translate(5 1)"><rect transform="scale(2)" width="1" height="1"/></g></svg>"#,
    )
    .unwrap();
    let PathCmd::MoveTo(p) = image.items[0].path.0[0] else {
        panic!()
    };
    assert_eq!(p, [5.0, 1.0]);
    let PathCmd::LineTo(q) = image.items[0].path.0[2] else {
        panic!()
    };
    assert_eq!(q, [7.0, 3.0]);
    assert_eq!(
        image.items[0].fill,
        Some((
            SvgPaint::Color(Paint {
                rgba: [0.0, 0.0, 0.0, 1.0]
            }),
            FillRule::Nonzero
        ))
    );
    // A size without a viewBox works too.
    let image =
        svgfile::parse(r#"<svg width="20px" height="10px"><circle cx="5" cy="5" r="4"/></svg>"#)
            .unwrap();
    assert_eq!([image.width, image.height], [20.0, 10.0]);
}

#[test]
fn what_cannot_be_drawn_is_refused_by_name() {
    for (svg, says) in [
        (r#"<svg viewBox="0 0 1 1"><text>hi</text></svg>"#, "<text>"),
        (
            r##"<svg viewBox="0 0 1 1"><use href="#a"/></svg>"##,
            "<use>",
        ),
        (
            r#"<svg viewBox="0 0 1 1"><rect fill="url(#g)" width="1" height="1"/></svg>"#,
            "gradients",
        ),
        (
            r#"<svg viewBox="0 0 1 1"><g clip-path="url(#c)"/></svg>"#,
            "clip-path",
        ),
        (
            r#"<svg viewBox="0 0 1 1"><style>rect{fill:red}</style></svg>"#,
            "<style>",
        ),
        (r#"<svg viewBox="0 0 1 1"><svg/></svg>"#, "nested"),
        (r#"<svg><rect width="1" height="1"/></svg>"#, "viewBox"),
        (r#"<html/>"#, "<html>"),
        ("not xml", "XML"),
        (
            r#"<!DOCTYPE svg [<!ENTITY a "aaaa">]><svg viewBox="0 0 1 1"/>"#,
            "XML",
        ),
    ] {
        let err = svgfile::parse(svg).expect_err(svg);
        assert!(err.contains(says), "{svg}: {err}");
    }
}

fn scene(props: &str) -> Session {
    let props = if props.is_empty() {
        String::new()
    } else {
        format!(", {props}")
    };
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "b", "type": "svg", "props": {{"src": "bulb.svg"{props}}}}}
        ], "beats": [{{"id": "a", "frames": 20, "clips": []}}], "audio": []}}"#
    ))
    .unwrap()
}

fn drawn(s: &Session) -> Vec<DisplayItem> {
    s.display_list(0, 1280, 720)
        .unwrap()
        .items
        .into_iter()
        .filter(|i| matches!(i, DisplayItem::Fill { node, .. } | DisplayItem::Stroke { node, .. } if node.as_str() == "b"))
        .collect()
}

fn bounds(items: &[DisplayItem]) -> [f64; 4] {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for item in items {
        let (DisplayItem::Fill { path, .. } | DisplayItem::Stroke { path, .. }) = item else {
            continue;
        };
        for cmd in &path.0 {
            if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) = *cmd {
                b = [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ];
            }
        }
    }
    b
}

#[test]
fn an_svg_node_waits_for_its_file_then_draws_it_fitted() {
    let mut s = scene(r#""pos": [1, 0], "width": 4"#);
    // Not handed over yet: a crossed box, and the file listed as missing.
    assert_eq!(s.assets()[0].status, "missing");
    assert_eq!(drawn(&s).len(), 1);
    s.set_svg("bulb.svg", BULB).unwrap();
    assert_eq!(s.assets()[0].status, "ready");
    assert_eq!(s.info().unwrap().assets.len(), 1);
    let items = drawn(&s);
    assert_eq!(items.len(), 9);
    // 4 units wide (64 file units) about (1, 0): x from 560 to 880 px,
    // less the rays' round caps... the rays reach x = 1 and 63.
    let b = bounds(&items);
    assert!((b[0] - (720.0 - 160.0 + 5.0)).abs() < 1e-6, "{b:?}");
    assert!((b[2] - (720.0 + 160.0 - 5.0)).abs() < 1e-6, "{b:?}");
    // Even-odd survives into the display list.
    assert!(items.iter().any(|i| matches!(
        i,
        DisplayItem::Fill {
            rule: FillRule::EvenOdd,
            ..
        }
    )));
    // Strokes scale with the fit: 2.5 file units at 5 px a unit.
    assert!(
        items
            .iter()
            .any(|i| matches!(i, DisplayItem::Stroke { width, .. } if (width - 12.5).abs() < 1e-9))
    );
    // `color` recolours everything, keeping each paint's transparency.
    let mut tinted = scene(r#""color": "teal""#);
    tinted.set_svg("bulb.svg", BULB).unwrap();
    let teal = Paint::parse("teal").unwrap().rgba;
    for item in drawn(&tinted) {
        let (DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. }) = item else {
            continue;
        };
        assert_eq!(paint.rgba[..3], teal[..3]);
    }
    // A box of both width and height fits the file inside, keeping its
    // shape.
    let mut boxed = scene(r#""width": 6, "height": 2"#);
    boxed.set_svg("bulb.svg", BULB).unwrap();
    let b = bounds(&drawn(&boxed));
    assert!(
        b[3] - b[1] <= 160.0 + 1e-6 && b[2] - b[0] <= 160.0 + 1e-6,
        "{b:?}"
    );
}

#[test]
fn a_refused_file_is_recorded_and_drawn_as_missing() {
    let mut s = scene("");
    let err = s
        .set_svg("bulb.svg", r#"<svg viewBox="0 0 1 1"><text>x</text></svg>"#)
        .unwrap_err();
    assert_eq!(err.code, "asset");
    let a = &s.assets()[0];
    assert_eq!(a.status, "failed");
    assert!(a.problem.as_deref().unwrap().contains("<text>"));
    assert_eq!(drawn(&s).len(), 1, "the crossed box");
    // Files survive reloading the document.
    s.set_svg("bulb.svg", BULB).unwrap();
    let json = s.to_json();
    s.load_json(&json).unwrap();
    assert_eq!(s.assets()[0].status, "ready");
}

#[test]
fn an_svg_fades_in_as_it_is_created() {
    let mut s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "b", "type": "svg", "props": {"src": "bulb.svg"}}
        ], "beats": [{"id": "a", "frames": 20, "clips": [{"id": "c", "type": "create", "node": "b", "ease": "linear"}]}], "audio": []}"#,
    )
    .unwrap();
    s.set_svg("bulb.svg", BULB).unwrap();
    let glass = |frame| {
        s.display_list(frame, 1280, 720)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|i| match i {
                DisplayItem::Fill { node, paint, .. } if node.as_str() == "b" => {
                    Some(paint.rgba[3])
                }
                _ => None,
            })
            .next()
            .unwrap()
    };
    assert!((glass(10) - 0.5).abs() < 1e-3, "{}", glass(10));
}

const HILLS: &[u8] = include_bytes!("../../../examples/files/hills.png");

fn picture(group: &str, clips: &str) -> Session {
    let mut s = Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "g", "type": "group", "props": {{{group}}}}},
            {{"id": "p", "type": "image", "props": {{"group": "g", "src": "hills.png", "pos": [1, 0], "width": 4}}}}
        ], "beats": [{{"id": "a", "frames": 20, "clips": [{clips}]}}, {{"id": "z", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
    .unwrap();
    s.set_image("hills.png", HILLS.to_vec()).unwrap();
    s
}

/// The image item of node `p`: its quad's corners and opacity.
fn image(s: &Session, frame: u32) -> (Vec<[f64; 2]>, f64, [f64; 2]) {
    s.display_list(frame, 1280, 720)
        .unwrap()
        .items
        .into_iter()
        .find_map(|i| match i {
            DisplayItem::Image {
                node,
                path,
                opacity,
                size,
                ..
            } if node.as_str() == "p" => Some((
                path.0
                    .iter()
                    .filter_map(|c| match *c {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p),
                        _ => None,
                    })
                    .collect(),
                opacity,
                size,
            )),
            _ => None,
        })
        .expect("an image item")
}

#[test]
fn an_image_is_fitted_by_its_size_from_its_header() {
    assert_eq!(sifr_core::assets::image_size(HILLS), Some([320.0, 180.0]));
    let s = picture("", "");
    let (q, opacity, size) = image(&s, 0);
    assert_eq!(size, [320.0, 180.0]);
    assert_eq!(opacity, 1.0);
    // 4 units wide, 2.25 tall, about (1, 0): corners in px.
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    assert!(near(q[0], [720.0 - 160.0, 360.0 - 90.0]), "{q:?}");
    assert!(near(q[2], [720.0 + 160.0, 360.0 + 90.0]), "{q:?}");
    // Picked inside its quad.
    assert_eq!(
        s.pick(0, 1280, 720, [700.0, 380.0], 3.0)
            .unwrap()
            .map(|i| i.to_string())
            .as_deref(),
        Some("p")
    );
    // SVG output embeds it.
    let svg = s.svg(0, 1280, 720).unwrap();
    assert!(
        svg.contains(r#"href="data:image/png;base64,iVBORw0KGgo"#),
        "{}",
        &svg[..400]
    );
    // A JPEG header gives its size too; anything else is refused.
    let jpeg = include_bytes!("../../../examples/files/hills.jpg");
    assert_eq!(sifr_core::assets::image_size(jpeg), Some([320.0, 180.0]));
    let mut bad = picture("", "");
    assert_eq!(
        bad.set_image("hills.png", b"GIF89a".to_vec())
            .unwrap_err()
            .code,
        "asset"
    );
    assert_eq!(bad.assets()[0].status, "failed");
}

#[test]
fn an_image_fades_turns_with_its_group_and_rides_a_bend() {
    let s = picture(
        "",
        r#"{"id": "c", "type": "create", "node": "p", "ease": "linear"}"#,
    );
    assert!((image(&s, 10).1 - 0.5).abs() < 1e-9, "half faded in");
    // A quarter turn of its group: the quad turns with it.
    let s = picture(r#""rotate": 90"#, "");
    let (q, ..) = image(&s, 0);
    // Turned a quarter counter-clockwise, its top edge runs up the screen.
    assert!(
        (q[1][0] - q[0][0]).abs() < 1e-9 && q[1][1] < q[0][1],
        "{q:?}"
    );
    // In a shearing group it keeps its shape and moves with its centre:
    // (1, 0) stays (1, 0) under x' = x + y, so nothing moves.
    let plain = image(&picture("", ""), 0).0;
    let sheared = image(&picture(r#""matrix": [1, 1, 0, 1]"#, ""), 0).0;
    assert_eq!(plain, sheared);
    let lifted = image(&picture(r#""matrix": [1, 0, 0, 1], "pos": [0, 1]"#, ""), 0).0;
    assert!((lifted[0][1] - plain[0][1] + 80.0).abs() < 1e-9);
}

#[test]
fn lint_sees_images() {
    let mut s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "p", "type": "image", "props": {"src": "hills.png", "pos": [7, 0], "width": 4}}
        ], "beats": [{"id": "a", "frames": 5, "clips": []}], "audio": []}"#,
    )
    .unwrap();
    s.set_image("hills.png", HILLS.to_vec()).unwrap();
    let findings = sifr_core::lint::lint(&s, &Default::default()).unwrap();
    assert!(findings.iter().any(|f| f.code == "clipped"), "{findings:?}");
}
