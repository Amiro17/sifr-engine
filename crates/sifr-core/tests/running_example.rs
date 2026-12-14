//! Tests on the running example: a parabola on axes, a dot riding it as
//! param `a` moves from -2 to 2, and one equation morphing into another.

use sifr_core::{
    Applied, AudioTrack, Beat, Clip, ClipKind, Document, Ease, History, Id, Node, Op, OpError,
    Param, Prop, PropPath, Registry, Transaction, ValidationError, Value, apply, compile, evaluate,
};

const EXAMPLE: &str = include_str!("../../../examples/parabola.json");

fn example() -> Document {
    Document::from_json(EXAMPLE).expect("example parses")
}

fn registry() -> Registry {
    Registry::builtin()
}

fn num(v: &Value) -> f64 {
    v.as_number().expect("number")
}

fn vec2(v: &Value) -> [f64; 2] {
    let v = v.as_vector().expect("vector");
    assert_eq!(v.len(), 2);
    [v[0], v[1]]
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

fn apply_ok(doc: &Document, tx: impl Into<Transaction>) -> Applied {
    apply(&registry(), doc, &tx.into()).expect("transaction applies")
}

fn apply_err(doc: &Document, tx: impl Into<Transaction>) -> OpError {
    apply(&registry(), doc, &tx.into()).expect_err("transaction is rejected")
}

fn set_expr(node: &str, prop: &str, src: &str) -> Op {
    Op::SetProp {
        node: Id::from(node),
        prop: prop.into(),
        value: Some(Prop::expr(src)),
    }
}

// ------------------------------------------------------------- loading

#[test]
fn example_loads_and_validates() {
    let doc = example();
    assert_eq!(doc.fps, 60);
    assert_eq!(doc.nodes.len(), 5);
    assert_eq!(doc.beats.len(), 3);
    assert_eq!(
        doc.node("dot").unwrap().props["pos"],
        Prop::expr("[a, a^2]")
    );
    sifr_core::validate(&registry(), &doc).expect("example is valid");
}

#[test]
fn json_round_trips() {
    let doc = example();
    let json = doc.to_json().unwrap();
    assert_eq!(Document::from_json(&json).unwrap(), doc);
}

#[test]
fn unknown_fields_are_rejected() {
    let bad = EXAMPLE.replace("\"fps\": 60", "\"fps\": 60, \"fsp\": 30");
    assert!(Document::from_json(&bad).is_err());
    let bad = EXAMPLE.replace("{ \"expr\": \"x^2\" }", "{ \"expr\": \"x^2\", \"exp\": 1 }");
    assert!(Document::from_json(&bad).is_err());
}

// ------------------------------------------------------------ timeline

#[test]
fn beat_starts_are_computed() {
    let registry = registry();
    let doc = example();
    let c = compile(&registry, &doc).unwrap();
    assert_eq!(c.timeline().beat_starts(), &[0, 60, 180]);
    assert_eq!(c.timeline().total_frames(), 270);
    assert_eq!(c.beat_start("b3"), Some(180));
    // Half-open beats: frame 60 is the first frame of b2.
    assert_eq!(c.timeline().beat_at(59), Some(0));
    assert_eq!(c.timeline().beat_at(60), Some(1));
    assert_eq!(c.timeline().beat_at(270), None);
}

#[test]
fn resizing_b2_shifts_b3() {
    let doc = example();
    let resized = apply_ok(
        &doc,
        Op::ResizeBeat {
            id: "b2".into(),
            frames: 60,
        },
    )
    .doc;
    let registry = registry();
    let c = compile(&registry, &resized).unwrap();
    assert_eq!(c.beat_start("b3"), Some(120));
    assert_eq!(c.timeline().total_frames(), 210);
    // The tween spans its whole beat, so it now finishes 60 frames sooner.
    assert_eq!(num(&c.value_at(&PropPath::param("a"), 120).unwrap()), 2.0);
    let morph = c.evaluate(120).unwrap();
    assert_eq!(morph.morphs.len(), 1);
    assert_eq!(morph.morphs[0].progress, 0.0);
}

// ---------------------------------------------------------- evaluation

#[test]
fn frame_130_is_eased_and_dot_follows() {
    let scene = evaluate(&registry(), &example(), 130).unwrap();
    assert_eq!(scene.beat, Some(1));

    // Progress through b2 is (130 - 60) / 120 = 7/12. Smoothstep of 7/12 is
    // 539/864, so a = -2 + 4 * 539/864 = 107/216. Hard-coded, not computed
    // with the library's ease, so a wrong curve fails here.
    let expected_a = 107.0 / 216.0;
    assert!(close(expected_a, 0.495_370_370_370_370_4));
    let a = num(&scene.params[&Id::from("a")]);
    assert!(close(a, expected_a), "a = {a}");

    let [x, y] = vec2(scene.node("dot").unwrap().prop("pos").unwrap());
    assert!(close(x, a) && close(y, a * a), "dot at [{x}, {y}]");
    assert!(close(y, 0.245_391_803_840_877_9));
}

#[test]
fn any_frame_is_a_direct_lookup() {
    let registry = registry();
    let doc = example();
    let c = compile(&registry, &doc).unwrap();
    let a = |f| num(&c.value_at(&PropPath::param("a"), f).unwrap());
    // Out of order, with no replay: each frame stands alone.
    assert_eq!(a(200), 2.0);
    assert_eq!(a(0), -2.0);
    assert_eq!(a(60), -2.0); // first frame of b2: progress 0
    assert_eq!(a(120), 0.0); // halfway, smoothstep(0.5) = 0.5
    assert_eq!(a(180), 2.0); // first frame of b3: tween done
    assert_eq!(a(59), -2.0);
    // Frames past the end clamp to the last frame.
    assert_eq!(c.evaluate(10_000).unwrap(), c.evaluate(269).unwrap());
    // Evaluating twice gives the same scene.
    assert_eq!(c.evaluate(130).unwrap(), c.evaluate(130).unwrap());
}

#[test]
fn create_and_morph_visibility() {
    let registry = registry();
    let doc = example();
    let c = compile(&registry, &doc).unwrap();

    let s = c.evaluate(0).unwrap();
    let plot = s.node("parabola").unwrap();
    assert!(plot.visible);
    assert_eq!(plot.created, 0.0);
    assert!(s.node("eq1").unwrap().visible);
    assert!(!s.node("eq2").unwrap().visible);
    assert!(s.morphs.is_empty());

    let s = c.evaluate(30).unwrap();
    assert_eq!(s.node("parabola").unwrap().created, 0.5);

    let s = c.evaluate(60).unwrap();
    assert_eq!(s.node("parabola").unwrap().created, 1.0);

    // During the morph both equations are hidden; the morph draws them.
    let s = c.evaluate(225).unwrap();
    assert!(!s.node("eq1").unwrap().visible);
    assert!(!s.node("eq2").unwrap().visible);
    assert_eq!(s.morphs.len(), 1);
    assert_eq!(s.morphs[0].from, "eq1");
    assert_eq!(s.morphs[0].to, "eq2");
    assert_eq!(s.morphs[0].progress, 0.5); // 45/90, smoothstep(0.5)

    // After the morph, only the second equation remains.
    let longer = apply_ok(
        &doc,
        Op::AddBeat {
            beat: Beat {
                id: "b4".into(),
                name: None,
                caption: None,
                frames: 30,
                clips: vec![],
            },
            index: None,
        },
    )
    .doc;
    let s = evaluate(&registry, &longer, 270).unwrap();
    assert!(!s.node("eq1").unwrap().visible);
    assert!(s.node("eq2").unwrap().visible);
    assert!(s.morphs.is_empty());
}

#[test]
fn plot_function_can_be_sampled() {
    let scene = evaluate(&registry(), &example(), 0).unwrap();
    let plot = scene.node("parabola").unwrap();
    let f = &plot.functions["fn"];
    assert_eq!(f.vars, ["x"]);
    assert_eq!(f.call(&[3.0]).unwrap(), 9.0);
    assert_eq!(f.call(&[-1.5]).unwrap(), 2.25);
    assert_eq!(plot.prop("axes"), Some(&Value::from("axes")));
}

#[test]
fn expressions_read_tweened_node_props() {
    let doc = example();
    let label = Node {
        id: "label".into(),
        ty: "math".into(),
        props: [
            ("src".to_owned(), Prop::from("P")),
            ("pos".to_owned(), Prop::expr("dot.pos + [0, 0.5]")),
            ("opacity".to_owned(), Prop::expr("eq1.opacity / 2")),
        ]
        .into(),
    };
    let fade = Clip {
        id: "fade".into(),
        offset: 0,
        frames: None,
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::node("eq1", "opacity"),
            to: 0.0.into(),
            ease: Ease::Linear,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    let doc = apply_ok(
        &doc,
        Transaction::new(vec![
            Op::AddNode {
                node: label,
                index: None,
            },
            Op::AddClip {
                beat: "b2".into(),
                clip: fade,
                index: None,
            },
        ]),
    )
    .doc;
    let scene = evaluate(&registry(), &doc, 90).unwrap();
    let a = num(&scene.params[&Id::from("a")]);
    let [x, y] = vec2(scene.node("label").unwrap().prop("pos").unwrap());
    assert!(close(x, a) && close(y, a * a + 0.5));
    // eq1.opacity is a linear tween 1 -> 0 over b2; at frame 90 it is 0.75.
    assert_eq!(
        num(scene.node("eq1").unwrap().prop("opacity").unwrap()),
        0.75
    );
    assert_eq!(
        num(scene.node("label").unwrap().prop("opacity").unwrap()),
        0.375
    );
}

#[test]
fn chained_tweens_start_from_the_previous_end() {
    let doc = example();
    let back = Clip {
        id: "back".into(),
        offset: 0,
        frames: Some(30),
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::param("a"),
            to: 0.0.into(),
            ease: Ease::Linear,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    let doc = apply_ok(
        &doc,
        Op::AddClip {
            beat: "b3".into(),
            clip: back,
            index: None,
        },
    )
    .doc;
    let registry = registry();
    let c = compile(&registry, &doc).unwrap();
    let a = |f| num(&c.value_at(&PropPath::param("a"), f).unwrap());
    assert_eq!(a(180), 2.0); // start value is the previous tween's `to`
    assert_eq!(a(195), 1.0); // halfway, linear
    assert_eq!(a(210), 0.0);
    assert_eq!(a(269), 0.0);
}

// ------------------------------------------------------- undo and redo

/// Every op kind, each as its own transaction against `doc`.
fn one_of_each(doc: &Document) -> Vec<(Document, Transaction)> {
    let with_b = apply_ok(
        doc,
        Op::AddParam {
            param: Param {
                id: "b".into(),
                name: None,
                value: 1.0.into(),
            },
            index: None,
        },
    )
    .doc;
    let with_audio = apply_ok(
        doc,
        Op::AddAudio {
            track: AudioTrack {
                id: "vo".into(),
                src: "vo.wav".into(),
                beat: "b2".into(),
                offset: 0,
                gain: 1.0,
                caption: None,
                seconds: None,
            },
            index: None,
        },
    )
    .doc;
    let dot2 = Node {
        id: "dot2".into(),
        ty: "dot".into(),
        props: [("pos".to_owned(), Prop::from([1.0, 1.0]))].into(),
    };
    let grow = Clip {
        id: "grow".into(),
        offset: 10,
        frames: Some(40),
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::node("dot", "radius"),
            to: 0.2.into(),
            ease: Ease::EaseOut,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    let c2_linear = Clip {
        id: "c2".into(),
        offset: 0,
        frames: None,
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::param("a"),
            to: 1.0.into(),
            ease: Ease::Linear,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    let d = || doc.clone();
    vec![
        (
            d(),
            Op::AddParam {
                param: Param {
                    id: "b".into(),
                    name: Some("b".into()),
                    value: [0.0, 1.0].into(),
                },
                index: Some(0),
            }
            .into(),
        ),
        (with_b, Op::RemoveParam { id: "b".into() }.into()),
        (
            d(),
            Op::SetParam {
                id: "a".into(),
                value: 1.0.into(),
            }
            .into(),
        ),
        (
            d(),
            Op::AddNode {
                node: dot2,
                index: Some(1),
            }
            .into(),
        ),
        (d(), Op::RemoveNode { id: "dot".into() }.into()),
        (
            d(),
            Op::SetProp {
                node: "dot".into(),
                prop: "color".into(),
                value: Some("#ff0000".into()),
            }
            .into(),
        ),
        (
            d(),
            Op::SetProp {
                node: "eq1".into(),
                prop: "pos".into(),
                value: None,
            }
            .into(),
        ),
        (d(), set_expr("dot", "pos", "[a, 2 * a]").into()),
        (
            d(),
            Op::AddBeat {
                beat: Beat {
                    id: "b0".into(),
                    name: None,
                    caption: None,
                    frames: 30,
                    clips: vec![],
                },
                index: Some(0),
            }
            .into(),
        ),
        (d(), Op::RemoveBeat { id: "b2".into() }.into()),
        (
            d(),
            Op::ResizeBeat {
                id: "b2".into(),
                frames: 60,
            }
            .into(),
        ),
        (
            d(),
            Op::AddClip {
                beat: "b3".into(),
                clip: grow,
                index: Some(0),
            }
            .into(),
        ),
        (d(), Op::RemoveClip { id: "c2".into() }.into()),
        (d(), Op::SetClip { clip: c2_linear }.into()),
        (
            with_audio.clone(),
            Op::RemoveAudio { id: "vo".into() }.into(),
        ),
        (
            with_audio,
            Op::SetAudio {
                track: AudioTrack {
                    id: "vo".into(),
                    src: "vo2.wav".into(),
                    beat: "b3".into(),
                    offset: 5,
                    gain: 0.8,
                    caption: Some("Hello.".into()),
                    seconds: None,
                },
            }
            .into(),
        ),
        (
            d(),
            Op::SetAspect {
                aspect: Some([9, 16]),
            }
            .into(),
        ),
        (
            d(),
            Op::SetDescription {
                description: Some("Why the slope of x² is 2x.".into()),
            }
            .into(),
        ),
        (
            d(),
            Op::SetBeat {
                id: "b2".into(),
                name: None,
                caption: Some(Some("The dot slides.".into())),
            }
            .into(),
        ),
        (
            d(),
            Op::AddAudio {
                track: AudioTrack {
                    id: "music".into(),
                    src: "m.ogg".into(),
                    beat: "b1".into(),
                    offset: -10,
                    gain: 0.5,
                    caption: None,
                    seconds: None,
                },
                index: None,
            }
            .into(),
        ),
    ]
}

#[test]
fn every_op_round_trips_through_its_inverse() {
    let registry = registry();
    for (before, tx) in one_of_each(&example()) {
        let done = apply(&registry, &before, &tx).unwrap_or_else(|e| panic!("{tx:?} failed: {e}"));
        assert_ne!(done.doc, before, "{tx:?} changed nothing");

        let undone = apply(&registry, &done.doc, &done.inverse).unwrap();
        assert_eq!(undone.doc, before, "undo of {tx:?}");
        assert_eq!(
            undone.doc.to_json().unwrap(),
            before.to_json().unwrap(),
            "undo of {tx:?} (JSON)"
        );

        // The inverse of the inverse redoes the change.
        let redone = apply(&registry, &undone.doc, &undone.inverse).unwrap();
        assert_eq!(redone.doc, done.doc, "redo of {tx:?}");
    }
}

#[test]
fn transactions_undo_as_one_step() {
    let registry = registry();
    let doc = example();
    let mut ops: Vec<Op> = one_of_each(&doc)
        .into_iter()
        .filter(|(before, _)| *before == doc)
        .flat_map(|(_, tx)| tx.ops)
        // RemoveBeat b2 would drop c2, which RemoveClip c2 / SetClip c2 need.
        .filter(|op| {
            !matches!(
                op,
                Op::RemoveBeat { .. } | Op::RemoveClip { .. } | Op::RemoveNode { .. }
            )
        })
        .collect();
    // The ops also serialise to JSON and back unchanged.
    let json = serde_json::to_string(&ops).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Op>>(&json).unwrap(), ops);
    ops.push(Op::RemoveBeat { id: "b0".into() });

    let tx = Transaction::labelled("big edit", ops);
    let done = apply(&registry, &doc, &tx).unwrap();
    assert_eq!(done.inverse.label.as_deref(), Some("big edit"));
    assert_eq!(apply(&registry, &done.doc, &done.inverse).unwrap().doc, doc);
}

#[test]
fn history_undo_redo() {
    let registry = registry();
    let v0 = example();
    let mut history = History::new();
    let v1 = history
        .apply(
            &registry,
            &v0,
            &Op::ResizeBeat {
                id: "b2".into(),
                frames: 90,
            }
            .into(),
        )
        .unwrap();
    let v2 = history
        .apply(
            &registry,
            &v1,
            &Op::SetParam {
                id: "a".into(),
                value: 0.0.into(),
            }
            .into(),
        )
        .unwrap();
    assert!(history.can_undo() && !history.can_redo());

    let back1 = history.undo(&registry, &v2).unwrap().unwrap();
    assert_eq!(back1, v1);
    let back0 = history.undo(&registry, &back1).unwrap().unwrap();
    assert_eq!(back0, v0);
    assert_eq!(history.undo(&registry, &back0).unwrap(), None);

    let fwd1 = history.redo(&registry, &back0).unwrap().unwrap();
    assert_eq!(fwd1, v1);
    let fwd2 = history.redo(&registry, &fwd1).unwrap().unwrap();
    assert_eq!(fwd2, v2);
    assert!(!history.can_redo());
}

// ---------------------------------------------------------- rejections

#[test]
fn a_selection_box_takes_what_is_entirely_inside_it() {
    let session = sifr_core::Session::from_json(EXAMPLE).unwrap();
    let end = session.total_frames() - 1;
    let (w, h) = (1280, 720);
    let all = session
        .within(end, w, h, [0.0, 0.0], [1280.0, 720.0])
        .unwrap();
    let drawn: Vec<_> = session
        .bounds(end, w, h)
        .unwrap()
        .into_iter()
        .map(|b| b.node)
        .collect();
    // The whole frame holds everything drawn inside it; corners in either order.
    assert!(
        !all.is_empty() && all.iter().all(|id| drawn.contains(id)),
        "{all:?}"
    );
    assert_eq!(
        session
            .within(end, w, h, [1280.0, 720.0], [0.0, 0.0])
            .unwrap(),
        all
    );
    // A box around the dot alone takes the dot, and not the axes it sits on.
    let dot = session
        .bounds(end, w, h)
        .unwrap()
        .into_iter()
        .find(|b| b.node.as_str() == "dot")
        .unwrap()
        .rect;
    let around = session
        .within(
            end,
            w,
            h,
            [dot.x - 2.0, dot.y - 2.0],
            [dot.x + dot.w + 2.0, dot.y + dot.h + 2.0],
        )
        .unwrap();
    assert!(
        around.iter().any(|id| id.as_str() == "dot")
            && !around.iter().any(|id| id.as_str() == "axes"),
        "{around:?}"
    );
    // An empty corner holds nothing.
    assert!(
        session
            .within(end, w, h, [0.0, 0.0], [3.0, 3.0])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_description_is_kept_and_has_a_limit() {
    let doc = example();
    let said = "Why the slope of x² is 2x.";
    let done = apply(
        &registry(),
        &doc,
        &Op::SetDescription {
            description: Some(said.into()),
        }
        .into(),
    )
    .unwrap();
    // It is saved with the scene, and read back as written.
    let json = done.doc.to_json().unwrap();
    assert_eq!(
        Document::from_json(&json).unwrap().description.as_deref(),
        Some(said)
    );
    let long = "x".repeat(sifr_core::document::MAX_DESCRIPTION + 1);
    match apply_err(
        &doc,
        Op::SetDescription {
            description: Some(long),
        },
    ) {
        OpError::Invalid(ValidationError::Invalid { at, .. }) => assert_eq!(at, "description"),
        other => panic!("expected a description too long, got {other:?}"),
    }
}

#[test]
fn expression_cycle_is_rejected() {
    let doc = example();
    let err = apply_err(
        &doc,
        Transaction::new(vec![
            set_expr("eq1", "pos", "eq2.pos + [0, 1]"),
            set_expr("eq2", "pos", "eq1.pos"),
        ]),
    );
    match err {
        OpError::Invalid(ValidationError::Cycle(path)) => {
            assert_eq!(path.first(), path.last());
            assert!(path.contains(&"eq1.pos".to_owned()) && path.contains(&"eq2.pos".to_owned()));
        }
        other => panic!("expected a cycle, got {other:?}"),
    }
    // A property reading itself is a cycle too.
    assert!(matches!(
        apply_err(&doc, set_expr("dot", "pos", "dot.pos")),
        OpError::Invalid(ValidationError::Cycle(_))
    ));
    // Reading another property of the same node is fine.
    apply_ok(&doc, set_expr("dot", "radius", "length(dot.pos) / 20"));
}

#[test]
fn missing_node_reference_is_rejected() {
    let doc = example();
    let unknown = |err: OpError| match err {
        OpError::Invalid(ValidationError::UnknownNode { id, .. }) => id,
        other => panic!("expected an unknown node, got {other:?}"),
    };
    assert_eq!(
        unknown(apply_err(&doc, set_expr("dot", "pos", "ghost.pos"))),
        "ghost"
    );
    let create_ghost = Clip {
        id: "c9".into(),
        offset: 0,
        frames: None,
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Create {
            node: "ghost".into(),
            part: None,
            style: Default::default(),
            shift: None,
            origin: None,
            ease: Ease::Smooth,
            lag: 0.0,
        },
    };
    assert_eq!(
        unknown(apply_err(
            &doc,
            Op::AddClip {
                beat: "b1".into(),
                clip: create_ghost,
                index: None
            }
        )),
        "ghost"
    );
    // Removing a node that something still refers to is rejected the same way.
    assert_eq!(
        unknown(apply_err(&doc, Op::RemoveNode { id: "eq2".into() })),
        "eq2"
    );
    assert_eq!(
        unknown(apply_err(&doc, Op::RemoveNode { id: "axes".into() })),
        "axes"
    );
    // An unknown param, too.
    assert!(matches!(
        apply_err(&doc, set_expr("dot", "pos", "[b, 0]")),
        OpError::Invalid(ValidationError::UnknownParam { .. })
    ));
}

#[test]
fn type_errors_are_rejected() {
    let doc = example();
    let mismatch =
        |err: OpError| matches!(err, OpError::Invalid(ValidationError::TypeMismatch { .. }));
    // A number where a 2D position is expected.
    assert!(mismatch(apply_err(&doc, set_expr("dot", "pos", "a"))));
    assert!(mismatch(apply_err(
        &doc,
        Op::SetProp {
            node: "dot".into(),
            prop: "radius".into(),
            value: Some([1.0, 2.0].into()),
        }
    )));
    // Tweening a number param to a vector.
    let bad = Clip {
        id: "c2".into(),
        offset: 0,
        frames: None,
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::param("a"),
            to: [1.0, 2.0].into(),
            ease: Ease::Smooth,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    assert!(mismatch(apply_err(&doc, Op::SetClip { clip: bad })));
    // A plot's axes must be an axes node.
    assert!(mismatch(apply_err(
        &doc,
        Op::SetProp {
            node: "parabola".into(),
            prop: "axes".into(),
            value: Some("dot".into()),
        }
    )));
    // Morphing between different node types.
    let morph = Clip {
        id: "c3".into(),
        offset: 0,
        frames: None,
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Morph {
            from: "eq1".into(),
            to: "dot".into(),
            match_rule: Default::default(),
            ease: Ease::Smooth,
        },
    };
    assert!(mismatch(apply_err(&doc, Op::SetClip { clip: morph })));
}

#[test]
fn other_invalid_edits_are_rejected() {
    let doc = example();
    let invalid = |err: OpError| matches!(err, OpError::Invalid(_));
    // A clip running past its beat (it would also stop b2 from shrinking).
    let long = Clip {
        id: "c2".into(),
        offset: 0,
        frames: Some(120),
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::param("a"),
            to: 2.0.into(),
            ease: Ease::Smooth,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    let doc_long = apply_ok(&doc, Op::SetClip { clip: long }).doc;
    assert!(invalid(apply_err(
        &doc_long,
        Op::ResizeBeat {
            id: "b2".into(),
            frames: 100
        }
    )));
    assert!(invalid(apply_err(
        &doc,
        Op::ResizeBeat {
            id: "b2".into(),
            frames: 0
        }
    )));
    // Two tweens on the same target at once.
    let overlap = Clip {
        id: "c4".into(),
        offset: 50,
        frames: Some(10),
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::param("a"),
            to: 0.0.into(),
            ease: Ease::Smooth,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    assert!(invalid(apply_err(
        &doc,
        Op::AddClip {
            beat: "b2".into(),
            clip: overlap,
            index: None
        }
    )));
    // Tweening an expression-valued property.
    let tween_expr = Clip {
        id: "c4".into(),
        offset: 0,
        frames: None,
        cue: None,
        after: None,
        with: None,
        kind: ClipKind::Tween {
            target: PropPath::node("dot", "pos"),
            to: [0.0, 0.0].into(),
            ease: Ease::Smooth,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        },
    };
    assert!(invalid(apply_err(
        &doc,
        Op::AddClip {
            beat: "b3".into(),
            clip: tween_expr,
            index: None
        }
    )));
    // Duplicate ids, unknown props, bad syntax.
    assert!(matches!(
        apply_err(
            &doc,
            Op::AddParam {
                param: Param {
                    id: "dot".into(),
                    name: None,
                    value: 0.0.into()
                },
                index: None
            }
        ),
        OpError::DuplicateId(_)
    ));
    assert!(matches!(
        apply_err(&doc, set_expr("dot", "size", "1")),
        OpError::Invalid(ValidationError::UnknownProp { .. })
    ));
    assert!(matches!(
        apply_err(&doc, set_expr("dot", "pos", "[a, a^]")),
        OpError::Invalid(ValidationError::Expr { .. })
    ));
    // Not-found and bad index are op errors, not validation errors.
    assert!(matches!(
        apply_err(&doc, Op::RemoveClip { id: "nope".into() }),
        OpError::NotFound { .. }
    ));
    assert!(matches!(
        apply_err(
            &doc,
            Op::AddBeat {
                beat: Beat {
                    id: "b9".into(),
                    name: None,
                    caption: None,
                    frames: 1,
                    clips: vec![]
                },
                index: Some(7)
            }
        ),
        OpError::IndexOutOfRange { .. }
    ));
}

#[test]
fn rejected_transactions_change_nothing() {
    let registry = registry();
    let doc = example();
    let mut history = History::new();
    let tx = Transaction::new(vec![
        Op::ResizeBeat {
            id: "b2".into(),
            frames: 30,
        },
        set_expr("dot", "pos", "ghost.pos"),
    ]);
    assert!(history.apply(&registry, &doc, &tx).is_err());
    assert!(!history.can_undo());
    assert_eq!(doc, example());
}

#[test]
fn runtime_numeric_errors_surface_per_frame() {
    let doc = apply_ok(&example(), set_expr("dot", "pos", "[a, sqrt(a)]")).doc;
    let registry = registry();
    let c = compile(&registry, &doc).unwrap();
    let err = c.evaluate(0).unwrap_err(); // a = -2
    assert_eq!(err.at.as_deref(), Some("dot.pos"));
    assert!(c.evaluate(269).is_ok()); // a = 2
}

#[test]
fn transient_duplicate_ids_are_rejected() {
    // Without a per-op check this transaction validates (one `dot` remains),
    // but its inverse would remove the original `dot` instead of the new one.
    let doc = example();
    let impostor = Node {
        id: "dot".into(),
        ty: "dot".into(),
        props: [("pos".to_owned(), Prop::from([1.0, 1.0]))].into(),
    };
    let tx = Transaction::new(vec![
        Op::AddNode {
            node: impostor,
            index: None,
        },
        Op::RemoveNode { id: "dot".into() },
    ]);
    assert_eq!(apply_err(&doc, tx), OpError::DuplicateId("dot".into()));

    // A new beat may not carry a clip id that is already taken.
    let beat = Beat {
        id: "b4".into(),
        name: None,
        caption: None,
        frames: 10,
        clips: vec![Clip {
            id: "c1".into(),
            offset: 0,
            frames: None,
            cue: None,
            after: None,
            with: None,
            kind: ClipKind::Create {
                node: "dot".into(),
                part: None,
                style: Default::default(),
                shift: None,
                origin: None,
                ease: Ease::Smooth,
                lag: 0.0,
            },
        }],
    };
    assert_eq!(
        apply_err(&doc, Op::AddBeat { beat, index: None }),
        OpError::DuplicateId("c1".into())
    );
}

#[test]
fn hand_written_transaction_json() {
    // The wire format the editor will send.
    let json = r#"{
        "label": "slow down",
        "ops": [
            { "op": "resizeBeat", "id": "b2", "frames": 60 },
            { "op": "setProp", "node": "dot", "prop": "pos", "value": { "expr": "[a, a^2 / 2]" } },
            { "op": "setProp", "node": "eq1", "prop": "pos", "value": null },
            { "op": "addClip", "beat": "b3",
              "clip": { "id": "fade", "type": "tween", "target": "eq2.opacity", "to": 0.5, "frames": 30 } }
        ]
    }"#;
    let tx: Transaction = serde_json::from_str(json).unwrap();
    assert_eq!(
        tx.ops[0],
        Op::ResizeBeat {
            id: "b2".into(),
            frames: 60
        }
    );
    let Op::AddClip { clip, .. } = &tx.ops[3] else {
        panic!("expected addClip");
    };
    assert_eq!(clip.frames, Some(30));
    assert_eq!(
        clip.kind,
        ClipKind::Tween {
            target: PropPath::node("eq2", "opacity"),
            to: 0.5.into(),
            ease: Ease::Smooth,
            lag: 0.0,
            repeat: 1,
            alternate: false,
        }
    );

    let done = apply_ok(&example(), tx);
    let registry = registry();
    let c = compile(&registry, &done.doc).unwrap();
    assert_eq!(c.beat_start("b3"), Some(120));
    let undone = apply_ok(&done.doc, done.inverse);
    assert_eq!(undone.doc, example());
}
