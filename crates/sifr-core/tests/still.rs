//! What a session keeps between calls, and which frames repeat the one
//! before: the validated document, the frame drawn last, and the still runs
//! of the timeline. Each must give exactly what working it out again gives.

use std::sync::Arc;

use sifr_core::{Id, Op, Prop, Session, Transaction, Value};

const SCENE: &str = r##"{
  "schema": 1,
  "fps": 30,
  "params": [{ "id": "a", "value": 0 }],
  "nodes": [
    { "id": "dot", "type": "dot", "props": { "pos": { "expr": "[a, 0]" } } },
    { "id": "eq", "type": "math", "props": { "src": "x^2", "pos": [0, 2] } }
  ],
  "beats": [
    { "id": "b1", "frames": 30, "clips": [{ "id": "c1", "type": "create", "node": "eq", "frames": 10 }] },
    { "id": "b2", "frames": 60, "clips": [{ "id": "c2", "type": "tween", "target": "a", "to": 3, "offset": 20, "frames": 20 }] },
    { "id": "b3", "frames": 30, "clips": [] }
  ],
  "audio": []
}"##;

fn session(json: &str) -> Session {
    Session::from_json(json).expect("scene is valid")
}

fn set_color(node: &str, color: &str) -> Transaction {
    Transaction::from(Op::SetProp {
        node: Id::from(node),
        prop: "color".into(),
        value: Some(Prop::Const(Value::Text(color.into()))),
    })
}

fn color(session: &Session, node: &str) -> Option<Prop> {
    session
        .document()
        .node(node)
        .and_then(|n| n.props.get("color").cloned())
}

/// A drawing made afresh, bypassing what the session keeps.
fn fresh(session: &Session, frame: u32) -> sifr_core::draw::Drawing {
    let scene = session.compiled().unwrap().evaluate(frame).unwrap();
    sifr_core::draw::build_drawing(session.registry(), &scene, 640, 360)
}

// ------------------------------------------------------------ still runs

#[test]
fn still_runs_lie_between_the_clips() {
    let s = session(SCENE);
    let p = s.prepared();
    // c1 covers frames 0-9, c2 frames 50-69; the scene is 120 frames.
    assert_eq!(p.still(0), (0, 0));
    assert_eq!(p.still(9), (9, 9));
    assert_eq!(p.still(10), (10, 49));
    assert_eq!(p.still(30), (10, 49));
    assert_eq!(p.still(49), (10, 49));
    assert_eq!(p.still(50), (50, 50));
    assert_eq!(p.still(69), (69, 69));
    assert_eq!(p.still(70), (70, 119));
    // Past the end: the last frame.
    assert_eq!(p.still(5000), (70, 119));
    // Each still run once, with how many frames show it.
    let frames = p.distinct_frames(0, 120);
    assert_eq!(frames.len(), 10 + 1 + 20 + 1);
    assert_eq!(frames[10], (10, 40));
    assert_eq!(frames[31], (70, 50));
    assert_eq!(frames.iter().map(|f| f.1).sum::<u32>(), 120);
    // A range cuts runs at its ends; frames past the end repeat the last.
    assert_eq!(p.distinct_frames(20, 40), vec![(20, 20)]);
    assert_eq!(p.distinct_frames(100, 200), vec![(100, 100)]);
    assert_eq!(p.distinct_frames(150, 160), vec![(150, 10)]);
}

#[test]
fn an_empty_timeline_is_one_still_frame() {
    let s =
        session(r#"{"schema": 1, "fps": 30, "params": [], "nodes": [], "beats": [], "audio": []}"#);
    assert_eq!(s.prepared().still(0), (0, 0));
    assert_eq!(s.prepared().distinct_frames(0, 3), vec![(0, 3)]);
}

/// Every frame of a still run draws exactly what its first frame draws,
/// in every example: the promise export and the editor rely on.
#[test]
fn still_frames_repeat_in_every_example() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.push(format!("{dir}/derivative/scene.json").into());
    paths.sort();
    assert!(paths.len() > 20, "the examples are there");
    let mut runs = 0;
    for path in paths {
        let s = session(&std::fs::read_to_string(&path).unwrap());
        let total = s.total_frames();
        let c = s.compiled().unwrap();
        let draw = |f: u32| sifr_core::draw::build(s.registry(), &c.evaluate(f).unwrap(), 320, 180);
        for (first, repeats) in s.prepared().distinct_frames(0, total) {
            if repeats < 2 {
                continue;
            }
            runs += 1;
            let last = first + repeats - 1;
            let shown = draw(first);
            for f in [first + 1, first + repeats / 2, last] {
                assert!(
                    draw(f) == shown,
                    "{}: frame {f} differs from frame {first}, in the still run {first}-{last}",
                    path.display()
                );
            }
        }
    }
    assert!(runs > 20, "the examples have still runs ({runs})");
}

/// A trail keeps changing after its target stops, for as long as its
/// window reaches back into the movement, and while it grows from frame 0.
#[test]
fn a_trail_stretches_what_moves() {
    let scene = |length: &str| {
        format!(
            r#"{{
  "schema": 1, "fps": 30,
  "params": [{{ "id": "a", "value": 0 }}],
  "nodes": [
    {{ "id": "dot", "type": "dot", "props": {{ "pos": {{ "expr": "[a, sin(a)]" }} }} }},
    {{ "id": "tail", "type": "trail", "props": {{ "target": "dot"{length} }} }}
  ],
  "beats": [
    {{ "id": "b1", "frames": 100, "clips": [{{ "id": "c", "type": "tween", "target": "a", "to": 3, "offset": 40, "frames": 20 }}] }},
    {{ "id": "b2", "frames": 200, "clips": [] }}
  ],
  "audio": []
}}"#
        )
    };
    // A window of 10 frames: it grows over frames 0-10, then holds until
    // the dot moves (40-59), and trails it for 10 more frames.
    let s = session(&scene(r#", "length": 10"#));
    let p = s.prepared();
    assert_eq!(p.still(5), (5, 5));
    assert_eq!(p.still(11), (11, 39));
    assert_eq!(p.still(65), (65, 65));
    assert_eq!(p.still(70), (70, 70));
    assert_eq!(p.still(71), (71, 299));
    for (first, repeats) in p.distinct_frames(0, 300) {
        let shown = fresh(&s, first);
        for f in first..first + repeats {
            assert!(fresh(&s, f) == shown, "frame {f} differs from {first}");
        }
    }
    // The frames it calls moving do differ: the tail is still shortening.
    assert!(fresh(&s, 65) != fresh(&s, 71));
    assert!(fresh(&s, 5) != fresh(&s, 11));

    // The default length (120) reaches further.
    let s = session(&scene(""));
    assert_eq!(s.prepared().still(150), (150, 150));
    assert_eq!(s.prepared().still(181), (181, 299));
    for (first, repeats) in s.prepared().distinct_frames(0, 300) {
        let shown = fresh(&s, first);
        for f in [first, first + repeats / 2, first + repeats - 1] {
            assert!(fresh(&s, f) == shown, "frame {f} differs from {first}");
        }
    }

    // A length something animates could be anything: nothing is still
    // within the longest window.
    let animated = scene(r#", "length": 10"#).replace(
        r#""clips": [] }"#,
        r#""clips": [{ "id": "t", "type": "tween", "target": "tail.length", "to": 30 }] }"#,
    );
    let s = session(&animated);
    assert_eq!(s.prepared().still(20), (20, 20));
    assert_eq!(s.prepared().still(299), (299, 299));
}

// ------------------------------------------------------ what a session keeps

#[test]
fn a_frame_is_drawn_once_until_something_changes() {
    let mut s = session(SCENE);
    let first = s.drawing(20, 640, 360).unwrap();
    assert!(*first == fresh(&s, 20));
    // The same frame again, and another frame of its still run.
    assert!(Arc::ptr_eq(&first, &s.drawing(20, 640, 360).unwrap()));
    assert!(Arc::ptr_eq(&first, &s.drawing(45, 640, 360).unwrap()));
    assert!(*first == fresh(&s, 45));
    assert!(Arc::ptr_eq(&s.scene(20).unwrap(), &s.scene(20).unwrap()));
    // Picking and bounds read the kept drawing.
    assert_eq!(
        s.bounds(45, 640, 360).unwrap(),
        sifr_core::hit::bounds(&first.list, &first.regions)
    );

    // Another size, or a frame where something moves, is drawn afresh.
    assert!(!Arc::ptr_eq(&first, &s.drawing(20, 1280, 720).unwrap()));
    let moving = s.drawing(55, 640, 360).unwrap();
    assert!(*moving == fresh(&s, 55));
    assert!(*moving != *first);
    assert!(*s.drawing(56, 640, 360).unwrap() == fresh(&s, 56));
    assert!(*s.drawing(56, 640, 360).unwrap() != *moving);

    // An edit: the kept frame is forgotten, and the new one shows the edit.
    let before = s.drawing(20, 640, 360).unwrap();
    s.apply(&set_color("eq", "#ff0000")).unwrap();
    let after = s.drawing(20, 640, 360).unwrap();
    assert!(*after != *before);
    assert!(*after == fresh(&s, 20));
    assert_eq!(
        s.scene(20).unwrap().node("eq").unwrap().prop("color"),
        Some(&Value::Text("#ff0000".into()))
    );

    // Undo and redo too.
    s.undo().unwrap();
    assert!(*s.drawing(20, 640, 360).unwrap() == *before);
    s.redo().unwrap();
    assert!(*s.drawing(20, 640, 360).unwrap() == *after);

    // A new timeline changes which frames are still.
    assert_eq!(s.prepared().still(100), (70, 119));
    s.apply(&Transaction::from(Op::ResizeBeat {
        id: Id::from("b3"),
        frames: 90,
    }))
    .unwrap();
    assert_eq!(s.total_frames(), 180);
    assert_eq!(s.prepared().still(100), (70, 179));

    // Loading another document.
    let kept = s.drawing(20, 640, 360).unwrap();
    s.load_json(&SCENE.replace("x^2", "y^3")).unwrap();
    assert!(*s.drawing(20, 640, 360).unwrap() != *kept);
    assert!(*s.drawing(20, 640, 360).unwrap() == fresh(&s, 20));
    // A document that does not load leaves the session as it was.
    let kept = s.drawing(20, 640, 360).unwrap();
    assert!(s.load_json(&SCENE.replace("x^2", "\\\\nope{")).is_err());
    assert!(Arc::ptr_eq(&kept, &s.drawing(20, 640, 360).unwrap()));
    assert_eq!(s.total_frames(), 120);
}

#[test]
fn a_file_handed_over_is_drawn_at_once() {
    let scene = r#"{
  "schema": 1, "fps": 30, "params": [],
  "nodes": [
    { "id": "pic", "type": "image", "props": { "src": "a.png" } },
    { "id": "art", "type": "svg", "props": { "src": "a.svg" } }
  ],
  "beats": [{ "id": "b1", "frames": 30, "clips": [] }],
  "audio": []
}"#;
    let mut s = session(scene);
    // Missing files draw as crossed boxes.
    let missing = s.drawing(0, 640, 360).unwrap();
    s.set_image_size("a.png", 400.0, 100.0);
    let sized = s.drawing(0, 640, 360).unwrap();
    assert!(*sized != *missing);
    assert!(*sized == fresh(&s, 0));
    s.set_svg(
        "a.svg",
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="5"/></svg>"#,
    )
    .unwrap();
    let drawn = s.drawing(0, 640, 360).unwrap();
    assert!(*drawn != *sized);
    assert!(*drawn == fresh(&s, 0));
    // A problem with a file: drawn again, whatever that changes.
    s.set_asset_problem("a.svg", "gone");
    let failed = s.drawing(0, 640, 360).unwrap();
    assert!(!Arc::ptr_eq(&failed, &drawn));
    assert!(*failed == fresh(&s, 0));
}

// ---------------------------------------------------- a gesture: one step

#[test]
fn amending_replaces_the_last_step() {
    let mut s = session(SCENE);
    assert_eq!(color(&s, "eq"), None);
    // Nothing to undo yet: amending is applying.
    s.amend(&set_color("eq", "#ff0000")).unwrap();
    assert!(s.can_undo());
    // Every further move of the gesture replaces the step.
    for c in ["#00ff00", "#0000ff"] {
        let inverse = s.amend(&set_color("eq", c)).unwrap();
        assert_eq!(color(&s, "eq"), Some(Prop::Const(Value::Text(c.into()))));
        // The inverse goes back to before the gesture, not to the last move.
        assert_eq!(
            inverse.ops,
            set_color("eq", "")
                .ops
                .iter()
                .map(|_| Op::SetProp {
                    node: Id::from("eq"),
                    prop: "color".into(),
                    value: None,
                })
                .collect::<Vec<_>>()
        );
    }
    assert!(*s.drawing(20, 640, 360).unwrap() == fresh(&s, 20));

    // A move that is refused changes nothing: the last good one stays.
    let p = s.amend(&set_color("eq", "not a colour")).unwrap_err();
    assert_eq!(p.code, "invalid");
    assert_eq!(
        color(&s, "eq"),
        Some(Prop::Const(Value::Text("#0000ff".into())))
    );

    // One undo step for the whole gesture, and it can be redone.
    assert!(s.undo().unwrap());
    assert_eq!(color(&s, "eq"), None);
    assert!(!s.can_undo());
    assert!(s.redo().unwrap());
    assert_eq!(
        color(&s, "eq"),
        Some(Prop::Const(Value::Text("#0000ff".into())))
    );

    // It is what undo-then-apply gives, the document included.
    let mut by_hand = session(SCENE);
    by_hand.apply(&set_color("eq", "#ff0000")).unwrap();
    by_hand.undo().unwrap();
    by_hand.apply(&set_color("eq", "#0000ff")).unwrap();
    assert_eq!(by_hand.to_json(), s.to_json());

    // Amending clears what could be redone, as applying does.
    let mut s = session(SCENE);
    s.apply(&set_color("eq", "#ff0000")).unwrap();
    s.apply(&set_color("dot", "#ff0000")).unwrap();
    s.undo().unwrap();
    assert!(s.can_redo());
    s.amend(&set_color("eq", "#00ff00")).unwrap();
    assert!(!s.can_redo());
    assert_eq!(color(&s, "dot"), None);
    s.undo().unwrap();
    assert_eq!(color(&s, "eq"), None);
    assert!(!s.can_undo());
}

/// Validation remembers which formulas lay out; a formula that does not is
/// still refused every time, with the same words.
#[test]
fn a_bad_formula_is_refused_every_time() {
    let mut s = session(SCENE);
    let bad = Transaction::from(Op::SetProp {
        node: Id::from("eq"),
        prop: "src".into(),
        value: Some(Prop::Const(Value::Text("\\frac{a}".into()))),
    });
    let first = s.apply(&bad).unwrap_err();
    assert_eq!(first.code, "tex");
    let again = s.apply(&bad).unwrap_err();
    assert_eq!((first.message, first.hint), (again.message, again.hint));
    // And a good one keeps its parts, however often it is asked.
    s.apply(&Transaction::from(Op::SetProp {
        node: Id::from("eq"),
        prop: "src".into(),
        value: Some(Prop::Const(Value::Text(
            "\\part{lhs}{y} = \\part{rhs}{x^2}".into(),
        ))),
    }))
    .unwrap();
    for _ in 0..3 {
        let info = s.info().unwrap();
        let eq = info.nodes.iter().find(|n| n.id == "eq").unwrap();
        assert_eq!(eq.parts, ["lhs", "rhs"]);
    }
}
