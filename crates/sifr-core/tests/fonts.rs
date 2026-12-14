//! Font files: handed over by the host, registered by content, used by
//! text and lists; what they cannot set is reported.

use sifr_core::Session;
use sifr_core::font::{USER_FACES, face_of};
use sifr_core::typeset::Item;

static FONT: &[u8] = include_bytes!("../fonts/DejaVuSansMono-Bold.ttf");

fn scene(src: &str) -> Result<Session, sifr_core::Problem> {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [
            {{"id": "t", "type": "text", "props": {{"src": "{src}", "fontFile": "fonts/mine.ttf"}}}}],
            "beats": [{{"id": "b", "frames": 5, "clips": []}}], "audio": []}}"#
    ))
}

fn faces(s: &Session) -> Vec<u32> {
    let state = s.evaluate(0).unwrap();
    let f = sifr_core::figures::text_layout(state.node("t").unwrap(), &state.assets).unwrap();
    f.items
        .iter()
        .filter_map(|i| match *i {
            Item::Glyph { glyph, .. } => Some(face_of(glyph)),
            _ => None,
        })
        .collect()
}

#[test]
fn text_is_set_in_a_handed_over_font() {
    let mut s = scene("Hello").unwrap();
    let status = |s: &Session| s.assets()[0].status.clone();
    assert_eq!(s.assets()[0].kind, sifr_core::assets::AssetKind::Font);
    assert_eq!(status(&s), "missing");
    // Until it arrives, the text is laid out in its `font`.
    assert!(faces(&s).iter().all(|&f| f < USER_FACES));
    s.set_font("fonts/mine.ttf", FONT).unwrap();
    assert_eq!(status(&s), "ready");
    let set = faces(&s);
    assert!(set.iter().all(|&f| f >= USER_FACES), "{set:?}");
    // The same bytes again are the same face.
    let mut again = scene("Hello").unwrap();
    again.set_font("fonts/mine.ttf", FONT).unwrap();
    assert_eq!(faces(&again), set);
}

#[test]
fn what_a_font_file_lacks_is_reported() {
    // Validation cannot see the file, so a script the bundled faces lack
    // is accepted when a font file is named...
    let mut s = scene("\u{4E2D}\u{6587}").unwrap();
    // ...and refused without one.
    let plain = Session::from_json(
        r#"{"schema": 1, "fps": 30, "params": [], "nodes": [
            {"id": "t", "type": "text", "props": {"src": "中"}}],
            "beats": [], "audio": []}"#,
    )
    .err()
    .expect("refused");
    assert_eq!(plain.code, "tex");
    assert!(plain.message.contains("fontFile"), "{}", plain.message);
    // Once the file is there, a character neither it nor the bundled
    // faces have marks it failed, naming the character.
    s.set_font("fonts/mine.ttf", FONT).unwrap();
    let info = &s.assets()[0];
    assert_eq!(info.status, "failed");
    assert!(
        info.problem.as_deref().unwrap_or("").contains("U+4E2D"),
        "{info:?}"
    );
    // A file that is not a font is refused.
    let mut bad = scene("Hello").unwrap();
    let err = bad.set_font("fonts/mine.ttf", b"not a font").unwrap_err();
    assert_eq!(err.code, "asset");
    assert_eq!(bad.assets()[0].status, "failed");
}
