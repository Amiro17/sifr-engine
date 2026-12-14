//! The display list: the stable boundary between evaluation and renderers.
//!
//! A display list is a flat sequence of drawing commands in **frame pixels**:
//! origin at the top-left, y pointing down, already projected through the
//! camera. Renderers interpret it and know nothing about node types, so the
//! Canvas2D preview, SVG export and PNG export always agree. Build one with
//! [`crate::draw::build`].
//!
//! Everything is a path, text included: formulas and labels arrive as glyph
//! outlines from the bundled math font, so no renderer needs fonts. Fills
//! use the **nonzero** winding rule (glyph counters depend on it).

use serde::{Deserialize, Serialize};

use crate::document::Id;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DisplayList {
    pub width: u32,
    pub height: u32,
    pub items: Vec<DisplayItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum DisplayItem {
    Fill {
        node: Id,
        path: Path,
        paint: Paint,
        /// Which regions are inside (default nonzero).
        #[serde(default, skip_serializing_if = "FillRule::is_nonzero")]
        rule: FillRule,
    },
    Stroke {
        node: Id,
        path: Path,
        paint: Paint,
        /// Line width in pixels.
        width: f64,
        /// How open ends are drawn (default round).
        #[serde(default, skip_serializing_if = "LineCap::is_round")]
        cap: LineCap,
        /// How corners are drawn (default round).
        #[serde(default, skip_serializing_if = "LineJoin::is_round")]
        join: LineJoin,
    },
    /// A bitmap from a file (by its `src`), drawn so its corners land on
    /// the quad `path`: MoveTo top-left, LineTo top-right, bottom-right,
    /// bottom-left, Close. `size` is its own size in pixels; renderers map
    /// the bitmap's pixel rectangle by the affine map that takes its
    /// top-left, top-right and bottom-left corners to the quad's.
    Image {
        node: Id,
        src: String,
        path: Path,
        size: [f64; 2],
        opacity: f64,
    },
    /// Start a group drawn with shared opacity and transform (e.g. a node
    /// fading in). Always balanced by a `PopLayer`.
    PushLayer {
        node: Id,
        opacity: f64,
        transform: Transform,
    },
    PopLayer,
}

/// Which regions of a path a fill covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FillRule {
    /// Inside where the path winds around a point a nonzero number of
    /// times (the default).
    #[default]
    Nonzero,
    /// Inside where a ray from the point crosses the path an odd number of
    /// times (SVG files that ask for it).
    EvenOdd,
}

impl FillRule {
    pub fn is_nonzero(&self) -> bool {
        *self == FillRule::Nonzero
    }
}

/// The end of an open stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineCap {
    #[default]
    Round,
    /// Flat, ending exactly at the end point.
    Butt,
    /// Flat, extending half the width past the end point.
    Square,
}

impl LineCap {
    pub fn is_round(&self) -> bool {
        *self == LineCap::Round
    }
}

/// The corner between two segments of a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineJoin {
    #[default]
    Round,
    /// Sharp (mitred, falling back to bevel past a 4:1 miter ratio).
    Miter,
    Bevel,
}

impl LineJoin {
    pub fn is_round(&self) -> bool {
        *self == LineJoin::Round
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Path(pub Vec<PathCmd>);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", content = "p", rename_all = "camelCase")]
pub enum PathCmd {
    MoveTo([f64; 2]),
    LineTo([f64; 2]),
    QuadTo([f64; 2], [f64; 2]),
    CubicTo([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

impl Path {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn move_to(&mut self, p: [f64; 2]) {
        self.0.push(PathCmd::MoveTo(p));
    }

    pub fn line_to(&mut self, p: [f64; 2]) {
        self.0.push(PathCmd::LineTo(p));
    }

    pub fn close(&mut self) {
        self.0.push(PathCmd::Close);
    }

    /// A single open polyline.
    pub fn polyline(points: &[[f64; 2]]) -> Path {
        let mut path = Path::default();
        for (i, p) in points.iter().enumerate() {
            if i == 0 {
                path.move_to(*p);
            } else {
                path.line_to(*p);
            }
        }
        path
    }

    pub fn rect(x: f64, y: f64, w: f64, h: f64) -> Path {
        let mut path = Path::polyline(&[[x, y], [x + w, y], [x + w, y + h], [x, y + h]]);
        path.close();
        path
    }

    /// A circle made of four cubic Béziers.
    pub fn circle(c: [f64; 2], r: f64) -> Path {
        const K: f64 = 0.552_284_749_830_793_4; // 4/3 * (sqrt(2) - 1)
        let k = K * r;
        let [x, y] = c;
        Path(vec![
            PathCmd::MoveTo([x + r, y]),
            PathCmd::CubicTo([x + r, y + k], [x + k, y + r], [x, y + r]),
            PathCmd::CubicTo([x - k, y + r], [x - r, y + k], [x - r, y]),
            PathCmd::CubicTo([x - r, y - k], [x - k, y - r], [x, y - r]),
            PathCmd::CubicTo([x + k, y - r], [x + r, y - k], [x + r, y]),
            PathCmd::Close,
        ])
    }
}

/// A solid colour, straight (not premultiplied) RGBA in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub rgba: [f32; 4],
}

impl Paint {
    pub const WHITE: Paint = Paint {
        rgba: [1.0, 1.0, 1.0, 1.0],
    };

    /// Parse `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` or a basic colour name.
    pub fn parse(s: &str) -> Option<Paint> {
        let s = s.trim();
        let named = match s.to_ascii_lowercase().as_str() {
            "white" => Some("#ffffff"),
            "black" => Some("#000000"),
            "red" => Some("#fc6255"),
            "green" => Some("#83c167"),
            "blue" => Some("#58c4dd"),
            "yellow" => Some("#ffd75e"),
            "orange" => Some("#ff8c42"),
            "purple" => Some("#9a72ac"),
            "pink" => Some("#d147bd"),
            "teal" => Some("#5cd0b3"),
            "gray" | "grey" => Some("#888888"),
            "transparent" => Some("#00000000"),
            _ => None,
        };
        let hex = named.unwrap_or(s).strip_prefix('#')?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let nibble = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok().map(|v| v * 17);
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        let channels: Vec<u8> = match hex.len() {
            3 | 4 => (0..hex.len()).map(nibble).collect::<Option<_>>()?,
            6 | 8 => (0..hex.len()).step_by(2).map(byte).collect::<Option<_>>()?,
            _ => return None,
        };
        let c = |i: usize| f32::from(channels.get(i).copied().unwrap_or(255)) / 255.0;
        Some(Paint {
            rgba: [c(0), c(1), c(2), c(3)],
        })
    }

    /// The same colour with its alpha multiplied by `k`.
    pub fn fade(self, k: f64) -> Paint {
        let [r, g, b, a] = self.rgba;
        Paint {
            rgba: [r, g, b, a * k.clamp(0.0, 1.0) as f32],
        }
    }

    /// `#rrggbb` (alpha dropped) for formats that take it separately.
    pub fn hex_rgb(&self) -> String {
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let [r, g, b, _] = self.rgba;
        format!("#{:02x}{:02x}{:02x}", to(r), to(g), to(b))
    }

    pub fn alpha(&self) -> f32 {
        self.rgba[3]
    }
}

/// A 2D affine transform `[a, b, c, d, e, f]`, in the same order as
/// Canvas2D's `setTransform(a, b, c, d, e, f)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Transform(pub [f64; 6]);

impl Transform {
    pub const IDENTITY: Transform = Transform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn is_identity(&self) -> bool {
        *self == Transform::IDENTITY
    }
}

impl Default for Transform {
    fn default() -> Self {
        Transform::IDENTITY
    }
}

/// The affine map `[a, b, c, d, e, f]` (x' = a x + c y + e,
/// y' = b x + d y + f) taking a bitmap of `size` pixels onto the quad
/// `path` of an [`DisplayItem::Image`]: its top-left, top-right and
/// bottom-left corners onto the quad's first, second and fourth points.
pub fn image_transform(path: &Path, size: [f64; 2]) -> Option<[f64; 6]> {
    let corners: Vec<[f64; 2]> = path
        .0
        .iter()
        .filter_map(|c| match c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(*p),
            _ => None,
        })
        .collect();
    let [p0, p1, _, p3] = corners.get(..4)? else {
        return None;
    };
    let [w, h] = size;
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    Some([
        (p1[0] - p0[0]) / w,
        (p1[1] - p0[1]) / w,
        (p3[0] - p0[0]) / h,
        (p3[1] - p0[1]) / h,
        p0[0],
        p0[1],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse() {
        assert_eq!(Paint::parse("#fff"), Some(Paint::WHITE));
        assert_eq!(Paint::parse("#ffffff"), Some(Paint::WHITE));
        assert_eq!(Paint::parse("white"), Some(Paint::WHITE));
        assert_eq!(Paint::parse("#ff000080").unwrap().rgba[3], 128.0 / 255.0);
        assert_eq!(Paint::parse("#58c4dd").unwrap().hex_rgb(), "#58c4dd");
        for bad in [
            "",
            "#",
            "#12",
            "#12345",
            "fff",
            "#ggg",
            "chartreuse",
            "#ffé",
        ] {
            assert_eq!(Paint::parse(bad), None, "{bad}");
        }
    }
}
