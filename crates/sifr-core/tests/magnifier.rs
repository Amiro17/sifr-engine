//! The magnifier: copies cut to its region, enlarged into the inset, as
//! plain paths that stay inside it.

use sifr_core::display::PathCmd;
use sifr_core::{DisplayItem, Session};

fn scene(nodes: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}],
            "beats": [{{"id": "b", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn items(s: &Session, id: &str) -> Vec<DisplayItem> {
    s.display_list(0, 1280, 720)
        .unwrap()
        .items
        .into_iter()
        .filter(|i| match i {
            DisplayItem::Fill { node, .. }
            | DisplayItem::Stroke { node, .. }
            | DisplayItem::Image { node, .. }
            | DisplayItem::PushLayer { node, .. } => node.as_str() == id,
            DisplayItem::PopLayer => false,
        })
        .collect()
}

fn points(item: &DisplayItem) -> Vec<[f64; 2]> {
    let path = match item {
        DisplayItem::Fill { path, .. }
        | DisplayItem::Stroke { path, .. }
        | DisplayItem::Image { path, .. } => path,
        _ => return Vec::new(),
    };
    path.0
        .iter()
        .filter_map(|c| match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p),
            PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => Some(p),
            PathCmd::Close => None,
        })
        .collect()
}

#[test]
fn copies_stay_inside_the_inset() {
    // The inset at (4, 2), 4 x 2 units: 320 x 160 px about (960, 200).
    let s = scene(
        r#"{"id": "c", "type": "circle", "props": {"pos": [-4, 0], "radius": 0.5, "width": 0.1}},
           {"id": "t", "type": "math", "props": {"src": "x^2", "pos": [-3.6, 0.2], "size": 0.3}},
           {"id": "m", "type": "magnifier", "props": {"pos": [4, 2], "size": [4, 2], "source": [-4, 0], "zoom": 3}}"#,
    );
    let mine = items(&s, "m");
    // The region's outline and two joining lines, the background, the
    // copies, the border.
    let copies = &mine[4..mine.len() - 1];
    assert!(copies.len() >= 2, "{} copies", copies.len());
    for item in copies {
        let w = match item {
            DisplayItem::Stroke { width, .. } => *width / 2.0,
            _ => 0.0,
        };
        for p in points(item) {
            assert!(
                p[0] >= 800.0 - w - 1e-6
                    && p[0] <= 1120.0 + w + 1e-6
                    && p[1] >= 120.0 - w - 1e-6
                    && p[1] <= 280.0 + w + 1e-6,
                "{p:?} outside the inset"
            );
        }
    }
    // The circle's outline is enlarged with its width.
    assert!(copies.iter().any(|i| matches!(i, DisplayItem::Stroke { width, .. } if (*width - 0.1 * 80.0 * 3.0).abs() < 1e-6)));
    // Clicking the inset picks the magnifier.
    let picked = s.pick(0, 1280, 720, [960.0, 200.0], 2.0).unwrap();
    assert_eq!(picked.as_ref().map(|i| i.as_str()), Some("m"));
}

#[test]
fn only_what_meets_the_region_is_copied() {
    // Nothing near the source: only the background is copied.
    let s = scene(
        r#"{"id": "c", "type": "circle", "props": {"pos": [-6, -3]}},
           {"id": "m", "type": "magnifier", "props": {"pos": [4, 2], "source": [3, -3]}}"#,
    );
    assert_eq!(items(&s, "m").len(), 4 + 1 + 1);
    // Magnifiers looking at each other's insets grow the list in step,
    // not exponentially.
    let mut nodes = vec![
        r#"{"id": "c", "type": "circle", "props": {"pos": [-6, 0], "radius": 0.4}}"#.to_owned(),
    ];
    let mut source = [-6.0, 0.0];
    for k in 0..6 {
        let pos = [-4.0 + 2.2 * f64::from(k), 2.5];
        nodes.push(format!(
            r#"{{"id": "m{k}", "type": "magnifier", "props": {{"pos": [{}, {}], "size": [2, 1.4], "source": [{}, {}], "zoom": 1.5}}}}"#,
            pos[0], pos[1], source[0], source[1]
        ));
        source = pos;
    }
    let s = scene(&nodes.join(","));
    let total = s.display_list(0, 1280, 720).unwrap().items.len();
    assert!(total < 200, "{total} items");
}

#[test]
fn images_are_copied_whole_or_not_at_all() {
    let s = scene(
        r#"{"id": "inside", "type": "image", "props": {"src": "a.png", "pos": [-4, 0], "width": 0.4}},
           {"id": "across", "type": "image", "props": {"src": "b.png", "pos": [-3.3, 0], "width": 0.6}},
           {"id": "m", "type": "magnifier", "props": {"pos": [4, 2], "size": [4, 2], "source": [-4, 0], "zoom": 3}}"#,
    );
    let mut s = s;
    // A 2:1 bitmap's size, as a host hands it over.
    s.set_image_size("a.png", 200.0, 100.0);
    s.set_image_size("b.png", 200.0, 100.0);
    let copied: Vec<String> = items(&s, "m")
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Image { src, .. } => Some(src.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(copied, ["a.png"]);
}

#[test]
fn faded_nodes_elsewhere_add_nothing_to_the_inset() {
    let s = scene(
        r#"{"id": "far", "type": "circle", "props": {"pos": [-6, -3], "opacity": 0.5}},
           {"id": "near", "type": "circle", "props": {"pos": [-4, 0], "radius": 0.3, "opacity": 0.5}},
           {"id": "m", "type": "magnifier", "props": {"pos": [4, 2], "size": [4, 2], "source": [-4, 0], "zoom": 3}}"#,
    );
    let layers = items(&s, "m")
        .iter()
        .filter(|i| matches!(i, DisplayItem::PushLayer { .. }))
        .count();
    // Only the near circle's layer comes with it.
    assert_eq!(layers, 1);
    let list = s.display_list(0, 1280, 720).unwrap();
    let pushes = list
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::PushLayer { .. }))
        .count();
    let pops = list
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::PopLayer))
        .count();
    assert_eq!(pushes, pops, "balanced");
}
