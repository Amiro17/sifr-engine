//! Formulas for an editor's fields: an expression written as TeX
//! ([`expr_tex`]), and TeX drawn as a small SVG picture cut to what is drawn
//! ([`formula_svg`]), so a field can show what it holds as a formula, drawn
//! by the same typesetter as the scene.

use crate::display::DisplayList;
use crate::document::Document;
use crate::error::Problem;
use crate::expr::{self, BinOp, Expr};
use crate::registry::Registry;
use crate::session::Session;

/// An expression (`(1 + 0.5*cos(v))*cos(u)`) as TeX math that lays out
/// (`\left(1 + 0.5 \cos v\right) \cos u`). A vector at the top is a column.
/// One that does not parse is refused with code `expression`.
pub fn expr_tex(src: &str) -> Result<String, Problem> {
    let e = expr::parse(src).map_err(|err| Problem::new("expression", err.to_string()))?;
    Ok(match &e {
        Expr::Vector(items) => {
            let rows: Vec<String> = items.iter().map(|i| tex(i, 0)).collect();
            format!(
                "\\begin{{bmatrix}} {} \\end{{bmatrix}}",
                rows.join(" \\\\ ")
            )
        }
        _ => tex(&e, 0),
    })
}

// How tightly each form binds, for parentheses: a part binding more loosely
// than its place asks is put in them.
const SUM: u8 = 1;
const PRODUCT: u8 = 2;
const NEGATED: u8 = 3;
/// A fraction or a power: no parentheses in a sum or product, but as a
/// power's base it needs them.
const RAISED: u8 = 4;
const ATOM: u8 = 5;

fn prec(e: &Expr) -> u8 {
    match e {
        Expr::Num(n) if *n < 0.0 => NEGATED,
        Expr::Neg(_) => NEGATED,
        Expr::Binary(BinOp::Add | BinOp::Sub, ..) => SUM,
        Expr::Binary(BinOp::Mul, ..) => PRODUCT,
        Expr::Binary(BinOp::Div | BinOp::Pow, ..) => RAISED,
        Expr::Call(name, _) if name == "pow" || name == "exp" => RAISED,
        _ => ATOM,
    }
}

fn paren(s: &str) -> String {
    format!("\\left({s}\\right)")
}

/// `e` as TeX, in parentheses if it binds more loosely than `min`.
fn tex(e: &Expr, min: u8) -> String {
    let s = bare(e);
    if prec(e) < min { paren(&s) } else { s }
}

fn bare(e: &Expr) -> String {
    match e {
        Expr::Num(n) => number(*n),
        Expr::Var(v) => name(v),
        Expr::Prop { node, prop } => format!("\\text{{{}.{}}}", escape(node), escape(prop)),
        Expr::Vector(items) => format!("\\left[{}\\right]", list(items)),
        Expr::Neg(inner) => {
            // `-(-x)` and `-(a + b)` keep their parentheses.
            let min = if matches!(**inner, Expr::Neg(_)) {
                ATOM
            } else {
                PRODUCT
            };
            format!("-{}", tex(inner, min))
        }
        Expr::Binary(op, a, b) => binary(*op, a, b),
        Expr::Call(name, args) => call(name, args),
        Expr::Apply { node, prop, args } => {
            format!(
                "\\text{{{}.{}}}\\left({}\\right)",
                escape(node),
                escape(prop),
                list(args)
            )
        }
        Expr::Index(base, index) => format!("{}_{{{}}}", tex(base, ATOM), tex(index, 0)),
    }
}

fn list(items: &[Expr]) -> String {
    items
        .iter()
        .map(|i| tex(i, 0))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A right operand that starts with a sign gets parentheses: `a + (-b)`.
fn signed(e: &Expr, min: u8) -> String {
    if prec(e) == NEGATED {
        paren(&bare(e))
    } else {
        tex(e, min)
    }
}

fn binary(op: BinOp, a: &Expr, b: &Expr) -> String {
    match op {
        BinOp::Add => format!("{} + {}", tex(a, SUM), signed(b, SUM)),
        BinOp::Sub => format!("{} - {}", tex(a, SUM), signed(b, PRODUCT)),
        BinOp::Mul => {
            let left = tex(a, PRODUCT);
            let right = signed(b, PRODUCT);
            // Side by side, as written by hand (2x, a \cos u), unless the
            // right one starts with a digit or a sign, where a dot keeps
            // 2 · 3 from reading as 23.
            let dot = right.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
                || right.starts_with("\\left(-");
            if dot {
                format!("{left} \\cdot {right}")
            } else {
                format!("{left} {right}")
            }
        }
        BinOp::Div => format!("\\frac{{{}}}{{{}}}", tex(a, 0), tex(b, 0)),
        BinOp::Pow => format!("{}^{{{}}}", tex(a, ATOM), tex(b, 0)),
    }
}

/// Functions TeX names itself (`\sin`), by the expression's name.
const OPERATORS: &[(&str, &str)] = &[
    ("sin", "\\sin"),
    ("cos", "\\cos"),
    ("tan", "\\tan"),
    ("asin", "\\arcsin"),
    ("acos", "\\arccos"),
    ("atan", "\\arctan"),
    ("sinh", "\\sinh"),
    ("cosh", "\\cosh"),
    ("tanh", "\\tanh"),
    ("ln", "\\ln"),
    ("log2", "\\log_{2}"),
    ("log10", "\\log_{10}"),
    ("min", "\\min"),
    ("max", "\\max"),
];

fn call(fname: &str, args: &[Expr]) -> String {
    let one = || tex(&args[0], 0);
    match (fname, args.len()) {
        ("sqrt", 1) => format!("\\sqrt{{{}}}", one()),
        ("cbrt", 1) => format!("\\sqrt[3]{{{}}}", one()),
        ("abs", 1) => format!("\\left|{}\\right|", one()),
        ("length", 1) => format!("\\left\\lVert {}\\right\\rVert", one()),
        ("floor", 1) => format!("\\left\\lfloor {}\\right\\rfloor", one()),
        ("ceil", 1) => format!("\\left\\lceil {}\\right\\rceil", one()),
        ("exp", 1) => format!("e^{{{}}}", one()),
        ("pow", 2) => format!("{}^{{{}}}", tex(&args[0], ATOM), tex(&args[1], 0)),
        _ => {
            let op = OPERATORS
                .iter()
                .find(|(n, _)| *n == fname)
                .map(|(_, t)| (*t).to_string())
                .unwrap_or_else(|| format!("\\operatorname{{{}}}", escape(fname)));
            // `\sin u` for a single letter or number, else `\sin\left(...\right)`.
            match args {
                [a] if matches!(a, Expr::Var(_)) || matches!(a, Expr::Num(n) if *n >= 0.0) => {
                    format!("{op} {}", bare(a))
                }
                _ => format!("{op}{}", paren(&list(args))),
            }
        }
    }
}

const GREEK: &[&str] = &[
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "pi", "rho", "sigma", "tau", "upsilon", "phi", "chi", "psi",
    "omega", "Gamma", "Delta", "Theta", "Lambda", "Xi", "Pi", "Sigma", "Phi", "Psi", "Omega",
];

/// A param or variable: one letter as itself, a Greek name as its letter,
/// a letter and digits as a subscript (`x1` → x₁), anything else upright.
fn name(v: &str) -> String {
    if v.len() == 1 {
        return v.to_string();
    }
    if GREEK.contains(&v) {
        return format!("\\{v}");
    }
    let mut chars = v.chars();
    if let Some(first) = chars.next() {
        let rest: String = chars.collect();
        if first.is_ascii_alphabetic() && rest.chars().all(|c| c.is_ascii_digit()) {
            return format!("{first}_{{{rest}}}");
        }
    }
    format!("\\mathrm{{{}}}", escape(v))
}

/// Ids hold letters, digits and `_`; TeX reads `_` as a subscript.
fn escape(s: &str) -> String {
    s.replace('_', "\\_")
}

fn number(n: f64) -> String {
    if n < 0.0 {
        return format!("-{}", number(-n));
    }
    if n.is_finite() && n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// TeX math drawn as an SVG document cut to what is drawn, in `color`, for
/// a field's preview. TeX the typesetter refuses is a Problem (code `tex`),
/// as in a scene.
pub fn formula_svg(registry: &Registry, src: &str, color: &str) -> Result<String, Problem> {
    // Its own words first, about the TeX alone (not a node in a scene).
    crate::typeset::check(src).map_err(|e| Problem::new("tex", e.to_string()))?;
    let json = serde_json::json!({
        "schema": 1,
        "fps": 30,
        "params": [],
        // Small, so that a long formula still fits in the frame.
        "nodes": [{ "id": "it", "type": "math", "props": { "src": src, "color": color, "size": 0.3 } }],
        "beats": [],
    });
    let doc =
        Document::from_json(&json.to_string()).map_err(|e| Problem::new("json", e.to_string()))?;
    let session = Session::new(registry.clone(), doc)?;
    let (w, h) = (1280, 720);
    let drawing = session.drawing(0, w, h)?;
    // The first item is the frame's background.
    let list = DisplayList {
        width: w,
        height: h,
        items: drawing.list.items.iter().skip(1).cloned().collect(),
    };
    let [x0, y0, x1, y1] =
        crate::catalogue::drawn_area(&list).unwrap_or([0.0, 0.0, f64::from(w), f64::from(h)]);
    let pad = 4.0;
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\">\n",
        round(x0 - pad),
        round(y0 - pad),
        round(x1 - x0 + 2.0 * pad),
        round(y1 - y0 + 2.0 * pad)
    );
    crate::svg::write_body_with(&list, &mut out, &|src| session.image_href(src));
    out.push_str("</svg>\n");
    Ok(out)
}

/// A formula set for a page of text: its picture, and its size in em, so a
/// page can give it the height of its own type and rest it on the line.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PageFormula {
    /// An SVG document cut to the formula's box. What is drawn in the colour
    /// asked for is `currentColor`, so it takes the colour of the text around
    /// it; colours the TeX sets itself (`\color`) stay.
    pub svg: String,
    /// The box's width and height, in em.
    pub width: f64,
    pub height: f64,
    /// How far the box reaches below the baseline, in em: a line of text
    /// holds it with `vertical-align: -depth`.
    pub depth: f64,
}

/// The colour a page formula is drawn in before it becomes `currentColor`:
/// one no formula sets itself.
const PAGE_INK: &str = "#01fe02";

/// TeX math set for a page of text ([`PageFormula`]): `inline` in text style,
/// as `$...$` in a line of a `text` node; otherwise displayed, as a `math`
/// node. TeX the typesetter refuses is a Problem (code `tex`), as in a scene.
pub fn page_formula(registry: &Registry, src: &str, inline: bool) -> Result<PageFormula, Problem> {
    crate::typeset::check(src).map_err(|e| Problem::new("tex", e.to_string()))?;
    // Small, so that a long formula still fits in the frame.
    let size = 0.3;
    let node = if inline {
        serde_json::json!({ "id": "it", "type": "text", "props": {
            "src": format!("${src}$"), "markup": true, "color": PAGE_INK, "size": size } })
    } else {
        serde_json::json!({ "id": "it", "type": "math", "props": {
            "src": src, "color": PAGE_INK, "size": size } })
    };
    let json =
        serde_json::json!({ "schema": 1, "fps": 30, "params": [], "nodes": [node], "beats": [] });
    let doc =
        Document::from_json(&json.to_string()).map_err(|e| Problem::new("json", e.to_string()))?;
    let session = Session::new(registry.clone(), doc)?;
    let (w, h) = (1280, 720);
    let drawing = session.drawing(0, w, h)?;
    // The first item is the frame's background.
    let list = DisplayList {
        width: w,
        height: h,
        items: drawing.list.items.iter().skip(1).cloned().collect(),
    };
    // The frame shows 16 units across, and the node sits at its middle: the
    // centre of its width, on its math axis.
    let em = size * f64::from(w) / 16.0;
    let axis = f64::from(h) / 2.0;
    let baseline = axis + crate::font::font().constants.axis_height * em;
    let [x0, y0, x1, y1] = crate::catalogue::drawn_area(&list).unwrap_or([
        f64::from(w) / 2.0,
        baseline - em,
        f64::from(w) / 2.0,
        baseline,
    ]);
    // A line of text keeps the room of its letters: a formula of low letters
    // (`a`) stands as high as one with tall ones, so lines keep their rhythm.
    let (top, bottom) = if inline {
        (y0.min(baseline - 0.7 * em), y1.max(baseline + 0.2 * em))
    } else {
        (y0, y1)
    };
    let pad = 0.04 * em;
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\">\n",
        round(x0 - pad),
        round(top - pad),
        round(x1 - x0 + 2.0 * pad),
        round(bottom - top + 2.0 * pad)
    );
    crate::svg::write_body_with(&list, &mut svg, &|src| session.image_href(src));
    svg.push_str("</svg>\n");
    Ok(PageFormula {
        svg: svg.replace(PAGE_INK, "currentColor"),
        width: round((x1 - x0 + 2.0 * pad) / em),
        height: round((bottom - top + 2.0 * pad) / em),
        depth: round((bottom + pad - baseline) / em),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The TeX for `src`, which must lay out.
    fn t(src: &str) -> String {
        let tex = expr_tex(src).unwrap();
        crate::typeset::check(&tex).unwrap_or_else(|e| panic!("{src} → {tex}: {e}"));
        tex
    }

    #[test]
    fn parentheses_follow_precedence() {
        assert_eq!(t("-x^2"), "-x^{2}");
        assert_eq!(t("(-x)^2"), "\\left(-x\\right)^{2}");
        assert_eq!(t("a/(b+c)"), "\\frac{a}{b + c}");
        assert_eq!(t("(a/b)^2"), "\\left(\\frac{a}{b}\\right)^{2}");
        assert_eq!(t("a^(b+c)"), "a^{b + c}");
        assert_eq!(t("2^3^2"), "2^{3^{2}}");
        assert_eq!(t("(2^3)^2"), "\\left(2^{3}\\right)^{2}");
        assert_eq!(t("a-(b+c)"), "a - \\left(b + c\\right)");
        assert_eq!(t("a-(b-c)"), "a - \\left(b - c\\right)");
        assert_eq!(t("a+(b-c)"), "a + b - c");
        assert_eq!(t("a + -b"), "a + \\left(-b\\right)");
        assert_eq!(t("-(a+b)"), "-\\left(a + b\\right)");
        assert_eq!(t("-(-x)"), "-\\left(-x\\right)");
        assert_eq!(t("(a+b)*c"), "\\left(a + b\\right) c");
        assert_eq!(t("2*3"), "2 \\cdot 3");
        assert_eq!(t("2*x"), "2 x");
        assert_eq!(t("x*-2"), "x \\cdot \\left(-2\\right)");
    }

    #[test]
    fn names_and_functions() {
        assert_eq!(t("theta + pi"), "\\theta + \\pi");
        assert_eq!(t("x1"), "x_{1}");
        assert_eq!(t("my_rate"), "\\mathrm{my\\_rate}");
        assert_eq!(t("dot.pos[0]"), "\\text{dot.pos}_{0}");
        assert_eq!(t("sin(u)"), "\\sin u");
        assert_eq!(t("cos(2*u)"), "\\cos\\left(2 u\\right)");
        assert_eq!(t("atan2(y, x)"), "\\operatorname{atan2}\\left(y, x\\right)");
        assert_eq!(t("sqrt(1 - x^2)"), "\\sqrt{1 - x^{2}}");
        assert_eq!(t("exp(-t)"), "e^{-t}");
        assert_eq!(
            t("[a, a^2]"),
            "\\begin{bmatrix} a \\\\ a^{2} \\end{bmatrix}"
        );
    }

    #[test]
    fn a_bad_expression_or_formula_is_refused() {
        assert_eq!(expr_tex("1 +").unwrap_err().code, "expression");
        let p = formula_svg(&Registry::builtin(), "\\frac{x", "#fff").unwrap_err();
        assert_eq!(p.code, "tex");
        assert!(!p.message.contains("`it`"), "{}", p.message);
    }

    /// A page's formula comes with its size in em, rests on the line of text
    /// around it and takes that text's colour.
    #[test]
    fn a_page_formula_knows_its_size_and_its_line() {
        let registry = Registry::builtin();
        let x = page_formula(&registry, "x", true).unwrap();
        assert!(x.svg.starts_with("<svg") && x.svg.contains("<path"));
        assert!(
            x.svg.contains("currentColor") && !x.svg.contains(PAGE_INK),
            "{}",
            x.svg
        );
        // A low letter keeps the room of a line: nothing under the baseline but the padding.
        assert!((0.3..0.8).contains(&x.width), "{x:?}");
        assert!(
            (0.9..1.1).contains(&x.height) && (0.2..0.3).contains(&x.depth),
            "{x:?}"
        );
        // A fraction in a line is in text style: lower than the same one displayed, and it hangs below the line.
        let inline = page_formula(&registry, "\\frac{a}{b}", true).unwrap();
        let shown = page_formula(&registry, "\\frac{a}{b}", false).unwrap();
        assert!(inline.height < shown.height, "{inline:?} {shown:?}");
        assert!(
            inline.depth > 0.3 && shown.width > inline.width,
            "{inline:?} {shown:?}"
        );
        // What the TeX colours itself keeps its colour.
        let red = page_formula(&registry, "a + {\\color{#fc6255} b}", true).unwrap();
        assert!(
            red.svg.contains("#fc6255") && red.svg.contains("currentColor"),
            "{}",
            red.svg
        );
        // Rows are one picture.
        let rows = page_formula(&registry, "a &= b \\\\ &= c", false).unwrap();
        assert!(rows.height > 2.0, "{rows:?}");
        let p = page_formula(&registry, "\\frac{x", true).unwrap_err();
        assert_eq!(p.code, "tex");
        assert!(!p.message.contains("`it`"), "{}", p.message);
    }

    /// Every function, and every expression in the examples, gives TeX the
    /// typesetter lays out.
    #[test]
    fn every_function_and_example_lays_out() {
        let registry = Registry::builtin();
        let mut sources: Vec<String> = expr::functions()
            .map(|f| {
                let n = match f {
                    "clamp" | "lerp" => 3,
                    "atan2" | "pow" | "mod" | "dot" | "cross" | "cmul" | "cdiv" | "cpow" => 2,
                    _ => 1,
                };
                let args = ["u", "v", "w"][..n].join(", ");
                let sum = ["1 + x", "v", "w"][..n].join(", ");
                format!("{f}({args}) + {f}({sum})^2")
            })
            .collect();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
        let mut found = 0;
        let mut walk = vec![std::path::PathBuf::from(dir)];
        while let Some(path) = walk.pop() {
            for entry in std::fs::read_dir(&path).unwrap().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk.push(p);
                } else if p.extension().is_some_and(|e| e == "json") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                    collect(&value, &mut sources);
                    found += 1;
                }
            }
        }
        assert!(found > 10, "the examples were not found");
        for src in &sources {
            let tex = expr_tex(src).unwrap_or_else(|p| panic!("{src}: {}", p.message));
            crate::typeset::check(&tex).unwrap_or_else(|e| panic!("{src} → {tex}: {e}"));
        }
        // And one drawn as a picture.
        let svg = formula_svg(&registry, &expr_tex(&sources[0]).unwrap(), "#fff").unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("<path"));
    }

    fn collect(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(map) => {
                if let (Some(serde_json::Value::String(e)), 1) = (map.get("expr"), map.len()) {
                    out.push(e.clone());
                }
                map.values().for_each(|x| collect(x, out));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|x| collect(x, out)),
            _ => {}
        }
    }
}
