//! TeX parsing, math layout against the font's MATH constants, glyph
//! matching for morphs, and morph endpoints.

use sifr_core::display::{DisplayItem, DisplayList};
use sifr_core::draw::{self, DrawContext, Painter, View};
use sifr_core::font::font;
use sifr_core::tex;
use sifr_core::typeset::{self, Item, match_glyphs};
use sifr_core::{Id, Session};

const EXAMPLE: &str = include_str!("../../../examples/parabola.json");

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn glyph(ch: char) -> u32 {
    u32::from(font().glyph(ch).unwrap().0)
}

/// Glyph items of a formula as (glyph, x, y, scale).
fn glyphs(src: &str) -> Vec<(u32, f64, f64, f64)> {
    typeset::typeset(src)
        .unwrap()
        .items
        .iter()
        .filter_map(|item| match *item {
            Item::Glyph {
                glyph, x, y, scale, ..
            } => Some((glyph, x, y, scale)),
            _ => None,
        })
        .collect()
}

/// Matching keys of a formula's glyphs, in layout order.
fn keys(src: &str) -> Vec<u32> {
    typeset::typeset(src)
        .unwrap()
        .items
        .iter()
        .filter_map(|item| match *item {
            Item::Glyph { key, .. } => Some(key),
            _ => None,
        })
        .collect()
}

fn script(ch: char) -> u32 {
    u32::from(font().script_variant(font().glyph(ch).unwrap(), 1).0)
}

#[test]
fn rows_align_at_the_ampersand_and_tables_centre_on_the_axis() {
    let eq = u32::from(font().glyph('=').unwrap().0);
    let f = typeset::typeset(r"a + b &= c \\ d &= e + f + g \\").unwrap();
    let equals: Vec<(f64, f64)> = f
        .items
        .iter()
        .filter_map(|item| match *item {
            Item::Glyph { glyph, x, y, .. } if glyph == eq => Some((x, y)),
            _ => None,
        })
        .collect();
    // Two rows (the trailing `\\` adds none), `=` signs one above the other.
    assert_eq!(equals.len(), 2);
    assert!(close(equals[0].0, equals[1].0), "{equals:?}");
    assert!(equals[1].1 < equals[0].1 - 1.0);
    // The block is centred on the math axis.
    let axis = font().constants.axis_height;
    assert!(
        close(f.height - axis, f.depth + axis),
        "{} {}",
        f.height,
        f.depth
    );

    // A matrix: centred columns between growing parentheses, also centred.
    let m = typeset::typeset(r"\begin{pmatrix} 1 & 222 \\ 33 & 4 \end{pmatrix}").unwrap();
    assert!(close(m.height - axis, m.depth + axis));
    let paren = font().glyph('(').unwrap();
    let tall = font().vertical_variants(paren).iter().any(|(g, _)| {
        m.items
            .iter()
            .any(|i| matches!(*i, Item::Glyph { glyph, .. } if glyph == u32::from(g.0) && glyph != u32::from(paren.0)))
    });
    assert!(tall, "the parentheses grow");
    // cases: a brace on the left only; the same rows without it.
    let cases = typeset::typeset(r"\begin{cases} a & b \\ c & d \end{cases}").unwrap();
    let plain = typeset::typeset(r"\begin{matrix} a & b \\ c & d \end{matrix}").unwrap();
    assert!(cases.width > plain.width);
    // A single row is exactly what it was without tables.
    assert_eq!(
        typeset::typeset(r"\begin{matrix} x \end{matrix}")
            .unwrap()
            .items
            .len(),
        typeset::typeset("x").unwrap().items.len()
    );
    // `\rightarrow` inside `\left ... \right` is a symbol, not `\right`.
    assert!(tex::parse(r"\left( a \rightarrow b \right)").is_ok());
}

#[test]
fn colour_marks_glyphs_and_keeps_spacing() {
    let red = sifr_core::Paint::parse("red").unwrap();
    let colours = |src: &str| -> Vec<Option<sifr_core::Paint>> {
        typeset::typeset(src)
            .unwrap()
            .items
            .iter()
            .map(|item| match *item {
                Item::Glyph { color, .. } | Item::Rule { color, .. } | Item::Mark { color, .. } => {
                    color
                }
            })
            .collect()
    };
    assert_eq!(colours(r"\textcolor{red}{x} y"), [Some(red), None]);
    assert_eq!(
        colours(r"{\color{red} a b} c"),
        [Some(red), Some(red), None]
    );
    // A fraction bar takes the colour too.
    assert!(
        colours(r"\textcolor{red}{\frac{a}{b}}")
            .iter()
            .all(|c| *c == Some(red))
    );
    // A coloured relation is still spaced as one.
    let spaced = |src: &str| glyphs(src)[2].1;
    assert!(close(spaced(r"a \textcolor{red}{=} b"), spaced("a = b")));
}

#[test]
fn the_font_has_the_expected_math_constants() {
    // Latin Modern Math 1.959, units per em 1000. Hard-coded so a different
    // font file is noticed.
    let c = font().constants;
    assert!(close(c.axis_height, 0.25));
    assert!(close(c.script_scale, 0.7) && close(c.script_script_scale, 0.5));
    assert!(close(c.superscript_shift_up, 0.363));
    assert!(close(c.subscript_shift_down, 0.247));
    assert!(close(c.fraction_rule_thickness, 0.04));
    assert!(close(c.fraction_numerator_display_shift_up, 0.677));
    assert!(close(c.fraction_denominator_display_shift_down, 0.686));
}

#[test]
fn parse_errors_say_where() {
    let err = |src: &str| tex::parse(src).unwrap_err();
    let e = err(r"x + \foo");
    assert!(e.message.contains("unknown command `\\foo`"));
    assert_eq!(e.offset, Some(4));
    assert!(err("x^2^3").message.contains("double superscript"));
    assert!(err("x_1_2").message.contains("double subscript"));
    assert!(err("{x").message.contains("unclosed"));
    assert!(err("x}").message.contains("unmatched"));
    assert!(err(r"\sqrt[3{x}").message.contains("unclosed `[`"));
    assert!(err(r"\mathcal{x}").message.contains("capital letters only"));
    assert!(err("{a & b}").message.contains("top level"));
    assert!(err(r"\left( a \\ b \right)").message.contains("top level"));
    assert!(
        err(r"\begin{tabular} a \end{tabular}")
            .message
            .contains("unknown environment")
    );
    assert!(
        err(r"\begin{matrix} a \end{pmatrix}")
            .message
            .contains("ends with")
    );
    assert!(
        err(r"\begin{matrix} a")
            .message
            .contains("without `\\end{matrix}`")
    );
    assert!(
        err(r"a \end{matrix}")
            .message
            .contains("without a matching `\\begin`")
    );
    assert!(
        err(r"\textcolor{nocolour}{x}")
            .message
            .contains("not a colour")
    );
    assert!(err(r"\left( x").message.contains("matching `\\right`"));
    assert!(err(r"x \right)").message.contains("matching `\\left`"));
    assert!(err("x^").message.contains("missing argument"));
    // Deep nesting is refused rather than overflowing the stack, through
    // braces and through commands alike.
    assert!(tex::parse(&("{".repeat(500) + &"}".repeat(500))).is_err());
    assert!(tex::parse(&(r"\sqrt".repeat(500) + "x")).is_err());
    assert!(tex::parse(&(r"\left(".repeat(300) + "x" + &r"\right)".repeat(300))).is_err());
}

#[test]
fn letters_are_math_italic_and_words_upright() {
    assert_eq!(tex::math_italic('x'), '\u{1D465}');
    assert_eq!(tex::math_italic('h'), '\u{210E}');
    let g = glyphs(r"x\text{x}\sin");
    assert_eq!(g[0].0, glyph('\u{1D465}'));
    assert_eq!(g[1].0, glyph('x'));
    assert_eq!(g[2].0, glyph('s'));
}

#[test]
fn superscripts_use_the_math_constants() {
    // x^2: the 2 is at 70% size, raised by superscriptShiftUp (0.363 em),
    // after the advance of the italic x (0.572 em; no italic correction).
    let g = glyphs("x^2");
    assert_eq!(g.len(), 2);
    let (two, x, y, scale) = g[1];
    // The script-size alternate of 2 (ssty), keyed as a plain 2.
    assert_eq!(two, script('2'));
    assert_eq!(keys("x^2")[1], glyph('2'));
    assert!(close(scale, 0.7));
    assert!(close(y, 0.363));
    assert!(close(x, 0.572));
    // Subscripts drop by subscriptShiftDown.
    let g = glyphs("x_1");
    assert!(close(g[1].2, -0.247));
}

#[test]
fn spacing_follows_the_atom_classes() {
    let adv = |ch: char| font().advance(font().glyph(ch).unwrap());
    // Relation: a thick space (5/18 em) on each side.
    let g = glyphs("a=b");
    assert!(close(g[1].1, adv('\u{1D44E}') + 5.0 / 18.0));
    assert!(close(g[2].1, adv('\u{1D44E}') + 10.0 / 18.0 + adv('=')));
    // Binary: a medium space (4/18 em), but a leading minus is unary.
    let g = glyphs("a+b");
    assert!(close(g[1].1, adv('\u{1D44E}') + 4.0 / 18.0));
    let g = glyphs("-x");
    assert!(close(g[1].1, adv('\u{2212}')));
    // A function name gets a thin space (3/18 em) before its argument.
    let g = glyphs(r"\sin x");
    assert!(close(g[3].1, adv('s') + adv('i') + adv('n') + 3.0 / 18.0));
}

#[test]
fn fractions_sit_on_the_math_axis() {
    let f = typeset::typeset(r"\frac{1}{2}").unwrap();
    let rule = f
        .items
        .iter()
        .find_map(|i| match *i {
            Item::Rule { y, h, .. } => Some((y, h)),
            _ => None,
        })
        .unwrap();
    // Bar centred on the axis (0.25 em), 0.04 em thick.
    assert!(close(rule.0, 0.23) && close(rule.1, 0.04));
    // Display style: numerator up 0.677 em, denominator down 0.686 em, at
    // text size.
    let g = glyphs(r"\frac{1}{2}");
    assert!(close(g[0].2, 0.677) && close(g[0].3, 1.0));
    assert!(close(g[1].2, -0.686));
}

#[test]
fn primes_are_inline_and_sums_take_limits() {
    // f' is f^{\prime}, as in TeX: the script-size prime (the font's
    // `minute.st`, made to be raised) after f's italic correction.
    let f_adv = font().advance(font().glyph('\u{1D453}').unwrap());
    let f_ital = font().italic_correction(font().glyph('\u{1D453}').unwrap());
    let g = glyphs("f'");
    assert_eq!(g[1].0, script('\u{2032}'));
    assert_ne!(script('\u{2032}'), glyph('\u{2032}'));
    assert!(close(g[1].1, f_adv + f_ital) && close(g[1].2, 0.363) && close(g[1].3, 0.7));
    // f'^2 is f^{\prime 2}: one superscript.
    let g = glyphs("f'^2");
    assert!(close(g[1].3, 0.7) && close(g[2].3, 0.7) && close(g[1].2, g[2].2));
    // \sum limits go above and below in display style.
    let g = glyphs(r"\sum_{n=1}^{N}");
    // Limits are script size, so they use the script alternates.
    let find = |ch: char| *g.iter().find(|x| x.0 == script(ch)).unwrap();
    let (sum, top, bottom) = (g[0], find('\u{1D441}'), find('1'));
    assert!(top.2 > sum.2 + 0.5, "upper limit above");
    assert!(bottom.2 < sum.2 - 0.5, "lower limit below");
}

#[test]
fn growing_delimiters_and_radicals_pick_size_variants() {
    let normal = glyphs("(x)")[0].0;
    let tall = glyphs(r"\left( \frac{a}{b} \right)")[0].0;
    assert_eq!(normal, glyph('('));
    assert_ne!(tall, normal, "a taller variant is chosen");
    let small = glyphs(r"\sqrt{x}")[0].0;
    let big = glyphs(r"\sqrt{\frac{a}{b}}")[0].0;
    assert_ne!(small, big);
}

#[test]
fn every_glyph_exists_or_validation_says_so() {
    assert!(typeset::check(r"\alpha + \Omega \leq \infty").is_ok());
    let err = typeset::check("☃").unwrap_err();
    assert!(err.message.contains("no glyph"));
    let mut s = Session::from_json(EXAMPLE).unwrap();
    let err = s
        .apply_json(r#"{"op": "setProp", "node": "eq1", "prop": "src", "value": "\\frac{1}{"}"#)
        .unwrap_err();
    assert_eq!(err.code, "tex");
    assert!(err.message.contains("TeX"), "{}", err.message);
    assert!(err.hint.unwrap().contains(r"\frac"));
}

#[test]
fn single_backslashes_from_json_are_caught() {
    // JSON written with single backslashes, "\theta \to \frac{a}{b}", arrives
    // as a tab, "heta", a tab, "o", a form feed, "rac{a}{b}": refuse it.
    let err = tex::parse("\u{9}heta \u{9}o \u{c}rac{a}{b}").unwrap_err();
    assert!(
        err.message.contains("double every backslash"),
        "{}",
        err.message
    );
    assert_eq!(err.offset, Some(0));
    let mut s = Session::from_json(EXAMPLE).unwrap();
    let err = s
        .apply_json(r#"{"op": "setProp", "node": "eq1", "prop": "src", "value": "\theta"}"#)
        .unwrap_err();
    assert_eq!(err.code, "tex");
    // Written correctly it is fine.
    s.apply_json(r#"{"op": "setProp", "node": "eq1", "prop": "src", "value": "\\theta"}"#)
        .unwrap();
}

#[test]
fn glyph_matching_pairs_the_running_example() {
    // f(x) = x^2  ->  f'(x) = 2x, by matching keys (source glyphs).
    let a = [
        glyph('\u{1D453}'),
        glyph('('),
        glyph('\u{1D465}'),
        glyph(')'),
        glyph('='),
        glyph('\u{1D465}'),
        glyph('2'),
    ];
    let b = [
        glyph('\u{1D453}'),
        glyph('\u{2032}'),
        glyph('('),
        glyph('\u{1D465}'),
        glyph(')'),
        glyph('='),
        glyph('2'),
        glyph('\u{1D465}'),
    ];
    // f ( x ) = keep their order; the exponent 2 becomes the coefficient
    // 2, and the x of x^2 moves to the end. The prime is new.
    assert_eq!(
        match_glyphs(&a, &b),
        vec![(0, 0), (1, 2), (2, 3), (3, 4), (4, 5), (6, 6), (5, 7)]
    );
    // The layout produces exactly these key sequences.
    assert_eq!(keys("f(x) = x^2"), a);
    assert_eq!(keys("f'(x) = 2x"), b);
    // Ties go to the earliest occurrence.
    let x = glyph('\u{1D465}');
    let plus = glyph('+');
    assert_eq!(match_glyphs(&[x, plus, x], &[x]), vec![(0, 0)]);
    assert_eq!(match_glyphs(&[x], &[x, plus, x]), vec![(0, 0)]);
}

fn eq_fills(list: &DisplayList, node: &str) -> Vec<String> {
    let mut fills: Vec<String> = list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Fill {
                node: n,
                path,
                paint,
                ..
            } if n == node => Some(format!("{:?}{:?}", path.0.first(), paint)),
            _ => None,
        })
        .collect();
    fills.sort();
    fills
}

#[test]
fn a_morph_starts_exactly_where_the_formula_was() {
    let s = Session::from_json(EXAMPLE).unwrap();
    // Frame 179: eq1 drawn normally. Frame 180: the morph at progress 0.
    let before = eq_fills(&s.display_list(179, 1280, 720).unwrap(), "eq1");
    let start = eq_fills(&s.display_list(180, 1280, 720).unwrap(), "eq1");
    assert_eq!(before, start);
    // Nothing is drawn as text any more: formulas are glyph fills.
    assert_eq!(before.len(), 7);
}

#[test]
fn a_morph_ends_exactly_where_the_target_is() {
    // Long enough that eq2 is drawn normally after the morph.
    let mut s = Session::from_json(EXAMPLE).unwrap();
    s.apply_json(r#"{"op": "addBeat", "beat": {"id": "b4", "frames": 10, "clips": []}}"#)
        .unwrap();
    let after = eq_fills(&s.display_list(270, 1280, 720).unwrap(), "eq2");

    // The morph function itself at progress 1.
    let scene = s.evaluate(269).unwrap();
    let ctx = DrawContext {
        scene: &scene,
        view: View::of(&scene, 1280, 720),
        registry: s.registry(),
    };
    let (mut items, mut regions) = (Vec::new(), Vec::new());
    let from = scene.node("eq1").unwrap();
    let to = scene.node("eq2").unwrap();
    draw::morph_glyphs(
        &ctx,
        from,
        to,
        1.0,
        &mut Painter::new(Id::from("eq2"), &mut items, &mut regions),
    );
    let end = eq_fills(
        &DisplayList {
            width: 1280,
            height: 720,
            items,
        },
        "eq2",
    );
    assert_eq!(end, after);
    assert_eq!(regions.len(), 1);
}

#[test]
fn clicking_between_glyphs_still_picks_the_formula() {
    let s = Session::from_json(EXAMPLE).unwrap();
    // eq1 is centred on x = 1000 px with its math axis at y = 200 px: the
    // gap between the two bars of "=" is empty, but the formula's hit
    // region covers it.
    assert_eq!(
        s.pick(0, 1280, 720, [1000.0, 200.0], 0.0).unwrap(),
        Some(Id::from("eq1"))
    );
    // Inside the plot area, axis labels (glyph fills) do not swallow clicks.
    assert_eq!(s.pick(60, 1280, 720, [520.0, 200.0], 0.0).unwrap(), None);
}

/// The code points of a formula's glyphs (via the font's cmap), in order.
fn chars_of(src: &str) -> Vec<u32> {
    glyphs(src).iter().map(|g| g.0).collect()
}

#[test]
fn math_alphabets_pick_the_unicode_letters() {
    let one = |src: &str| chars_of(src)[0];
    assert_eq!(one(r"\mathbb{R}"), glyph('\u{211D}'));
    assert_eq!(one(r"\mathbb{1}"), glyph('\u{1D7D9}'));
    assert_eq!(one(r"\mathbf{v}"), glyph('\u{1D42F}'));
    assert_eq!(one(r"\mathbf{\Gamma}"), glyph('\u{1D6AA}'));
    assert_eq!(one(r"\boldsymbol{\alpha}"), glyph('\u{1D736}'));
    assert_eq!(one(r"\bm{x}"), glyph('\u{1D499}'));
    assert_eq!(one(r"\mathcal{L}"), glyph('\u{2112}'));
    assert_eq!(one(r"\mathcal{A}"), glyph('\u{1D49C}'));
    assert_eq!(one(r"\mathfrak{g}"), glyph('\u{1D524}'));
    assert_eq!(one(r"\mathsf{A}"), glyph('\u{1D5A0}'));
    assert_eq!(one(r"\mathtt{a}"), glyph('\u{1D68A}'));
    // Operators inside keep their own glyphs; the alphabet ends with the
    // argument.
    assert_eq!(
        chars_of(r"\mathbb{N}+x"),
        [glyph('\u{2115}'), glyph('+'), glyph('\u{1D465}')]
    );
    // Script has capitals only, and says so where the letter is.
    let e = tex::parse(r"a \mathcal{Ab}").unwrap_err();
    assert!(e.message.contains(r"`\mathcal` has capital letters only"));
    assert_eq!(e.offset, Some(12));
}

#[test]
fn roots_take_a_degree() {
    let plain = typeset::typeset(r"\sqrt{x}").unwrap();
    let cube = typeset::typeset(r"\sqrt[3]{x}").unwrap();
    assert!(
        cube.width > plain.width,
        "the radical moves right for the degree"
    );
    let g = glyphs(r"\sqrt[3]{x}");
    let radical = g.iter().find(|x| x.0 == glyphs(r"\sqrt{x}")[0].0).unwrap();
    let three = g
        .iter()
        .find(|x| close(x.3, font().constants.script_script_scale))
        .expect("the degree is set in script-script size");
    assert!(
        three.1 < radical.1 + 0.3,
        "the degree sits over the radical's hook"
    );
    assert!(three.2 > 0.2, "the degree is raised above the baseline");
    // A `]` inside braces does not end the degree.
    assert!(typeset::typeset(r"\sqrt[{a]}]{x}").is_ok());
}

#[test]
fn binomials_braces_and_marks() {
    let rules = |src: &str| {
        typeset::typeset(src)
            .unwrap()
            .items
            .iter()
            .filter(|i| matches!(i, Item::Rule { .. }))
            .count()
    };
    let marks = |src: &str| -> Vec<typeset::MarkShape> {
        typeset::typeset(src)
            .unwrap()
            .items
            .iter()
            .filter_map(|i| match *i {
                Item::Mark { shape, .. } => Some(shape),
                _ => None,
            })
            .collect()
    };
    // A binomial is a stack without a bar, in parentheses.
    assert_eq!(rules(r"\binom{n}{k}"), 0);
    assert_eq!(chars_of(r"\binom{n}{k}").len(), 4);
    // \boxed keeps a fraction's bar as its only rule (so a morph pairs bars).
    assert_eq!(rules(r"\boxed{\frac{a}{b}}"), 1);
    assert_eq!(marks(r"\boxed{x}"), [typeset::MarkShape::Frame]);
    assert_eq!(marks(r"\cancel{x}"), [typeset::MarkShape::Slash]);
    assert_eq!(
        marks(r"\xcancel{x}"),
        [typeset::MarkShape::Slash, typeset::MarkShape::Backslash]
    );
    // An underbrace's label sits below the brace, centred under the body.
    let f = typeset::typeset(r"\underbrace{a+b+c}_{n}").unwrap();
    let brace = f
        .items
        .iter()
        .find_map(|i| match *i {
            Item::Mark { shape, x, y, w, .. } => {
                assert_eq!(shape, typeset::MarkShape::BraceUnder);
                Some((x, y, w))
            }
            _ => None,
        })
        .unwrap();
    let n = *glyphs(r"\underbrace{a+b+c}_{n}").last().unwrap();
    assert!(n.2 < brace.1, "the label is under the brace");
    assert!((n.1 - (brace.0 + brace.2 / 2.0)).abs() < 0.3, "and centred");
    assert!(f.depth > typeset::typeset("a+b+c").unwrap().depth + 0.3);
    let over = typeset::typeset(r"\overbrace{a+b}^{2}").unwrap();
    assert!(over.height > typeset::typeset("a+b").unwrap().height + 0.3);
}

#[test]
fn stacked_symbols_keep_their_class() {
    // `\stackrel{def}{=}` is spaced like `=`: b lands where it would.
    let x_of_b = |src: &str| glyphs(src).last().unwrap().1;
    assert!(close(x_of_b(r"a \stackrel{d}{=} b"), x_of_b(r"a = b")));
    let f = typeset::typeset(r"\stackrel{\text{def}}{=}").unwrap();
    assert!(f.height > typeset::typeset("=").unwrap().height + 0.3);
    let under = typeset::typeset(r"\underset{x \to 0}{\lim}").unwrap();
    assert!(under.depth > 0.3);
}

#[test]
fn lim_and_max_take_limits_below() {
    let g = glyphs(r"\lim_{x \to 0} f");
    let l = g[0];
    let x = g.iter().find(|q| q.0 == script('\u{1D465}')).unwrap();
    assert!(x.2 < l.2 - 0.4, "the limit goes under lim");
    assert!(x.1 < l.1 + 1.0, "centred under it, not to its right");
}

#[test]
fn nested_marks_lay_out_quickly() {
    let deep = format!("{}x{}", r"\boxed{\cancel{".repeat(14), "}}".repeat(14));
    let start = std::time::Instant::now();
    assert!(typeset::typeset(&deep).is_ok());
    assert!(start.elapsed().as_secs_f64() < 2.0, "{:?}", start.elapsed());
}

#[test]
fn every_standalone_command_lays_out_with_the_bundled_font() {
    // A command is only offered if the font can draw it: no lookalikes.
    let missing: Vec<String> = tex::standalone()
        .into_iter()
        .filter(|c| typeset::check(c).is_err())
        .collect();
    assert!(missing.is_empty(), "no glyph for: {}", missing.join(" "));
    // And each name is one command.
    let mut names = tex::commands();
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count, "a command is listed twice");
}

#[test]
fn special_characters_take_a_backslash() {
    // \% \$ \& \# \_ draw the character, in math and inside \text{...}.
    for (src, ch) in [
        (r"50\%", '%'),
        (r"\$100", '$'),
        (r"a \& b", '&'),
        (r"\#3", '#'),
        (r"x\_1", '_'),
    ] {
        assert!(glyphs(src).iter().any(|g| g.0 == glyph(ch)), "{src}");
    }
    assert_eq!(
        keys(r"\text{\$5 \& 50\%}"),
        keys(r"\text{$5 & 50%}"),
        "escaped or not, text holds the same characters"
    );
    // Bare in math they are refused, and the message says what to write.
    let err = tex::parse("50%").unwrap_err();
    assert!(err.message.contains(r"write `\%`"), "{}", err.message);
    assert!(
        tex::parse("$5")
            .unwrap_err()
            .message
            .contains(r"write `\$`")
    );
    // Other commands stay out of text arguments.
    assert!(tex::parse(r"\text{a \frac b}").is_err());
    // A tie is an interword space.
    let adv = |ch: char| font().advance(font().glyph(ch).unwrap());
    let g = glyphs("a~b");
    assert!(close(g[1].1, adv('\u{1D44E}') + 1.0 / 3.0));
    // An escaped ampersand is no cell boundary, in a formula or a table.
    assert_eq!(typeset::table_cells(r"a \& b & c").len(), 1);
    assert_eq!(typeset::table_cells(r"a \& b & c")[0].len(), 2);
    assert!(typeset::typeset(r"\text{R\&D} &= 5 \\ x &= 1").is_ok());
}

#[test]
fn new_symbols_keep_tex_spacing() {
    let adv = |ch: char| font().advance(font().glyph(ch).unwrap());
    let a = adv('\u{1D44E}');
    // A relation: a thick space on each side.
    assert!(close(glyphs(r"a \ll b")[1].1, a + 5.0 / 18.0));
    assert!(close(glyphs(r"a \perp b")[1].1, a + 5.0 / 18.0));
    // A binary operator: a medium space.
    assert!(close(glyphs(r"a \land b")[1].1, a + 4.0 / 18.0));
    assert!(close(glyphs(r"a \bmod b")[1].1, a + 4.0 / 18.0));
    // An ordinary symbol: none.
    assert!(close(glyphs(r"a \angle b")[1].1, a));
    // \implies is \;\Longrightarrow\;: a thick space more on each side.
    let g = glyphs(r"a \implies b");
    assert_eq!(g[1].0, glyph('\u{27F9}'));
    assert!(close(g[1].1, a + 10.0 / 18.0));
    assert!(close(g[2].1, a + 20.0 / 18.0 + adv('\u{27F9}')));
    // \not strikes the relation after it: the negated character.
    assert_eq!(glyphs(r"a \not= b")[1].0, glyph('\u{2260}'));
    assert_eq!(glyphs(r"a \not\in B")[1].0, glyph('\u{2209}'));
    assert_eq!(glyphs(r"a \not \subseteq B")[1].0, glyph('\u{2288}'));
    let err = tex::parse(r"\not\alpha").unwrap_err();
    assert!(
        err.message.contains(r"`\not` works before"),
        "{}",
        err.message
    );
    // What was there before draws as before.
    assert_eq!(glyphs(r"a \iff b")[1].0, glyph('\u{21D4}'));
    assert!(close(glyphs(r"a \iff b")[1].1, a + 5.0 / 18.0));
}

#[test]
fn floors_grow_and_big_operators_take_limits() {
    let normal = glyphs(r"\lfloor x \rfloor")[0].0;
    let tall = glyphs(r"\left\lfloor \frac{a}{b} \right\rfloor")[0].0;
    assert_eq!(normal, glyph('\u{230A}'));
    assert_ne!(tall, normal, "a taller variant is chosen");
    assert_eq!(keys(r"\left< x \right>")[0], glyph('\u{27E8}'));
    assert_ne!(
        glyphs(r"\left\lVert \frac{a}{b} \right\rVert")[0].0,
        glyph('\u{2016}')
    );
    // Every big operator but the integrals takes its limits above and below.
    let g = glyphs(r"\bigcup_{i=1}^{n}");
    let find = |ch: char| *g.iter().find(|x| x.0 == script(ch)).unwrap();
    let (op, top, bottom) = (g[0], find('\u{1D45B}'), find('1'));
    assert!(top.2 > op.2 + 0.5, "upper limit above");
    assert!(bottom.2 < op.2 - 0.5, "lower limit below");
    let width = |src: &str| typeset::typeset(src).unwrap().width;
    let g = glyphs(r"\iiint_{V}");
    assert!(
        g[1].1 > 0.8 * width(r"\iiint"),
        "an integral's stays at its side"
    );
    // \Pr takes its limit below, as \max does; \ker does not.
    let g = glyphs(r"\Pr_{x}");
    assert!(g[2].1 < width(r"\Pr") && g[2].2 < -0.3, "{g:?}");
    let g = glyphs(r"\ker_{x}");
    assert!(g[3].1 >= width(r"\ker") - 1e-9, "{g:?}");
}

#[test]
fn an_equation_environment_is_the_formula_itself() {
    assert_eq!(
        glyphs(r"\begin{equation} a = \frac{b}{c} \end{equation}"),
        glyphs(r"a = \frac{b}{c}")
    );
    assert_eq!(
        glyphs(r"\begin{split} a &= b \\ &= c \end{split}"),
        glyphs(r"\begin{aligned} a &= b \\ &= c \end{aligned}")
    );
    let err = tex::parse(r"\begin{equation} a \\ b \end{equation}").unwrap_err();
    assert!(err.message.contains("holds one formula"), "{}", err.message);
}

#[test]
fn an_unknown_command_says_what_to_write() {
    let hint = |src: &str| tex::hint(&tex::parse(src).unwrap_err().to_string());
    // What people reach for and is not there: the supported way.
    assert!(hint(r"\widehat{AB}").contains(r"\hat{x}"));
    assert!(hint(r"\displaystyle x").contains("display style already"));
    assert!(hint(r"\big( x \big)").contains(r"\left("));
    assert!(hint(r"\textbf{Step}").contains("`text` node"));
    // A slip: the nearest names.
    assert!(
        hint(r"\fracc{a}{b}").starts_with(r"did you mean \frac"),
        "{}",
        hint(r"\fracc{a}{b}")
    );
    assert!(hint(r"\Alpha").contains(r"\alpha"));
    assert!(hint(r"\zzzzzz").contains("not one of the supported commands"));
    // Anything else: how formulas are written.
    assert!(hint("{x").contains("double every backslash"));
    // The hint reaches the problem.
    let mut s = Session::from_json(EXAMPLE).unwrap();
    let err = s
        .apply_json(r#"{"op": "setProp", "node": "eq1", "prop": "src", "value": "\\underline{x}"}"#)
        .unwrap_err();
    assert_eq!(err.code, "tex");
    assert!(err.hint.unwrap().contains(r"\overline{x}"));
}
