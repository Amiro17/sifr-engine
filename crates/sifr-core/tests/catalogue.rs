//! The catalogue (`catalogue.json`) against the registry: every type has a
//! starter, every starter is valid and its figure draws what it shows, and
//! adding a node gives what its figure shows.

use std::collections::BTreeSet;

use sifr_core::catalogue::{MAIN, catalogue, draws, figure_list, figure_svg};
use sifr_core::{Op, Registry, Session};

/// The most a figure may weigh: a picker shows every one at once.
const MOST_BYTES: usize = 50_000;

#[test]
fn every_type_has_one_entry_and_every_entry_a_type() {
    let registry = Registry::builtin();
    let cat = catalogue();
    let names: BTreeSet<&str> = registry.types().map(|t| t.name.as_str()).collect();
    let mut seen = BTreeSet::new();
    for entry in &cat.entries {
        assert!(
            names.contains(entry.ty.as_str()),
            "`{}` is not a node type",
            entry.ty
        );
        assert!(
            seen.insert(entry.ty.as_str()),
            "`{}` has two entries",
            entry.ty
        );
        assert!(
            cat.categories.iter().any(|c| c.id == entry.category),
            "`{}` is in an unknown category `{}`",
            entry.ty,
            entry.category
        );
        assert!(
            !entry.title.trim().is_empty(),
            "`{}` has no title",
            entry.ty
        );
        let main = entry
            .main()
            .unwrap_or_else(|| panic!("`{}` has no node `it`", entry.ty));
        assert_eq!(
            main.ty, entry.ty,
            "`{}`'s node `it` is a {}",
            entry.ty, main.ty
        );
    }
    for name in &names {
        assert!(
            seen.contains(name),
            "`{name}` has no entry in catalogue.json"
        );
    }
    for category in &cat.categories {
        assert!(
            cat.entries.iter().any(|e| e.category == category.id),
            "category `{}` is empty",
            category.id
        );
    }
    // `types` says the same.
    for info in registry.describe() {
        let entry = cat.entry(&info.name).unwrap();
        assert_eq!(info.title.as_deref(), Some(entry.title.as_str()));
        assert_eq!(info.category.as_deref(), Some(entry.category.as_str()));
    }
}

#[test]
fn every_figure_draws_what_it_shows() {
    let registry = Registry::builtin();
    let mut total = 0;
    for entry in &catalogue().entries {
        let ty = entry.ty.as_str();
        let (list, session) = figure_list(&registry, ty).unwrap_or_else(|p| panic!("{ty}: {p:?}"));
        assert!(!list.items.is_empty(), "the figure of `{ty}` draws nothing");
        let node_type = registry.get(ty).unwrap();
        if node_type.draw.is_some() || node_type.geometry3d.is_some() {
            // Its own items, or (a view, a group) its members'.
            let members: Vec<&str> = entry
                .nodes
                .iter()
                .filter(|n| n.props.values().any(|v| v == &sifr_core::Prop::from(MAIN)))
                .map(|n| n.id.as_str())
                .collect();
            assert!(
                draws(&list, MAIN) || members.iter().any(|m| draws(&list, m)),
                "the figure of `{ty}` does not draw it"
            );
        }
        // The files it names are there (no crossed box).
        for asset in session.assets() {
            assert_eq!(asset.status, "ready", "{ty}: {asset:?}");
        }
        let svg = figure_svg(&registry, ty).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("viewBox"), "{ty}");
        assert!(
            svg.len() <= MOST_BYTES,
            "the figure of `{ty}` is {} bytes",
            svg.len()
        );
        total += svg.len();
    }
    assert!(total <= 700_000, "the figures weigh {total} bytes together");
}

#[test]
fn every_type_can_be_added_to_an_empty_scene() {
    let registry = Registry::builtin();
    for entry in &catalogue().entries {
        let ty = entry.ty.as_str();
        let mut s = Session::from_json(r#"{"schema": 1, "fps": 30}"#).unwrap();
        let tx = s
            .add_node_tx(ty, Some([1.0, -1.0]))
            .unwrap_or_else(|p| panic!("{ty}: {p:?}"));
        let Some(Op::AddNode { node, .. }) = tx.ops.last() else {
            panic!("{ty}: the last op adds the node")
        };
        assert_eq!(node.ty, ty);
        let id = node.id.to_string();
        s.apply(&tx)
            .unwrap_or_else(|p| panic!("adding `{ty}` to an empty scene: {p:?}"));
        s.display_list(0, 640, 360)
            .unwrap_or_else(|p| panic!("{ty}: {p:?}"));
        // Twice: fresh ids, and it still works.
        let again = s.add_node_tx(ty, None).unwrap();
        s.apply(&again)
            .unwrap_or_else(|p| panic!("adding a second `{ty}`: {p:?}"));
        assert!(s.document().node(&id).is_some());
        let _ = registry.get(ty).unwrap();
    }
}

#[test]
fn adding_uses_what_the_scene_has() {
    let mut s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "nodes": [
            {"id": "ax", "type": "axes", "props": {}},
            {"id": "v", "type": "view3d", "props": {"pos": [4, 0]}}
        ]}"#,
    )
    .unwrap();
    // A plot goes on the scene's axes, a sphere into its view: nothing else comes.
    for (ty, prop, target) in [("plot", "axes", "ax"), ("sphere", "view", "v")] {
        let tx = s.add_node_tx(ty, Some([0.0, 0.0])).unwrap();
        assert_eq!(tx.ops.len(), 1, "{ty}: {tx:?}");
        let Op::AddNode { node, .. } = &tx.ops[0] else {
            panic!()
        };
        assert_eq!(node.props[prop], sifr_core::Prop::from(target), "{ty}");
        s.apply(&tx).unwrap();
    }
    // In an empty scene a plot brings its axes, placed where it was asked for.
    let empty = Session::from_json(r#"{"schema": 1, "fps": 30}"#).unwrap();
    let tx = empty.add_node_tx("plot", Some([2.0, 1.0])).unwrap();
    let kinds: Vec<&str> = tx
        .ops
        .iter()
        .map(|op| match op {
            Op::AddNode { node, .. } => node.ty.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(kinds, ["axes", "plot"]);
    let Op::AddNode { node: axes, .. } = &tx.ops[0] else {
        panic!()
    };
    let Op::AddNode { node: plot, .. } = &tx.ops[1] else {
        panic!()
    };
    assert_eq!(axes.id.as_str(), "axes1");
    assert_eq!(axes.props["pos"], sifr_core::Prop::from([2.0, 1.0]));
    assert_eq!(plot.props["axes"], sifr_core::Prop::from("axes1"));
    // A new 3D view comes with what its figure shows in it.
    let tx = empty.add_node_tx("view3d", None).unwrap();
    assert!(tx.ops.len() > 1, "{tx:?}");
    let Some(Op::AddNode { node, .. }) = tx.ops.last() else {
        panic!()
    };
    assert_eq!(node.ty, "view3d");
}

#[test]
fn grouping_does_not_take_a_starter() {
    // A group made around nodes changes nothing (a starter's group turns).
    let mut s = Session::from_json(
        r#"{"schema": 1, "fps": 30, "nodes": [
            {"id": "a", "type": "circle", "props": {}},
            {"id": "b", "type": "circle", "props": {"pos": [2, 0]}}
        ]}"#,
    )
    .unwrap();
    let before = s.display_list(0, 640, 360).unwrap();
    let tx = s.group_tx(&["a", "b"]).unwrap();
    s.apply(&tx).unwrap();
    assert_eq!(
        s.display_list(0, 640, 360).unwrap().items.len(),
        before.items.len()
    );
    let group = s.document().nodes.iter().find(|n| n.ty == "group").unwrap();
    assert!(!group.props.contains_key("rotate"), "{group:?}");
}
