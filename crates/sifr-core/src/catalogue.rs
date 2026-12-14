//! The catalogue (`catalogue.json`): for every node type, the category a
//! picker files it under, a title in plain words, and a starter, a small
//! scene that shows it. The starter is both the figure a picker draws for
//! the type ([`figure_svg`]) and what adding one gives ([`crate::edit::add_node`]),
//! so what a person picks is what lands in their scene.
//!
//! - **The main node** is the starter's node with id `it`.
//! - **Helpers** are the other nodes. Those the main node names through a
//!   reference (a plot's `axes`, a member's `view`) come along when one is
//!   added and the scene has nothing that fits; the rest (a group's members,
//!   what a magnifier enlarges) are drawn in the figure only.
//! - **`figure`** holds what only the figure needs: params, props drawn
//!   differently, beats and the frame to draw (a trail needs a history).
//!
//! A test holds the catalogue to the registry: every type has exactly one
//! entry, every starter is valid and its figure draws its main node.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::display::{DisplayItem, DisplayList};
use crate::document::{Beat, Document, Node, Param, Prop};
use crate::error::Problem;
use crate::registry::Registry;
use crate::session::Session;

/// The id of a starter's main node.
pub const MAIN: &str = "it";

/// A group of types, as a picker shows them, in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    pub title: String,
}

/// One type's place in the catalogue.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(rename = "type")]
    pub ty: String,
    pub category: String,
    pub title: String,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub figure: FigureOnly,
}

/// What only the figure needs.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FigureOnly {
    #[serde(default)]
    pub params: Vec<Param>,
    /// Props drawn differently in the figure, by node id.
    #[serde(default)]
    pub props: BTreeMap<String, BTreeMap<String, Prop>>,
    #[serde(default)]
    pub beats: Vec<Beat>,
    /// The frame drawn (0 by default).
    #[serde(default)]
    pub frame: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub categories: Vec<Category>,
    #[serde(rename = "types")]
    pub entries: Vec<Entry>,
}

impl Catalogue {
    /// The entry for a type.
    pub fn entry(&self, ty: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.ty == ty)
    }
}

/// The catalogue, read once.
pub fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        serde_json::from_str(include_str!("catalogue.json")).expect("catalogue.json is valid")
    })
}

impl Entry {
    /// The starter's main node.
    pub fn main(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == MAIN)
    }

    /// The starter as a document of its own, as the figure draws it.
    pub fn figure_document(&self) -> Document {
        let mut doc = Document::new(30);
        doc.params = self.figure.params.clone();
        doc.nodes = self.nodes.clone();
        for node in &mut doc.nodes {
            if let Some(props) = self.figure.props.get(node.id.as_str()) {
                node.props.extend(props.clone());
            }
        }
        doc.beats = self.figure.beats.clone();
        doc
    }
}

/// The frame a figure is drawn in, in pixels: what is drawn is then cut
/// out of it.
const FRAME: (u32, u32) = (640, 360);

/// The picture an `image` starter names (`picture.png`): a landscape.
const PICTURE: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 160 100'>\
<rect width='160' height='100' rx='6' fill='#24476b'/>\
<circle cx='118' cy='32' r='13' fill='#ffd75e'/>\
<path d='M0 100 L50 40 L82 76 L106 54 L160 100 Z' fill='#83c167'/>\
<path d='M0 100 L38 64 L74 100 Z' fill='#4f8f45'/></svg>";

/// The drawing an `svg` starter names (`drawing.svg`): a flower, in what
/// the SVG file reader takes (shapes, groups, flat colours).
const DRAWING: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'>\
<g transform='translate(50 50)'>\
<g transform='rotate(0)'><ellipse cy='-24' rx='11' ry='22' fill='#fc6255'/></g>\
<g transform='rotate(60)'><ellipse cy='-24' rx='11' ry='22' fill='#fc6255'/></g>\
<g transform='rotate(120)'><ellipse cy='-24' rx='11' ry='22' fill='#fc6255'/></g>\
<g transform='rotate(180)'><ellipse cy='-24' rx='11' ry='22' fill='#fc6255'/></g>\
<g transform='rotate(240)'><ellipse cy='-24' rx='11' ry='22' fill='#fc6255'/></g>\
<g transform='rotate(300)'><ellipse cy='-24' rx='11' ry='22' fill='#fc6255'/></g>\
<circle r='14' fill='#ffd75e'/></g></svg>";

/// `text` as a `data:` URL, every byte but letters and digits escaped.
fn data_url(mime: &str, text: &str) -> String {
    let mut out = format!("data:{mime},");
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What a type's figure draws: its starter in a frame of [`FRAME`] pixels,
/// without the background. Also gives the session that drew it.
pub fn figure_list(registry: &Registry, ty: &str) -> Result<(DisplayList, Session), Problem> {
    let entry = catalogue().entry(ty).ok_or_else(|| {
        Problem::new("not-found", format!("no figure for `{ty}`"))
            .with_hint("`sifr types` lists the node types")
    })?;
    let mut session = Session::new(registry.clone(), entry.figure_document())?;
    // The files the starters name are handed over here: the core reads none.
    session.set_svg("drawing.svg", DRAWING)?;
    session.set_image_size("picture.png", 160.0, 100.0);
    let (w, h) = FRAME;
    let drawing = session.drawing(entry.figure.frame, w, h)?;
    // The first item is the background (the camera's, or the frame's).
    let list = DisplayList {
        width: w,
        height: h,
        items: drawing.list.items.iter().skip(1).cloned().collect(),
    };
    Ok((list, session))
}

/// A type's figure: its starter drawn as an SVG document, cut to what is
/// drawn (the background left out), for a picker's tile.
pub fn figure_svg(registry: &Registry, ty: &str) -> Result<String, Problem> {
    let (list, session) = figure_list(registry, ty)?;
    let (w, h) = FRAME;
    let [x0, y0, x1, y1] = drawn_area(&list).unwrap_or([0.0, 0.0, f64::from(w), f64::from(h)]);
    // A margin around what is drawn, and never a sliver.
    let pad = (x1 - x0).max(y1 - y0) * 0.06 + 2.0;
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (bw, bh) = (
        (x1 - x0 + 2.0 * pad).max(24.0),
        (y1 - y0 + 2.0 * pad).max(24.0),
    );
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\">\n",
        round(cx - bw / 2.0),
        round(cy - bh / 2.0),
        round(bw),
        round(bh)
    );
    crate::svg::write_body_with(&list, &mut out, &|src| {
        if src == "picture.png" {
            data_url("image/svg+xml", PICTURE)
        } else {
            session.image_href(src)
        }
    });
    out.push_str("</svg>\n");
    Ok(out)
}

/// Where the list draws, as `[x0, y0, x1, y1]` inside its frame.
pub(crate) fn drawn_area(list: &DisplayList) -> Option<[f64; 4]> {
    let bounds = crate::hit::bounds(list, &[]);
    let mut area: Option<[f64; 4]> = None;
    for b in bounds {
        let r = b.rect;
        let [x0, y0, x1, y1] = [r.x, r.y, r.x + r.w, r.y + r.h];
        area = Some(match area {
            None => [x0, y0, x1, y1],
            Some([a, b, c, d]) => [a.min(x0), b.min(y0), c.max(x1), d.max(y1)],
        });
    }
    // Images count by their quad, which `bounds` already takes.
    let [x0, y0, x1, y1] = area?;
    let (w, h) = (f64::from(list.width), f64::from(list.height));
    let clamped = [x0.max(0.0), y0.max(0.0), x1.min(w), y1.min(h)];
    (clamped[2] > clamped[0] && clamped[3] > clamped[1]).then_some(clamped)
}

fn round(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Whether the figure's list draws anything for `node`.
pub fn draws(list: &DisplayList, node: &str) -> bool {
    list.items.iter().any(|item| match item {
        DisplayItem::Fill { node: n, .. }
        | DisplayItem::Stroke { node: n, .. }
        | DisplayItem::Image { node: n, .. } => n == node,
        _ => false,
    })
}
