//! The bundled fonts (see `crates/sifr-core/fonts/` and its NOTICE.txt):
//! the math font, Latin Modern Math, and the faces text and code are set
//! in. They are compiled into the core so every renderer draws from the
//! same outlines, with no installed fonts.
//!
//! All measurements here are in em (font units / units-per-em), y up from
//! the baseline.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use ttf_parser::{Face, GlyphId, OutlineBuilder};

static FONT_DATA: &[u8] = include_bytes!("../fonts/latinmodern-math.otf");

/// One segment of a glyph outline, in em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    Move(f64, f64),
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
    Cubic(f64, f64, f64, f64, f64, f64),
    Close,
}

/// The OpenType MATH constants the layout uses, in em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constants {
    pub axis_height: f64,
    pub script_scale: f64,
    pub script_script_scale: f64,
    pub superscript_shift_up: f64,
    pub superscript_bottom_min: f64,
    pub superscript_baseline_drop_max: f64,
    pub subscript_shift_down: f64,
    pub subscript_top_max: f64,
    pub subscript_baseline_drop_min: f64,
    pub sub_superscript_gap_min: f64,
    pub space_after_script: f64,
    pub fraction_numerator_shift_up: f64,
    pub fraction_numerator_display_shift_up: f64,
    pub fraction_denominator_shift_down: f64,
    pub fraction_denominator_display_shift_down: f64,
    pub fraction_numerator_gap_min: f64,
    pub fraction_numerator_display_gap_min: f64,
    pub fraction_denominator_gap_min: f64,
    pub fraction_denominator_display_gap_min: f64,
    pub fraction_rule_thickness: f64,
    pub radical_vertical_gap: f64,
    pub radical_display_vertical_gap: f64,
    pub radical_rule_thickness: f64,
    pub radical_extra_ascender: f64,
    pub display_operator_min_height: f64,
    pub delimited_sub_formula_min_height: f64,
    pub upper_limit_gap_min: f64,
    pub upper_limit_baseline_rise_min: f64,
    pub lower_limit_gap_min: f64,
    pub lower_limit_baseline_drop_min: f64,
    pub radical_kern_before_degree: f64,
    pub radical_kern_after_degree: f64,
    /// Where a root's degree sits: its bottom this fraction of the way up
    /// the radical sign.
    pub radical_degree_bottom_raise: f64,
}

pub struct MathFont {
    face: Face<'static>,
    upem: f64,
    pub constants: Constants,
    outlines: Mutex<HashMap<u16, Arc<Vec<Seg>>>>,
}

/// The bundled math font, parsed once.
pub fn font() -> &'static MathFont {
    static FONT: OnceLock<MathFont> = OnceLock::new();
    FONT.get_or_init(|| MathFont::parse(FONT_DATA).expect("the bundled math font parses"))
}

impl MathFont {
    fn parse(data: &'static [u8]) -> Option<MathFont> {
        let face = Face::parse(data, 0).ok()?;
        let upem = f64::from(face.units_per_em());
        let c = face.tables().math?.constants?;
        let em = |v: i16| f64::from(v) / upem;
        let constants = Constants {
            axis_height: em(c.axis_height().value),
            script_scale: f64::from(c.script_percent_scale_down()) / 100.0,
            script_script_scale: f64::from(c.script_script_percent_scale_down()) / 100.0,
            superscript_shift_up: em(c.superscript_shift_up().value),
            superscript_bottom_min: em(c.superscript_bottom_min().value),
            superscript_baseline_drop_max: em(c.superscript_baseline_drop_max().value),
            subscript_shift_down: em(c.subscript_shift_down().value),
            subscript_top_max: em(c.subscript_top_max().value),
            subscript_baseline_drop_min: em(c.subscript_baseline_drop_min().value),
            sub_superscript_gap_min: em(c.sub_superscript_gap_min().value),
            space_after_script: em(c.space_after_script().value),
            fraction_numerator_shift_up: em(c.fraction_numerator_shift_up().value),
            fraction_numerator_display_shift_up: em(c
                .fraction_numerator_display_style_shift_up()
                .value),
            fraction_denominator_shift_down: em(c.fraction_denominator_shift_down().value),
            fraction_denominator_display_shift_down: em(c
                .fraction_denominator_display_style_shift_down()
                .value),
            fraction_numerator_gap_min: em(c.fraction_numerator_gap_min().value),
            fraction_numerator_display_gap_min: em(c.fraction_num_display_style_gap_min().value),
            fraction_denominator_gap_min: em(c.fraction_denominator_gap_min().value),
            fraction_denominator_display_gap_min: em(c
                .fraction_denom_display_style_gap_min()
                .value),
            fraction_rule_thickness: em(c.fraction_rule_thickness().value),
            radical_vertical_gap: em(c.radical_vertical_gap().value),
            radical_display_vertical_gap: em(c.radical_display_style_vertical_gap().value),
            radical_rule_thickness: em(c.radical_rule_thickness().value),
            radical_extra_ascender: em(c.radical_extra_ascender().value),
            display_operator_min_height: f64::from(c.display_operator_min_height()) / upem,
            delimited_sub_formula_min_height: f64::from(c.delimited_sub_formula_min_height())
                / upem,
            upper_limit_gap_min: em(c.upper_limit_gap_min().value),
            upper_limit_baseline_rise_min: em(c.upper_limit_baseline_rise_min().value),
            lower_limit_gap_min: em(c.lower_limit_gap_min().value),
            lower_limit_baseline_drop_min: em(c.lower_limit_baseline_drop_min().value),
            radical_kern_before_degree: em(c.radical_kern_before_degree().value),
            radical_kern_after_degree: em(c.radical_kern_after_degree().value),
            radical_degree_bottom_raise: f64::from(c.radical_degree_bottom_raise_percent()) / 100.0,
        };
        Some(MathFont {
            face,
            upem,
            constants,
            outlines: Mutex::new(HashMap::new()),
        })
    }

    pub fn glyph(&self, ch: char) -> Option<GlyphId> {
        self.face.glyph_index(ch).filter(|g| g.0 != 0)
    }

    pub fn advance(&self, g: GlyphId) -> f64 {
        f64::from(self.face.glyph_hor_advance(g).unwrap_or(0)) / self.upem
    }

    /// Ink box `(x_min, y_min, x_max, y_max)`; zeros for empty glyphs.
    pub fn bbox(&self, g: GlyphId) -> (f64, f64, f64, f64) {
        self.face
            .glyph_bounding_box(g)
            .map_or((0.0, 0.0, 0.0, 0.0), |b| {
                (
                    f64::from(b.x_min) / self.upem,
                    f64::from(b.y_min) / self.upem,
                    f64::from(b.x_max) / self.upem,
                    f64::from(b.y_max) / self.upem,
                )
            })
    }

    pub fn italic_correction(&self, g: GlyphId) -> f64 {
        self.face
            .tables()
            .math
            .and_then(|m| m.glyph_info)
            .and_then(|i| i.italic_corrections)
            .and_then(|ic| ic.get(g))
            .map_or(0.0, |v| f64::from(v.value) / self.upem)
    }

    /// Taller versions of a glyph (delimiters, radicals, big operators),
    /// smallest first, with their heights in em. Includes the glyph itself.
    pub fn vertical_variants(&self, g: GlyphId) -> Vec<(GlyphId, f64)> {
        let mut out: Vec<(GlyphId, f64)> = self
            .face
            .tables()
            .math
            .and_then(|m| m.variants)
            .and_then(|v| v.vertical_constructions.get(g))
            .map(|c| {
                c.variants
                    .into_iter()
                    .map(|v| {
                        (
                            v.variant_glyph,
                            f64::from(v.advance_measurement) / self.upem,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if out.is_empty() {
            let (_, y0, _, y1) = self.bbox(g);
            out.push((g, y1 - y0));
        }
        out
    }

    /// The `ssty` (script style) alternate of a glyph, as TeX engines apply
    /// it: `level` 1 at script size, 2 at scriptscript size. Glyphs without
    /// one come back unchanged. For example the prime U+2032 becomes
    /// `minute.st`, which is drawn to be raised as a superscript.
    pub fn script_variant(&self, g: GlyphId, level: u16) -> GlyphId {
        use ttf_parser::gsub::{SingleSubstitution, SubstitutionSubtable};
        let Some(gsub) = self.face.tables().gsub else {
            return g;
        };
        let Some(feature) = gsub.features.find(ttf_parser::Tag::from_bytes(b"ssty")) else {
            return g;
        };
        for index in feature.lookup_indices {
            let Some(lookup) = gsub.lookups.get(index) else {
                continue;
            };
            for subtable in lookup.subtables.into_iter::<SubstitutionSubtable>() {
                match subtable {
                    SubstitutionSubtable::Single(SingleSubstitution::Format1 {
                        coverage,
                        delta,
                    }) => {
                        if coverage.contains(g) {
                            return GlyphId((i32::from(g.0) + i32::from(delta)) as u16);
                        }
                    }
                    SubstitutionSubtable::Single(SingleSubstitution::Format2 {
                        coverage,
                        substitutes,
                    }) => {
                        if let Some(s) = coverage.get(g).and_then(|i| substitutes.get(i)) {
                            return s;
                        }
                    }
                    SubstitutionSubtable::Alternate(alt) => {
                        if let Some(set) =
                            alt.coverage.get(g).and_then(|i| alt.alternate_sets.get(i))
                        {
                            let n = set.alternates.len();
                            if n > 0 {
                                return set
                                    .alternates
                                    .get((level.max(1) - 1).min(n - 1))
                                    .unwrap_or(g);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        g
    }

    /// The glyph's outline in em, cached per glyph.
    pub fn outline(&self, g: GlyphId) -> Arc<Vec<Seg>> {
        if let Some(segs) = self.outlines.lock().ok().and_then(|m| m.get(&g.0).cloned()) {
            return segs;
        }
        let mut builder = Builder {
            k: 1.0 / self.upem,
            segs: Vec::new(),
        };
        self.face.outline_glyph(g, &mut builder);
        let segs = Arc::new(builder.segs);
        if let Ok(mut map) = self.outlines.lock() {
            map.insert(g.0, segs.clone());
        }
        segs
    }
}

struct Builder {
    k: f64,
    segs: Vec<Seg>,
}

impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.segs
            .push(Seg::Move(f64::from(x) * self.k, f64::from(y) * self.k));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.segs
            .push(Seg::Line(f64::from(x) * self.k, f64::from(y) * self.k));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let k = self.k;
        self.segs.push(Seg::Quad(
            f64::from(x1) * k,
            f64::from(y1) * k,
            f64::from(x) * k,
            f64::from(y) * k,
        ));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let k = self.k;
        self.segs.push(Seg::Cubic(
            f64::from(x1) * k,
            f64::from(y1) * k,
            f64::from(x2) * k,
            f64::from(y2) * k,
            f64::from(x) * k,
            f64::from(y) * k,
        ));
    }

    fn close(&mut self) {
        self.segs.push(Seg::Close);
    }
}

/// A glyph of one of the faces: the face's number in the high 16 bits and
/// its glyph id within the face in the low 16. Face 0 is the math face
/// (Latin Modern Math), so its glyphs are their own ids.
pub type Glyph = u32;

/// The face of a [`Glyph`].
pub fn face_of(glyph: Glyph) -> u32 {
    glyph >> 16
}

/// A glyph id within the face of a [`Glyph`].
pub fn id_of(glyph: Glyph) -> GlyphId {
    GlyphId((glyph & 0xffff) as u16)
}

/// The bundled faces after the math face (0), by number: text is set in
/// them, shaped (see [`crate::text`]).
pub mod faces {
    /// DejaVu Sans Mono (code, and `mono` text).
    pub const MONO: u32 = 1;
    pub const MONO_BOLD: u32 = 2;
    pub const MONO_OBLIQUE: u32 = 3;
    pub const MONO_BOLD_OBLIQUE: u32 = 4;
    /// Latin Modern Roman 10 (bold and italic `serif` text; regular serif
    /// text is the math face's upright letters).
    pub const SERIF_BOLD: u32 = 5;
    pub const SERIF_ITALIC: u32 = 6;
    pub const SERIF_BOLD_ITALIC: u32 = 7;
    /// DejaVu Sans (`sans` text, and the face any other face falls back
    /// to for what it lacks).
    pub const SANS: u32 = 8;
    pub const SANS_BOLD: u32 = 9;
    pub const SANS_OBLIQUE: u32 = 10;
    pub const SANS_BOLD_OBLIQUE: u32 = 11;
    /// How many faces are bundled (the math face included).
    pub const COUNT: u32 = 12;
}

/// The bundled faces' files, by face number (the math face first).
static FACE_DATA: [&[u8]; faces::COUNT as usize] = [
    FONT_DATA,
    include_bytes!("../fonts/DejaVuSansMono.ttf"),
    include_bytes!("../fonts/DejaVuSansMono-Bold.ttf"),
    include_bytes!("../fonts/DejaVuSansMono-Oblique.ttf"),
    include_bytes!("../fonts/DejaVuSansMono-BoldOblique.ttf"),
    include_bytes!("../fonts/lmroman10-bold.otf"),
    include_bytes!("../fonts/lmroman10-italic.otf"),
    include_bytes!("../fonts/lmroman10-bolditalic.otf"),
    include_bytes!("../fonts/DejaVuSans.ttf"),
    include_bytes!("../fonts/DejaVuSans-Bold.ttf"),
    include_bytes!("../fonts/DejaVuSans-Oblique.ttf"),
    include_bytes!("../fonts/DejaVuSans-BoldOblique.ttf"),
];

/// The monospaced face (code): its glyphs are `MONO + id`.
pub const MONO: Glyph = faces::MONO << 16;

/// A face text is set in: parsed once, its outlines cached per glyph.
pub struct TextFace {
    /// Its number (the high 16 bits of its [`Glyph`]s).
    pub number: u32,
    face: rustybuzz::Face<'static>,
    upem: f64,
    outlines: Mutex<HashMap<u16, Arc<Vec<Seg>>>>,
}

/// A text face by number: bundled (1 to `faces::COUNT - 1`) or a
/// registered font file (from [`USER_FACES`]).
pub fn text_face(number: u32) -> Option<&'static TextFace> {
    static FACES: [OnceLock<Option<TextFace>>; faces::COUNT as usize] =
        [const { OnceLock::new() }; faces::COUNT as usize];
    if number == 0 {
        return None;
    }
    if number >= USER_FACES {
        let faces = user_faces().lock().ok()?;
        return faces
            .get((number - USER_FACES) as usize)
            .map(|(_, _, f)| *f);
    }
    let data = *FACE_DATA.get(number as usize)?;
    FACES[number as usize]
        .get_or_init(|| {
            let face = rustybuzz::Face::from_slice(data, 0)?;
            Some(TextFace {
                number,
                upem: f64::from(face.units_per_em()),
                face,
                outlines: Mutex::new(HashMap::new()),
            })
        })
        .as_ref()
}

/// Faces handed over by hosts (font files a scene names) are numbered
/// from here.
pub const USER_FACES: u32 = 16;

/// At most this many font files are registered in one process.
const MAX_USER_FACES: usize = 4096;

/// Registered font files: each file's content hash, its bytes and face.
type UserFaces = Vec<(u64, &'static [u8], &'static TextFace)>;

fn user_faces() -> &'static Mutex<UserFaces> {
    static USER: OnceLock<Mutex<UserFaces>> = OnceLock::new();
    USER.get_or_init(|| Mutex::new(Vec::new()))
}

/// Register a font file's bytes as a face text can be set in, and return
/// its number. The same bytes always give the same face, so a host may
/// hand a file over again (on every reload) at no cost. `Err` says why
/// the file is not a font.
pub fn register_face(bytes: &[u8]) -> Result<u32, String> {
    // FNV-1a over the bytes, then a full comparison on a match.
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let mut faces = user_faces()
        .lock()
        .map_err(|_| "the font registry is unavailable".to_owned())?;
    if let Some(i) = faces
        .iter()
        .position(|(h, data, _)| *h == hash && *data == bytes)
    {
        return Ok(USER_FACES + i as u32);
    }
    if faces.len() >= MAX_USER_FACES {
        return Err(format!("more than {MAX_USER_FACES} font files"));
    }
    // A face borrows its bytes for as long as the process runs.
    let data: &'static [u8] = Box::leak(bytes.to_vec().into_boxed_slice());
    let face = rustybuzz::Face::from_slice(data, 0).ok_or(
        "not a TrueType or OpenType font (or a collection whose first font cannot be read)",
    )?;
    let number = USER_FACES + faces.len() as u32;
    let face: &'static TextFace = Box::leak(Box::new(TextFace {
        number,
        upem: f64::from(face.units_per_em()),
        face,
        outlines: Mutex::new(HashMap::new()),
    }));
    faces.push((hash, data, face));
    Ok(number)
}

/// The bundled monospaced face (DejaVu Sans Mono), for code.
pub fn mono() -> &'static TextFace {
    text_face(faces::MONO).expect("the bundled monospaced font parses")
}

impl TextFace {
    /// For shaping.
    pub fn shaper(&self) -> &rustybuzz::Face<'static> {
        &self.face
    }

    /// Font units per em.
    pub fn upem(&self) -> f64 {
        self.upem
    }

    /// The glyph for a character, as a [`Glyph`] of this face; `None` if
    /// the face lacks it.
    pub fn glyph(&self, c: char) -> Option<Glyph> {
        let g = self.face.glyph_index(c)?;
        (g.0 > 0).then_some((self.number << 16) | u32::from(g.0))
    }

    /// Whether the face has a glyph for a character.
    pub fn has(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some_and(|g| g.0 > 0)
    }

    /// The advance of the digit zero, in em: in a monospaced face, every
    /// glyph's.
    pub fn advance(&self) -> f64 {
        let g = self.face.glyph_index('0').unwrap_or(GlyphId(0));
        f64::from(self.face.glyph_hor_advance(g).unwrap_or(0)) / self.upem
    }

    /// Ascender and descender (positive down), in em.
    pub fn extent(&self) -> (f64, f64) {
        (
            f64::from(self.face.ascender()) / self.upem,
            -f64::from(self.face.descender()) / self.upem,
        )
    }

    fn outline(&self, g: GlyphId) -> Arc<Vec<Seg>> {
        if let Some(segs) = self.outlines.lock().ok().and_then(|m| m.get(&g.0).cloned()) {
            return segs;
        }
        let mut builder = Builder {
            k: 1.0 / self.upem,
            segs: Vec::new(),
        };
        self.face.outline_glyph(g, &mut builder);
        let segs = Arc::new(builder.segs);
        if let Ok(mut map) = self.outlines.lock() {
            map.insert(g.0, segs.clone());
        }
        segs
    }

    /// A glyph's bounding box in em, `(x0, y0, x1, y1)`.
    pub fn bbox(&self, g: GlyphId) -> (f64, f64, f64, f64) {
        self.face
            .glyph_bounding_box(g)
            .map_or((0.0, 0.0, 0.0, 0.0), |b| {
                (
                    f64::from(b.x_min) / self.upem,
                    f64::from(b.y_min) / self.upem,
                    f64::from(b.x_max) / self.upem,
                    f64::from(b.y_max) / self.upem,
                )
            })
    }
}

/// The outline of a formula glyph, from whichever face it names.
pub fn outline_of(glyph: Glyph) -> Arc<Vec<Seg>> {
    match text_face(face_of(glyph)) {
        Some(f) => f.outline(id_of(glyph)),
        None => font().outline(id_of(glyph)),
    }
}

/// The bounding box (em) of a formula glyph, from whichever face it names.
pub fn bbox_of(glyph: Glyph) -> (f64, f64, f64, f64) {
    match text_face(face_of(glyph)) {
        Some(f) => f.bbox(id_of(glyph)),
        None => font().bbox(id_of(glyph)),
    }
}
