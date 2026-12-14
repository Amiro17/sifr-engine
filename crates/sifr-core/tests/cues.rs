//! Word cues: clips that start on a word of the narration.

use std::collections::HashMap;

use sifr_core::Session;
use sifr_core::captions::{self, Fit};

const CAPTION: &str = "The [slope] of the [tan: tangent line] is 2x.";

#[test]
fn marks_are_read_and_not_shown() {
    assert_eq!(
        captions::spoken(CAPTION),
        "The slope of the tangent line is 2x."
    );
    let marks = captions::marks(CAPTION);
    assert_eq!(marks.len(), 2);
    assert_eq!(
        (marks[0].name.as_str(), marks[0].word, marks[0].words),
        ("slope", 1, 1)
    );
    assert_eq!(
        (marks[1].name.as_str(), marks[1].word, marks[1].words),
        ("tan", 4, 2)
    );
    // A mark at the very start, and one with several words and no name.
    let m = captions::marks("[First] words, then [two more].");
    assert_eq!((m[0].name.as_str(), m[0].word), ("first", 0));
    assert_eq!(
        (m[1].name.as_str(), m[1].word, m[1].words),
        ("two_more", 3, 2)
    );
}

#[test]
fn words_take_time_by_their_letters_with_pauses() {
    let t = captions::word_times("Hi, longword.", 2.0);
    assert_eq!(t.len(), 2);
    assert!(t[0].0 == 0.0 && t[0].1 < t[1].0, "a pause after the comma");
    assert!(
        t[1].1 - t[1].0 > 2.0 * (t[0].1 - t[0].0),
        "longer words take longer"
    );
    assert!(t[1].1 <= 2.0 + 1e-12);
}

fn scene(clips: &str, seconds: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "c", "type": "circle", "props": {{}}}},
            {{"id": "d", "type": "dot", "props": {{"pos": [3, 0]}}}}
        ], "beats": [
            {{"id": "b1", "frames": 120, "clips": [{clips}]}},
            {{"id": "b2", "frames": 60, "clips": []}}
        ], "audio": [
            {{"id": "vo", "src": "vo.wav", "beat": "b1", "offset": 10, "caption": "{CAPTION}"{seconds}}}
        ]}}"#
    ))
}

fn span(s: &Session, clip: &str) -> (u32, u32) {
    let info = s.info().unwrap();
    let c = info
        .beats
        .iter()
        .flat_map(|b| &b.clips)
        .find(|c| c.id.as_str() == clip)
        .unwrap();
    (c.start, c.end)
}

#[test]
fn a_cued_clip_starts_on_its_word() {
    let s = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan"}"#,
        r#", "seconds": 3"#,
    )
    .unwrap();
    let times = captions::word_times(&captions::spoken(CAPTION), 3.0);
    let start = (10.0 + times[4].0 * 30.0).round() as u32;
    let end = start + ((times[5].1 - times[4].0) * 30.0).round() as u32;
    assert_eq!(span(&s, "k"), (start, end));
    // `frames` overrides how long it lasts.
    let s = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.slope", "frames": 40}"#,
        r#", "seconds": 3"#,
    )
    .unwrap();
    assert_eq!(span(&s, "k").1 - span(&s, "k").0, 40);
    // Without a length, the track lasts to the end of its beat (110 frames).
    let s = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan"}"#,
        "",
    )
    .unwrap();
    let times = captions::word_times(&captions::spoken(CAPTION), 110.0 / 30.0);
    assert_eq!(span(&s, "k").0, (10.0 + times[4].0 * 30.0).round() as u32);
}

#[test]
fn cues_are_checked() {
    let err = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.normal"}"#,
        "",
    )
    .err()
    .expect("refused");
    assert_eq!(err.code, "unknown-cue");
    assert_eq!(err.hint.as_deref(), Some("cues are: vo.slope, vo.tan"));
    let err = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan", "offset": 5}"#,
        "",
    )
    .err()
    .expect("refused");
    assert!(err.message.contains("not both"), "{}", err.message);
    // A cue said during b1 cannot start a clip in b2.
    let err = Session::from_json(
        &scene("", "")
            .unwrap()
            .to_json()
            .replace(r#""id": "b2",
      "frames": 60,
      "clips": []"#, r#""id": "b2", "frames": 60, "clips": [{"id": "k", "type": "create", "node": "d", "cue": "vo.slope"}]"#),
    );
    if let Err(err) = err {
        assert!(err.message.contains("outside its beat"), "{}", err.message);
    } else {
        panic!("a cue outside the clip's beat was accepted");
    }
}

#[test]
fn fitting_audio_records_lengths_and_cues_follow() {
    let mut s = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan"}"#,
        "",
    )
    .unwrap();
    let before = span(&s, "k").0;
    let seconds = HashMap::from([("vo".to_owned(), 2.0)]);
    let tx = captions::fit_beats(
        s.document(),
        &seconds,
        Fit {
            pad: 0.3,
            grow_only: false,
            stretch: false,
        },
    );
    s.apply(&tx).unwrap();
    assert_eq!(s.document().audio[0].seconds, Some(2.0));
    let times = captions::word_times(&captions::spoken(CAPTION), 2.0);
    assert_eq!(span(&s, "k").0, (10.0 + times[4].0 * 30.0).round() as u32);
    assert_ne!(span(&s, "k").0, before);
}

#[test]
fn captions_show_the_words_without_brackets() {
    let s = scene("", r#", "seconds": 3"#).unwrap();
    let cues = captions::cues(&s.compiled().unwrap(), &HashMap::new());
    let text: String = cues
        .iter()
        .map(|c| c.text.replace('\n', " "))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(text, "The slope of the tangent line is 2x.");
    // The recorded length is used when the caller measured nothing.
    assert!((cues.last().unwrap().end - (10.0 / 30.0 + 3.0)).abs() < 1e-9);
}

#[test]
fn a_cued_clip_can_change_length_but_not_move() {
    let s = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan"}"#,
        r#", "seconds": 3"#,
    )
    .unwrap();
    let err = s.retime_clip_tx("k", 50, None).unwrap_err();
    assert_eq!(err.code, "cued");
    let tx = s.retime_clip_tx("k", 50, Some(20)).unwrap();
    let mut s2 = scene(
        r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan"}"#,
        r#", "seconds": 3"#,
    )
    .unwrap();
    let start = span(&s2, "k").0;
    s2.apply(&tx).unwrap();
    assert_eq!(span(&s2, "k"), (start, start + 20));
}

const DIRECTED: &str = "{warmly} The [slope] of the {slowly} [tan: tangent line] is 2x. {laughs}";

#[test]
fn directions_reach_the_voice_but_not_the_words() {
    // Shown and spoken: no braces, no doubled spaces.
    assert_eq!(
        captions::spoken(DIRECTED),
        "The slope of the tangent line is 2x."
    );
    // The voice: each direction as an audio tag, cue brackets gone.
    assert_eq!(
        captions::directed(DIRECTED),
        "[warmly] The slope of the [slowly] tangent line is 2x. [laughs]"
    );
    let d = captions::directions(DIRECTED);
    let found: Vec<_> = d.iter().map(|d| (d.text.as_str(), d.word)).collect();
    assert_eq!(found, [("warmly", 0), ("slowly", 4), ("laughs", 8)]);
    // The cues count the same words as without directions.
    assert_eq!(captions::marks(DIRECTED), captions::marks(CAPTION));
    assert_eq!(
        captions::word_times(&captions::spoken(DIRECTED), 3.0),
        captions::word_times(&captions::spoken(CAPTION), 3.0)
    );
    // A caption without directions is untouched, spaces and all.
    assert_eq!(captions::spoken("a  [b] c"), "a  b c");
    assert_eq!(captions::directed("a  [b] c"), "a  b c");
}

#[test]
fn a_directed_caption_times_its_cues_as_before() {
    let directed = |clips: &str| {
        Session::from_json(
            &scene(clips, r#", "seconds": 3"#)
                .unwrap()
                .to_json()
                .replace(
                    &format!(r#""caption": "{CAPTION}""#),
                    &format!(r#""caption": "{DIRECTED}""#),
                ),
        )
    };
    let clip = r#"{"id": "k", "type": "create", "node": "c", "cue": "vo.tan"}"#;
    let plain = scene(clip, r#", "seconds": 3"#).unwrap();
    let s = directed(clip).unwrap();
    assert!(
        s.to_json().contains("{slowly}"),
        "the direction stays in the document"
    );
    assert_eq!(span(&s, "k"), span(&plain, "k"));
}

#[test]
fn directions_are_checked() {
    for (caption, says) in [
        ("{whispers The slope", "never closed"),
        ("The slope} is", "closes no direction"),
        ("{ } The slope", "empty"),
        ("The [slope {softly}] is", "inside a cue"),
        ("{[whispers]} The slope", "brackets inside"),
        ("{a {b}} The slope", "inside a direction"),
    ] {
        let message = captions::check(caption).expect_err(caption);
        assert!(message.contains(says), "{caption}: {message}");
    }
    assert_eq!(captions::check(DIRECTED), Ok(()));
    assert_eq!(captions::check("Unclosed [cue stays as it was"), Ok(()));
    let err = Session::from_json(&scene("", "").unwrap().to_json().replace(
        &format!(r#""caption": "{CAPTION}""#),
        r#""caption": "{whispers The slope""#,
    ))
    .err()
    .expect("refused");
    assert_eq!(err.code, "caption");
    assert_eq!(err.at.as_deref(), Some("audio `vo` caption"));
    assert!(err.hint.is_some());
}
