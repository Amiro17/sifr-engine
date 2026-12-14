//! Files a scene draws (images, SVG files), as the host gives them to the
//! core: the core does no I/O. Hosts read each `src` a document needs
//! (relative to the scene file) and hand over what drawing needs: a
//! bitmap's size, an SVG file's text (parsed here into paths).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;

use crate::svgfile::VectorImage;

/// What kind of file a node draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetKind {
    /// A bitmap (PNG or JPEG): the host gives its size in pixels, and the
    /// renderers its pixels.
    Image,
    /// An SVG file: the host gives its text, parsed into paths.
    Vector,
    /// A font file (TrueType or OpenType): the host gives its bytes, and
    /// text is set in it.
    Font,
}

impl AssetKind {
    /// The extensions a file of this kind may have, in lower case (what
    /// `sifr types` lists as a prop's `files`).
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            AssetKind::Image => &["png", "jpg", "jpeg"],
            AssetKind::Vector => &["svg"],
            AssetKind::Font => &["ttf", "otf", "ttc"],
        }
    }
}

/// The files a host has handed over, by `src`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Assets {
    /// Bitmap sizes in pixels.
    pub sizes: BTreeMap<String, [f64; 2]>,
    /// Parsed SVG files.
    pub vectors: BTreeMap<String, Arc<VectorImage>>,
    /// Bitmap files' bytes, where the host handed them over (so SVG output
    /// can embed them).
    pub bytes: BTreeMap<String, Arc<Vec<u8>>>,
    /// Font files: the face each was registered as (see
    /// [`crate::font::register_face`]).
    pub fonts: BTreeMap<String, u32>,
    /// Why a file could not be used (not found, or an SVG the parser
    /// refuses).
    pub problems: BTreeMap<String, String>,
}

/// A file a document needs, and whether the host has handed it over.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AssetInfo {
    pub src: String,
    pub kind: AssetKind,
    /// The nodes that draw it.
    pub nodes: Vec<String>,
    /// `ready`, `missing` (not handed over yet) or `failed`.
    pub status: String,
    /// For `failed`: why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// For a ready bitmap or SVG file: its size (pixels, or the SVG's own
    /// units).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
}

/// The size in pixels of a PNG or JPEG file, from its header.
pub fn image_size(bytes: &[u8]) -> Option<[f64; 2]> {
    // PNG: the IHDR chunk follows the 8-byte signature.
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return (w > 0 && h > 0).then(|| [f64::from(w), f64::from(h)]);
    }
    // JPEG: walk the segments to a start-of-frame marker.
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                return None;
            }
            let marker = bytes[i + 1];
            let len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
            let sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
            if sof {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]);
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]);
                return (w > 0 && h > 0).then(|| [f64::from(w), f64::from(h)]);
            }
            i += 2 + len;
        }
    }
    None
}

/// The media type of a PNG or JPEG file, from its first bytes.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// `bytes` as a `data:` URL (for SVG output).
pub fn data_url(bytes: &[u8]) -> Option<String> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = format!("data:{};base64,", image_type(bytes)?);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    Some(out)
}
