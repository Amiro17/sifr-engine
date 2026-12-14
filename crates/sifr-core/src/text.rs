//! Text: paragraphs set in a family (serif, sans or mono) and a style
//! (bold, italic), shaped, wrapped to a width, aligned, with optional
//! markup (`**bold**`, `*italic*`, `$math$`).
//!
//! - **Faces:** regular serif text is the math face's upright letters,
//!   placed one by one as they always were, so it pairs with `\text{}` in
//!   formulas when morphing. Every other face is shaped (ligatures,
//!   kerning, joined scripts, marks). A character the face lacks comes
//!   from DejaVu Sans in the same style; one no face has is an error.
//! - **Directions:** each paragraph is ordered by the Unicode
//!   bidirectional algorithm, so Hebrew and Arabic run right to left.
//!   Lines are broken in reading order, then each line is put in visual
//!   order; items stay in reading order (so writing and morphs follow the
//!   reading), only their positions are visual.
//! - **Lines:** `\n` starts a paragraph. With a width, lines break at
//!   spaces, after dashes and slashes, and between CJK characters; a word
//!   wider than the line stays whole.

use unicode_bidi::BidiInfo;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::font::{self, faces};
use crate::tex::TexError;
use crate::typeset::{self, Formula, FormulaPart, Item};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Serif,
    Sans,
    Mono,
    /// A font file the host handed over, by its face number (see
    /// [`crate::font::register_face`]).
    File(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub style: Style,
    /// Line width in em; `None` keeps each paragraph on one line.
    pub wrap: Option<f64>,
    pub align: Align,
    /// Baseline to baseline, in em.
    pub line_height: f64,
    /// Read `**bold**`, `*italic*`, `$math$` and `\` escapes.
    pub markup: bool,
    /// Leave out what no face has instead of failing (captions).
    pub lenient: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            style: Style {
                family: Family::Serif,
                bold: false,
                italic: false,
            },
            wrap: None,
            align: Align::Center,
            line_height: 1.25,
            markup: false,
            lenient: false,
        }
    }
}

impl Family {
    pub fn parse(name: &str) -> Option<Family> {
        Some(match name {
            "serif" => Family::Serif,
            "sans" => Family::Sans,
            "mono" => Family::Mono,
            _ => return None,
        })
    }
}

impl Align {
    pub fn parse(name: &str) -> Option<Align> {
        Some(match name {
            "left" => Align::Left,
            "center" => Align::Center,
            "right" => Align::Right,
            _ => return None,
        })
    }
}

/// The options a node's props give: `font`, `bold`, `italic`, `wrap` (in
/// scene units, over `size`), `align`, `lineHeight` and `markup`. A prop
/// that is not a constant here takes its default.
/// A `fontFile` is set in the face the host registered for it in
/// `assets`; without it (not handed over yet, or `assets` is `None` while
/// validating) the text is laid out in `font`, and characters no face has
/// are left out rather than refused (the file may have them).
pub fn options(
    get: &dyn Fn(&str) -> Option<crate::document::Value>,
    markup_default: bool,
    assets: Option<&crate::assets::Assets>,
) -> Options {
    use crate::document::Value;
    let flag = |name: &str, default: bool| match get(name) {
        Some(Value::Bool(b)) => b,
        _ => default,
    };
    let number = |name: &str| {
        get(name)
            .and_then(|v| v.as_number())
            .filter(|v| v.is_finite())
    };
    let word = |name: &str| match get(name) {
        Some(Value::Text(s)) => Some(s),
        _ => None,
    };
    let size = number("size").unwrap_or(0.5).abs().max(1e-6);
    let file = word("fontFile");
    let face = file
        .as_ref()
        .and_then(|f| assets.and_then(|a| a.fonts.get(f)).copied());
    Options {
        style: Style {
            family: match face {
                Some(face) => Family::File(face),
                None => word("font")
                    .and_then(|f| Family::parse(&f))
                    .unwrap_or(Family::Serif),
            },
            bold: flag("bold", false),
            italic: flag("italic", false),
        },
        wrap: number("wrap").filter(|w| *w > 0.0).map(|w| w / size),
        align: word("align")
            .and_then(|a| Align::parse(&a))
            .unwrap_or(Align::Center),
        line_height: number("lineHeight").unwrap_or(1.25),
        markup: flag("markup", markup_default),
        lenient: file.is_some() && face.is_none(),
    }
}

/// The face a style is set in; 0 is the math face (regular serif).
fn primary(style: Style) -> u32 {
    use faces::*;
    match (style.family, style.bold, style.italic) {
        (Family::Serif, false, false) => 0,
        (Family::Serif, true, false) => SERIF_BOLD,
        (Family::Serif, false, true) => SERIF_ITALIC,
        (Family::Serif, true, true) => SERIF_BOLD_ITALIC,
        (Family::Sans, false, false) => SANS,
        (Family::Sans, true, false) => SANS_BOLD,
        (Family::Sans, false, true) => SANS_OBLIQUE,
        (Family::Sans, true, true) => SANS_BOLD_OBLIQUE,
        (Family::Mono, false, false) => MONO,
        (Family::Mono, true, false) => MONO_BOLD,
        (Family::Mono, false, true) => MONO_OBLIQUE,
        (Family::Mono, true, true) => MONO_BOLD_OBLIQUE,
        (Family::File(face), _, _) => face,
    }
}

/// The faces to try for a style, in order: its own, then DejaVu Sans in
/// the same style, then regular DejaVu Sans.
fn faces_for(style: Style) -> Vec<u32> {
    let mut out = vec![primary(style)];
    for f in [
        primary(Style {
            family: Family::Sans,
            ..style
        }),
        faces::SANS,
    ] {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

fn is_mark(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Mark || matches!(c, '\u{200C}' | '\u{200D}')
}

/// Whether a face can set a cluster (a base and its marks). The math face
/// places glyphs one by one, so it takes no marks.
fn can_set(face: u32, cluster: &str) -> bool {
    match font::text_face(face) {
        Some(f) => cluster.chars().all(|c| f.has(c) || is_space(c)),
        None => {
            cluster.chars().count() == 1
                && cluster
                    .chars()
                    .all(|c| c == ' ' || typeset::text_char(c).is_some())
        }
    }
}

fn is_space(c: char) -> bool {
    c == ' ' || c == '\u{00A0}' || c == '\u{3000}'
}

/// A rough script of a character, enough to keep scripts apart when
/// shaping: 0 for what belongs to none (spaces, digits, punctuation,
/// symbols); otherwise a number per script, or per 128-character block
/// for scripts not listed.
fn script_of(c: char) -> u32 {
    if c.general_category_group() != GeneralCategoryGroup::Letter {
        return 0;
    }
    match u32::from(c) {
        0x0041..=0x024F | 0x1E00..=0x1EFF | 0xFB00..=0xFB06 => 1,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => 2,
        0x0400..=0x052F => 3,
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => 4,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            5
        }
        n => 100 + (n >> 7),
    }
}

fn is_cjk(c: char) -> bool {
    matches!(u32::from(c),
        0x2E80..=0x2FFF | 0x3000..=0x303F | 0x3040..=0x30FF | 0x3100..=0x312F
        | 0x3190..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

/// A piece of a paragraph that is placed whole: a cluster of glyphs, a
/// space, or inline math.
#[derive(Debug, Clone)]
struct Atom {
    items: Vec<Item>,
    width: f64,
    height: f64,
    depth: f64,
    /// A space: dropped at the end of a wrapped line.
    space: bool,
    /// A line may end after it.
    break_after: bool,
    /// Its first and last characters (for CJK breaks).
    first: char,
    last: char,
    level: u8,
}

/// A shaped glyph: the glyph, its offset (x, y) and its advance, in em.
type Shaped = (u32, f64, f64, f64);

/// A laid-out line: its items, width, height and depth.
type Line = (Vec<Item>, f64, f64, f64);

/// A run of a paragraph: text in one style, or inline math.
enum Span {
    Text {
        /// Each character with its byte offset in the source.
        chars: Vec<(char, usize)>,
        style: Style,
    },
    Math {
        tex: String,
        offset: usize,
    },
}

fn err(message: String, offset: usize) -> TexError {
    TexError {
        message,
        offset: Some(offset),
    }
}

/// Split marked-up text (`**bold**`, `*italic*`, `$math$`, `\` escapes)
/// into spans; `base` is the source offset of the paragraph.
fn markup(par: &str, base: usize, style: Style) -> Result<Vec<Span>, TexError> {
    let mut spans = Vec::new();
    let mut chars: Vec<(char, usize)> = Vec::new();
    let (mut bold, mut italic) = (style.bold, style.italic);
    let (mut bold_at, mut italic_at) = (0, 0);
    let cur = |bold, italic| Style {
        family: style.family,
        bold,
        italic,
    };
    let mut it = par.char_indices().peekable();
    let flush = |spans: &mut Vec<Span>, chars: &mut Vec<(char, usize)>, s: Style| {
        if !chars.is_empty() {
            spans.push(Span::Text {
                chars: std::mem::take(chars),
                style: s,
            });
        }
    };
    while let Some((i, c)) = it.next() {
        match c {
            '\\' => match it.next() {
                Some((j, e)) => chars.push((e, base + j)),
                None => chars.push(('\\', base + i)),
            },
            '$' => {
                flush(&mut spans, &mut chars, cur(bold, italic));
                let start = i + 1;
                let mut end = None;
                let mut escaped = false;
                for (j, d) in it.by_ref() {
                    if escaped {
                        escaped = false;
                    } else if d == '\\' {
                        escaped = true;
                    } else if d == '$' {
                        end = Some(j);
                        break;
                    }
                }
                let end = end.ok_or_else(|| {
                    err(
                        "a `$` with no closing `$`: write `\\$` for a dollar sign".into(),
                        base + i,
                    )
                })?;
                spans.push(Span::Math {
                    tex: par[start..end].to_owned(),
                    offset: base + start,
                });
            }
            '*' => {
                flush(&mut spans, &mut chars, cur(bold, italic));
                if it.peek().is_some_and(|&(_, d)| d == '*') {
                    it.next();
                    bold = !bold;
                    bold_at = base + i;
                } else {
                    italic = !italic;
                    italic_at = base + i;
                }
            }
            _ => chars.push((c, base + i)),
        }
    }
    flush(&mut spans, &mut chars, cur(bold, italic));
    if bold != style.bold {
        return Err(err(
            "a `**` with no closing `**` in its paragraph: write `\\*` for an asterisk".into(),
            bold_at,
        ));
    }
    if italic != style.italic {
        return Err(err(
            "a `*` with no closing `*` in its paragraph: write `\\*` for an asterisk".into(),
            italic_at,
        ));
    }
    Ok(spans)
}

/// Items of a formula shifted, with its box.
fn shifted(items: &[Item], dx: f64, dy: f64) -> impl Iterator<Item = Item> + '_ {
    items.iter().map(move |item| match *item {
        Item::Glyph {
            glyph,
            key,
            x,
            y,
            scale,
            color,
        } => Item::Glyph {
            glyph,
            key,
            x: x + dx,
            y: y + dy,
            scale,
            color,
        },
        Item::Rule { x, y, w, h, color } => Item::Rule {
            x: x + dx,
            y: y + dy,
            w,
            h,
            color,
        },
        Item::Mark {
            shape,
            x,
            y,
            w,
            h,
            thickness,
            color,
        } => Item::Mark {
            shape,
            x: x + dx,
            y: y + dy,
            w,
            h,
            thickness,
            color,
        },
    })
}

/// The atoms of one run of text in one face, shaped (or, in the math
/// face, one per character).
fn shape_run(face: u32, text: &str, rtl: bool, level: u8) -> Vec<Atom> {
    let mut atoms = Vec::new();
    let mut atom =
        |start: usize, end: usize, items: Vec<Item>, width: f64, height: f64, depth: f64| {
            let s = &text[start..end];
            let space = !s.is_empty() && s.chars().all(is_space);
            let last = s.chars().last().unwrap_or(' ');
            atoms.push(Atom {
                items,
                width,
                height,
                depth,
                space,
                break_after: space || matches!(last, '-' | '\u{2013}' | '\u{2014}' | '/'),
                first: s.chars().next().unwrap_or(' '),
                last,
                level,
            });
        };
    let Some(tf) = font::text_face(face) else {
        // The math face: each character as itself, spaces a third of an em.
        for (i, c) in text.char_indices() {
            let end = i + c.len_utf8();
            if c == ' ' {
                atom(i, end, Vec::new(), 1.0 / 3.0, 0.0, 0.0);
            } else if let Some(b) = typeset::text_char(c) {
                atom(i, end, b.items, b.width, b.height, b.depth);
            }
        }
        return atoms;
    };
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    buffer.set_direction(if rtl {
        rustybuzz::Direction::RightToLeft
    } else {
        rustybuzz::Direction::LeftToRight
    });
    let shaped = rustybuzz::shape(tf.shaper(), &[], buffer);
    let k = 1.0 / tf.upem();
    // Glyphs come in visual order; group them by cluster (the byte where
    // their characters start), each cluster's glyphs left to right.
    let mut clusters: Vec<(usize, Vec<Shaped>)> = Vec::new();
    for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let c = info.cluster as usize;
        let g = (
            (face << 16) | (info.glyph_id & 0xffff),
            f64::from(pos.x_offset) * k,
            f64::from(pos.y_offset) * k,
            f64::from(pos.x_advance) * k,
        );
        match clusters.last_mut() {
            Some((start, glyphs)) if *start == c => glyphs.push(g),
            _ => clusters.push((c, vec![g])),
        }
    }
    clusters.sort_by_key(|(start, _)| *start);
    let ends: Vec<usize> = clusters
        .iter()
        .skip(1)
        .map(|(s, _)| *s)
        .chain(std::iter::once(text.len()))
        .collect();
    for ((start, glyphs), end) in clusters.into_iter().zip(ends) {
        let (mut x, mut height, mut depth) = (0.0f64, 0.0f64, 0.0f64);
        let mut items = Vec::new();
        // A space only moves the pen.
        let blank = text[start..end].chars().all(char::is_whitespace);
        for (glyph, dx, dy, advance) in glyphs {
            if blank {
                x += advance;
                continue;
            }
            let (_, y0, _, y1) = font::bbox_of(glyph);
            height = height.max(y1 + dy);
            depth = depth.max(-y0 - dy);
            items.push(Item::Glyph {
                glyph,
                key: glyph,
                x: x + dx,
                y: dy,
                scale: 1.0,
                color: None,
            });
            x += advance;
        }
        atom(start, end, items, x, height, depth);
    }
    atoms
}

/// One paragraph as lines of placed items, each with its width, height
/// and depth.
fn paragraph(par: &str, base: usize, opts: &Options) -> Result<Vec<Line>, TexError> {
    let spans = if opts.markup {
        markup(par, base, opts.style)?
    } else {
        vec![Span::Text {
            chars: par.char_indices().map(|(i, c)| (c, base + i)).collect(),
            style: opts.style,
        }]
    };
    // The plain text the bidi levels are found for (math as one object).
    let mut plain = String::new();
    let mut starts = Vec::new();
    for span in &spans {
        starts.push(plain.len());
        match span {
            Span::Text { chars, .. } => plain.extend(chars.iter().map(|(c, _)| *c)),
            Span::Math { .. } => plain.push('\u{FFFC}'),
        }
    }
    let bidi = BidiInfo::new(&plain, None);
    let level_at = |i: usize| bidi.levels.get(i).map_or(0, |l| l.number());

    let mut atoms: Vec<Atom> = Vec::new();
    for (span, &start) in spans.iter().zip(&starts) {
        match span {
            Span::Math { tex, offset } => {
                let f = typeset::typeset_inline(tex).map_err(|e| TexError {
                    offset: Some(offset + e.offset.unwrap_or(0)),
                    ..e
                })?;
                atoms.push(Atom {
                    items: f.items,
                    width: f.width,
                    height: f.height,
                    depth: f.depth,
                    space: false,
                    break_after: false,
                    first: 'x',
                    last: 'x',
                    level: level_at(start),
                });
            }
            Span::Text { chars, style } => {
                // Clusters: a character and the marks after it.
                let mut clusters: Vec<(usize, usize)> = Vec::new();
                for (i, (c, _)) in chars.iter().enumerate() {
                    if c.is_control() {
                        if opts.lenient {
                            continue;
                        }
                        return Err(err(
                            format!("control character U+{:04X} in text", u32::from(*c)),
                            chars[i].1,
                        ));
                    }
                    match clusters.last_mut() {
                        Some((_, n)) if is_mark(*c) => *n += 1,
                        _ => clusters.push((i, 1)),
                    }
                }
                // Each cluster's face: a word is set in the first face
                // that has all of it (so it is not split between faces),
                // otherwise each cluster in the first face that has it;
                // a space in the face of the word before it.
                let tries = faces_for(*style);
                let texts: Vec<String> = clusters
                    .iter()
                    .map(|&(first, n)| chars[first..first + n].iter().map(|(c, _)| *c).collect())
                    .collect();
                let blank = |t: &String| t.chars().all(is_space);
                let mut faces: Vec<Option<u32>> = vec![None; texts.len()];
                let mut w = 0;
                while w < texts.len() {
                    let mut e = w;
                    while e < texts.len() && blank(&texts[e]) == blank(&texts[w]) {
                        e += 1;
                    }
                    if !blank(&texts[w]) {
                        let whole = tries
                            .iter()
                            .copied()
                            .find(|&f| texts[w..e].iter().all(|t| can_set(f, t)));
                        for k in w..e {
                            faces[k] = whole
                                .or_else(|| tries.iter().copied().find(|&f| can_set(f, &texts[k])));
                        }
                    }
                    w = e;
                }
                for k in 0..texts.len() {
                    if blank(&texts[k]) {
                        let near = faces[..k]
                            .iter()
                            .rev()
                            .chain(faces[k + 1..].iter())
                            .flatten()
                            .copied()
                            .find(|&f| can_set(f, &texts[k]));
                        faces[k] =
                            near.or_else(|| tries.iter().copied().find(|&f| can_set(f, &texts[k])));
                    }
                }
                // Runs of one face, level and script (spaces, digits and
                // punctuation join the run they are in).
                let mut runs: Vec<(u32, u8, String, usize, u32)> = Vec::new();
                let mut at = start;
                let mut index = 0;
                for (k, (first, n)) in clusters.into_iter().enumerate() {
                    // Skip control characters left out above.
                    while index < first {
                        at += chars[index].0.len_utf8();
                        index += 1;
                    }
                    let text = &texts[k];
                    let face = faces[k];
                    index = first + n;
                    let Some(face) = face else {
                        if opts.lenient {
                            at += text.len();
                            continue;
                        }
                        let c = chars[first].0;
                        return Err(err(
                            match style.family {
                                Family::File(_) => format!(
                                    "neither the font file nor the bundled faces have `{c}` (U+{:04X})",
                                    u32::from(c)
                                ),
                                _ => format!(
                                    "no bundled face has `{c}` (U+{:04X}); the faces cover Latin, Greek, Cyrillic, Hebrew and Arabic (for other scripts, give a fontFile)",
                                    u32::from(c)
                                ),
                            },
                            chars[first].1,
                        ));
                    };
                    let level = level_at(at);
                    let script = text.chars().next().map_or(0, script_of);
                    match runs.last_mut() {
                        Some((f, l, s, run_at, sc))
                            if *f == face
                                && *l == level
                                && *run_at + s.len() == at
                                && (script == 0 || *sc == 0 || *sc == script) =>
                        {
                            s.push_str(text);
                            if *sc == 0 {
                                *sc = script;
                            }
                        }
                        _ => runs.push((face, level, text.clone(), at, script)),
                    }
                    at += text.len();
                }
                for (face, level, text, _, _) in runs {
                    atoms.extend(shape_run(face, &text, level % 2 == 1, level));
                }
            }
        }
    }
    // A break between two CJK characters.
    for i in 1..atoms.len() {
        if is_cjk(atoms[i - 1].last) && is_cjk(atoms[i].first) {
            atoms[i - 1].break_after = true;
        }
    }

    // Lines, in reading order.
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    match opts.wrap {
        None => ranges.push(0..atoms.len()),
        Some(wrap) => {
            let content = |r: std::ops::Range<usize>| -> f64 {
                let mut end = r.end;
                while end > r.start && atoms[end - 1].space {
                    end -= 1;
                }
                atoms[r.start..end].iter().map(|a| a.width).sum()
            };
            let (mut s, mut i, mut brk) = (0usize, 0usize, None::<usize>);
            while i < atoms.len() {
                if content(s..i + 1) > wrap
                    && let Some(b) = brk.filter(|&b| b >= s && b < i)
                {
                    ranges.push(s..b + 1);
                    s = b + 1;
                    while s < atoms.len() && atoms[s].space {
                        s += 1;
                    }
                    brk = None;
                    i = s;
                    continue;
                }
                if atoms[i].break_after {
                    brk = Some(i);
                }
                i += 1;
            }
            ranges.push(s..atoms.len());
        }
    }

    let mut lines = Vec::new();
    for r in ranges {
        let mut end = r.end;
        if opts.wrap.is_some() {
            while end > r.start && atoms[end - 1].space {
                end -= 1;
            }
        }
        let line = r.start..end;
        // Visual order: reverse runs from the highest level down to the
        // lowest odd one.
        let mut order: Vec<usize> = line.clone().collect();
        let max = order.iter().map(|&i| atoms[i].level).max().unwrap_or(0);
        let min_odd = order
            .iter()
            .map(|&i| atoms[i].level)
            .filter(|l| l % 2 == 1)
            .min();
        if let Some(lowest) = min_odd {
            for level in (lowest..=max).rev() {
                let mut k = 0;
                while k < order.len() {
                    if atoms[order[k]].level >= level {
                        let from = k;
                        while k < order.len() && atoms[order[k]].level >= level {
                            k += 1;
                        }
                        order[from..k].reverse();
                    } else {
                        k += 1;
                    }
                }
            }
        }
        let mut xs = vec![0.0; atoms.len()];
        let mut x = 0.0;
        for &i in &order {
            xs[i] = x;
            x += atoms[i].width;
        }
        let (mut items, mut height, mut depth) = (Vec::new(), 0.0f64, 0.0f64);
        for i in line {
            items.extend(shifted(&atoms[i].items, xs[i], 0.0));
            height = height.max(atoms[i].height);
            depth = depth.max(atoms[i].depth);
        }
        lines.push((items, x, height, depth));
    }
    Ok(lines)
}

/// Lay out text. With more than one paragraph, each is a part (`line1`,
/// `line2`, ...).
pub fn layout(src: &str, opts: &Options) -> Result<Formula, TexError> {
    let mut lines: Vec<(usize, Vec<Item>, f64, f64, f64)> = Vec::new();
    let mut offset = 0;
    let paragraphs: Vec<&str> = src.split('\n').collect();
    for (k, par) in paragraphs.iter().enumerate() {
        for (items, w, h, d) in paragraph(par, offset, opts)? {
            lines.push((k, items, w, h, d));
        }
        offset += par.len() + 1;
    }
    let width = lines.iter().map(|l| l.2).fold(0.0, f64::max);
    let lh = opts.line_height;
    let shift = (lines.len() as f64 - 1.0) * lh / 2.0;
    let mut out = Formula {
        width,
        ..Formula::default()
    };
    let mut part_starts = vec![None; paragraphs.len()];
    for (i, (k, items, w, h, d)) in lines.into_iter().enumerate() {
        let dx = match opts.align {
            Align::Left => 0.0,
            Align::Center => (width - w) / 2.0,
            Align::Right => width - w,
        };
        let dy = shift - i as f64 * lh;
        part_starts[k].get_or_insert(out.items.len());
        out.items.extend(shifted(&items, dx, dy));
        out.height = out.height.max(h + dy);
        out.depth = out.depth.max(d - dy);
    }
    if paragraphs.len() > 1 {
        let mut end = out.items.len();
        for k in (0..paragraphs.len()).rev() {
            let start = part_starts[k].unwrap_or(end);
            out.parts.push(FormulaPart {
                name: format!("line{}", k + 1),
                items: start..end,
            });
            end = start;
        }
        out.parts.reverse();
    }
    Ok(out)
}

/// A caption line wrapped to `wrap` em, as one formula per line (what no
/// face has left out).
pub fn caption_lines(src: &str, wrap: f64) -> Vec<Formula> {
    let line: String = src
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let opts = Options {
        lenient: true,
        wrap: Some(wrap.max(1.0)),
        ..Options::default()
    };
    paragraph(&line, 0, &opts)
        .unwrap_or_default()
        .into_iter()
        .map(|(items, width, height, depth)| Formula {
            width,
            height,
            depth,
            items,
            parts: Vec::new(),
        })
        .collect()
}

/// How a list marks its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bullet {
    /// •, then ◦ and ▪ for deeper levels.
    Dot,
    /// An en dash.
    Dash,
    /// 1., then a. and i. for deeper levels.
    Number,
    /// No marker (the indent stays).
    None,
}

impl Bullet {
    pub fn parse(name: &str) -> Option<Bullet> {
        Some(match name {
            "dot" => Bullet::Dot,
            "dash" => Bullet::Dash,
            "number" => Bullet::Number,
            "none" => Bullet::None,
            _ => return None,
        })
    }

    /// The marker of the `n`th item (from 1) at a nesting level.
    fn marker(self, level: usize, n: usize) -> String {
        match self {
            Bullet::Dot => ["\u{2022}", "\u{25E6}", "\u{25AA}"][level % 3].to_owned(),
            Bullet::Dash => "\u{2013}".to_owned(),
            Bullet::None => String::new(),
            Bullet::Number => match level % 3 {
                0 => format!("{n}."),
                1 => {
                    // a, b, ..., z, aa, ab, ...
                    let mut s = String::new();
                    let mut k = n;
                    while k > 0 {
                        k -= 1;
                        s.insert(0, char::from(b'a' + (k % 26) as u8));
                        k /= 26;
                    }
                    format!("{s}.")
                }
                _ => format!("{}.", roman(n)),
            },
        }
    }
}

fn roman(mut n: usize) -> String {
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in table {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

/// The items of a list: one per line of `src`, two leading spaces per
/// nesting level. Returns (level, the item's text, its byte offset).
pub fn list_items(src: &str) -> Vec<(usize, &str, usize)> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in src.split('\n') {
        let trimmed = line.trim_start_matches(' ');
        let level = (line.len() - trimmed.len()) / 2;
        let body = trimmed.trim_end();
        if !body.is_empty() {
            out.push((level, body, offset + line.len() - trimmed.len()));
        }
        offset += line.len() + 1;
    }
    out
}

/// A list: each item (see [`list_items`]) marked by `bullet` and set like
/// text (wrapped to `opts.wrap` less its indent), left aligned, `indent`
/// em further per level and `gap` em between items. Each item is a part
/// (`item1`, `item2`, ...), its marker with it; the block is centred on
/// y = 0 like text.
pub fn list(
    src: &str,
    opts: &Options,
    bullet: Bullet,
    indent: f64,
    gap: f64,
) -> Result<Formula, TexError> {
    let lh = opts.line_height;
    let plain = Options {
        markup: false,
        wrap: None,
        ..opts.clone()
    };
    // (part start, items, baseline of the item's first line)
    let mut out = Formula::default();
    let mut counts: Vec<usize> = Vec::new();
    let mut y = 0.0;
    let mut first_and_last: Option<(f64, f64)> = None;
    for (k, (level, body, offset)) in list_items(src).into_iter().enumerate() {
        counts.truncate(level + 1);
        counts.resize(level + 1, 0);
        counts[level] += 1;
        let start = out.items.len();
        let x0 = level as f64 * indent;
        let mark = layout(&bullet.marker(level, counts[level]), &plain)?;
        let hang = if bullet == Bullet::None {
            0.0
        } else {
            mark.width.max(0.6) + 0.5
        };
        let item_opts = Options {
            wrap: opts.wrap.map(|w| (w - x0 - hang).max(1.0)),
            align: Align::Left,
            ..opts.clone()
        };
        let lines = paragraph(body, offset, &item_opts)?;
        out.items.extend(shifted(&mark.items, x0, y));
        out.height = out.height.max(mark.height + y);
        out.depth = out.depth.max(mark.depth - y);
        let n = lines.len().max(1);
        for (j, (items, w, h, d)) in lines.into_iter().enumerate() {
            let dy = y - j as f64 * lh;
            out.items.extend(shifted(&items, x0 + hang, dy));
            out.width = out.width.max(x0 + hang + w);
            out.height = out.height.max(h + dy);
            out.depth = out.depth.max(d - dy);
        }
        let last = y - (n - 1) as f64 * lh;
        first_and_last = Some((first_and_last.map_or(y, |f| f.0), last));
        out.parts.push(FormulaPart {
            name: format!("item{}", k + 1),
            items: start..out.items.len(),
        });
        y = last - lh - gap;
    }
    // Centred on y = 0, as text is.
    if let Some((first, last)) = first_and_last {
        let shift = -(first + last) / 2.0;
        out.items = shifted(&out.items, 0.0, shift).collect();
        out.height += shift;
        out.depth -= shift;
    }
    Ok(out)
}
