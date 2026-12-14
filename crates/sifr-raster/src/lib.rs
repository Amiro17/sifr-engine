//! Rasterise a Sifr display list into pixels with tiny-skia.
//!
//! A dumb interpreter of the display list, like the Canvas2D renderer: it
//! knows nothing about node types. Fills use the nonzero rule, strokes have
//! round caps and joins, and layers are composited as groups (drawn
//! offscreen, then blended once with their opacity), as in SVG and Canvas2D.
//! Used for PNG stills and video export.
//!
//! A [`Canvas`] is drawn on again and again (a video's pictures): it keeps
//! its pixels, its layers and its Y'CbCr between pictures and works only
//! where something is or was drawn, so a picture costs what it shows, not
//! the size of the frame. A background that fills the frame is painted
//! once, not for every picture. What it draws is the same, byte for byte,
//! as a canvas made for that one picture ([`render_with`]).

use sifr_core::display::{
    DisplayItem, DisplayList, FillRule as SifrRule, LineCap as SifrCap, LineJoin as SifrJoin,
    Paint as SifrPaint, Path as SifrPath, PathCmd, Transform as SifrTransform,
};
use tiny_skia::{
    Color, FillRule, FilterQuality, LineCap, LineJoin, Paint, Path, PathBuilder, Pattern, Pixmap,
    Rect, SpreadMode, Stroke, Transform,
};

/// Decoded bitmaps by `src`, for [`render_with`].
pub type Images = std::collections::HashMap<String, Pixmap>;

/// Decode a PNG or JPEG file.
pub fn decode(bytes: &[u8]) -> Result<Pixmap, RasterError> {
    if bytes.starts_with(b"\x89PNG") {
        return Pixmap::decode_png(bytes).map_err(|e| RasterError(format!("PNG: {e}")));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        use zune_jpeg::zune_core::colorspace::ColorSpace;
        use zune_jpeg::zune_core::options::DecoderOptions;
        let bad = |what: &str| RasterError(format!("JPEG: {what}"));
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder =
            zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(bytes), options);
        decoder.decode_headers().map_err(|e| bad(&e.to_string()))?;
        let data = decoder.decode().map_err(|e| bad(&e.to_string()))?;
        if decoder.output_colorspace() != Some(ColorSpace::RGBA) {
            return Err(bad("cannot decode to RGBA"));
        }
        let info = decoder.info().ok_or_else(|| bad("no size"))?;
        // Opaque, so its colours need no premultiplying.
        let size = tiny_skia::IntSize::from_wh(u32::from(info.width), u32::from(info.height))
            .ok_or_else(|| bad("empty"))?;
        return Pixmap::from_vec(data, size).ok_or_else(|| bad("wrong size"));
    }
    Err(RasterError("not a PNG or JPEG file".into()))
}

pub use tiny_skia;

pub mod video;

#[cfg(test)]
mod layer_tests;

/// What sits behind the drawing. Video needs `Opaque` (frames have no
/// alpha); PNG keeps transparency when the scene's background has any.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Backdrop {
    /// Transparent: pixels keep the display list's own alpha.
    Transparent,
    /// Composite over this opaque colour (e.g. black for video).
    Opaque([u8; 3]),
}

/// Why a frame could not be rasterised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterError(pub String);

impl std::fmt::Display for RasterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RasterError {}

fn paint(p: &SifrPaint) -> Paint<'static> {
    let [r, g, b, a] = p.rgba.map(|v| v.clamp(0.0, 1.0));
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba(r, g, b, a).unwrap_or(Color::BLACK));
    paint.anti_alias = true;
    paint
}

fn path(cmds: &[PathCmd]) -> Option<Path> {
    let mut b = PathBuilder::new();
    let f = |v: f64| v as f32;
    for cmd in cmds {
        match *cmd {
            PathCmd::MoveTo([x, y]) => b.move_to(f(x), f(y)),
            PathCmd::LineTo([x, y]) => b.line_to(f(x), f(y)),
            PathCmd::QuadTo([x1, y1], [x, y]) => b.quad_to(f(x1), f(y1), f(x), f(y)),
            PathCmd::CubicTo([x1, y1], [x2, y2], [x, y]) => {
                b.cubic_to(f(x1), f(y1), f(x2), f(y2), f(x), f(y))
            }
            PathCmd::Close => b.close(),
        }
    }
    b.finish()
}

fn transform(t: &SifrTransform) -> Transform {
    let [a, b, c, d, e, f] = t.0.map(|v| v as f32);
    Transform::from_row(a, b, c, d, e, f)
}

// ------------------------------------------------------------- where
//
// Where an item can leave pixels, worked out from its path: generously,
// never too small. The canvas clears, composites and converts only there,
// so a rectangle that missed pixels would leave them behind.

/// The side of a cell of the grid a canvas keeps of where it drew, in
/// pixels. Even, so the 2x2 blocks of 4:2:0 chroma never straddle cells.
const CELL: usize = 64;

/// A rectangle of pixels, `x0 <= x < x1` and `y0 <= y < y1`, inside the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Area {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Area {
    fn union(self, other: Area) -> Area {
        Area {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/// An affine map `[a, b, c, d, e, f]` in f64 (x' = a x + c y + e,
/// y' = b x + d y + f): the layer transforms, as the rasteriser applies
/// them in f32.
type Map = [f64; 6];

const SAME: Map = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Coordinates past this (a NaN too) are not trusted to land where the
/// arithmetic here says: such an item counts as the whole frame.
const FAR: f64 = 1e6;

/// `outer` after `inner`.
fn then(outer: &Map, inner: &Map) -> Map {
    let (o, i) = (outer, inner);
    [
        o[0] * i[0] + o[2] * i[1],
        o[1] * i[0] + o[3] * i[1],
        o[0] * i[2] + o[2] * i[3],
        o[1] * i[2] + o[3] * i[3],
        o[0] * i[4] + o[2] * i[5] + o[4],
        o[1] * i[4] + o[3] * i[5] + o[5],
    ]
}

/// The pixels a path can touch once mapped by `map`, drawn with `reach`
/// more around it in its own units (half a stroke's width, and what its
/// joins and caps add). `None` when that is nothing inside the frame. A
/// path that is not finite counts as the whole frame.
fn area(cmds: &[PathCmd], map: &Map, reach: f64, width: usize, height: usize) -> Option<Area> {
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut finite = true;
    let mut add = |[x, y]: [f64; 2]| {
        // Far out, f32 no longer tells pixels apart: no promises there.
        finite &= x.abs() < FAR && y.abs() < FAR;
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    };
    // Curves lie inside the hull of their control points.
    for cmd in cmds {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => add(p),
            PathCmd::QuadTo(c, p) => {
                add(c);
                add(p);
            }
            PathCmd::CubicTo(c1, c2, p) => {
                add(c1);
                add(c2);
                add(p);
            }
            PathCmd::Close => {}
        }
    }
    let whole = Area {
        x0: 0,
        y0: 0,
        x1: width,
        y1: height,
    };
    if !finite || !reach.is_finite() || map.iter().any(|v| !v.is_finite()) {
        return Some(whole);
    }
    if x0 > x1 {
        return None; // no points
    }
    // The box's corners, mapped.
    let (mut dx0, mut dy0, mut dx1, mut dy1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let (px, py) = (
            map[0] * x + map[2] * y + map[4],
            map[1] * x + map[3] * y + map[5],
        );
        dx0 = dx0.min(px);
        dy0 = dy0.min(py);
        dx1 = dx1.max(px);
        dy1 = dy1.max(py);
    }
    // No direction is stretched by more than this.
    let stretch = (map[0] * map[0] + map[1] * map[1] + map[2] * map[2] + map[3] * map[3]).sqrt();
    // Two pixels more: anti-aliasing reaches one, and the rasteriser works
    // in f32.
    let pad = reach * stretch + 2.0;
    if ![dx0, dy0, dx1, dy1, pad].iter().all(|v| v.abs() < FAR) {
        return Some(whole);
    }
    let lo = |v: f64, most: usize| (v - pad).floor().clamp(0.0, most as f64) as usize;
    let hi = |v: f64, most: usize| (v + pad).ceil().clamp(0.0, most as f64) as usize;
    let found = Area {
        x0: lo(dx0, width),
        y0: lo(dy0, height),
        x1: hi(dx1, width),
        y1: hi(dy1, height),
    };
    (found.x0 < found.x1 && found.y0 < found.y1).then_some(found)
}

/// How far a stroke reaches from its path, in its own units: half its
/// width, and what a mitre (up to the limit of 4) or a square cap adds.
fn stroke_reach(width: f64, join: SifrJoin) -> f64 {
    let half = width.abs() / 2.0;
    match join {
        SifrJoin::Miter => half * 4.0,
        SifrJoin::Round | SifrJoin::Bevel => half * 1.5,
    }
}

/// Whether a path is a rectangle with its sides along the axes that covers
/// a `width` x `height` frame.
fn covers(cmds: &[PathCmd], width: usize, height: usize) -> bool {
    let [
        PathCmd::MoveTo(a),
        PathCmd::LineTo(b),
        PathCmd::LineTo(c),
        PathCmd::LineTo(d),
        PathCmd::Close,
    ] = cmds
    else {
        return false;
    };
    // Each side runs along one axis, either way round.
    let along = (a[1] == b[1] && b[0] == c[0] && c[1] == d[1] && d[0] == a[0])
        || (a[0] == b[0] && b[1] == c[1] && c[0] == d[0] && d[1] == a[1]);
    let (x0, x1) = (a[0].min(c[0]), a[0].max(c[0]));
    let (y0, y1) = (a[1].min(c[1]), a[1].max(c[1]));
    along && x0 <= 0.0 && y0 <= 0.0 && x1 >= width as f64 && y1 >= height as f64 && x1 < FAR
}

/// The fill a drawing begins with, when it paints the whole frame one
/// opaque colour: a scene's background.
fn wash(list: &DisplayList) -> Option<(&SifrPath, SifrPaint, SifrRule)> {
    let DisplayItem::Fill {
        path, paint, rule, ..
    } = list.items.first()?
    else {
        return None;
    };
    (paint.rgba[3] >= 1.0 && covers(&path.0, list.width as usize, list.height as usize))
        .then_some((path, *paint, *rule))
}

fn rule(rule: SifrRule) -> FillRule {
    match rule {
        SifrRule::Nonzero => FillRule::Winding,
        SifrRule::EvenOdd => FillRule::EvenOdd,
    }
}

/// The cells of a frame, each on or off.
#[derive(Debug, Clone)]
struct Cells {
    cols: usize,
    rows: usize,
    on: Vec<bool>,
}

impl Cells {
    fn new(width: usize, height: usize, on: bool) -> Cells {
        let (cols, rows) = (width.div_ceil(CELL), height.div_ceil(CELL));
        Cells {
            cols,
            rows,
            on: vec![on; cols * rows],
        }
    }

    fn fill(&mut self, on: bool) {
        self.on.fill(on);
    }

    /// Turn on every cell `area` touches.
    fn mark(&mut self, area: Area) {
        let (c0, c1) = (area.x0 / CELL, area.x1.div_ceil(CELL).min(self.cols));
        let (r0, r1) = (area.y0 / CELL, area.y1.div_ceil(CELL).min(self.rows));
        for r in r0..r1 {
            self.on[r * self.cols + c0..r * self.cols + c1].fill(true);
        }
    }

    /// Turn on every cell that is on in `other`.
    fn add(&mut self, other: &Cells) {
        for (mine, theirs) in self.on.iter_mut().zip(&other.on) {
            *mine |= *theirs;
        }
    }

    /// The cells that are on, as areas of a `width` x `height` frame: each
    /// a run of cells side by side.
    fn areas(&self, width: usize, height: usize) -> Vec<Area> {
        let mut out = Vec::new();
        for r in 0..self.rows {
            let row = &self.on[r * self.cols..(r + 1) * self.cols];
            let mut c = 0;
            while c < self.cols {
                if !row[c] {
                    c += 1;
                    continue;
                }
                let first = c;
                while c < self.cols && row[c] {
                    c += 1;
                }
                out.push(Area {
                    x0: first * CELL,
                    y0: r * CELL,
                    x1: (c * CELL).min(width),
                    y1: ((r + 1) * CELL).min(height),
                });
            }
        }
        out
    }
}

/// Set the pixels of `area` to `pixel`.
fn flood(data: &mut [u8], width: usize, area: Area, pixel: [u8; 4]) {
    for y in area.y0..area.y1 {
        let row = &mut data[(y * width + area.x0) * 4..(y * width + area.x1) * 4];
        if pixel == [0; 4] {
            row.fill(0);
        } else {
            for px in row.as_chunks_mut::<4>().0 {
                *px = pixel;
            }
        }
    }
}

// ------------------------------------------------------------- canvas

/// A layer being drawn: a group with its own opacity and transform.
struct Layer {
    pixmap: Pixmap,
    opacity: f32,
    transform: Transform,
    /// The same transform, for working out where its items land.
    map: Map,
    /// Where it has been drawn on so far.
    drawn: Option<Area>,
}

/// A frame drawn on again and again: display lists of one size over one
/// backdrop, as a video's pictures are.
///
/// It keeps its pixels between pictures and remembers where the last one
/// drew, so the next clears only that; a background that fills the frame
/// is painted when it changes, not for every picture; a layer is
/// composited and wiped only where it was drawn on; and its Y'CbCr
/// ([`Canvas::yuv420`]) is converted again only where the pixels may have
/// changed. Every picture is, byte for byte, what a new canvas would draw.
pub struct Canvas {
    width: usize,
    height: usize,
    /// The backdrop as a premultiplied pixel.
    ground: [u8; 4],
    /// What `base` shows wherever `drawn` is off: the backdrop, or what
    /// `wash` left of it.
    under: [u8; 4],
    /// The fill over the whole frame the picture on `base` began with, when
    /// it left every pixel the same (`under`): the rasteriser's own answer,
    /// so the next picture that begins with it need not ask again.
    wash: Option<(SifrPath, SifrPaint, SifrRule)>,
    base: Pixmap,
    /// Layers not in use, each fully transparent.
    spare: Vec<Pixmap>,
    /// Where the picture on `base` was drawn on.
    drawn: Cells,
    /// Where `yuv` no longer matches `base`.
    stale: Cells,
    /// `base` as planar Y'CbCr 4:2:0, once asked for.
    yuv: Vec<u8>,
    /// A draw failed part-way: everything is cleared before the next.
    broken: bool,
    /// How many pixels of layers were blended onto what is under them, so
    /// a test can hold a small layer to costing little.
    #[cfg(test)]
    blended: usize,
}

impl Canvas {
    /// A canvas of `width` x `height` pixels showing the backdrop.
    pub fn new(width: u32, height: u32, backdrop: Backdrop) -> Result<Canvas, RasterError> {
        let mut base = Pixmap::new(width.max(1), height.max(1))
            .ok_or_else(|| RasterError(format!("cannot allocate a {width}x{height} image")))?;
        let ground = match backdrop {
            Backdrop::Transparent => [0; 4],
            Backdrop::Opaque([r, g, b]) => [r, g, b, 255],
        };
        let (w, h) = (base.width() as usize, base.height() as usize);
        if ground != [0; 4] {
            flood(
                base.data_mut(),
                w,
                Area {
                    x0: 0,
                    y0: 0,
                    x1: w,
                    y1: h,
                },
                ground,
            );
        }
        Ok(Canvas {
            width: w,
            height: h,
            ground,
            under: ground,
            wash: None,
            base,
            spare: Vec::new(),
            drawn: Cells::new(w, h, false),
            stale: Cells::new(w, h, true),
            yuv: Vec::new(),
            broken: false,
            #[cfg(test)]
            blended: 0,
        })
    }

    pub fn width(&self) -> u32 {
        self.width as u32
    }

    pub fn height(&self) -> u32 {
        self.height as u32
    }

    /// Draw a display list of this canvas's size in place of what it shows,
    /// with its images from `images` (by `src`; ones not there are left
    /// out). An image is filled as a pattern over its pixel rectangle, as
    /// resvg draws SVG images, so PNG output and SVG output agree.
    pub fn draw(&mut self, list: &DisplayList, images: &Images) -> Result<(), RasterError> {
        if (list.width.max(1) as usize, list.height.max(1) as usize) != (self.width, self.height) {
            return Err(RasterError(format!(
                "a {}x{} drawing on a {}x{} canvas",
                list.width, list.height, self.width, self.height
            )));
        }
        let (width, height) = (self.width, self.height);
        if self.broken {
            // Start again: nothing kept can be trusted.
            self.spare.clear();
            self.drawn.fill(true);
            self.under = self.ground;
            self.wash = None;
        }
        self.broken = true; // until this draw ends well
        let mut items = &list.items[..];
        match wash(list) {
            // The background the last picture had: it is there already,
            // but for where that picture drew on it.
            Some((p, c, r))
                if self
                    .wash
                    .as_ref()
                    .is_some_and(|(wp, wc, wr)| wp == p && *wc == c && *wr == r) =>
            {
                self.clear(self.under);
                items = &items[1..];
            }
            // Another background: painted over the backdrop, as on a new
            // canvas, to see what it leaves.
            Some((p, c, r)) => {
                self.clear(self.ground);
                if let Some(shape) = path(&p.0) {
                    self.base
                        .fill_path(&shape, &paint(&c), rule(r), Transform::identity(), None);
                }
                self.stale.fill(true);
                let (pixels, _) = self.base.data().as_chunks::<4>();
                let first = pixels[0];
                if pixels.iter().all(|px| *px == first) {
                    self.under = first;
                    self.wash = Some((p.clone(), c, r));
                } else {
                    // Not one colour after all: a part of the picture.
                    self.drawn.fill(true);
                }
                items = &items[1..];
            }
            None => self.clear(self.ground),
        }

        // The stack of open layers; drawing goes to the top one (or the base).
        let mut stack: Vec<Layer> = Vec::new();
        // How many layers are open inside one that shows nothing, that one
        // included: what they hold is passed over.
        let mut passing = 0usize;
        for item in items {
            if passing > 0 {
                match item {
                    DisplayItem::PushLayer { .. } => passing += 1,
                    DisplayItem::PopLayer => passing -= 1,
                    _ => {}
                }
                continue;
            }
            match item {
                DisplayItem::PushLayer {
                    opacity,
                    transform: t,
                    ..
                } => {
                    let opacity = (*opacity as f32).clamp(0.0, 1.0);
                    // Blended with no opacity it changes nothing, whatever
                    // is drawn on it: as if not drawn.
                    let seen = opacity > 0.0;
                    if !seen {
                        passing = 1;
                        continue;
                    }
                    let (parent, parent_map) = stack
                        .last()
                        .map_or((Transform::identity(), SAME), |l| (l.transform, l.map));
                    let pixmap = match self.spare.pop() {
                        Some(pixmap) => pixmap,
                        None => Pixmap::new(width as u32, height as u32).ok_or_else(|| {
                            RasterError(format!("cannot allocate a {width}x{height} image"))
                        })?,
                    };
                    stack.push(Layer {
                        pixmap,
                        opacity,
                        transform: parent.pre_concat(transform(t)),
                        map: then(&parent_map, &t.0),
                        drawn: None,
                    });
                }
                DisplayItem::PopLayer => {
                    let mut layer = stack
                        .pop()
                        .ok_or_else(|| RasterError("unbalanced popLayer".into()))?;
                    if let Some(area) = layer.drawn {
                        #[cfg(test)]
                        {
                            self.blended += (area.x1 - area.x0) * (area.y1 - area.y0);
                        }
                        // Blend it onto what is under it, as `draw_pixmap`
                        // does, but only where it was drawn on: the rest
                        // of it is transparent and would change nothing.
                        let target = stack.last_mut().map_or(&mut self.base, |l| &mut l.pixmap);
                        let blend = Paint {
                            shader: Pattern::new(
                                layer.pixmap.as_ref(),
                                SpreadMode::Pad,
                                FilterQuality::Nearest,
                                layer.opacity,
                                Transform::identity(),
                            ),
                            anti_alias: false,
                            ..Paint::default()
                        };
                        if let Some(rect) = Rect::from_ltrb(
                            area.x0 as f32,
                            area.y0 as f32,
                            area.x1 as f32,
                            area.y1 as f32,
                        ) {
                            target.fill_rect(rect, &blend, Transform::identity(), None);
                        }
                        match stack.last_mut() {
                            Some(under) => {
                                under.drawn = Some(under.drawn.map_or(area, |d| d.union(area)));
                            }
                            None => self.drawn.mark(area),
                        }
                        // Transparent again, for whoever takes it next.
                        flood(layer.pixmap.data_mut(), width, area, [0; 4]);
                    }
                    self.spare.push(layer.pixmap);
                }
                DisplayItem::Image {
                    src,
                    path: p,
                    size,
                    opacity,
                    ..
                } => {
                    let (Some(bitmap), Some([a, b, c, d, e, f])) = (
                        images.get(src),
                        sifr_core::display::image_transform(p, *size),
                    ) else {
                        continue;
                    };
                    let (ts, map) = stack
                        .last()
                        .map_or((Transform::identity(), SAME), |l| (l.transform, l.map));
                    // The bitmap's own size, whatever the header said.
                    let (w, h) = (bitmap.width() as f32, bitmap.height() as f32);
                    let scale = Transform::from_scale(size[0] as f32 / w, size[1] as f32 / h);
                    let place = ts
                        .pre_concat(Transform::from_row(
                            a as f32, b as f32, c as f32, d as f32, e as f32, f as f32,
                        ))
                        .pre_concat(scale);
                    let paint = Paint {
                        shader: Pattern::new(
                            bitmap.as_ref(),
                            SpreadMode::Pad,
                            FilterQuality::Bicubic,
                            (*opacity as f32).clamp(0.0, 1.0),
                            Transform::identity(),
                        ),
                        ..Paint::default()
                    };
                    if let Some(rect) = Rect::from_xywh(0.0, 0.0, w, h) {
                        let target = stack.last_mut().map_or(&mut self.base, |l| &mut l.pixmap);
                        target.fill_rect(rect, &paint, place, None);
                        // Where the bitmap lands: its own rectangle, placed
                        // as it was drawn (not the item's quad, which may
                        // be no parallelogram).
                        let corners = [
                            PathCmd::MoveTo([0.0, 0.0]),
                            PathCmd::LineTo([size[0], 0.0]),
                            PathCmd::LineTo([size[0], size[1]]),
                            PathCmd::LineTo([0.0, size[1]]),
                        ];
                        let placed = then(&map, &[a, b, c, d, e, f]);
                        self.touch(&mut stack, area(&corners, &placed, 0.0, width, height));
                    }
                }
                DisplayItem::Fill {
                    path: p,
                    paint: c,
                    rule,
                    ..
                } => {
                    let (ts, map) = stack
                        .last()
                        .map_or((Transform::identity(), SAME), |l| (l.transform, l.map));
                    if let Some(shape) = path(&p.0) {
                        let target = stack.last_mut().map_or(&mut self.base, |l| &mut l.pixmap);
                        target.fill_path(&shape, &paint(c), self::rule(*rule), ts, None);
                        self.touch(&mut stack, area(&p.0, &map, 0.0, width, height));
                    }
                }
                DisplayItem::Stroke {
                    path: p,
                    paint: c,
                    width: line,
                    cap,
                    join,
                    ..
                } => {
                    let (ts, map) = stack
                        .last()
                        .map_or((Transform::identity(), SAME), |l| (l.transform, l.map));
                    if let Some(shape) = path(&p.0) {
                        let stroke = Stroke {
                            width: *line as f32,
                            line_cap: match cap {
                                SifrCap::Round => LineCap::Round,
                                SifrCap::Butt => LineCap::Butt,
                                SifrCap::Square => LineCap::Square,
                            },
                            line_join: match join {
                                SifrJoin::Round => LineJoin::Round,
                                SifrJoin::Miter => LineJoin::Miter,
                                SifrJoin::Bevel => LineJoin::Bevel,
                            },
                            miter_limit: 4.0,
                            ..Stroke::default()
                        };
                        let target = stack.last_mut().map_or(&mut self.base, |l| &mut l.pixmap);
                        target.stroke_path(&shape, &paint(c), &stroke, ts, None);
                        let reach = stroke_reach(*line, *join);
                        self.touch(&mut stack, area(&p.0, &map, reach, width, height));
                    }
                }
            }
        }
        if !stack.is_empty() || passing > 0 {
            return Err(RasterError("unbalanced pushLayer".into()));
        }
        self.stale.add(&self.drawn);
        self.broken = false;
        Ok(())
    }

    /// Take the last picture away, leaving `to` everywhere: the backdrop,
    /// or the background both pictures share. Only where that picture drew,
    /// unless what is under it changes too.
    fn clear(&mut self, to: [u8; 4]) {
        let (width, height) = (self.width, self.height);
        if to != self.under {
            self.drawn.fill(true);
            self.wash = None;
        }
        self.stale.add(&self.drawn);
        for area in self.drawn.areas(width, height) {
            flood(self.base.data_mut(), width, area, to);
        }
        self.drawn.fill(false);
        self.under = to;
    }

    /// Note where the item just drawn landed: on the open layer, or on the
    /// base.
    fn touch(&mut self, stack: &mut [Layer], area: Option<Area>) {
        let Some(area) = area else {
            return;
        };
        match stack.last_mut() {
            Some(layer) => layer.drawn = Some(layer.drawn.map_or(area, |d| d.union(area))),
            None => self.drawn.mark(area),
        }
    }

    /// What the canvas shows: premultiplied RGBA, row by row.
    pub fn pixmap(&self) -> &Pixmap {
        &self.base
    }

    /// The canvas's pixmap, for keeps.
    pub fn into_pixmap(self) -> Pixmap {
        self.base
    }

    /// What the canvas shows as planar Y'CbCr 4:2:0, as [`yuv420_bt709`]
    /// converts it (the canvas must be opaque: video has no alpha). Only
    /// where the pixels may have changed since the last call is converted.
    pub fn yuv420(&mut self) -> &[u8] {
        let (width, height) = (self.width, self.height);
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        if self.yuv.is_empty() {
            self.yuv = vec![0u8; width * height + 2 * cw * ch];
            self.stale.fill(true);
        }
        for area in self.stale.areas(width, height) {
            yuv420_area(self.base.data(), width, height, area, &mut self.yuv);
        }
        self.stale.fill(false);
        &self.yuv
    }
}

/// Rasterise a display list at its own pixel size, without bitmaps (images
/// are left out).
pub fn render(list: &DisplayList, backdrop: Backdrop) -> Result<Pixmap, RasterError> {
    render_with(list, backdrop, &Images::new())
}

/// Rasterise a display list at its own pixel size, drawing its images
/// from `images` (by `src`; ones not there are left out): one picture on a
/// [`Canvas`] of its own.
pub fn render_with(
    list: &DisplayList,
    backdrop: Backdrop,
    images: &Images,
) -> Result<Pixmap, RasterError> {
    let mut canvas = Canvas::new(list.width, list.height, backdrop)?;
    canvas.draw(list, images)?;
    Ok(canvas.into_pixmap())
}

/// Straight (not premultiplied) RGBA bytes, row by row.
pub fn rgba(pixmap: &Pixmap) -> Vec<u8> {
    pixmap.clone().take_demultiplied()
}

// 16.16 fixed point. Y' = 16 + 219 (0.2126 R + 0.7152 G + 0.0722 B) / 255;
// Cb and Cr = 128 + 224 (their colour difference) / 255. Each chroma row
// sums to zero, so greys are exactly neutral.
const Y: [i32; 3] = [11966, 40254, 4064];
const CB: [i32; 3] = [-6596, -22189, 28785];
const CR: [i32; 3] = [28785, -26146, -2639];

/// The luma of a row of RGBA pixels.
fn luma_row(rgba: &[u8], luma: &mut [u8]) {
    for (&[r, g, b, _], dst) in rgba.as_chunks::<4>().0.iter().zip(luma.iter_mut()) {
        let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
        *dst = ((Y[0] * r + Y[1] * g + Y[2] * b + (16 << 16) + (1 << 15)) >> 16) as u8;
    }
}

/// The chroma of the sum of a block of four pixels.
fn chroma(r: i32, g: i32, b: i32) -> (u8, u8) {
    // The sums are of four pixels: two more bits to shift away.
    let half = (128 << 18) + (1 << 17);
    (
        ((CB[0] * r + CB[1] * g + CB[2] * b + half) >> 18) as u8,
        ((CR[0] * r + CR[1] * g + CR[2] * b + half) >> 18) as u8,
    )
}

/// The chroma of two rows of RGBA pixels, one sample for each two pixels
/// along them (a last pixel without a neighbour is repeated).
fn chroma_rows(top: &[u8], bottom: &[u8], cb: &mut [u8], cr: &mut [u8]) {
    let (top_pairs, top_last) = top.as_chunks::<8>();
    let (bottom_pairs, bottom_last) = bottom.as_chunks::<8>();
    let pairs = top_pairs.len();
    for (((t, b), u), v) in top_pairs
        .iter()
        .zip(bottom_pairs)
        .zip(cb.iter_mut())
        .zip(cr.iter_mut())
    {
        let sum = |c: usize| {
            i32::from(t[c]) + i32::from(t[c + 4]) + i32::from(b[c]) + i32::from(b[c + 4])
        };
        (*u, *v) = chroma(sum(0), sum(1), sum(2));
    }
    if top_last.len() >= 4 {
        let sum = |c: usize| 2 * (i32::from(top_last[c]) + i32::from(bottom_last[c]));
        (cb[pairs], cr[pairs]) = chroma(sum(0), sum(1), sum(2));
    }
}

/// Convert `area` of an opaque picture into its place in `out`
/// (`yuv420p`). The area starts on even pixels and ends on even pixels or
/// at the picture's edge, so it holds whole chroma blocks.
fn yuv420_area(rgba: &[u8], width: usize, height: usize, area: Area, out: &mut [u8]) {
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let (luma, chroma) = out.split_at_mut(width * height);
    let (cb, cr) = chroma.split_at_mut(cw * ch);
    let row = |y: usize| &rgba[(y * width + area.x0) * 4..(y * width + area.x1) * 4];
    for y in area.y0..area.y1 {
        luma_row(row(y), &mut luma[y * width + area.x0..y * width + area.x1]);
    }
    let (c0, c1) = (area.x0 / 2, area.x1.div_ceil(2));
    for j in area.y0 / 2..area.y1.div_ceil(2) {
        // The last row of an odd height is its own neighbour.
        let (top, bottom) = (row(2 * j), row((2 * j + 1).min(height - 1)));
        chroma_rows(
            top,
            bottom,
            &mut cb[j * cw + c0..j * cw + c1],
            &mut cr[j * cw + c0..j * cw + c1],
        );
    }
}

/// An opaque picture as planar Y'CbCr 4:2:0 (`yuv420p`: the Y plane, then
/// Cb, then Cr, each chroma plane half as wide and half as high, rounded
/// up), with the BT.709 matrix at TV range: what video encoders take.
///
/// `rgba` holds `width` x `height` RGBA pixels, row by row; alpha is not
/// read. Each chroma sample is the mean of its 2x2 pixels (the last column
/// or row repeated in an odd size), which is where ffmpeg's own conversion
/// puts it by default. A third of the bytes of RGBA, so frames reach the
/// encoder faster, and the conversion runs on the render threads.
pub fn yuv420_bt709(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    assert_eq!(rgba.len(), width * height * 4, "RGBA of this size");
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let mut out = vec![0u8; width * height + 2 * cw * ch];
    let whole = Area {
        x0: 0,
        y0: 0,
        x1: width,
        y1: height,
    };
    if width > 0 && height > 0 {
        yuv420_area(rgba, width, height, whole, &mut out);
    }
    out
}

/// PNG bytes.
pub fn png(pixmap: &Pixmap) -> Result<Vec<u8>, RasterError> {
    pixmap.encode_png().map_err(|e| RasterError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One colour over a `w` x `h` picture, as (Y, Cb, Cr) of its first
    /// samples, after checking every sample is the same.
    fn flat(rgb: [u8; 3], w: usize, h: usize) -> [u8; 3] {
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect();
        let out = yuv420_bt709(&rgba, w, h);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        assert_eq!(out.len(), w * h + 2 * cw * ch);
        let (y, c) = out.split_at(w * h);
        let (cb, cr) = c.split_at(cw * ch);
        for plane in [y, cb, cr] {
            assert!(plane.iter().all(|v| *v == plane[0]), "{rgb:?}");
        }
        [y[0], cb[0], cr[0]]
    }

    #[test]
    fn colours_convert_with_the_bt709_matrix_at_tv_range() {
        assert_eq!(flat([255, 255, 255], 4, 4), [235, 128, 128]);
        assert_eq!(flat([0, 0, 0], 4, 4), [16, 128, 128]);
        assert_eq!(flat([255, 0, 0], 4, 4), [63, 102, 240]);
        assert_eq!(flat([0, 255, 0], 4, 4), [173, 42, 26]);
        assert_eq!(flat([0, 0, 255], 4, 4), [32, 240, 118]);
        // Every grey is neutral.
        for v in 0..=255u8 {
            let [_, cb, cr] = flat([v, v, v], 2, 2);
            assert_eq!((cb, cr), (128, 128), "grey {v}");
        }
        // Odd sizes repeat the last column and row.
        assert_eq!(flat([255, 0, 0], 3, 5), [63, 102, 240]);
        assert_eq!(flat([20, 22, 26], 1, 1), flat([20, 22, 26], 2, 2));
    }

    #[test]
    fn chroma_is_the_mean_of_its_four_pixels() {
        // Red beside blue in one 2x2 block: luma keeps both, chroma is
        // their mean.
        let (red, blue) = ([255u8, 0, 0, 255], [0u8, 0, 255, 255]);
        let rgba: Vec<u8> = [red, blue, red, blue].concat();
        let out = yuv420_bt709(&rgba, 2, 2);
        assert_eq!(&out[..4], &[63, 32, 63, 32]);
        assert_eq!(&out[4..], &[171, 179]);
    }

    /// The conversion as it was first written, a pixel at a time: what
    /// every faster one must still give.
    fn plain(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let mut out = vec![0u8; width * height + 2 * cw * ch];
        let (luma, chroma) = out.split_at_mut(width * height);
        for (&[r, g, b, _], dst) in rgba.as_chunks::<4>().0.iter().zip(luma.iter_mut()) {
            let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
            *dst = ((Y[0] * r + Y[1] * g + Y[2] * b + (16 << 16) + (1 << 15)) >> 16) as u8;
        }
        let (cb, cr) = chroma.split_at_mut(cw * ch);
        let row = width * 4;
        for j in 0..ch {
            let top = &rgba[2 * j * row..][..row];
            let bottom = &rgba[(2 * j + 1).min(height - 1) * row..][..row];
            for i in 0..cw {
                let (x0, x1) = (2 * i * 4, (2 * i + 1).min(width - 1) * 4);
                let sum = |c: usize| {
                    i32::from(top[x0 + c])
                        + i32::from(top[x1 + c])
                        + i32::from(bottom[x0 + c])
                        + i32::from(bottom[x1 + c])
                };
                let (r, g, b) = (sum(0), sum(1), sum(2));
                let half = (128 << 18) + (1 << 17);
                cb[j * cw + i] = ((CB[0] * r + CB[1] * g + CB[2] * b + half) >> 18) as u8;
                cr[j * cw + i] = ((CR[0] * r + CR[1] * g + CR[2] * b + half) >> 18) as u8;
            }
        }
        out
    }

    /// Bytes that look random, the same every run.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn the_conversion_is_the_plain_one_in_every_size() {
        for (w, h) in [
            (1, 1),
            (2, 2),
            (3, 5),
            (64, 64),
            (65, 63),
            (130, 66),
            (201, 137),
        ] {
            let rgba = noise(w * h * 4, (w * 1000 + h) as u64);
            assert_eq!(yuv420_bt709(&rgba, w, h), plain(&rgba, w, h), "{w}x{h}");
        }
    }

    #[test]
    fn cells_cover_what_is_marked_and_no_more_than_their_rows() {
        let (w, h) = (200, 130);
        let mut cells = Cells::new(w, h, false);
        assert!(cells.areas(w, h).is_empty());
        cells.mark(Area {
            x0: 60,
            y0: 10,
            x1: 70,
            y1: 20,
        });
        // Two cells side by side are one run.
        assert_eq!(
            cells.areas(w, h),
            [Area {
                x0: 0,
                y0: 0,
                x1: 128,
                y1: 64
            }]
        );
        // The last cells end at the frame's edge.
        cells.mark(Area {
            x0: 199,
            y0: 129,
            x1: 200,
            y1: 130,
        });
        assert_eq!(
            cells.areas(w, h)[1],
            Area {
                x0: 192,
                y0: 128,
                x1: 200,
                y1: 130
            }
        );
    }

    #[test]
    fn an_area_reaches_past_a_stroke_and_stays_in_the_frame() {
        let line = [PathCmd::MoveTo([10.0, 10.0]), PathCmd::LineTo([50.0, 10.0])];
        let found = area(&line, &SAME, stroke_reach(8.0, SifrJoin::Round), 100, 100).unwrap();
        assert!(found.x0 <= 4 && found.y0 <= 4 && found.x1 >= 56 && found.y1 >= 16);
        // Off the frame: nothing. Not finite: everything.
        let off = [
            PathCmd::MoveTo([-90.0, -90.0]),
            PathCmd::LineTo([-50.0, -80.0]),
        ];
        assert_eq!(area(&off, &SAME, 1.0, 100, 100), None);
        let wild = [
            PathCmd::MoveTo([f64::NAN, 0.0]),
            PathCmd::LineTo([5.0, 5.0]),
        ];
        assert_eq!(
            area(&wild, &SAME, 1.0, 100, 80),
            Some(Area {
                x0: 0,
                y0: 0,
                x1: 100,
                y1: 80
            })
        );
        // A layer's transform moves and stretches it.
        let moved = area(&line, &[2.0, 0.0, 0.0, 2.0, 100.0, 0.0], 0.0, 400, 100).unwrap();
        assert!(moved.x0 <= 120 && moved.x1 >= 200 && moved.x0 >= 110);
    }
}
