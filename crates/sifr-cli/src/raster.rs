//! SVG to PNG with resvg, and storyboard composition.

use std::fmt::Write;
use std::sync::OnceLock;

use resvg::{tiny_skia, usvg};
use sifr_core::{Problem, Session};

/// Font database, loaded once per process (system fonts).
fn options() -> &'static usvg::Options<'static> {
    static OPTIONS: OnceLock<usvg::Options<'static>> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        let mut opt = usvg::Options::default();
        opt.fontdb_mut().load_system_fonts();
        opt
    })
}

/// Rasterise an SVG document to PNG bytes at `width` x `height`.
pub fn png(svg: &str, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let tree = usvg::Tree::from_str(svg, options()).map_err(|e| e.to_string())?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("invalid image size")?;
    let size = tree.size();
    let transform = tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| e.to_string())
}

const GAP: u32 = 12;
const LABEL: u32 = 26;

/// One SVG with a labelled tile per frame. Each tile is rendered with its
/// shorter side 720 (1280x720 for 16:9) and scaled down, so line widths
/// match full frames.
/// Returns the SVG and its pixel size.
pub fn storyboard(
    session: &Session,
    frames: &[u32],
    tile_w: u32,
    tile_h: u32,
    cols: u32,
) -> Result<(String, u32, u32), Problem> {
    let cols = cols.min(frames.len().max(1) as u32);
    let rows = (frames.len() as u32).div_ceil(cols).max(1);
    let width = cols * tile_w + (cols + 1) * GAP;
    let height = rows * (tile_h + LABEL) + (rows + 1) * GAP;
    // Render each frame at a reference size (its shorter side 720) so it
    // looks like the full-size frame, just smaller.
    let (ref_w, ref_h) = if tile_w >= tile_h {
        (
            ((720.0 * f64::from(tile_w) / f64::from(tile_h.max(1))).round() as u32).max(1),
            720,
        )
    } else {
        (
            720,
            ((720.0 * f64::from(tile_h) / f64::from(tile_w.max(1))).round() as u32).max(1),
        )
    };
    let fps = f64::from(session.document().fps);
    let info = session.info()?;

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n<rect width=\"{width}\" height=\"{height}\" fill=\"#0b0c0e\"/>\n"
    );
    for (i, &frame) in frames.iter().enumerate() {
        let (col, row) = (i as u32 % cols, i as u32 / cols);
        let x = GAP + col * (tile_w + GAP);
        let y = GAP + row * (tile_h + LABEL + GAP);
        let list = session.display_list(frame, ref_w, ref_h)?;
        let _ = writeln!(
            svg,
            "<svg x=\"{x}\" y=\"{y}\" width=\"{tile_w}\" height=\"{tile_h}\" viewBox=\"0 0 {ref_w} {ref_h}\">"
        );
        // Images embedded, so resvg draws them.
        sifr_core::svg::write_body_with(&list, &mut svg, &|src| session.image_href(src));
        svg.push_str("</svg>\n");
        let beat = info
            .beats
            .iter()
            .find(|b| (b.start..b.end).contains(&frame))
            .map(|b| format!(" · {}", b.id))
            .unwrap_or_default();
        let label = format!("frame {frame}{beat} · {:.2}s", f64::from(frame) / fps);
        let _ = writeln!(
            svg,
            "<text x=\"{}\" y=\"{}\" font-size=\"15\" font-family=\"Segoe UI, Helvetica, Arial, sans-serif\" fill=\"#c9ced8\">{}</text>",
            x + 2,
            y + tile_h + 18,
            sifr_core::svg::escape(&label)
        );
    }
    svg.push_str("</svg>\n");
    Ok((svg, width, height))
}
