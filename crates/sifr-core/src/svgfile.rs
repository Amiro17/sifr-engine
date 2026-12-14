//! SVG files as paths: the shapes of a file (paths, rectangles, circles,
//! ellipses, lines, polylines, polygons, in groups with transforms) with
//! their flat fill and stroke colours, so `svg` nodes draw them like any
//! other outline. What cannot be drawn that way (text, gradients, `<use>`,
//! clip paths, masks, filters, `<style>` sheets, embedded images) is
//! refused with the element named, never dropped silently. No DTDs, and no
//! external references are followed.

use std::str::FromStr;

use crate::display::{FillRule, LineCap, LineJoin, Paint, Path, PathCmd};

/// A colour from the file, or `currentColor` (the node's `color`, white by
/// default).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SvgPaint {
    Color(Paint),
    Current { alpha: f32 },
}

/// One drawn shape, in the file's own units (y down).
#[derive(Debug, Clone, PartialEq)]
pub struct VectorItem {
    pub path: Path,
    pub fill: Option<(SvgPaint, FillRule)>,
    /// Paint, width (file units), cap and join.
    pub stroke: Option<(SvgPaint, f64, LineCap, LineJoin)>,
}

/// A parsed SVG file: its view box and its shapes in drawing order.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorImage {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub items: Vec<VectorItem>,
}

/// An affine map `[a, b, c, d, e, f]`: x' = a x + c y + e, y' = b x + d y + f.
type Affine = [f64; 6];

const IDENTITY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn then(outer: &Affine, inner: &Affine) -> Affine {
    let [a, b, c, d, e, f] = *outer;
    let [g, h, i, j, k, l] = *inner;
    [
        a * g + c * h,
        b * g + d * h,
        a * i + c * j,
        b * i + d * j,
        a * k + c * l + e,
        b * k + d * l + f,
    ]
}

fn apply(m: &Affine, p: [f64; 2]) -> [f64; 2] {
    [
        m[0] * p[0] + m[2] * p[1] + m[4],
        m[1] * p[0] + m[3] * p[1] + m[5],
    ]
}

/// The style a shape inherits.
#[derive(Debug, Clone)]
struct Style {
    fill: Option<SvgPaint>,
    fill_opacity: f64,
    rule: FillRule,
    stroke: Option<SvgPaint>,
    stroke_opacity: f64,
    stroke_width: f64,
    cap: LineCap,
    join: LineJoin,
    opacity: f64,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            // SVG's default fill is black.
            fill: Some(SvgPaint::Color(Paint {
                rgba: [0.0, 0.0, 0.0, 1.0],
            })),
            fill_opacity: 1.0,
            rule: FillRule::Nonzero,
            stroke: None,
            stroke_opacity: 1.0,
            stroke_width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            opacity: 1.0,
        }
    }
}

/// Elements that only describe things: skipped.
const SKIPPED: &[&str] = &[
    "title",
    "desc",
    "metadata",
    "defs",
    "symbol",
    "linearGradient",
    "radialGradient",
];

/// Elements the parser cannot draw as flat paths.
const REFUSED: &[&str] = &[
    "text",
    "tspan",
    "textPath",
    "use",
    "image",
    "clipPath",
    "mask",
    "pattern",
    "filter",
    "foreignObject",
    "style",
    "switch",
    "marker",
    "script",
];

/// Parse an SVG file's text.
pub fn parse(text: &str) -> Result<VectorImage, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("not valid XML: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(format!(
            "the root element is <{}>, not <svg>",
            root.tag_name().name()
        ));
    }
    let number = |name: &str| {
        root.attribute(name)
            .and_then(|v| svgtypes::Length::from_str(v).ok())
            .map(|l| l.number)
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    let (x, y, width, height) = match root.attribute("viewBox") {
        Some(v) => {
            let n: Vec<f64> = v
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .map(|s| s.parse::<f64>())
                .collect::<Result<_, _>>()
                .map_err(|_| format!("viewBox `{v}` is not four numbers"))?;
            match n.as_slice() {
                [x, y, w, h] if *w > 0.0 && *h > 0.0 => (*x, *y, *w, *h),
                _ => {
                    return Err(format!(
                        "viewBox `{v}` is not four numbers with a positive size"
                    ));
                }
            }
        }
        None => match (number("width"), number("height")) {
            (Some(w), Some(h)) => (0.0, 0.0, w, h),
            _ => {
                return Err(
                    "the <svg> element has neither a viewBox nor a width and height".into(),
                );
            }
        },
    };
    let mut items = Vec::new();
    walk(root, &Style::default(), &IDENTITY, &mut items)?;
    Ok(VectorImage {
        x,
        y,
        width,
        height,
        items,
    })
}

/// An element's own value for a presentation attribute: from its `style`
/// attribute first, then the attribute itself.
fn property<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    if let Some(style) = node.attribute("style") {
        for declaration in style.split(';') {
            if let Some((key, value)) = declaration.split_once(':')
                && key.trim() == name
            {
                return Some(value.trim());
            }
        }
    }
    node.attribute(name).map(str::trim)
}

fn paint(value: &str, element: &str) -> Result<Option<SvgPaint>, String> {
    match svgtypes::Paint::from_str(value) {
        Ok(svgtypes::Paint::None) => Ok(None),
        Ok(svgtypes::Paint::CurrentColor) => Ok(Some(SvgPaint::Current { alpha: 1.0 })),
        Ok(svgtypes::Paint::Color(c)) => Ok(Some(SvgPaint::Color(Paint {
            rgba: [
                f32::from(c.red) / 255.0,
                f32::from(c.green) / 255.0,
                f32::from(c.blue) / 255.0,
                f32::from(c.alpha) / 255.0,
            ],
        }))),
        Ok(svgtypes::Paint::FuncIRI(..)) => Err(format!(
            "<{element}> is painted with `{value}`: gradients and patterns are not supported, only flat colours"
        )),
        _ => Err(format!(
            "<{element}> has a paint `{value}` that is not a colour"
        )),
    }
}

fn opacity(value: Option<&str>) -> f64 {
    value
        .and_then(|v| {
            v.trim_end_matches('%')
                .parse::<f64>()
                .ok()
                .map(|n| if v.ends_with('%') { n / 100.0 } else { n })
        })
        .map_or(1.0, |o| o.clamp(0.0, 1.0))
}

fn length(node: roxmltree::Node<'_, '_>, name: &str) -> f64 {
    node.attribute(name)
        .and_then(|v| svgtypes::Length::from_str(v).ok())
        .map_or(0.0, |l| l.number)
}

fn walk(
    node: roxmltree::Node<'_, '_>,
    parent: &Style,
    transform: &Affine,
    out: &mut Vec<VectorItem>,
) -> Result<(), String> {
    let name = node.tag_name().name();
    if REFUSED.contains(&name) {
        return Err(format!(
            "<{name}> is not supported: SVG files may hold paths and basic shapes with flat colours"
        ));
    }
    for attribute in ["clip-path", "mask", "filter"] {
        if property(node, attribute).is_some_and(|v| v != "none") {
            return Err(format!(
                "<{name}> has `{attribute}`, which is not supported"
            ));
        }
    }
    if property(node, "display") == Some("none") || property(node, "visibility") == Some("hidden") {
        return Ok(());
    }
    // This element's style, inherited by its children.
    let mut style = parent.clone();
    if let Some(v) = property(node, "fill") {
        style.fill = match v {
            "inherit" => parent.fill,
            _ => paint(v, name)?,
        };
    }
    if let Some(v) = property(node, "stroke") {
        style.stroke = match v {
            "inherit" => parent.stroke,
            _ => paint(v, name)?,
        };
    }
    if let Some(v) = property(node, "fill-opacity") {
        style.fill_opacity = opacity(Some(v));
    }
    if let Some(v) = property(node, "stroke-opacity") {
        style.stroke_opacity = opacity(Some(v));
    }
    if let Some(v) = property(node, "stroke-width").and_then(|v| svgtypes::Length::from_str(v).ok())
    {
        style.stroke_width = v.number.max(0.0);
    }
    match property(node, "fill-rule") {
        Some("evenodd") => style.rule = FillRule::EvenOdd,
        Some("nonzero") => style.rule = FillRule::Nonzero,
        _ => {}
    }
    match property(node, "stroke-linecap") {
        Some("round") => style.cap = LineCap::Round,
        Some("square") => style.cap = LineCap::Square,
        Some("butt") => style.cap = LineCap::Butt,
        _ => {}
    }
    match property(node, "stroke-linejoin") {
        Some("round") => style.join = LineJoin::Round,
        Some("bevel") => style.join = LineJoin::Bevel,
        Some("miter") => style.join = LineJoin::Miter,
        _ => {}
    }
    // Opacity multiplies down the tree (an approximation of a group
    // layer).
    style.opacity = parent.opacity * opacity(property(node, "opacity"));
    let transform = match node.attribute("transform") {
        Some(t) => {
            let m = svgtypes::Transform::from_str(t)
                .map_err(|_| format!("<{name}> has a transform `{t}` that cannot be read"))?;
            then(transform, &[m.a, m.b, m.c, m.d, m.e, m.f])
        }
        None => *transform,
    };

    let path = match name {
        "svg" if node.parent_element().is_some() => {
            return Err("a nested <svg> is not supported".into());
        }
        "svg" | "g" | "a" => {
            for child in node.children().filter(|c| c.is_element()) {
                walk(child, &style, &transform, out)?;
            }
            return Ok(());
        }
        n if SKIPPED.contains(&n) => return Ok(()),
        "path" => path_data(node.attribute("d").unwrap_or(""))?,
        "rect" => {
            let (x, y) = (length(node, "x"), length(node, "y"));
            let (w, h) = (length(node, "width"), length(node, "height"));
            let (mut rx, mut ry) = (length(node, "rx"), length(node, "ry"));
            if node.attribute("rx").is_none() {
                rx = ry;
            }
            if node.attribute("ry").is_none() {
                ry = rx;
            }
            rect(x, y, w, h, rx.min(w / 2.0), ry.min(h / 2.0))
        }
        "circle" => {
            let r = length(node, "r");
            ellipse(length(node, "cx"), length(node, "cy"), r, r)
        }
        "ellipse" => ellipse(
            length(node, "cx"),
            length(node, "cy"),
            length(node, "rx"),
            length(node, "ry"),
        ),
        "line" => {
            let mut p = Path::default();
            p.move_to([length(node, "x1"), length(node, "y1")]);
            p.line_to([length(node, "x2"), length(node, "y2")]);
            p
        }
        "polyline" | "polygon" => {
            let points: Vec<[f64; 2]> =
                svgtypes::PointsParser::from(node.attribute("points").unwrap_or(""))
                    .map(|(x, y)| [x, y])
                    .collect();
            let mut p = Path::polyline(&points);
            if name == "polygon" && points.len() > 2 {
                p.0.push(PathCmd::Close);
            }
            p
        }
        other => {
            return Err(format!(
                "<{other}> is not supported: SVG files may hold paths and basic shapes with flat colours"
            ));
        }
    };
    if path.0.is_empty() {
        return Ok(());
    }
    let path = Path(
        path.0
            .into_iter()
            .map(|cmd| match cmd {
                PathCmd::MoveTo(p) => PathCmd::MoveTo(apply(&transform, p)),
                PathCmd::LineTo(p) => PathCmd::LineTo(apply(&transform, p)),
                PathCmd::QuadTo(c, p) => {
                    PathCmd::QuadTo(apply(&transform, c), apply(&transform, p))
                }
                PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(
                    apply(&transform, a),
                    apply(&transform, b),
                    apply(&transform, p),
                ),
                PathCmd::Close => PathCmd::Close,
            })
            .collect(),
    );
    let fade = |p: SvgPaint, k: f64| match p {
        SvgPaint::Color(mut c) => {
            c.rgba[3] *= k as f32;
            SvgPaint::Color(c)
        }
        SvgPaint::Current { alpha } => SvgPaint::Current {
            alpha: alpha * k as f32,
        },
    };
    // Lines have nothing to fill.
    let fill = if matches!(name, "line" | "polyline") {
        None
    } else {
        style
            .fill
            .map(|p| (fade(p, style.fill_opacity * style.opacity), style.rule))
    };
    // Strokes scale with the transform (by its area's square root).
    let scale = (transform[0] * transform[3] - transform[1] * transform[2])
        .abs()
        .sqrt();
    let stroke = style.stroke.filter(|_| style.stroke_width > 0.0).map(|p| {
        (
            fade(p, style.stroke_opacity * style.opacity),
            style.stroke_width * scale,
            style.cap,
            style.join,
        )
    });
    if fill.is_some() || stroke.is_some() {
        out.push(VectorItem { path, fill, stroke });
    }
    Ok(())
}

fn path_data(d: &str) -> Result<Path, String> {
    let mut p = Path::default();
    for segment in svgtypes::SimplifyingPathParser::from(d) {
        match segment.map_err(|e| format!("path data cannot be read: {e}"))? {
            svgtypes::SimplePathSegment::MoveTo { x, y } => p.move_to([x, y]),
            svgtypes::SimplePathSegment::LineTo { x, y } => p.line_to([x, y]),
            svgtypes::SimplePathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => p.0.push(PathCmd::CubicTo([x1, y1], [x2, y2], [x, y])),
            svgtypes::SimplePathSegment::Quadratic { x1, y1, x, y } => {
                p.0.push(PathCmd::QuadTo([x1, y1], [x, y]));
            }
            svgtypes::SimplePathSegment::ClosePath => p.0.push(PathCmd::Close),
        }
    }
    Ok(p)
}

/// How far along a quarter circle's tangents its cubic's handles reach.
const KAPPA: f64 = 0.552_284_749_830_793_4;

fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64) -> Path {
    let mut p = Path::default();
    if rx <= 0.0 || ry <= 0.0 {
        return p;
    }
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    p.move_to([cx + rx, cy]);
    p.0.push(PathCmd::CubicTo(
        [cx + rx, cy + ky],
        [cx + kx, cy + ry],
        [cx, cy + ry],
    ));
    p.0.push(PathCmd::CubicTo(
        [cx - kx, cy + ry],
        [cx - rx, cy + ky],
        [cx - rx, cy],
    ));
    p.0.push(PathCmd::CubicTo(
        [cx - rx, cy - ky],
        [cx - kx, cy - ry],
        [cx, cy - ry],
    ));
    p.0.push(PathCmd::CubicTo(
        [cx + kx, cy - ry],
        [cx + rx, cy - ky],
        [cx + rx, cy],
    ));
    p.0.push(PathCmd::Close);
    p
}

fn rect(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Path {
    let mut p = Path::default();
    if w <= 0.0 || h <= 0.0 {
        return p;
    }
    if rx <= 0.0 || ry <= 0.0 {
        p.move_to([x, y]);
        p.line_to([x + w, y]);
        p.line_to([x + w, y + h]);
        p.line_to([x, y + h]);
        p.0.push(PathCmd::Close);
        return p;
    }
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    p.move_to([x + rx, y]);
    p.line_to([x + w - rx, y]);
    p.0.push(PathCmd::CubicTo(
        [x + w - rx + kx, y],
        [x + w, y + ry - ky],
        [x + w, y + ry],
    ));
    p.line_to([x + w, y + h - ry]);
    p.0.push(PathCmd::CubicTo(
        [x + w, y + h - ry + ky],
        [x + w - rx + kx, y + h],
        [x + w - rx, y + h],
    ));
    p.line_to([x + rx, y + h]);
    p.0.push(PathCmd::CubicTo(
        [x + rx - kx, y + h],
        [x, y + h - ry + ky],
        [x, y + h - ry],
    ));
    p.line_to([x, y + ry]);
    p.0.push(PathCmd::CubicTo(
        [x, y + ry - ky],
        [x + rx - kx, y],
        [x + rx, y],
    ));
    p.0.push(PathCmd::Close);
    p
}
