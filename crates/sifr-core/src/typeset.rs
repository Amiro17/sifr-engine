//! Math layout: parsed TeX ([`crate::tex`]) to positioned glyphs and rules,
//! following the OpenType MATH layout rules in simplified form.
//!
//! Units are em at the formula's font size; `y` points up from the
//! baseline. Formulas are set in display style.
//!
//! Simplifications, on purpose:
//! - no cramped styles;
//! - script positions use only the shift, gap and drop constants (no
//!   cut-in kerning);
//! - the limits of `\sum` and `\int` are set as scripts on the right;
//! - a growing delimiter or radical uses its largest size variant when it
//!   needs to be taller (no assembly from parts).

use ttf_parser::GlyphId;

use crate::display::Paint;
use crate::font::{Constants, font};
use crate::tex::{self, Class, Mark, Node, TableKind, TexError};

/// A placed part of a formula.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Item {
    /// A glyph with its origin (on its baseline) at `(x, y)`, drawn at
    /// `scale` × the formula's font size. `key` is the glyph of the source
    /// character before any size or script variant was substituted; morphs
    /// match glyphs by key, so the `2` of `x^2` pairs with the `2` of `2x`.
    Glyph {
        glyph: crate::font::Glyph,
        key: crate::font::Glyph,
        x: f64,
        y: f64,
        scale: f64,
        /// Set by `\textcolor`; otherwise the node's colour.
        color: Option<Paint>,
    },
    /// A filled rectangle (fraction bar, radical overbar); `y` is its bottom.
    Rule {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: Option<Paint>,
    },
    /// A stroked mark in the box `(x, y)` (bottom left) to `(x + w, y + h)`,
    /// `thickness` em wide: a horizontal brace, a `\boxed` frame or a
    /// `\cancel` stroke.
    Mark {
        shape: MarkShape,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        thickness: f64,
        color: Option<Paint>,
    },
}

/// What an [`Item::Mark`] draws in its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkShape {
    /// `\underbrace`: the tip points down.
    BraceUnder,
    /// `\overbrace`: the tip points up.
    BraceOver,
    /// `\boxed`: the box's outline.
    Frame,
    /// Bottom left to top right (`\cancel`).
    Slash,
    /// Top left to bottom right (`\bcancel`).
    Backslash,
    /// The ellipse in the box (a network's vertex).
    Ellipse,
    /// A straight line from `(x, y)` to `(x + w, y + h)`; `w` and `h` may
    /// be negative (a network's edge).
    Line,
}

impl Item {
    /// Colour the item unless an inner `\textcolor` already did.
    fn tint(&mut self, paint: Paint) {
        let (Item::Glyph { color, .. } | Item::Rule { color, .. } | Item::Mark { color, .. }) =
            self;
        color.get_or_insert(paint);
    }
}

/// A laid-out formula: `width` of advance, `height` above and `depth`
/// below the baseline, all in em.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Formula {
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub items: Vec<Item>,
    /// Named parts (`\part{name}{...}`), outermost first.
    pub parts: Vec<FormulaPart>,
}

/// A named part of a formula: the items it covers (a part's items are
/// always consecutive).
#[derive(Debug, Clone, PartialEq)]
pub struct FormulaPart {
    pub name: String,
    pub items: std::ops::Range<usize>,
}

impl Formula {
    /// The items of the part called `name`.
    pub fn part(&self, name: &str) -> Option<std::ops::Range<usize>> {
        self.parts
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.items.clone())
    }

    /// The names of the formula's parts, outermost first.
    pub fn part_names(&self) -> Vec<&str> {
        self.parts.iter().map(|p| p.name.as_str()).collect()
    }

    pub(crate) fn append(&mut self, other: Formula, dx: f64, dy: f64) {
        let base = self.items.len();
        self.parts
            .extend(other.parts.into_iter().map(|p| FormulaPart {
                name: p.name,
                items: p.items.start + base..p.items.end + base,
            }));
        for item in other.items {
            self.items.push(match item {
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
            });
        }
        self.height = self.height.max(other.height + dy);
        self.depth = self.depth.max(other.depth - dy);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Style {
    Display,
    Text,
    Script,
    ScriptScript,
}

impl Style {
    fn scale(self, c: &Constants) -> f64 {
        match self {
            Style::Display | Style::Text => 1.0,
            Style::Script => c.script_scale,
            Style::ScriptScript => c.script_script_scale,
        }
    }

    fn script(self) -> Style {
        match self {
            Style::Display | Style::Text => Style::Script,
            _ => Style::ScriptScript,
        }
    }

    fn fraction_part(self) -> Style {
        match self {
            Style::Display => Style::Text,
            Style::Text => Style::Script,
            _ => Style::ScriptScript,
        }
    }

    fn tight(self) -> bool {
        self >= Style::Script
    }
}

/// Space between neighbouring atoms, in em at scale 1 (TeX's table).
fn spacing(left: Class, right: Class, tight: bool) -> f64 {
    use Class::*;
    let (thin, med, thick) = (3.0 / 18.0, 4.0 / 18.0, 5.0 / 18.0);
    let loose = |v: f64| if tight { 0.0 } else { v };
    match (left, right) {
        (Ord | Op | Close, Op) | (Op, Ord) => thin,
        (Ord | Close, Bin) | (Bin, Ord | Op | Open) => loose(med),
        (Ord | Op | Close, Rel) | (Rel, Ord | Op | Open) => loose(thick),
        (Punct, Ord | Op | Rel | Open | Close | Punct) => loose(thin),
        _ => 0.0,
    }
}

fn missing(ch: char) -> TexError {
    TexError {
        message: format!(
            "the math font has no glyph for `{ch}` (U+{:04X})",
            ch as u32
        ),
        offset: None,
    }
}

/// Function names whose scripts are set as limits in display style.
const LIMIT_WORDS: &[&str] = &["lim", "max", "min", "sup", "inf", "det", "gcd", "Pr"];

/// A single glyph as a formula; also returns its italic correction.
fn glyph_box(g: GlyphId, key: GlyphId, s: f64, dy: f64) -> (Formula, f64) {
    let f = font();
    let (_, y0, _, y1) = f.bbox(g);
    (
        Formula {
            width: f.advance(g) * s,
            height: (y1 * s + dy).max(0.0),
            depth: (-y0 * s - dy).max(0.0),
            items: vec![Item::Glyph {
                glyph: u32::from(g.0),
                key: u32::from(key.0),
                x: 0.0,
                y: dy,
                scale: s,
                color: None,
            }],
            parts: Vec::new(),
        },
        f.italic_correction(g) * s,
    )
}

/// A character at a style's size, using the font's script-size alternate
/// (`ssty`) in script styles, as TeX does.
fn char_box(ch: char, style: Style) -> Result<(Formula, f64), TexError> {
    let f = font();
    let base = f.glyph(ch).ok_or_else(|| missing(ch))?;
    let g = match style {
        Style::Script => f.script_variant(base, 1),
        Style::ScriptScript => f.script_variant(base, 2),
        _ => base,
    };
    Ok(glyph_box(g, base, style.scale(&f.constants), 0.0))
}

/// The smallest variant of `ch` at least `height` em tall (at scale `s`),
/// centred on the math axis.
fn sized_glyph(ch: char, height: f64, s: f64) -> Result<Formula, TexError> {
    let f = font();
    let g = f.glyph(ch).ok_or_else(|| missing(ch))?;
    let variants = f.vertical_variants(g);
    let (pick, _) = variants
        .iter()
        .copied()
        .find(|(_, h)| h * s >= height)
        .unwrap_or_else(|| *variants.last().expect("at least the glyph itself"));
    let (_, y0, _, y1) = f.bbox(pick);
    let axis = f.constants.axis_height * s;
    let dy = axis - (y0 + y1) / 2.0 * s;
    Ok(glyph_box(pick, g, s, dy).0)
}

enum Entry {
    Atom(Class, Formula),
    Space(f64),
}

/// The atoms of a list with parts unwrapped: each node with the indices
/// (into `names`) of the parts it is inside. Parts are transparent, so a
/// part's contents join the list as if it were not there.
fn flatten<'n>(
    nodes: &'n [Node],
    open: &mut Vec<usize>,
    names: &mut Vec<&'n str>,
    flat: &mut Vec<(&'n Node, Vec<usize>)>,
) {
    for node in nodes {
        if let Node::Part { name, body } = node {
            names.push(name);
            open.push(names.len() - 1);
            match body.as_ref() {
                Node::Group(inner) => flatten(inner, open, names, flat),
                other => flatten(std::slice::from_ref(other), open, names, flat),
            }
            open.pop();
        } else {
            flat.push((node, open.clone()));
        }
    }
}

/// A part's body without the braces of a one-atom group: `\part{b}{x}^2`
/// lays out as `x^2`.
fn unwrap_one(body: &Node) -> &Node {
    match body {
        Node::Group(inner) if inner.len() == 1 => &inner[0],
        other => other,
    }
}

fn layout_list(nodes: &[Node], style: Style) -> Result<Formula, TexError> {
    let c = font().constants;
    let s = style.scale(&c);
    let mut names = Vec::new();
    let mut flat = Vec::new();
    flatten(nodes, &mut Vec::new(), &mut names, &mut flat);
    let mut entries = Vec::with_capacity(flat.len());
    for &(node, _) in &flat {
        entries.push(match node {
            Node::Space(em) => Entry::Space(em * s),
            other => {
                let (class, formula) = layout_node(other, style)?;
                Entry::Atom(class, formula)
            }
        });
    }
    // A binary operator with nothing to its left (or after another
    // operator, relation or opening) is unary: it becomes ordinary. So is
    // one directly before a relation, closing or punctuation.
    let classes: Vec<Option<Class>> = entries
        .iter()
        .map(|e| match e {
            Entry::Atom(class, ..) => Some(*class),
            Entry::Space(_) => None,
        })
        .collect();
    let atom_indices: Vec<usize> = (0..entries.len())
        .filter(|&i| classes[i].is_some())
        .collect();
    let mut effective: Vec<Option<Class>> = classes.clone();
    for (k, &i) in atom_indices.iter().enumerate() {
        if effective[i] != Some(Class::Bin) {
            continue;
        }
        let prev = k.checked_sub(1).and_then(|p| effective[atom_indices[p]]);
        let next = atom_indices.get(k + 1).and_then(|&n| classes[n]);
        let unary_left = matches!(
            prev,
            None | Some(Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct)
        );
        let unary_right = matches!(next, None | Some(Class::Rel | Class::Close | Class::Punct));
        if unary_left || unary_right {
            effective[i] = Some(Class::Ord);
        }
    }

    let mut out = Formula::default();
    let mut prev: Option<Class> = None;
    let mut ranges: Vec<Option<std::ops::Range<usize>>> = vec![None; names.len()];
    for (i, entry) in entries.into_iter().enumerate() {
        match entry {
            Entry::Space(w) => out.width += w,
            Entry::Atom(_, formula) => {
                let class = effective[i].unwrap_or(Class::Ord);
                if let Some(p) = prev {
                    out.width += spacing(p, class, style.tight()) * s;
                }
                let w = formula.width;
                let x = out.width;
                let before = out.items.len();
                out.append(formula, x, 0.0);
                let after = out.items.len();
                for &k in &flat[i].1 {
                    ranges[k].get_or_insert(before..after).end = after;
                }
                out.width = x + w;
                prev = Some(class);
            }
        }
    }
    let end = out.items.len();
    for (name, range) in names.into_iter().zip(ranges) {
        out.parts.push(FormulaPart {
            name: name.to_owned(),
            items: range.unwrap_or(end..end),
        });
    }
    Ok(out)
}

fn layout_node(node: &Node, style: Style) -> Result<(Class, Formula), TexError> {
    let f = font();
    let c = f.constants;
    let s = style.scale(&c);
    Ok(match node {
        Node::Char { ch, class } => (*class, char_box(*ch, style)?.0),
        Node::Word { text, class } => {
            let mut out = Formula::default();
            for ch in text.chars() {
                if ch == ' ' {
                    out.width += s / 3.0;
                    continue;
                }
                let (b, _) = char_box(ch, style)?;
                let (x, w) = (out.width, b.width);
                out.append(b, x, 0.0);
                out.width = x + w;
            }
            (*class, out)
        }
        Node::BigOp(ch) => {
            let min = if style == Style::Display {
                c.display_operator_min_height
            } else {
                0.0
            };
            (Class::Op, sized_glyph(*ch, min * s, s)?)
        }
        Node::Group(nodes) => (Class::Ord, layout_list(nodes, style)?),
        Node::Space(em) => (
            Class::Ord,
            Formula {
                width: em * s,
                ..Formula::default()
            },
        ),
        Node::Scripts { base, sup, sub } => {
            layout_scripts(base, sup.as_deref(), sub.as_deref(), style)?
        }
        Node::Frac(num, den) => (Class::Ord, layout_frac(num, den, style)?),
        Node::Sqrt(body) => (Class::Ord, layout_sqrt(body, None, style)?),
        Node::Root { degree, body } => (Class::Ord, layout_sqrt(body, Some(degree), style)?),
        Node::Binom(n, k) => (
            Class::Ord,
            delimit(layout_stack(n, k, style, false)?, Some('('), Some(')'), s)?,
        ),
        Node::HBrace { body, over } => (Class::Ord, layout_hbrace(body, *over, style)?),
        Node::Marked { mark, body } => {
            let (_, inner) = layout_node(body, style)?;
            (atom_class(body), layout_marked(*mark, inner, style))
        }
        Node::Part { body, .. } => (
            atom_class(unwrap_one(body)),
            layout_list(std::slice::from_ref(node), style)?,
        ),
        Node::Stacked { over, small, base } => {
            let class = atom_class(base);
            let (_, base) = layout_node(base, style)?;
            let (_, small) = layout_node(small, style.script())?;
            let (sup, sub) = if *over {
                (Some(small), None)
            } else {
                (None, Some(small))
            };
            (class, layout_limits(base, sup, sub, s))
        }
        Node::Delimited { left, right, body } => (
            Class::Ord,
            delimit(layout_list(body, style)?, *left, *right, s)?,
        ),
        Node::Color { paint, body } => {
            let mut out = layout_list(body, style)?;
            for item in &mut out.items {
                item.tint(*paint);
            }
            // One coloured atom keeps its class, so `\textcolor{red}{=}`
            // is still spaced as a relation.
            (node_class(node), out)
        }
        Node::Table { rows, kind } => (Class::Ord, layout_table(rows, *kind, style)?),
        Node::Accent { accent, base } => {
            let (class, base) = layout_node(base, style)?;
            (class, layout_accent(*accent, base, style)?)
        }
        Node::Overline(base) => {
            let (_, base) = layout_node(base, style)?;
            // TeX: a gap and a rule of three and one rule thicknesses, and
            // one more of clearance above.
            let rule = c.fraction_rule_thickness * s;
            let y = base.height + 3.0 * rule;
            let mut out = Formula::default();
            let w = base.width;
            out.append(base, 0.0, 0.0);
            out.items.push(Item::Rule {
                x: 0.0,
                y,
                w,
                h: rule,
                color: None,
            });
            out.width = w;
            out.height = out.height.max(y + 2.0 * rule);
            (Class::Ord, out)
        }
    })
}

/// The spacing class of a command's argument: a group of one atom (`{=}`)
/// keeps that atom's class, so `\stackrel{def}{=}` is still a relation.
fn atom_class(node: &Node) -> Class {
    match node {
        Node::Group(inner) if inner.len() == 1 => node_class(&inner[0]),
        Node::Group(_) => Class::Ord,
        other => node_class(other),
    }
}

/// The class [`layout_node`] gives a node, read from the tree without
/// laying anything out (so nested marks cost nothing extra).
fn node_class(node: &Node) -> Class {
    match node {
        Node::Char { class, .. } | Node::Word { class, .. } => *class,
        Node::BigOp(_) => Class::Op,
        Node::Scripts { base, .. } | Node::Accent { base, .. } => node_class(base),
        Node::Color { body, .. } => match body.as_slice() {
            [Node::Group(inner)] if inner.len() == 1 => node_class(&inner[0]),
            [Node::Group(_)] => Class::Ord,
            [only] => node_class(only),
            _ => Class::Ord,
        },
        Node::Marked { body, .. } => atom_class(body),
        Node::Stacked { base, .. } => atom_class(base),
        Node::Part { body, .. } => atom_class(unwrap_one(body)),
        _ => Class::Ord,
    }
}

/// An accent glyph centred over `base`. Accents are drawn to sit over a
/// letter of x-height (Latin Modern's accent base height, 0.45 em); over a
/// taller base they move up by the difference.
fn layout_accent(accent: char, base: Formula, style: Style) -> Result<Formula, TexError> {
    let f = font();
    let s = style.scale(&f.constants);
    let g = f.glyph(accent).ok_or_else(|| missing(accent))?;
    let (x0, _, x1, y1) = f.bbox(g);
    let raise = (base.height - 0.45 * s).max(0.0);
    let dx = base.width / 2.0 - (x0 + x1) / 2.0 * s;
    let mut out = Formula::default();
    let w = base.width;
    out.append(base, 0.0, 0.0);
    out.items.push(Item::Glyph {
        glyph: u32::from(g.0),
        key: u32::from(g.0),
        x: dx,
        y: raise,
        scale: s,
        color: None,
    });
    out.width = w;
    out.height = out.height.max(raise + y1 * s);
    Ok(out)
}

/// Rows and columns of cells, centred on the math axis.
///
/// - **Align:** columns pair up right/left at each `&`, 2 em between pairs;
///   each right-hand cell starts as if after an ordinary atom, so `&=` is
///   spaced as a relation.
/// - **Gather:** one centred column.
/// - **Matrix:** centred columns 1 em apart in text style, between growing
///   delimiters.
/// - **Cases:** left-aligned columns 1 em apart after a growing `{`.
///
/// Rows are at least a strut tall (0.85 em above, 0.35 below the
/// baseline); aligned rows add 0.3 em between them, like TeX's `\jot`.
fn layout_table(
    rows: &[Vec<Vec<Node>>],
    kind: TableKind,
    style: Style,
) -> Result<Formula, TexError> {
    let c = font().constants;
    let s = style.scale(&c);
    let cell_style = match kind {
        TableKind::Align | TableKind::Gather => style,
        TableKind::Matrix(..) | TableKind::Cases => style.max(Style::Text),
    };
    let mut cells: Vec<Vec<Formula>> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut out = Vec::with_capacity(row.len());
        for (j, cell) in row.iter().enumerate() {
            let formula = if kind == TableKind::Align && j % 2 == 1 {
                let mut nodes = vec![Node::Group(Vec::new())];
                nodes.extend(cell.iter().cloned());
                layout_list(&nodes, cell_style)?
            } else {
                layout_list(cell, cell_style)?
            };
            out.push(formula);
        }
        cells.push(out);
    }
    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0.0f64; columns];
    for row in &cells {
        for (j, cell) in row.iter().enumerate() {
            widths[j] = widths[j].max(cell.width);
        }
    }
    let gap = |j: usize| match kind {
        TableKind::Align if j.is_multiple_of(2) => 2.0 * s,
        TableKind::Align => 0.0,
        _ => s,
    };
    let mut xs = Vec::with_capacity(columns);
    let mut x = 0.0;
    for (j, w) in widths.iter().enumerate() {
        if j > 0 {
            x += gap(j);
        }
        xs.push(x);
        x += w;
    }
    let width = x;

    let (strut_h, strut_d) = (0.85 * s, 0.35 * s);
    let row_gap = match kind {
        TableKind::Align | TableKind::Gather => 0.3 * s,
        _ => 0.0,
    };
    let mut body = Formula {
        width,
        ..Formula::default()
    };
    let mut baseline = 0.0;
    let mut top = 0.0;
    let mut bottom = 0.0;
    for (r, row) in cells.into_iter().enumerate() {
        let h = row.iter().map(|f| f.height).fold(strut_h, f64::max);
        let d = row.iter().map(|f| f.depth).fold(strut_d, f64::max);
        if r == 0 {
            top = h;
        } else {
            baseline -= row_gap + h;
        }
        for (j, cell) in row.into_iter().enumerate() {
            let slack = widths[j] - cell.width;
            let dx = match kind {
                TableKind::Align if j.is_multiple_of(2) => slack,
                TableKind::Align | TableKind::Cases => 0.0,
                _ => slack / 2.0,
            };
            body.append(cell, xs[j] + dx, baseline);
        }
        bottom = baseline - d;
        baseline -= d;
    }
    // Centre the block on the math axis.
    let axis = c.axis_height * s;
    let shift = axis - (top + bottom) / 2.0;
    let mut out = Formula::default();
    out.append(body, 0.0, shift);
    out.width = width;
    out.height = top + shift;
    out.depth = -(bottom + shift);

    let (left, right) = match kind {
        TableKind::Matrix(l, r) => (l, r),
        TableKind::Cases => (Some('{'), None),
        _ => (None, None),
    };
    if left.is_none() && right.is_none() {
        return Ok(out);
    }
    let target = 2.0 * (out.height - axis).max(out.depth + axis) * 0.901;
    let mut framed = Formula::default();
    if let Some(l) = left {
        let b = sized_glyph(l, target, s)?;
        let w = b.width;
        framed.append(b, 0.0, 0.0);
        framed.width = w;
    }
    let x = framed.width;
    let w = out.width;
    framed.append(out, x, 0.0);
    framed.width = x + w;
    if let Some(r) = right {
        let b = sized_glyph(r, target, s)?;
        let (x, w) = (framed.width, b.width);
        framed.append(b, x, 0.0);
        framed.width = x + w;
    }
    Ok(framed)
}

fn layout_scripts(
    base: &Node,
    sup: Option<&Node>,
    sub: Option<&Node>,
    style: Style,
) -> Result<(Class, Formula), TexError> {
    let f = font();
    let c = f.constants;
    let s = style.scale(&c);
    // A part as the base is transparent: its contents are the base, and
    // the part covers just the base's items.
    let mut base_parts = Vec::new();
    let mut base = base;
    while let Node::Part { name, body } = base {
        base_parts.push(name.as_str());
        base = unwrap_one(body);
    }
    let (class, mut base_box, italic) = match base {
        Node::Char { ch, class } => {
            let (b, ital) = char_box(*ch, style)?;
            (*class, b, ital)
        }
        other => {
            let (class, b) = layout_node(other, style)?;
            (class, b, 0.0)
        }
    };
    let covered = base_box.items.len();
    for name in base_parts {
        base_box.parts.push(FormulaPart {
            name: name.to_owned(),
            items: 0..covered,
        });
    }
    let is_char = matches!(base, Node::Char { .. });
    let script_style = style.script();
    let sup_box = sup
        .map(|n| layout_node(n, script_style).map(|(_, b)| b))
        .transpose()?;
    let sub_box = sub
        .map(|n| layout_node(n, script_style).map(|(_, b)| b))
        .transpose()?;

    // Sums, products and their kind (every big operator but the integrals)
    // take their limits above and below in display style.
    if matches!(base, Node::BigOp(op) if tex::takes_limits(*op)) && style == Style::Display {
        return Ok((Class::Op, layout_limits(base_box, sup_box, sub_box, s)));
    }
    // So do \lim, \max and their kind, as in TeX.
    if style == Style::Display
        && matches!(base, Node::Word { text, class: Class::Op } if LIMIT_WORDS.contains(&text.as_str()))
    {
        return Ok((Class::Op, layout_limits(base_box, sup_box, sub_box, s)));
    }
    // A brace's label goes under (over) it.
    if matches!(base, Node::HBrace { .. }) {
        return Ok((class, layout_limits(base_box, sup_box, sub_box, s)));
    }

    let mut sup_shift = 0.0;
    if let Some(b) = &sup_box {
        sup_shift = (c.superscript_shift_up * s).max(b.depth + c.superscript_bottom_min * s);
        if !is_char {
            sup_shift = sup_shift.max(base_box.height - c.superscript_baseline_drop_max * s);
        }
    }
    let mut sub_shift = 0.0;
    if let Some(b) = &sub_box {
        sub_shift = (c.subscript_shift_down * s).max(b.height - c.subscript_top_max * s);
        if !is_char {
            sub_shift = sub_shift.max(base_box.depth + c.subscript_baseline_drop_min * s);
        }
    }
    if let (Some(sp), Some(sb)) = (&sup_box, &sub_box) {
        let gap = (sup_shift - sp.depth) - (sb.height - sub_shift);
        let min = c.sub_superscript_gap_min * s;
        if gap < min {
            sup_shift += min - gap;
        }
    }

    let base_width = base_box.width;
    let mut width = base_width;
    let scripted = sup_box.is_some() || sub_box.is_some();
    if let Some(b) = sup_box {
        let x = base_width + italic;
        width = width.max(x + b.width);
        base_box.append(b, x, sup_shift);
    }
    if let Some(b) = sub_box {
        let x = base_width;
        width = width.max(x + b.width);
        base_box.append(b, x, -sub_shift);
    }
    base_box.width = width
        + if scripted {
            c.space_after_script * s
        } else {
            0.0
        };
    Ok((class, base_box))
}

/// Limits centred above and below a big operator (display style).
fn layout_limits(op: Formula, sup: Option<Formula>, sub: Option<Formula>, s: f64) -> Formula {
    let c = font().constants;
    let width = op
        .width
        .max(sup.as_ref().map_or(0.0, |b| b.width))
        .max(sub.as_ref().map_or(0.0, |b| b.width));
    let (op_h, op_d, op_w) = (op.height, op.depth, op.width);
    let mut out = Formula {
        width,
        ..Formula::default()
    };
    out.append(op, (width - op_w) / 2.0, 0.0);
    if let Some(b) = sup {
        let rise = (op_h + c.upper_limit_gap_min * s + b.depth)
            .max(op_h + c.upper_limit_baseline_rise_min * s);
        let w = b.width;
        out.append(b, (width - w) / 2.0, rise);
    }
    if let Some(b) = sub {
        let drop = (op_d + c.lower_limit_gap_min * s + b.height)
            .max(op_d + c.lower_limit_baseline_drop_min * s);
        let w = b.width;
        out.append(b, (width - w) / 2.0, -drop);
    }
    out
}

fn layout_frac(num: &Node, den: &Node, style: Style) -> Result<Formula, TexError> {
    layout_stack(num, den, style, true)
}

/// A numerator over a denominator, with a fraction bar (`rule`) or without
/// (`\binom`'s stack).
fn layout_stack(num: &Node, den: &Node, style: Style, bar: bool) -> Result<Formula, TexError> {
    let c = font().constants;
    let s = style.scale(&c);
    let part = style.fraction_part();
    let (_, nb) = layout_node(num, part)?;
    let (_, db) = layout_node(den, part)?;
    let display = style == Style::Display;
    let mut up = if display {
        c.fraction_numerator_display_shift_up
    } else {
        c.fraction_numerator_shift_up
    } * s;
    let mut down = if display {
        c.fraction_denominator_display_shift_down
    } else {
        c.fraction_denominator_shift_down
    } * s;
    let gap_num = if display {
        c.fraction_numerator_display_gap_min
    } else {
        c.fraction_numerator_gap_min
    } * s;
    let gap_den = if display {
        c.fraction_denominator_display_gap_min
    } else {
        c.fraction_denominator_gap_min
    } * s;
    let rule = c.fraction_rule_thickness * s;
    let axis = c.axis_height * s;
    let num_bottom = up - nb.depth;
    if num_bottom < axis + rule / 2.0 + gap_num {
        up += axis + rule / 2.0 + gap_num - num_bottom;
    }
    let den_top = db.height - down;
    if den_top > axis - rule / 2.0 - gap_den {
        down += den_top - (axis - rule / 2.0 - gap_den);
    }
    let pad = 0.12 * s;
    let inner = nb.width.max(db.width);
    let mut out = Formula {
        width: inner + 2.0 * pad,
        ..Formula::default()
    };
    let (nw, dw) = (nb.width, db.width);
    out.append(nb, pad + (inner - nw) / 2.0, up);
    out.append(db, pad + (inner - dw) / 2.0, -down);
    if bar {
        out.items.push(Item::Rule {
            x: pad,
            y: axis - rule / 2.0,
            w: inner,
            h: rule,
            color: None,
        });
    }
    out.height = out.height.max(axis + rule / 2.0);
    Ok(out)
}

fn layout_sqrt(body: &Node, degree: Option<&Node>, style: Style) -> Result<Formula, TexError> {
    let f = font();
    let c = f.constants;
    let s = style.scale(&c);
    let (_, inner) = layout_node(body, style)?;
    let gap = if style == Style::Display {
        c.radical_display_vertical_gap
    } else {
        c.radical_vertical_gap
    } * s;
    let rule = c.radical_rule_thickness * s;
    let needed = inner.height + inner.depth + gap + rule;
    let g = f.glyph('\u{221A}').ok_or_else(|| missing('\u{221A}'))?;
    let variants = f.vertical_variants(g);
    let (pick, _) = variants
        .iter()
        .copied()
        .find(|(_, h)| h * s >= needed)
        .unwrap_or_else(|| *variants.last().expect("at least the glyph itself"));
    let (_, y0, _, y1) = f.bbox(pick);
    // The radical's top sits on top of the overbar.
    let dy = inner.height + gap + rule - y1 * s;
    let (radical, _) = glyph_box(pick, g, s, dy);
    // A degree sits over the radical's hook, its bottom a set fraction of
    // the way up the sign; the radical moves right to make room.
    let degree = degree
        .map(|d| layout_node(d, Style::ScriptScript).map(|(_, b)| b))
        .transpose()?;
    let lead = degree.as_ref().map_or(0.0, |d| {
        (c.radical_kern_before_degree * s + d.width + c.radical_kern_after_degree * s).max(0.0)
    });
    let adv = radical.width;
    let mut out = Formula::default();
    out.append(radical, lead, 0.0);
    let w = inner.width;
    out.append(inner, lead + adv, 0.0);
    let bar_y = out.height.max(dy + y1 * s) - rule;
    out.items.push(Item::Rule {
        x: lead + adv,
        y: bar_y,
        w,
        h: rule,
        color: None,
    });
    if let Some(d) = degree {
        let bottom = dy + y0 * s + c.radical_degree_bottom_raise * (y1 - y0) * s;
        let depth = d.depth;
        out.append(d, c.radical_kern_before_degree * s, bottom + depth);
    }
    out.width = lead + adv + w;
    out.height = out.height.max(bar_y + rule + c.radical_extra_ascender * s);
    Ok(out)
}

/// `inner` between growing delimiters, tall enough to cover it
/// symmetrically about the axis (TeX's \delimiterfactor of 0.901).
fn delimit(
    inner: Formula,
    left: Option<char>,
    right: Option<char>,
    s: f64,
) -> Result<Formula, TexError> {
    let axis = font().constants.axis_height * s;
    let target = 2.0 * (inner.height - axis).max(inner.depth + axis) * 0.901;
    let mut out = Formula::default();
    if let Some(l) = left {
        let b = sized_glyph(l, target, s)?;
        let w = b.width;
        out.append(b, 0.0, 0.0);
        out.width = w;
    }
    let x = out.width;
    let w = inner.width;
    out.append(inner, x, 0.0);
    out.width = x + w;
    if let Some(r) = right {
        let b = sized_glyph(r, target, s)?;
        let (x, w) = (out.width, b.width);
        out.append(b, x, 0.0);
        out.width = x + w;
    }
    Ok(out)
}

/// A brace under (or over) its body, as wide as the body. Scripts on it are
/// set as limits by [`layout_scripts`].
fn layout_hbrace(body: &Node, over: bool, style: Style) -> Result<Formula, TexError> {
    let c = font().constants;
    let s = style.scale(&c);
    let (_, inner) = layout_node(body, style)?;
    let gap = 0.12 * s;
    let depth = (0.28 * s).min(inner.width / 3.0).max(0.12 * s);
    let thickness = 1.6 * c.fraction_rule_thickness * s;
    let w = inner.width;
    let (shape, y) = if over {
        (MarkShape::BraceOver, inner.height + gap)
    } else {
        (MarkShape::BraceUnder, -inner.depth - gap - depth)
    };
    let mut out = Formula::default();
    out.append(inner, 0.0, 0.0);
    out.items.push(Item::Mark {
        shape,
        x: 0.0,
        y,
        w,
        h: depth,
        thickness,
        color: None,
    });
    out.width = w;
    if over {
        out.height = out.height.max(y + depth + thickness / 2.0);
    } else {
        out.depth = out.depth.max(-y + thickness / 2.0);
    }
    Ok(out)
}

/// `\boxed`, `\cancel`, `\bcancel` and `\xcancel` around a laid-out body.
fn layout_marked(mark: Mark, inner: Formula, style: Style) -> Formula {
    let c = font().constants;
    let s = style.scale(&c);
    let thickness = c.fraction_rule_thickness * s;
    let mut out = Formula::default();
    if mark == Mark::Boxed {
        // LaTeX's \fbox: 3pt of padding and a 0.4pt rule at 10pt.
        let pad = 0.3 * s;
        let (w, h, d) = (inner.width, inner.height, inner.depth);
        out.append(inner, pad + thickness, 0.0);
        out.items.push(Item::Mark {
            shape: MarkShape::Frame,
            x: thickness / 2.0,
            y: -d - pad,
            w: w + 2.0 * pad + thickness,
            h: h + d + 2.0 * pad,
            thickness,
            color: None,
        });
        out.width = w + 2.0 * pad + 2.0 * thickness;
        out.height = out.height.max(h + pad + thickness);
        out.depth = out.depth.max(d + pad + thickness);
        return out;
    }
    let (w, h, d) = (inner.width, inner.height, inner.depth);
    out.append(inner, 0.0, 0.0);
    let shapes: &[MarkShape] = match mark {
        Mark::Cancel => &[MarkShape::Slash],
        Mark::BCancel => &[MarkShape::Backslash],
        _ => &[MarkShape::Slash, MarkShape::Backslash],
    };
    let over = 0.05 * s;
    for &shape in shapes {
        out.items.push(Item::Mark {
            shape,
            x: -over,
            y: -d - over,
            w: w + 2.0 * over,
            h: h + d + 2.0 * over,
            thickness,
            color: None,
        });
    }
    out.width = w;
    out
}

/// Lay out TeX math source in display style.
pub fn typeset(src: &str) -> Result<Formula, TexError> {
    let nodes = tex::parse(src)?;
    let mut f = layout_list(&nodes, Style::Display)?;
    // Outermost first: by first item, the longer part first.
    f.parts
        .sort_by_key(|p| (p.items.start, std::cmp::Reverse(p.items.end)));
    Ok(f)
}

/// Lay out TeX math source in text style, as inline math in a line of
/// text (`$...$` in marked-up text).
pub fn typeset_inline(src: &str) -> Result<Formula, TexError> {
    let nodes = tex::parse(src)?;
    let mut f = layout_list(&nodes, Style::Text)?;
    f.parts
        .sort_by_key(|p| (p.items.start, std::cmp::Reverse(p.items.end)));
    Ok(f)
}

/// A character in the math face's upright text style, as a formula (a
/// `text` node's serif letters), or `None` if the face lacks it.
pub(crate) fn text_char(ch: char) -> Option<Formula> {
    char_box(ch, Style::Text).ok().map(|(b, _)| b)
}

/// Check that a formula parses and every character has a glyph.
pub fn check(src: &str) -> Result<(), TexError> {
    typeset(src).map(drop)
}

/// Lay out a plain line of upright text in the default style (see
/// [`crate::text`]): every character as itself, spaces a third of an em.
/// A character no face has is an error at its offset.
pub fn text(src: &str) -> Result<Formula, TexError> {
    crate::text::layout(src, &crate::text::Options::default())
}

#[cfg(test)]
fn text_unshaped(src: &str) -> Result<Formula, TexError> {
    let mut out = Formula::default();
    for (offset, ch) in src.char_indices() {
        if ch == ' ' {
            out.width += 1.0 / 3.0;
            continue;
        }
        if ch.is_control() {
            return Err(TexError {
                message: format!("control character U+{:04X} in text", ch as u32),
                offset: Some(offset),
            });
        }
        let (b, _) = char_box(ch, Style::Text).map_err(|e| TexError {
            offset: Some(offset),
            ..e
        })?;
        let (x, w) = (out.width, b.width);
        out.append(b, x, 0.0);
        out.width = x + w;
    }
    Ok(out)
}

/// Like [`text`], but characters no face has are left out instead of
/// failing (captions show whatever was written), and any whitespace is a
/// space.
pub fn caption_line(src: &str) -> Formula {
    let line: String = src
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    crate::text::layout(
        &line,
        &crate::text::Options {
            lenient: true,
            ..Default::default()
        },
    )
    .unwrap_or_default()
}

#[cfg(test)]
fn caption_unshaped(src: &str) -> Formula {
    let mut out = Formula::default();
    for ch in src.chars() {
        if ch.is_whitespace() {
            out.width += 1.0 / 3.0;
            continue;
        }
        let Ok((b, _)) = char_box(ch, Style::Text) else {
            continue;
        };
        let (x, w) = (out.width, b.width);
        out.append(b, x, 0.0);
        out.width = x + w;
    }
    out
}

/// A run of upright characters with no math spacing (axis labels).
/// Characters the font lacks are skipped.
pub fn plain(text: &str) -> Formula {
    let mut out = Formula::default();
    for ch in text.chars() {
        let Ok((b, _)) = char_box(ch, Style::Text) else {
            continue;
        };
        let (x, w) = (out.width, b.width);
        out.append(b, x, 0.0);
        out.width = x + w;
    }
    out
}

/// Pair up equal glyphs between two formulas for a morph, as `(index in
/// a, index in b)`.
///
/// First the longest common subsequence (order-preserving pairs; on ties
/// the earliest occurrences pair), then any leftover equal glyphs in order,
/// so a glyph that changes place (the `2` in `x^2` becoming the `2` in
/// `2x`) still moves instead of fading.
pub fn match_glyphs(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    // lcs[i][j] = length of the LCS of a[i..] and b[j..].
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] && lcs[i][j] == lcs[i + 1][j + 1] + 1 {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let mut used_a = vec![false; n];
    let mut used_b = vec![false; m];
    for &(i, j) in &pairs {
        used_a[i] = true;
        used_b[j] = true;
    }
    for i in 0..n {
        if used_a[i] {
            continue;
        }
        if let Some(j) = (0..m).find(|&j| !used_b[j] && b[j] == a[i]) {
            used_a[i] = true;
            used_b[j] = true;
            pairs.push((i, j));
        }
    }
    pairs
}

/// A table's source split into rows of cells: rows end at `\\` and cells
/// at `&`, at the top level only (not inside braces or an environment).
/// Each cell's byte offset in `src` comes with it, for error messages.
pub fn table_cells(src: &str) -> Vec<Vec<(usize, &str)>> {
    let b = src.as_bytes();
    let (mut rows, mut row) = (Vec::new(), Vec::new());
    let (mut depth, mut envs, mut start, mut i) = (0i32, 0i32, 0usize, 0usize);
    while i < b.len() {
        match b[i] {
            b'\\' => {
                let rest = &src[i..];
                if rest.starts_with("\\\\") {
                    if depth == 0 && envs == 0 {
                        row.push((start, &src[start..i]));
                        rows.push(std::mem::take(&mut row));
                        start = i + 2;
                    }
                    i += 2;
                    continue;
                }
                if rest.starts_with("\\begin") {
                    envs += 1;
                } else if rest.starts_with("\\end") {
                    envs -= 1;
                }
                // Skip the command (or the escaped character).
                i += 2;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'&' if depth == 0 && envs == 0 => {
                row.push((start, &src[start..i]));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    row.push((start, &src[start..]));
    if !(row.len() == 1 && row[0].1.trim().is_empty()) || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// A table of formulas: `src` rows separated by `\\`, cells by `&`, each
/// cell TeX math. Columns are aligned by `align` (`l`, `c` or `r` per
/// column; the last letter repeats) and ruled by `lines`: `grid` (every
/// line), `rows` (between rows), `header` (under the first row) or `none`.
/// Rows are parts `r1`, `r2`, ...; cells `r1c1`, `r1c2`, ... inside them.
/// The block is centred on the math axis.
pub fn table(src: &str, align: &str, lines: &str) -> Result<Formula, TexError> {
    let rows = table_cells(src);
    let mut cells: Vec<Vec<Formula>> = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut out = Vec::with_capacity(row.len());
        for &(offset, cell) in row {
            let formula = typeset(cell).map_err(|e| TexError {
                message: e.message,
                offset: e.offset.map(|o| o + offset),
            })?;
            // r1, r2c3, ... name the table's own rows and cells.
            if let Some(name) = formula.part_names().into_iter().find(|n| {
                let rest = n.strip_prefix('r').unwrap_or("x");
                let (row, cell) = rest.split_once('c').unwrap_or((rest, "1"));
                !row.is_empty()
                    && row.bytes().all(|b| b.is_ascii_digit())
                    && !cell.is_empty()
                    && cell.bytes().all(|b| b.is_ascii_digit())
            }) {
                return Err(TexError {
                    message: format!(
                        "part `{name}` is one of the table's own names (rows r1, r2, ..., cells r1c1, ...); name it differently"
                    ),
                    offset: Some(offset),
                });
            }
            out.push(formula);
        }
        cells.push(out);
    }
    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<f64> = (0..columns)
        .map(|j| {
            cells
                .iter()
                .filter_map(|r| r.get(j))
                .map(|c| c.width)
                .fold(0.0, f64::max)
        })
        .collect();
    // Every row at least as tall as a digit, so empty rows keep their place.
    let (strut_h, strut_d): (f64, f64) = (0.7, 0.25);
    let heights: Vec<(f64, f64)> = cells
        .iter()
        .map(|r| {
            r.iter().fold((strut_h, strut_d), |(h, d), c| {
                (h.max(c.height), d.max(c.depth))
            })
        })
        .collect();
    let (pad_x, pad_y) = (0.45, 0.25);
    let letters: Vec<char> = align
        .chars()
        .filter(|c| matches!(c, 'l' | 'c' | 'r'))
        .collect();
    let align_of = |j: usize| letters.get(j).or(letters.last()).copied().unwrap_or('c');
    let total_w: f64 = widths.iter().map(|w| w + 2.0 * pad_x).sum();
    let total_h: f64 = heights.iter().map(|(h, d)| h + d + 2.0 * pad_y).sum();
    // y of the table's top, so its middle sits on the math axis.
    let axis = font().constants.axis_height;
    let top = axis + total_h / 2.0;

    let mut f = Formula {
        width: total_w,
        height: top,
        depth: total_h - top,
        items: Vec::new(),
        parts: Vec::new(),
    };
    let t = 0.04;
    let rows_len = cells.len();
    let mut y = top;
    let mut row_tops = vec![top];
    for (i, row) in cells.into_iter().enumerate() {
        let (h, d) = heights[i];
        let baseline = y - pad_y - h;
        let row_start = f.items.len();
        let mut x = 0.0;
        for (j, cell) in row.into_iter().enumerate() {
            let slack = widths[j] - cell.width;
            let dx = match align_of(j) {
                'l' => 0.0,
                'r' => slack,
                _ => slack / 2.0,
            };
            let start = f.items.len();
            f.append(cell, x + pad_x + dx, baseline);
            f.parts.push(FormulaPart {
                name: format!("r{}c{}", i + 1, j + 1),
                items: start..f.items.len(),
            });
            x += widths[j] + 2.0 * pad_x;
        }
        y -= h + d + 2.0 * pad_y;
        // The rule under a row belongs to it, so it comes with the row
        // (not after the last row, nor in a grid, whose rules frame it all).
        let below = match lines {
            "rows" => i + 1 < rows_len,
            "header" => i == 0 && rows_len > 1,
            _ => false,
        };
        if below {
            f.items.push(Item::Rule {
                x: 0.0,
                y: y - t / 2.0,
                w: total_w,
                h: t,
                color: None,
            });
        }
        f.parts.push(FormulaPart {
            name: format!("r{}", i + 1),
            items: row_start..f.items.len(),
        });
        row_tops.push(y);
    }
    // A grid's rules, after every cell (in no part).
    let bottom = y;
    let mut rule = |x: f64, y: f64, w: f64, h: f64| {
        f.items.push(Item::Rule {
            x,
            y,
            w,
            h,
            color: None,
        });
    };
    if lines == "grid" {
        for &ry in &row_tops {
            rule(0.0, ry - t / 2.0, total_w, t);
        }
        let mut x = 0.0;
        rule(x - t / 2.0, bottom, t, top - bottom);
        for w in &widths {
            x += w + 2.0 * pad_x;
            rule(x - t / 2.0, bottom, t, top - bottom);
        }
    }
    // Outermost first, as `typeset` sorts them.
    f.parts
        .sort_by_key(|p| (p.items.start, std::cmp::Reverse(p.items.end)));
    Ok(f)
}

#[cfg(test)]
mod text_engine_tests {
    use super::*;

    #[test]
    fn plain_text_lays_out_as_it_always_did() {
        for s in [
            "Hello, world",
            "x = 2",
            "  spaced  out ",
            "café – naïve?",
            "a",
            "",
        ] {
            assert_eq!(text(s).unwrap(), text_unshaped(s).unwrap(), "{s:?}");
            assert_eq!(caption_line(s), caption_unshaped(s), "{s:?}");
        }
    }
}
