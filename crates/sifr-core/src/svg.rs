//! SVG output for a display list. Pure string building with no dependencies,
//! so it works in WebAssembly too; the CLI rasterises it to PNG.

use std::fmt::Write;

use crate::display::{DisplayItem, DisplayList, LineCap, LineJoin, Paint, Path, PathCmd};

/// A complete SVG document for the display list. Images link to their
/// `src` as given; see [`to_svg_with`] to embed them.
pub fn to_svg(list: &DisplayList) -> String {
    to_svg_with(list, &|src| src.to_owned())
}

/// A complete SVG document for the display list, linking each image to
/// `href(src)` (a `data:` URL embeds it).
pub fn to_svg_with(list: &DisplayList, href: &dyn Fn(&str) -> String) -> String {
    let (w, h) = (list.width, list.height);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n"
    );
    write_body_with(list, &mut out, href);
    out.push_str("</svg>\n");
    out
}

/// The display list's elements without the outer `<svg>`, for embedding.
pub fn write_body(list: &DisplayList, out: &mut String) {
    write_body_with(list, out, &|src| src.to_owned());
}

/// [`write_body`], linking each image to `href(src)`.
pub fn write_body_with(list: &DisplayList, out: &mut String, href: &dyn Fn(&str) -> String) {
    for item in &list.items {
        match item {
            DisplayItem::Image {
                src,
                path,
                size,
                opacity,
                ..
            } => {
                let Some([a, b, c, d, e, f]) = crate::display::image_transform(path, *size) else {
                    continue;
                };
                let href = href(src)
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;");
                let alpha = if *opacity < 1.0 {
                    format!(" opacity=\"{}\"", num(*opacity))
                } else {
                    String::new()
                };
                let _ = writeln!(
                    out,
                    "<image width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" transform=\"matrix({} {} {} {} {} {})\"{alpha} href=\"{href}\"/>",
                    num(size[0]),
                    num(size[1]),
                    num(a),
                    num(b),
                    num(c),
                    num(d),
                    num(e),
                    num(f)
                );
            }
            DisplayItem::Fill {
                path, paint, rule, ..
            } => {
                let rule = if *rule == crate::display::FillRule::EvenOdd {
                    " fill-rule=\"evenodd\""
                } else {
                    ""
                };
                let _ = writeln!(
                    out,
                    "<path d=\"{}\" {}{rule}/>",
                    path_data(path),
                    fill(paint)
                );
            }
            DisplayItem::Stroke {
                path,
                paint,
                width,
                cap,
                join,
                ..
            } => {
                let cap = match cap {
                    LineCap::Round => "round",
                    LineCap::Butt => "butt",
                    LineCap::Square => "square",
                };
                let join = match join {
                    LineJoin::Round => "round",
                    LineJoin::Miter => "miter",
                    LineJoin::Bevel => "bevel",
                };
                let _ = writeln!(
                    out,
                    "<path d=\"{}\" fill=\"none\" stroke=\"{}\"{} stroke-width=\"{}\" stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"/>",
                    path_data(path),
                    paint.hex_rgb(),
                    opacity_attr("stroke-opacity", paint.alpha()),
                    num(*width)
                );
            }
            DisplayItem::PushLayer {
                opacity, transform, ..
            } => {
                out.push_str("<g");
                if *opacity < 1.0 {
                    let _ = write!(out, " opacity=\"{}\"", num(*opacity));
                }
                if !transform.is_identity() {
                    let [a, b, c, d, e, f] = transform.0.map(num);
                    let _ = write!(out, " transform=\"matrix({a} {b} {c} {d} {e} {f})\"");
                }
                out.push_str(">\n");
            }
            DisplayItem::PopLayer => out.push_str("</g>\n"),
        }
    }
}

fn fill(paint: &Paint) -> String {
    format!(
        "fill=\"{}\"{}",
        paint.hex_rgb(),
        opacity_attr("fill-opacity", paint.alpha())
    )
}

fn opacity_attr(name: &str, alpha: f32) -> String {
    if alpha >= 1.0 {
        String::new()
    } else {
        format!(" {name}=\"{}\"", num(f64::from(alpha)))
    }
}

fn path_data(path: &Path) -> String {
    let mut d = String::new();
    let pt = |p: &[f64; 2]| format!("{} {}", num(p[0]), num(p[1]));
    for cmd in &path.0 {
        let _ = match cmd {
            PathCmd::MoveTo(p) => write!(d, "M{}", pt(p)),
            PathCmd::LineTo(p) => write!(d, "L{}", pt(p)),
            PathCmd::QuadTo(c, p) => write!(d, "Q{} {}", pt(c), pt(p)),
            PathCmd::CubicTo(c1, c2, p) => write!(d, "C{} {} {}", pt(c1), pt(c2), pt(p)),
            PathCmd::Close => write!(d, "Z"),
        };
    }
    d
}

/// A number with at most 3 decimals and no trailing zeros.
fn num(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Escape text for SVG content and attribute values.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_compact() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.25), "1.25");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(2.0 / 3.0), "0.667");
    }
}
