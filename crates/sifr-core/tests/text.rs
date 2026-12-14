//! Text: faces and styles, fallback, wrapping, paragraphs, markup and
//! right-to-left scripts.

use sifr_core::font::{face_of, faces};
use sifr_core::text::{self, Align, Family, Options, Style};
use sifr_core::typeset::{Formula, Item};

fn opts(family: Family, bold: bool, italic: bool) -> Options {
    Options {
        style: Style {
            family,
            bold,
            italic,
        },
        ..Options::default()
    }
}

/// (glyph, x, y) of every glyph, in item order.
fn glyphs(f: &Formula) -> Vec<(u32, f64, f64)> {
    f.items
        .iter()
        .filter_map(|i| match *i {
            Item::Glyph { glyph, x, y, .. } => Some((glyph, x, y)),
            _ => None,
        })
        .collect()
}

fn faces_of(f: &Formula) -> Vec<u32> {
    let mut v: Vec<u32> = glyphs(f).iter().map(|g| face_of(g.0)).collect();
    v.dedup();
    v
}

#[test]
fn styles_pick_their_faces() {
    let lay = |o: &Options| text::layout("Toy fit", o).unwrap();
    assert_eq!(faces_of(&lay(&opts(Family::Serif, false, false))), [0]);
    assert_eq!(
        faces_of(&lay(&opts(Family::Serif, true, false))),
        [faces::SERIF_BOLD]
    );
    assert_eq!(
        faces_of(&lay(&opts(Family::Serif, false, true))),
        [faces::SERIF_ITALIC]
    );
    assert_eq!(
        faces_of(&lay(&opts(Family::Sans, true, true))),
        [faces::SANS_BOLD_OBLIQUE]
    );
    assert_eq!(
        faces_of(&lay(&opts(Family::Mono, true, false))),
        [faces::MONO_BOLD]
    );
    // Shaped faces join "fi" into one glyph; the math face sets it letter
    // by letter. Spaces are only room.
    assert_eq!(glyphs(&lay(&opts(Family::Serif, true, false))).len(), 5);
    assert_eq!(glyphs(&lay(&opts(Family::Serif, false, false))).len(), 6);
    assert_eq!(
        glyphs(&text::layout("a b", &opts(Family::Sans, false, false)).unwrap()).len(),
        2
    );
}

#[test]
fn what_a_face_lacks_comes_from_dejavu_sans_a_word_at_a_time() {
    let f = text::layout("Ελληνικά Русский", &Options::default()).unwrap();
    // The Greek word has an accented letter the serif face lacks, so all
    // of it is set in DejaVu Sans; so is the Cyrillic word.
    assert_eq!(faces_of(&f), [faces::SANS]);
    // A letter and a combining accent go together, shaped.
    let e = text::layout("e\u{301}", &Options::default()).unwrap();
    assert_eq!(faces_of(&e), [faces::SANS]);
    // What no face has is an error at its offset.
    let err = text::layout("ok 中", &Options::default()).unwrap_err();
    assert_eq!(err.offset, Some(3));
    assert!(err.message.contains("no bundled face"), "{}", err.message);
}

#[test]
fn paragraphs_wrap_and_align() {
    let src = "one two three four five six seven\nend";
    let o = Options {
        wrap: Some(6.0),
        align: Align::Left,
        ..opts(Family::Sans, false, false)
    };
    let f = text::layout(src, &o).unwrap();
    let g = glyphs(&f);
    let mut ys: Vec<f64> = g.iter().map(|g| g.2).collect();
    ys.dedup();
    assert!(ys.len() >= 3, "wrapped into lines: {ys:?}");
    // Lines are a line height apart and the block is centred on y = 0.
    assert!((ys[0] - ys[1] - 1.25).abs() < 1e-9);
    assert!((ys[0] + ys[ys.len() - 1]).abs() < 1e-9);
    // Each line starts at the left, and none is wider than the width.
    for &y in &ys {
        let xs: Vec<f64> = g.iter().filter(|g| g.2 == y).map(|g| g.1).collect();
        assert!(xs[0].abs() < 1e-9, "left aligned");
        assert!(xs.last().unwrap() < &6.0);
    }
    // Each paragraph is a part.
    assert_eq!(f.part_names(), ["line1", "line2"]);
    // A single paragraph has no parts (as before).
    assert!(text::layout("one", &o).unwrap().parts.is_empty());
}

#[test]
fn markup_sets_bold_italic_and_math() {
    let o = Options {
        markup: true,
        ..Options::default()
    };
    let f = text::layout(r"a **b** *c* $x^2$ \*", &o).unwrap();
    let fs: Vec<u32> = glyphs(&f).iter().map(|g| face_of(g.0)).collect();
    assert_eq!(fs[0], 0);
    assert_eq!(fs[1], faces::SERIF_BOLD);
    assert_eq!(fs[2], faces::SERIF_ITALIC);
    // The math is the math face (an italic x, a raised 2), the escaped
    // star a plain one.
    let x = sifr_core::font::font().glyph('x').unwrap();
    assert_ne!(glyphs(&f)[3].0, u32::from(x.0), "a math italic x");
    assert!(glyphs(&f)[4].2 > 0.2, "a superscript");
    assert_eq!(glyphs(&f).len(), 6);
    for bad in ["$x", "**a", "*a"] {
        assert!(text::layout(bad, &o).is_err(), "{bad}");
    }
    // Without markup the same characters are themselves.
    assert!(text::layout("$x **", &Options::default()).is_ok());
}

#[test]
fn right_to_left_runs_read_from_the_right() {
    let o = opts(Family::Sans, false, false);
    // Hebrew: items stay in reading order, placed right to left.
    let f = text::layout("אבג", &o).unwrap();
    let xs: Vec<f64> = glyphs(&f).iter().map(|g| g.1).collect();
    assert!(xs[0] > xs[1] && xs[1] > xs[2], "{xs:?}");
    // A number in it still reads left to right.
    let f = text::layout("אב 12", &o).unwrap();
    let g = glyphs(&f);
    assert!(g[2].1 < g[3].1, "1 left of 2");
    assert!(g[3].1 < g[0].1, "the number left of the Hebrew");
    // Arabic letters join: the first beh of two takes its initial form.
    let one = glyphs(&text::layout("\u{628}", &o).unwrap())[0].0;
    let two = glyphs(&text::layout("\u{628}\u{628}", &o).unwrap())[0].0;
    assert_ne!(one, two);
    // Still after Hebrew in the same line (each script shaped as itself).
    let mixed = glyphs(&text::layout("\u{5D0} \u{628}\u{628}", &o).unwrap());
    assert_eq!(mixed[1].0, two);
}

#[test]
fn lists_mark_nest_and_number_their_items() {
    let o = opts(Family::Sans, false, false);
    let src = "first\n  inner one\n  inner two\nsecond";
    let f = text::list(src, &o, text::Bullet::Number, 1.5, 0.3).unwrap();
    assert_eq!(f.part_names(), ["item1", "item2", "item3", "item4"]);
    // Markers: 1., a., b., 2. (the inner level counts in letters).
    let first_glyph = |part: &str| {
        let r = f.part(part).unwrap();
        match f.items[r.start] {
            Item::Glyph { glyph, x, .. } => (glyph, x),
            _ => panic!("a marker first"),
        }
    };
    let (one, x1) = first_glyph("item1");
    let (a, xa) = first_glyph("item2");
    let (b, _) = first_glyph("item3");
    let (two, x2) = first_glyph("item4");
    assert_ne!(one, a);
    assert_ne!(a, b);
    assert_ne!(one, two);
    // Nested items are indented; the levels line up.
    assert!(xa > x1 + 1.0);
    assert!((x1 - x2).abs() < 1e-9);
    // Items go down the page, the block centred on y = 0.
    let y = |part: &str| match f.items[f.part(part).unwrap().start] {
        Item::Glyph { y, .. } => y,
        _ => unreachable!(),
    };
    assert!(y("item1") > y("item2") && y("item3") > y("item4"));
    assert!((y("item1") + y("item4")).abs() < 1e-9);
    // Wrapped items hang under their first line, clear of the marker.
    let long = text::list(
        "a long item that has to wrap onto a second line",
        &Options {
            wrap: Some(8.0),
            ..o.clone()
        },
        text::Bullet::Dot,
        1.5,
        0.3,
    )
    .unwrap();
    let g = glyphs(&long);
    let second = g
        .iter()
        .find(|q| q.2 < g[1].2 - 0.5)
        .expect("a second line");
    assert!(second.1 > g[1].1 - 1e-9, "hung under the text, not the dot");
}
