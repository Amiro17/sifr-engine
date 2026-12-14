//! A parser for the subset of TeX math used by `math` nodes.
//!
//! Supported: letters (set in math italic) and digits, operators and
//! relations with TeX spacing classes, `^` and `_` scripts, primes (`f'`),
//! groups `{...}`, `\frac{a}{b}` (and `\dfrac`, `\tfrac`), `\sqrt{x}`,
//! `\left( ... \right)` with growing delimiters, Greek letters, common
//! symbols, function names such as `\sin`, `\text{...}` and `\mathrm{...}`,
//! the spaces `\,` `\:` `\;` `\!` `\quad` `\qquad`, colour
//! (`\textcolor{red}{x}`, `{\color{red} x}`), rows and alignment (`&` and
//! `\\` at the top level, aligned like `align*`), and the environments
//! `aligned`, `gathered`, `cases`, `matrix`, `pmatrix`, `bmatrix`,
//! `Bmatrix`, `vmatrix` and `Vmatrix`, the accents `\vec` `\hat` `\bar`
//! `\dot` `\ddot` `\tilde` and `\overline`, roots `\sqrt[n]{x}`, `\binom`,
//! `\underbrace{...}_{...}` and `\overbrace{...}^{...}`, `\cancel`
//! (`\bcancel`, `\xcancel`), `\boxed`, `\overset`, `\underset` and
//! `\stackrel`, and the math alphabets `\mathbf`, `\boldsymbol` (`\bm`),
//! `\mathit`, `\mathcal` (`\mathscr`), `\mathfrak`, `\mathbb`, `\mathsf`
//! and `\mathtt`. TeX's special characters take their backslash (`\%`,
//! `\$`, `\&`, `\#`, `\_`), also inside `\text{...}`; `\not` negates the
//! relation after it; `~` is an interword space.
//!
//! A command is offered only where it draws as LaTeX draws it. Not
//! supported (an error, never silently ignored or approximated): other
//! environments, macros, wide accents, style switches, fixed-size
//! delimiters. [`hint`] says what to write instead.

use std::fmt;

use crate::display::Paint;

/// How a table's cells are set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TableKind {
    /// Pairs of columns, right then left aligned, meeting at the `&`
    /// (as `align*` and `aligned`).
    Align,
    /// One centred column (`gathered`).
    Gather,
    /// Centred columns between optional delimiters (the matrix family).
    Matrix(Option<char>, Option<char>),
    /// Left-aligned columns after a growing `{` (`cases`).
    Cases,
}

/// Rows of cells, each cell a list of nodes.
pub type Rows = Vec<Vec<Vec<Node>>>;

/// TeX's atom classes, which decide the spacing between neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// One character, already mapped to the code point to draw (e.g. `x`
    /// becomes U+1D465 MATHEMATICAL ITALIC SMALL X).
    Char {
        ch: char,
        class: Class,
    },
    /// A large operator such as `\sum` or `\int` (larger in display style).
    BigOp(char),
    /// `{...}`: an ordinary sub-formula.
    Group(Vec<Node>),
    Scripts {
        base: Box<Node>,
        sup: Option<Box<Node>>,
        sub: Option<Box<Node>>,
    },
    Frac(Box<Node>, Box<Node>),
    Sqrt(Box<Node>),
    /// `\left( ... \right)`; `None` is the invisible delimiter `.`.
    Delimited {
        left: Option<char>,
        right: Option<char>,
        body: Vec<Node>,
    },
    /// Upright text set as one atom: a function name (class `Op`, so
    /// `\sin x` gets a thin space) or `\text{...}` (class `Ord`).
    Word {
        text: String,
        class: Class,
    },
    /// Horizontal space in em.
    Space(f64),
    /// Rows and columns of cells.
    Table {
        rows: Rows,
        kind: TableKind,
    },
    /// A coloured part (`\textcolor`, `\color`).
    Color {
        paint: Paint,
        body: Vec<Node>,
    },
    /// An accent glyph centred over its base (`\vec`, `\hat`, ...).
    Accent {
        accent: char,
        base: Box<Node>,
    },
    /// A rule over its base (`\overline`).
    Overline(Box<Node>),
    /// `\sqrt[degree]{body}`.
    Root {
        degree: Box<Node>,
        body: Box<Node>,
    },
    /// `\binom{n}{k}`: a stack in growing parentheses.
    Binom(Box<Node>, Box<Node>),
    /// `\underbrace` (`over: false`) or `\overbrace`. A `_` (`^`) script on
    /// it is set centred below (above) the brace.
    HBrace {
        body: Box<Node>,
        over: bool,
    },
    /// A mark drawn with its body: `\cancel`, `\bcancel`, `\xcancel`,
    /// `\boxed`.
    Marked {
        mark: Mark,
        body: Box<Node>,
    },
    /// `\part{name}{body}`: a named part of the formula, for clips to
    /// address. It lays out exactly as its body would without it.
    Part {
        name: String,
        body: Box<Node>,
    },
    /// `\overset{small}{base}` (`over: true`, also `\stackrel`) or
    /// `\underset{small}{base}`: `small` set as a limit on `base`, which
    /// keeps its class (so `\stackrel{def}{=}` is still a relation).
    Stacked {
        over: bool,
        small: Box<Node>,
        base: Box<Node>,
    },
}

/// What `\cancel` and its relatives draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// `\cancel`: a stroke up to the right.
    Cancel,
    /// `\bcancel`: a stroke down to the right.
    BCancel,
    /// `\xcancel`: both.
    XCancel,
    /// `\boxed`: a frame around it.
    Boxed,
}

/// A math alphabet (`\mathbf`, `\mathbb`, ...): which Unicode
/// mathematical alphanumeric symbols letters (and digits, and Greek in the
/// bold ones) are set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alphabet {
    Bold,
    Italic,
    BoldItalic,
    Script,
    Fraktur,
    DoubleStruck,
    SansSerif,
    Monospace,
}

impl Alphabet {
    /// The alphabet a command selects.
    pub fn of(command: &str) -> Option<Alphabet> {
        Some(match command {
            "mathbf" => Alphabet::Bold,
            "mathit" => Alphabet::Italic,
            "boldsymbol" | "bm" => Alphabet::BoldItalic,
            "mathcal" | "mathscr" => Alphabet::Script,
            "mathfrak" => Alphabet::Fraktur,
            "mathbb" => Alphabet::DoubleStruck,
            "mathsf" => Alphabet::SansSerif,
            "mathtt" => Alphabet::Monospace,
            _ => return None,
        })
    }

    /// An ASCII letter or digit in this alphabet, or `None` where the
    /// alphabet (or the bundled font) has no such letter: script has
    /// capitals only. Other characters are returned unchanged.
    pub fn letter(self, c: char) -> Option<char> {
        use Alphabet::*;
        let shifted = |base: u32, first: char| char::from_u32(base + (c as u32 - first as u32));
        match c {
            'A'..='Z' => {
                // Letters Unicode encoded before the mathematical block.
                let hole = match (self, c) {
                    (Script, 'B') => Some('\u{212C}'),
                    (Script, 'E') => Some('\u{2130}'),
                    (Script, 'F') => Some('\u{2131}'),
                    (Script, 'H') => Some('\u{210B}'),
                    (Script, 'I') => Some('\u{2110}'),
                    (Script, 'L') => Some('\u{2112}'),
                    (Script, 'M') => Some('\u{2133}'),
                    (Script, 'R') => Some('\u{211B}'),
                    (Fraktur, 'C') => Some('\u{212D}'),
                    (Fraktur, 'H') => Some('\u{210C}'),
                    (Fraktur, 'I') => Some('\u{2111}'),
                    (Fraktur, 'R') => Some('\u{211C}'),
                    (Fraktur, 'Z') => Some('\u{2128}'),
                    (DoubleStruck, 'C') => Some('\u{2102}'),
                    (DoubleStruck, 'H') => Some('\u{210D}'),
                    (DoubleStruck, 'N') => Some('\u{2115}'),
                    (DoubleStruck, 'P') => Some('\u{2119}'),
                    (DoubleStruck, 'Q') => Some('\u{211A}'),
                    (DoubleStruck, 'R') => Some('\u{211D}'),
                    (DoubleStruck, 'Z') => Some('\u{2124}'),
                    _ => None,
                };
                if hole.is_some() {
                    return hole;
                }
                let base = match self {
                    Bold => 0x1D400,
                    Italic => 0x1D434,
                    BoldItalic => 0x1D468,
                    Script => 0x1D49C,
                    Fraktur => 0x1D504,
                    DoubleStruck => 0x1D538,
                    SansSerif => 0x1D5A0,
                    Monospace => 0x1D670,
                };
                shifted(base, 'A')
            }
            'a'..='z' => {
                let base = match self {
                    Italic => return Some(math_italic(c)),
                    Script => return None,
                    Bold => 0x1D41A,
                    BoldItalic => 0x1D482,
                    Fraktur => 0x1D51E,
                    DoubleStruck => 0x1D552,
                    SansSerif => 0x1D5BA,
                    Monospace => 0x1D68A,
                };
                shifted(base, 'a')
            }
            '0'..='9' => match self {
                Bold | BoldItalic => shifted(0x1D7CE, '0'),
                DoubleStruck => shifted(0x1D7D8, '0'),
                SansSerif => shifted(0x1D7E2, '0'),
                Monospace => shifted(0x1D7F6, '0'),
                _ => Some(c),
            },
            _ => Some(c),
        }
    }

    /// A Greek letter or `\nabla` in a bold alphabet (other alphabets leave
    /// it as it is).
    pub fn symbol(self, c: char) -> char {
        let bold = match self {
            Alphabet::Bold => false,
            Alphabet::BoldItalic => true,
            _ => return c,
        };
        let u = c as u32;
        let mapped = match u {
            // Math italic Greek: bold upright is 0x3A below, bold italic above.
            0x1D6E2..=0x1D71B => {
                if bold {
                    u + 0x3A
                } else {
                    u - 0x3A
                }
            }
            // Upright capitals (as `\Gamma` gives them).
            0x0391..=0x03A9 => (if bold { 0x1D71C } else { 0x1D6A8 }) + (u - 0x0391),
            0x2207 => {
                if bold {
                    0x1D735
                } else {
                    0x1D6C1
                }
            }
            _ => u,
        };
        char::from_u32(mapped).unwrap_or(c)
    }
}

/// Accent commands and the combining characters they draw.
pub const ACCENTS: &[(&str, char)] = &[
    ("vec", '\u{20D7}'),
    ("hat", '\u{0302}'),
    ("bar", '\u{0304}'),
    ("dot", '\u{0307}'),
    ("ddot", '\u{0308}'),
    ("tilde", '\u{0303}'),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexError {
    pub message: String,
    /// Byte offset into the source.
    /// Byte offset into the source, when the error has one place.
    pub offset: Option<usize>,
}

impl fmt::Display for TexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.offset {
            Some(offset) => write!(f, "{} (at offset {offset})", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for TexError {}

/// Mathematical italic for a Latin letter (`h` is the Planck constant).
pub fn math_italic(c: char) -> char {
    match c {
        'h' => '\u{210E}',
        'a'..='z' => char::from_u32(0x1D44E + (c as u32 - 'a' as u32)).unwrap_or(c),
        'A'..='Z' => char::from_u32(0x1D434 + (c as u32 - 'A' as u32)).unwrap_or(c),
        _ => c,
    }
}

const GREEK_LOWER: &[(&str, u32)] = &[
    ("alpha", 0x1D6FC),
    ("beta", 0x1D6FD),
    ("gamma", 0x1D6FE),
    ("delta", 0x1D6FF),
    ("epsilon", 0x1D716),
    ("varepsilon", 0x1D700),
    ("zeta", 0x1D701),
    ("eta", 0x1D702),
    ("theta", 0x1D703),
    ("vartheta", 0x1D717),
    ("iota", 0x1D704),
    ("kappa", 0x1D705),
    ("lambda", 0x1D706),
    ("mu", 0x1D707),
    ("nu", 0x1D708),
    ("xi", 0x1D709),
    ("pi", 0x1D70B),
    ("rho", 0x1D70C),
    ("sigma", 0x1D70E),
    ("tau", 0x1D70F),
    ("upsilon", 0x1D710),
    ("phi", 0x1D719),
    ("varphi", 0x1D711),
    ("chi", 0x1D712),
    ("psi", 0x1D713),
    ("omega", 0x1D714),
    ("varkappa", 0x1D718),
    ("varpi", 0x1D71B),
    ("varrho", 0x1D71A),
    ("varsigma", 0x1D70D),
];

const GREEK_UPPER: &[(&str, char)] = &[
    ("Gamma", 'Γ'),
    ("Delta", 'Δ'),
    ("Theta", 'Θ'),
    ("Lambda", 'Λ'),
    ("Xi", 'Ξ'),
    ("Pi", 'Π'),
    ("Sigma", 'Σ'),
    ("Upsilon", 'Υ'),
    ("Phi", 'Φ'),
    ("Psi", 'Ψ'),
    ("Omega", 'Ω'),
];

const SYMBOLS: &[(&str, char, Class)] = &[
    ("cdot", '\u{22C5}', Class::Bin),
    ("times", '\u{00D7}', Class::Bin),
    ("div", '\u{00F7}', Class::Bin),
    ("pm", '\u{00B1}', Class::Bin),
    ("mp", '\u{2213}', Class::Bin),
    ("circ", '\u{2218}', Class::Bin),
    ("cup", '\u{222A}', Class::Bin),
    ("cap", '\u{2229}', Class::Bin),
    ("setminus", '\u{2216}', Class::Bin),
    ("triangle", '\u{25B3}', Class::Ord),
    ("oplus", '\u{2295}', Class::Bin),
    ("otimes", '\u{2297}', Class::Bin),
    ("odot", '\u{2299}', Class::Bin),
    ("leq", '\u{2264}', Class::Rel),
    ("le", '\u{2264}', Class::Rel),
    ("geq", '\u{2265}', Class::Rel),
    ("ge", '\u{2265}', Class::Rel),
    ("neq", '\u{2260}', Class::Rel),
    ("ne", '\u{2260}', Class::Rel),
    ("approx", '\u{2248}', Class::Rel),
    ("equiv", '\u{2261}', Class::Rel),
    ("sim", '\u{223C}', Class::Rel),
    ("propto", '\u{221D}', Class::Rel),
    ("to", '\u{2192}', Class::Rel),
    ("rightarrow", '\u{2192}', Class::Rel),
    ("leftarrow", '\u{2190}', Class::Rel),
    ("Rightarrow", '\u{21D2}', Class::Rel),
    ("Leftarrow", '\u{21D0}', Class::Rel),
    ("iff", '\u{21D4}', Class::Rel),
    ("mapsto", '\u{21A6}', Class::Rel),
    ("in", '\u{2208}', Class::Rel),
    ("notin", '\u{2209}', Class::Rel),
    ("subset", '\u{2282}', Class::Rel),
    ("subseteq", '\u{2286}', Class::Rel),
    ("infty", '\u{221E}', Class::Ord),
    ("partial", '\u{1D715}', Class::Ord),
    ("nabla", '\u{2207}', Class::Ord),
    ("prime", '\u{2032}', Class::Ord),
    ("forall", '\u{2200}', Class::Ord),
    ("exists", '\u{2203}', Class::Ord),
    ("emptyset", '\u{2205}', Class::Ord),
    ("varnothing", '\u{2300}', Class::Ord),
    ("ldots", '\u{2026}', Class::Ord),
    ("dots", '\u{2026}', Class::Ord),
    ("cdots", '\u{22EF}', Class::Ord),
    ("ell", '\u{2113}', Class::Ord),
    ("hbar", '\u{210F}', Class::Ord),
    // Dotless, for accents: \hat{\imath}.
    ("imath", '\u{1D6A4}', Class::Ord),
    ("jmath", '\u{1D6A5}', Class::Ord),
    ("{", '{', Class::Open),
    ("}", '}', Class::Close),
    ("lbrace", '{', Class::Open),
    ("rbrace", '}', Class::Close),
    ("langle", '\u{27E8}', Class::Open),
    ("rangle", '\u{27E9}', Class::Close),
    ("|", '\u{2016}', Class::Ord),
    ("vert", '|', Class::Ord),
    ("Vert", '\u{2016}', Class::Ord),
    // TeX's special characters, written with a backslash.
    ("%", '%', Class::Ord),
    ("$", '$', Class::Ord),
    ("&", '&', Class::Ord),
    ("#", '#', Class::Ord),
    ("_", '_', Class::Ord),
    // Binary operators.
    ("ast", '\u{2217}', Class::Bin),
    ("star", '\u{22C6}', Class::Bin),
    ("bullet", '\u{2219}', Class::Bin),
    ("wedge", '\u{2227}', Class::Bin),
    ("land", '\u{2227}', Class::Bin),
    ("vee", '\u{2228}', Class::Bin),
    ("lor", '\u{2228}', Class::Bin),
    ("dagger", '\u{2020}', Class::Bin),
    ("ddagger", '\u{2021}', Class::Bin),
    ("ominus", '\u{2296}', Class::Bin),
    ("oslash", '\u{2298}', Class::Bin),
    ("diamond", '\u{22C4}', Class::Bin),
    ("sqcup", '\u{2294}', Class::Bin),
    ("sqcap", '\u{2293}', Class::Bin),
    ("uplus", '\u{228E}', Class::Bin),
    // Relations.
    ("ll", '\u{226A}', Class::Rel),
    ("gg", '\u{226B}', Class::Rel),
    ("simeq", '\u{2243}', Class::Rel),
    ("cong", '\u{2245}', Class::Rel),
    ("perp", '\u{22A5}', Class::Rel),
    ("parallel", '\u{2225}', Class::Rel),
    ("nparallel", '\u{2226}', Class::Rel),
    ("mid", '\u{2223}', Class::Rel),
    ("nmid", '\u{2224}', Class::Rel),
    ("supset", '\u{2283}', Class::Rel),
    ("supseteq", '\u{2287}', Class::Rel),
    ("subsetneq", '\u{228A}', Class::Rel),
    ("supsetneq", '\u{228B}', Class::Rel),
    ("nsubseteq", '\u{2288}', Class::Rel),
    ("nsupseteq", '\u{2289}', Class::Rel),
    ("ni", '\u{220B}', Class::Rel),
    ("owns", '\u{220B}', Class::Rel),
    ("prec", '\u{227A}', Class::Rel),
    ("succ", '\u{227B}', Class::Rel),
    ("preceq", '\u{2AAF}', Class::Rel),
    ("succeq", '\u{2AB0}', Class::Rel),
    ("triangleq", '\u{225C}', Class::Rel),
    ("doteq", '\u{2250}', Class::Rel),
    ("asymp", '\u{224D}', Class::Rel),
    ("leqslant", '\u{2A7D}', Class::Rel),
    ("geqslant", '\u{2A7E}', Class::Rel),
    ("lesssim", '\u{2272}', Class::Rel),
    ("gtrsim", '\u{2273}', Class::Rel),
    ("vdash", '\u{22A2}', Class::Rel),
    ("dashv", '\u{22A3}', Class::Rel),
    ("models", '\u{22A8}', Class::Rel),
    ("nequiv", '\u{2262}', Class::Rel),
    ("nsim", '\u{2241}', Class::Rel),
    ("nleq", '\u{2270}', Class::Rel),
    ("ngeq", '\u{2271}', Class::Rel),
    ("nless", '\u{226E}', Class::Rel),
    ("ngtr", '\u{226F}', Class::Rel),
    ("coloneqq", '\u{2254}', Class::Rel),
    ("therefore", '\u{2234}', Class::Rel),
    ("because", '\u{2235}', Class::Rel),
    // Arrows.
    ("Leftrightarrow", '\u{21D4}', Class::Rel),
    ("leftrightarrow", '\u{2194}', Class::Rel),
    ("longrightarrow", '\u{27F6}', Class::Rel),
    ("longleftarrow", '\u{27F5}', Class::Rel),
    ("longleftrightarrow", '\u{27F7}', Class::Rel),
    ("Longrightarrow", '\u{27F9}', Class::Rel),
    ("Longleftarrow", '\u{27F8}', Class::Rel),
    ("Longleftrightarrow", '\u{27FA}', Class::Rel),
    ("longmapsto", '\u{27FC}', Class::Rel),
    ("gets", '\u{2190}', Class::Rel),
    ("uparrow", '\u{2191}', Class::Rel),
    ("downarrow", '\u{2193}', Class::Rel),
    ("updownarrow", '\u{2195}', Class::Rel),
    ("Uparrow", '\u{21D1}', Class::Rel),
    ("Downarrow", '\u{21D3}', Class::Rel),
    ("nearrow", '\u{2197}', Class::Rel),
    ("searrow", '\u{2198}', Class::Rel),
    ("swarrow", '\u{2199}', Class::Rel),
    ("nwarrow", '\u{2196}', Class::Rel),
    ("hookrightarrow", '\u{21AA}', Class::Rel),
    ("hookleftarrow", '\u{21A9}', Class::Rel),
    ("rightharpoonup", '\u{21C0}', Class::Rel),
    ("rightleftharpoons", '\u{21CC}', Class::Rel),
    ("twoheadrightarrow", '\u{21A0}', Class::Rel),
    ("nrightarrow", '\u{219B}', Class::Rel),
    ("nRightarrow", '\u{21CF}', Class::Rel),
    // Ordinary symbols.
    ("angle", '\u{2220}', Class::Ord),
    ("measuredangle", '\u{2221}', Class::Ord),
    ("square", '\u{25A1}', Class::Ord),
    ("blacksquare", '\u{25A0}', Class::Ord),
    ("checkmark", '\u{2713}', Class::Ord),
    ("aleph", '\u{2135}', Class::Ord),
    ("Re", '\u{211C}', Class::Ord),
    ("Im", '\u{2111}', Class::Ord),
    ("wp", '\u{2118}', Class::Ord),
    ("complement", '\u{2201}', Class::Ord),
    ("backslash", '\\', Class::Ord),
    ("neg", '\u{00AC}', Class::Ord),
    ("lnot", '\u{00AC}', Class::Ord),
    ("top", '\u{22A4}', Class::Ord),
    ("bot", '\u{22A5}', Class::Ord),
    ("vdots", '\u{22EE}', Class::Ord),
    ("ddots", '\u{22F1}', Class::Ord),
    ("dotsc", '\u{2026}', Class::Ord),
    ("dotsb", '\u{22EF}', Class::Ord),
    ("dotsm", '\u{22EF}', Class::Ord),
    ("nexists", '\u{2204}', Class::Ord),
    ("flat", '\u{266D}', Class::Ord),
    ("natural", '\u{266E}', Class::Ord),
    ("sharp", '\u{266F}', Class::Ord),
    ("clubsuit", '\u{2663}', Class::Ord),
    ("diamondsuit", '\u{2662}', Class::Ord),
    ("heartsuit", '\u{2661}', Class::Ord),
    ("spadesuit", '\u{2660}', Class::Ord),
    ("pounds", '\u{00A3}', Class::Ord),
    ("degree", '\u{00B0}', Class::Ord),
    ("colon", ':', Class::Punct),
    // Delimiters (they also grow after \left and \right).
    ("lfloor", '\u{230A}', Class::Open),
    ("rfloor", '\u{230B}', Class::Close),
    ("lceil", '\u{2308}', Class::Open),
    ("rceil", '\u{2309}', Class::Close),
    ("lvert", '|', Class::Open),
    ("rvert", '|', Class::Close),
    ("lVert", '\u{2016}', Class::Open),
    ("rVert", '\u{2016}', Class::Close),
    ("lbrack", '[', Class::Open),
    ("rbrack", ']', Class::Close),
];

/// Relations amsmath sets with a thick space on each side, beyond the
/// spacing a relation has anyway (`\implies` is `\;\Longrightarrow\;`).
const PADDED: &[(&str, char)] = &[("implies", '\u{27F9}'), ("impliedby", '\u{27F8}')];

/// What `\not` makes of the relation after it: the negated character.
const NEGATED: &[(&str, char, Class)] = &[
    ("=", '\u{2260}', Class::Rel),
    ("<", '\u{226E}', Class::Rel),
    (">", '\u{226F}', Class::Rel),
    ("in", '\u{2209}', Class::Rel),
    ("ni", '\u{220C}', Class::Rel),
    ("equiv", '\u{2262}', Class::Rel),
    ("subset", '\u{2284}', Class::Rel),
    ("supset", '\u{2285}', Class::Rel),
    ("subseteq", '\u{2288}', Class::Rel),
    ("supseteq", '\u{2289}', Class::Rel),
    ("leq", '\u{2270}', Class::Rel),
    ("le", '\u{2270}', Class::Rel),
    ("geq", '\u{2271}', Class::Rel),
    ("ge", '\u{2271}', Class::Rel),
    ("approx", '\u{2249}', Class::Rel),
    ("sim", '\u{2241}', Class::Rel),
    ("simeq", '\u{2244}', Class::Rel),
    ("cong", '\u{2247}', Class::Rel),
    ("mid", '\u{2224}', Class::Rel),
    ("parallel", '\u{2226}', Class::Rel),
    ("prec", '\u{2280}', Class::Rel),
    ("succ", '\u{2281}', Class::Rel),
    ("vdash", '\u{22AC}', Class::Rel),
    ("models", '\u{22AD}', Class::Rel),
    ("to", '\u{219B}', Class::Rel),
    ("rightarrow", '\u{219B}', Class::Rel),
    ("leftarrow", '\u{219A}', Class::Rel),
    ("Rightarrow", '\u{21CF}', Class::Rel),
    ("Leftrightarrow", '\u{21CE}', Class::Rel),
    ("exists", '\u{2204}', Class::Ord),
];

const BIG_OPS: &[(&str, char)] = &[
    ("sum", '\u{2211}'),
    ("prod", '\u{220F}'),
    ("int", '\u{222B}'),
    ("iint", '\u{222C}'),
    ("oint", '\u{222E}'),
    ("iiint", '\u{222D}'),
    ("coprod", '\u{2210}'),
    ("bigcup", '\u{22C3}'),
    ("bigcap", '\u{22C2}'),
    ("bigvee", '\u{22C1}'),
    ("bigwedge", '\u{22C0}'),
    ("bigoplus", '\u{2A01}'),
    ("bigotimes", '\u{2A02}'),
    ("bigodot", '\u{2A00}'),
    ("bigsqcup", '\u{2A06}'),
    ("biguplus", '\u{2A04}'),
];

/// Whether a big operator takes its limits above and below in display
/// style: all but the integrals, as in TeX.
pub fn takes_limits(op: char) -> bool {
    !matches!(op, '\u{222B}'..='\u{222E}')
}

const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "log", "ln", "exp", "lim", "max", "min", "sup", "inf", "det", "gcd", "deg", "dim", "arg", "Pr",
    "ker", "hom", "lg", "coth",
];

const SPACES: &[(&str, f64)] = &[
    (",", 3.0 / 18.0),
    (":", 4.0 / 18.0),
    (">", 4.0 / 18.0),
    (";", 5.0 / 18.0),
    ("!", -3.0 / 18.0),
    (" ", 1.0 / 3.0),
    ("quad", 1.0),
    ("qquad", 2.0),
    ("enspace", 0.5),
    ("thinspace", 3.0 / 18.0),
    ("medspace", 4.0 / 18.0),
    ("thickspace", 5.0 / 18.0),
    ("negthinspace", -3.0 / 18.0),
    ("negmedspace", -4.0 / 18.0),
    ("negthickspace", -5.0 / 18.0),
];

/// Class of a plain character.
fn char_class(c: char) -> Class {
    match c {
        '+' | '*' | '\u{2212}' => Class::Bin,
        '=' | '<' | '>' | ':' => Class::Rel,
        ',' | ';' => Class::Punct,
        '(' | '[' => Class::Open,
        ')' | ']' | '!' | '?' => Class::Close,
        _ => Class::Ord,
    }
}

/// Every command name the parser understands, for hints.
pub fn commands() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = vec![
        "frac",
        "dfrac",
        "tfrac",
        "sqrt",
        "left",
        "right",
        "text",
        "mathrm",
        "operatorname",
        "textcolor",
        "color",
        "begin",
        "end",
        "overline",
        "binom",
        "dbinom",
        "tbinom",
        "underbrace",
        "overbrace",
        "cancel",
        "bcancel",
        "xcancel",
        "boxed",
        "overset",
        "underset",
        "stackrel",
        "mathbf",
        "mathit",
        "boldsymbol",
        "bm",
        "mathcal",
        "mathscr",
        "mathfrak",
        "mathbb",
        "mathsf",
        "mathtt",
        "part",
        "textrm",
        "textup",
        "textnormal",
        "mbox",
        "not",
        "bmod",
    ];
    all.extend(PADDED.iter().map(|(n, _)| *n));
    all.extend(ACCENTS.iter().map(|(n, _)| *n));
    all.extend(GREEK_LOWER.iter().map(|(n, _)| *n));
    all.extend(GREEK_UPPER.iter().map(|(n, _)| *n));
    all.extend(
        SYMBOLS
            .iter()
            .map(|(n, _, _)| *n)
            .filter(|n| n.chars().all(char::is_alphabetic)),
    );
    all.extend(BIG_OPS.iter().map(|(n, _)| *n));
    all.extend(FUNCTIONS);
    all.extend(
        SPACES
            .iter()
            .map(|(n, _)| *n)
            .filter(|n| n.chars().all(char::is_alphabetic)),
    );
    all
}

/// Every command that stands alone (a symbol, an operator, a function name
/// or a space), with its backslash: each must lay out with the bundled font.
pub fn standalone() -> Vec<String> {
    let names = GREEK_LOWER
        .iter()
        .map(|(n, _)| *n)
        .chain(GREEK_UPPER.iter().map(|(n, _)| *n))
        .chain(SYMBOLS.iter().map(|(n, _, _)| *n))
        .chain(BIG_OPS.iter().map(|(n, _)| *n))
        .chain(FUNCTIONS.iter().copied())
        .chain(SPACES.iter().map(|(n, _)| *n))
        .chain(PADDED.iter().map(|(n, _)| *n))
        .chain(["bmod"]);
    let mut all: Vec<String> = names.map(|n| format!("\\{n}")).collect();
    all.extend(NEGATED.iter().map(|(n, _, _)| {
        if n.chars().all(|c| c.is_ascii_alphabetic()) {
            format!("\\not\\{n}")
        } else {
            format!("\\not{n}")
        }
    }));
    all
}

/// Commands people reach for that the parser does not have, with what to
/// write instead. Nothing here is drawn as an approximation: each is
/// refused, and the hint says what is supported.
const INSTEAD: &[(&[&str], &str)] = &[
    (
        &[
            "displaystyle",
            "textstyle",
            "scriptstyle",
            "scriptscriptstyle",
        ],
        "style switches are not supported: a formula is set in display style already, so leave it out",
    ),
    (
        &[
            "big", "Big", "bigg", "Bigg", "bigl", "bigr", "Bigl", "Bigr", "biggl", "biggr",
            "Biggl", "Biggr", "bigm", "Bigm",
        ],
        "fixed-size delimiters are not supported: write \\left( ... \\right), which grows to fit, or plain ( )",
    ),
    (
        &["middle"],
        "only \\left and \\right grow: write a plain | or \\mid between them",
    ),
    (
        &["widehat", "widetilde", "overrightarrow", "overleftarrow"],
        "wide accents are not supported: write \\hat{x}, \\tilde{x} or \\vec{v} over one letter, or \\overline{AB}",
    ),
    (
        &["underline"],
        "not supported: \\overline{x}, \\boxed{x} and \\underbrace{x}_{...} are",
    ),
    (
        &[
            "phantom", "hphantom", "vphantom", "hspace", "hskip", "kern", "mkern", "mskip",
        ],
        "not supported: space a formula with \\, \\: \\; \\quad or \\qquad",
    ),
    (
        &["limits", "nolimits"],
        "not supported: \\sum, \\prod, \\bigcup and \\lim take their limits above and below already, so leave it out",
    ),
    (
        &["pmod", "mod", "pod"],
        "not supported: write a \\bmod n, or (\\mathrm{mod}\\ n)",
    ),
    (
        &[
            "textbf", "textit", "textsf", "texttt", "emph", "bf", "it", "rm", "bold",
        ],
        "not supported: \\mathbf{x}, \\mathit{x}, \\mathsf{x} and \\mathtt{x} style symbols, and \\text{...} sets upright words; for bold or italic words use a `text` node",
    ),
    (
        &["tag", "label", "nonumber", "notag", "eqref", "ref"],
        "equation numbers and labels are not supported: leave it out",
    ),
    (
        &["liminf", "limsup"],
        "not supported: write \\operatorname{lim inf} or \\operatorname{lim sup}",
    ),
    (
        &["substack", "atop", "over", "choose"],
        "not supported: write \\frac{a}{b}, \\binom{n}{k} or \\overset{a}{b}",
    ),
    (
        &["cfrac", "sfrac", "nicefrac"],
        "not supported: write \\frac{a}{b}",
    ),
    (
        &["mathbbm", "mathds", "Bbb"],
        "not supported: write \\mathbb{R}",
    ),
    (
        &["newline", "linebreak", "cr"],
        "not supported: \\\\ starts a new row",
    ),
    (
        &["hline", "cline", "toprule", "midrule", "bottomrule"],
        "not supported in a formula: a `table` node draws ruled tables",
    ),
    (&["euro"], "not supported: write \\text{€}"),
];

/// The commands nearest to an unknown one (a slip of a letter or two).
fn nearest(name: &str) -> Vec<&'static str> {
    fn distance(a: &str, b: &str) -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.iter().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = (diagonal + usize::from(ca != cb))
                    .min(above + 1)
                    .min(row[j] + 1);
                diagonal = above;
            }
        }
        row[b.len()]
    }
    let limit = if name.chars().count() <= 4 { 1 } else { 2 };
    let mut found: Vec<(usize, &'static str)> = commands()
        .into_iter()
        .filter_map(|c| {
            let d = distance(&name.to_lowercase(), &c.to_lowercase());
            (d <= limit).then_some((d, c))
        })
        .collect();
    found.sort();
    found.dedup();
    found.into_iter().take(4).map(|(_, c)| c).collect()
}

/// What to do about a formula that does not parse, from its error message:
/// for an unknown command, what to write instead or the nearest names.
pub fn hint(message: &str) -> String {
    let general = "formulas are a subset of TeX math, e.g. \\frac{a}{b}, x^{2}, \\sqrt{x}, \\sum_{i=1}^{n}; words need \\text{...}; in JSON, double every backslash";
    let unknown = message
        .split_once("unknown command `\\")
        .and_then(|(_, rest)| rest.split_once('`'))
        .map(|(name, _)| name);
    let Some(name) = unknown else {
        return general.to_owned();
    };
    if let Some((_, instead)) = INSTEAD.iter().find(|(names, _)| names.contains(&name)) {
        return format!("`\\{name}`: {instead}");
    }
    let near = nearest(name);
    if near.is_empty() {
        format!("`\\{name}` is not one of the supported commands; {general}")
    } else {
        format!(
            "did you mean {}? {general}",
            near.iter()
                .map(|c| format!("\\{c}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

const MAX_DEPTH: usize = 64;

struct Parser<'s> {
    src: &'s str,
    pos: usize,
    depth: usize,
    /// The math alphabet in force (`\mathbb{...}`), with its command name.
    alphabet: Option<(Alphabet, &'s str)>,
    /// Inside `\sqrt[...]`: a `]` ends the list.
    bracket: usize,
    /// Part names so far (`\part{name}{...}`), which must be unique.
    parts: Vec<String>,
}

impl<'s> Parser<'s> {
    fn error<T>(&self, message: impl Into<String>, offset: usize) -> Result<T, TexError> {
        Err(TexError {
            message: message.into(),
            offset: Some(offset),
        })
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_space(&mut self) {
        while self.peek() == Some(' ') {
            self.bump();
        }
    }

    /// After a backslash: a run of letters, or one other character.
    fn command_name(&mut self) -> Result<&'s str, TexError> {
        let start = self.pos;
        match self.peek() {
            Some(c) if c.is_ascii_alphabetic() => {
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.bump();
                }
            }
            Some(_) => {
                self.bump();
            }
            None => return self.error("a lone `\\` at the end", start - 1),
        }
        Ok(&self.src[start..self.pos])
    }

    /// At `&`, `\\` or `\end`: the end of a table cell, row or body.
    fn at_cell_end(&self) -> bool {
        let rest = &self.src[self.pos..];
        rest.starts_with('&') || rest.starts_with("\\\\") || starts_with_command(rest, "end")
    }

    /// A list of atoms up to `}`, `\right`, the end of a table cell, or the
    /// end. `{\color{red} ...}` colours the rest of the list.
    fn list(&mut self) -> Result<Vec<Node>, TexError> {
        let mut nodes = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                None | Some('}') => return Ok(nodes),
                Some(']') if self.bracket > 0 => return Ok(nodes),
                Some('\\') if starts_with_command(&self.src[self.pos..], "right") => {
                    return Ok(nodes);
                }
                _ if self.at_cell_end() => return Ok(nodes),
                _ => {}
            }
            if starts_with_command(&self.src[self.pos..], "color") {
                let start = self.pos;
                self.pos += "\\color".len();
                let paint = self.color_argument(start)?;
                let body = self.list()?;
                nodes.push(Node::Color { paint, body });
                return Ok(nodes);
            }
            let rest = &self.src[self.pos..];
            if let Some((name, ch)) = PADDED.iter().find(|(n, _)| starts_with_command(rest, n)) {
                self.pos += 1 + name.len();
                let thick = Node::Space(5.0 / 18.0);
                nodes.extend([
                    thick.clone(),
                    Node::Char {
                        ch: *ch,
                        class: Class::Rel,
                    },
                    thick,
                ]);
                continue;
            }
            let atom = self.atom()?;
            nodes.push(atom);
        }
    }

    /// Rows of cells: `&` separates cells, `\\` rows. Stops at `}`,
    /// `\end` or the end. A trailing `\\` adds no empty row.
    fn rows(&mut self) -> Result<Rows, TexError> {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        loop {
            row.push(self.list()?);
            self.skip_space();
            let rest = &self.src[self.pos..];
            if rest.starts_with('&') {
                self.pos += 1;
            } else if rest.starts_with("\\\\") {
                self.pos += 2;
                rows.push(std::mem::take(&mut row));
            } else {
                break;
            }
        }
        rows.push(row);
        if rows.len() > 1 && rows.last().is_some_and(|r| r.len() == 1 && r[0].is_empty()) {
            rows.pop();
        }
        Ok(rows)
    }

    /// An error if a list stopped at a table mark outside a table.
    fn stray_cell_end(&self) -> Result<(), TexError> {
        let rest = &self.src[self.pos..];
        if rest.starts_with('&') || rest.starts_with("\\\\") {
            return self.error(
                "`&` and `\\\\` work at the top level or inside \\begin{...} ... \\end{...}, not inside braces or \\left ... \\right",
                self.pos,
            );
        }
        if starts_with_command(rest, "end") {
            return self.error("`\\end` without a matching `\\begin`", self.pos);
        }
        Ok(())
    }

    /// `{colour}`: a colour name or `#rgb`, `#rrggbb` or `#rrggbbaa`.
    fn color_argument(&mut self, start: usize) -> Result<Paint, TexError> {
        let at = self.pos;
        let name = self.text_argument()?;
        Paint::parse(name.trim()).map_or_else(
            || {
                self.error(
                    format!("`{name}` is not a colour: use #rgb, #rrggbb, #rrggbbaa or one of white, black, red, green, blue, yellow, orange, purple, pink, teal, gray"),
                    if at > start { at } else { start },
                )
            },
            Ok,
        )
    }

    /// One atom with any scripts and primes attached.
    fn atom(&mut self) -> Result<Node, TexError> {
        let start = self.pos;
        let base = match self.peek() {
            Some('^' | '_') => Node::Group(Vec::new()),
            _ => self.primary()?,
        };
        let mut sup: Option<Node> = None;
        let mut sub: Option<Node> = None;
        let mut primes = 0u8;
        loop {
            self.skip_space();
            match self.peek() {
                Some('\'') => {
                    self.bump();
                    primes = primes.saturating_add(1);
                }
                Some('^') => {
                    let at = self.pos;
                    self.bump();
                    if sup.is_some() {
                        return self.error("double superscript: use braces, like x^{ab}", at);
                    }
                    sup = Some(self.argument()?);
                }
                Some('_') => {
                    let at = self.pos;
                    self.bump();
                    if sub.is_some() {
                        return self.error("double subscript: use braces, like x_{ab}", at);
                    }
                    sub = Some(self.argument()?);
                }
                _ => break,
            }
        }
        if sup.is_none() && sub.is_none() && primes == 0 {
            return Ok(base);
        }
        if matches!(base, Node::Group(ref v) if v.is_empty()) && start == self.pos {
            return self.error("a script needs something to attach to", start);
        }
        // Primes are superscripts, as in TeX: f' is f^{\prime} and f'^2 is
        // f^{\prime 2}. (The script-size prime glyph is drawn to sit there.)
        let sup = if primes > 0 {
            let mut parts: Vec<Node> = (0..primes)
                .map(|_| Node::Char {
                    ch: '\u{2032}',
                    class: Class::Ord,
                })
                .collect();
            parts.extend(sup);
            Some(if parts.len() == 1 {
                parts.remove(0)
            } else {
                Node::Group(parts)
            })
        } else {
            sup
        };
        Ok(Node::Scripts {
            base: Box::new(base),
            sup: sup.map(Box::new),
            sub: sub.map(Box::new),
        })
    }

    /// A script or command argument: one token or a `{...}` group.
    fn argument(&mut self) -> Result<Node, TexError> {
        self.skip_space();
        match self.peek() {
            None => self.error("missing argument", self.pos),
            Some('{') => self.group(),
            Some('^' | '_' | '}') => self.error("missing argument", self.pos),
            _ => self.primary(),
        }
    }

    fn group(&mut self) -> Result<Node, TexError> {
        let open = self.pos;
        self.bump(); // {
        if self.depth >= MAX_DEPTH {
            return self.error("formula is nested too deeply", open);
        }
        self.depth += 1;
        // A `]` inside braces belongs to them, even within `\sqrt[...]`.
        let bracket = std::mem::take(&mut self.bracket);
        let body = self.list();
        self.bracket = bracket;
        let body = body?;
        self.depth -= 1;
        self.stray_cell_end()?;
        if self.peek() != Some('}') {
            return self.error("unclosed `{`", open);
        }
        self.bump();
        Ok(Node::Group(body))
    }

    /// The raw text of a `{...}` argument (for `\text`).
    fn text_argument(&mut self) -> Result<&'s str, TexError> {
        self.skip_space();
        let open = self.pos;
        if self.peek() != Some('{') {
            return self.error("expected `{`", open);
        }
        self.bump();
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == '}' {
                let text = &self.src[start..self.pos];
                self.bump();
                return Ok(text);
            }
            if c == '{' || c == '\\' {
                return self.error("text arguments cannot contain `{` or commands", self.pos);
            }
            self.bump();
        }
        self.error("unclosed `{`", open)
    }

    /// The words of a `{...}` argument set upright (`\text`). TeX's special
    /// characters may be written with their backslash, as in text:
    /// `\%`, `\$`, `\&`, `\#`, `\_`, `\{`, `\}` and `\ `.
    fn text_words(&mut self) -> Result<String, TexError> {
        self.skip_space();
        let open = self.pos;
        if self.peek() != Some('{') {
            return self.error("expected `{`", open);
        }
        self.bump();
        let mut text = String::new();
        loop {
            let at = self.pos;
            match self.bump() {
                None => return self.error("unclosed `{`", open),
                Some('}') => return Ok(text),
                Some('\\') => match self.bump() {
                    Some(c @ ('%' | '$' | '&' | '#' | '_' | '{' | '}' | ' ')) => text.push(c),
                    _ => {
                        return self.error(
                            "text arguments cannot contain `{` or commands (only \\% \\$ \\& \\# \\_ \\{ \\} and `\\ `)",
                            at,
                        );
                    }
                },
                Some('{') => {
                    return self.error("text arguments cannot contain `{` or commands", at);
                }
                Some(c) => text.push(c),
            }
        }
    }

    fn delimiter(&mut self, which: &str, at: usize) -> Result<Option<char>, TexError> {
        self.skip_space();
        let pos = self.pos;
        match self.bump() {
            Some('.') => Ok(None),
            Some(c @ ('(' | ')' | '[' | ']' | '|' | '/')) => Ok(Some(c)),
            Some('<') => Ok(Some('\u{27E8}')),
            Some('>') => Ok(Some('\u{27E9}')),
            Some('\\') => {
                let name = self.command_name()?;
                match name {
                    "{" | "lbrace" => Ok(Some('{')),
                    "}" | "rbrace" => Ok(Some('}')),
                    "langle" => Ok(Some('\u{27E8}')),
                    "rangle" => Ok(Some('\u{27E9}')),
                    "|" | "Vert" | "lVert" | "rVert" => Ok(Some('\u{2016}')),
                    "vert" | "lvert" | "rvert" => Ok(Some('|')),
                    "lfloor" => Ok(Some('\u{230A}')),
                    "rfloor" => Ok(Some('\u{230B}')),
                    "lceil" => Ok(Some('\u{2308}')),
                    "rceil" => Ok(Some('\u{2309}')),
                    "lbrack" => Ok(Some('[')),
                    "rbrack" => Ok(Some(']')),
                    _ => self.error(format!("`\\{name}` is not a delimiter"), pos),
                }
            }
            _ => self.error(
                format!("`\\{which}` needs a delimiter such as ( [ | . or \\{{"),
                at,
            ),
        }
    }

    fn primary(&mut self) -> Result<Node, TexError> {
        // Every nested construct (`\sqrt\sqrt...`, `\left(\left(...`) passes
        // through here, so this bounds the recursion.
        if self.depth >= MAX_DEPTH {
            return self.error("formula is nested too deeply", self.pos);
        }
        self.depth += 1;
        let node = self.primary_inner();
        self.depth -= 1;
        node
    }

    fn primary_inner(&mut self) -> Result<Node, TexError> {
        let start = self.pos;
        let Some(c) = self.bump() else {
            return self.error("unexpected end", start);
        };
        Ok(match c {
            '{' => {
                self.pos = start;
                self.group()?
            }
            '\\' => self.command(start)?,
            '&' => return self.error("alignment (`&`) is not supported", start),
            '#' | '%' | '$' => {
                return self.error(
                    format!("`{c}` is special in TeX: write `\\{c}` for the character"),
                    start,
                );
            }
            // A tie is an interword space, as `\ ` is.
            '~' => Node::Space(1.0 / 3.0),
            '}' => return self.error("unmatched `}`", start),
            '-' => Node::Char {
                ch: '\u{2212}',
                class: Class::Bin,
            },
            '*' => Node::Char {
                ch: '\u{2217}',
                class: Class::Bin,
            },
            c if c.is_ascii_alphanumeric() && self.alphabet.is_some() => {
                let (alphabet, name) = self.alphabet.expect("checked");
                let Some(ch) = alphabet.letter(c) else {
                    return self.error(format!("`\\{name}` has capital letters only"), start);
                };
                Node::Char {
                    ch,
                    class: Class::Ord,
                }
            }
            c if c.is_ascii_alphabetic() => Node::Char {
                ch: math_italic(c),
                class: Class::Ord,
            },
            c => Node::Char {
                ch: c,
                class: char_class(c),
            },
        })
    }

    /// An argument set in a math alphabet.
    fn styled_argument(&mut self, alphabet: Alphabet, name: &'s str) -> Result<Node, TexError> {
        let outer = self.alphabet.replace((alphabet, name));
        let node = self.argument();
        self.alphabet = outer;
        node
    }

    /// A Greek letter or symbol from a command, in the alphabet in force.
    fn symbol(&self, ch: char) -> char {
        self.alphabet.map_or(ch, |(a, _)| a.symbol(ch))
    }

    fn command(&mut self, start: usize) -> Result<Node, TexError> {
        let name = self.command_name()?;
        if let Some((_, cp)) = GREEK_LOWER.iter().find(|(n, _)| *n == name) {
            return Ok(Node::Char {
                ch: self.symbol(char::from_u32(*cp).unwrap_or('?')),
                class: Class::Ord,
            });
        }
        if let Some((_, ch)) = GREEK_UPPER.iter().find(|(n, _)| *n == name) {
            return Ok(Node::Char {
                ch: self.symbol(*ch),
                class: Class::Ord,
            });
        }
        if let Some((_, ch, class)) = SYMBOLS.iter().find(|(n, _, _)| *n == name) {
            return Ok(Node::Char {
                ch: self.symbol(*ch),
                class: *class,
            });
        }
        if let Some(alphabet) = Alphabet::of(name) {
            return self.styled_argument(alphabet, name);
        }
        if let Some((_, ch)) = BIG_OPS.iter().find(|(n, _)| *n == name) {
            return Ok(Node::BigOp(*ch));
        }
        if let Some((_, em)) = SPACES.iter().find(|(n, _)| *n == name) {
            return Ok(Node::Space(*em));
        }
        if FUNCTIONS.contains(&name) {
            return Ok(upright_word(name, Class::Op));
        }
        match name {
            "frac" | "dfrac" | "tfrac" => {
                let num = self.argument()?;
                let den = self.argument()?;
                Ok(Node::Frac(Box::new(num), Box::new(den)))
            }
            "sqrt" => {
                self.skip_space();
                if self.peek() == Some('[') {
                    let open = self.pos;
                    self.bump();
                    self.bracket += 1;
                    let degree = self.list();
                    self.bracket -= 1;
                    let degree = degree?;
                    self.stray_cell_end()?;
                    if self.peek() != Some(']') {
                        return self.error("unclosed `[` in `\\sqrt[...]`", open);
                    }
                    self.bump();
                    return Ok(Node::Root {
                        degree: Box::new(Node::Group(degree)),
                        body: Box::new(self.argument()?),
                    });
                }
                Ok(Node::Sqrt(Box::new(self.argument()?)))
            }
            "binom" | "dbinom" | "tbinom" => {
                let n = self.argument()?;
                let k = self.argument()?;
                Ok(Node::Binom(Box::new(n), Box::new(k)))
            }
            "underbrace" | "overbrace" => Ok(Node::HBrace {
                body: Box::new(self.argument()?),
                over: name == "overbrace",
            }),
            "cancel" | "bcancel" | "xcancel" | "boxed" => {
                let mark = match name {
                    "cancel" => Mark::Cancel,
                    "bcancel" => Mark::BCancel,
                    "xcancel" => Mark::XCancel,
                    _ => Mark::Boxed,
                };
                Ok(Node::Marked {
                    mark,
                    body: Box::new(self.argument()?),
                })
            }
            "part" => {
                let at = self.pos;
                let name = self.text_argument()?.trim();
                let valid = name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !valid {
                    return self.error(
                        format!("`{name}` is not a part name: use letters, digits and `_`, starting with a letter, as in \\part{{rhs}}{{...}}"),
                        at,
                    );
                }
                if self.parts.iter().any(|p| p == name) {
                    return self.error(format!("the part `{name}` is named twice"), at);
                }
                self.parts.push(name.to_owned());
                Ok(Node::Part {
                    name: name.to_owned(),
                    body: Box::new(self.argument()?),
                })
            }
            "overset" | "underset" | "stackrel" => {
                let small = self.argument()?;
                let base = self.argument()?;
                Ok(Node::Stacked {
                    over: name != "underset",
                    small: Box::new(small),
                    base: Box::new(base),
                })
            }
            "left" => {
                let left = self.delimiter("left", start)?;
                let body = self.list()?;
                self.stray_cell_end()?;
                let at = self.pos;
                if !self.src[self.pos..].starts_with("\\right") {
                    return self.error("`\\left` without a matching `\\right`", start);
                }
                self.pos += "\\right".len();
                let right = self.delimiter("right", at)?;
                Ok(Node::Delimited { left, right, body })
            }
            "right" => self.error("`\\right` without a matching `\\left`", start),
            "text" | "mathrm" | "operatorname" | "textrm" | "textup" | "textnormal" | "mbox" => {
                let text = self.text_words()?;
                let class = if name == "operatorname" {
                    Class::Op
                } else {
                    Class::Ord
                };
                Ok(upright_word(&text, class))
            }
            // `\not` strikes the relation after it: the negated character.
            "not" => {
                self.skip_space();
                let at = self.pos;
                let target = if self.peek() == Some('\\') {
                    self.bump();
                    self.command_name()?
                } else {
                    self.bump();
                    &self.src[at..self.pos]
                };
                match NEGATED.iter().find(|(n, _, _)| *n == target) {
                    Some((_, ch, class)) => Ok(Node::Char {
                        ch: *ch,
                        class: *class,
                    }),
                    None => self.error(
                        "`\\not` works before = < > and the relations \\in \\ni \\equiv \\subset \\supset \\subseteq \\supseteq \\leq \\geq \\approx \\sim \\simeq \\cong \\mid \\parallel \\prec \\succ \\vdash \\models \\to \\leftarrow \\Rightarrow \\Leftrightarrow \\exists",
                        at,
                    ),
                }
            }
            // A binary "mod", as in `a \bmod n`.
            "bmod" => Ok(upright_word("mod", Class::Bin)),
            // Where a list does not see them (as an argument), without the
            // extra space.
            _ if PADDED.iter().any(|(n, _)| *n == name) => {
                let ch = PADDED
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map_or(' ', |(_, c)| *c);
                Ok(Node::Char {
                    ch,
                    class: Class::Rel,
                })
            }
            "textcolor" => {
                let paint = self.color_argument(start)?;
                let body = self.argument()?;
                Ok(Node::Color {
                    paint,
                    body: vec![body],
                })
            }
            "begin" => self.environment(start),
            "overline" => Ok(Node::Overline(Box::new(self.argument()?))),
            _ if ACCENTS.iter().any(|(n, _)| *n == name) => {
                let accent = ACCENTS
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, c)| *c)
                    .unwrap_or(' ');
                Ok(Node::Accent {
                    accent,
                    base: Box::new(self.argument()?),
                })
            }
            "end" => self.error("`\\end` without a matching `\\begin`", start),
            _ => self.error(format!("unknown command `\\{name}`"), start),
        }
    }
}

impl Parser<'_> {
    /// `\begin{name} rows \end{name}`, after `\begin`.
    fn environment(&mut self, start: usize) -> Result<Node, TexError> {
        let name = self.text_argument()?;
        let kind = match name {
            "aligned" | "align" | "align*" | "split" => TableKind::Align,
            // One displayed formula: checked below, then set as if bare.
            "gathered" | "gather" | "gather*" | "equation" | "equation*" => TableKind::Gather,
            "cases" => TableKind::Cases,
            "matrix" => TableKind::Matrix(None, None),
            "pmatrix" => TableKind::Matrix(Some('('), Some(')')),
            "bmatrix" => TableKind::Matrix(Some('['), Some(']')),
            "Bmatrix" => TableKind::Matrix(Some('{'), Some('}')),
            "vmatrix" => TableKind::Matrix(Some('|'), Some('|')),
            "Vmatrix" => TableKind::Matrix(Some('\u{2016}'), Some('\u{2016}')),
            _ => {
                return self.error(
                    format!("unknown environment `{name}`; use aligned, gathered, cases, matrix, pmatrix, bmatrix, Bmatrix, vmatrix or Vmatrix"),
                    start,
                );
            }
        };
        if self.depth >= MAX_DEPTH {
            return self.error("formula is nested too deeply", start);
        }
        self.depth += 1;
        let rows = self.rows()?;
        self.depth -= 1;
        self.skip_space();
        if !starts_with_command(&self.src[self.pos..], "end") {
            return self.error(
                format!("`\\begin{{{name}}}` without `\\end{{{name}}}`"),
                start,
            );
        }
        let at = self.pos;
        self.pos += "\\end".len();
        let end = self.text_argument()?;
        if end != name {
            return self.error(
                format!("`\\begin{{{name}}}` ends with `\\end{{{end}}}`"),
                at,
            );
        }
        if name.starts_with("equation") {
            // An equation is one formula, laid out exactly as without the
            // environment.
            let mut rows = rows;
            if rows.len() != 1 || rows[0].len() != 1 {
                return self.error(
                    format!(
                        "`{name}` holds one formula: use aligned (or gathered) for rows and `&`"
                    ),
                    start,
                );
            }
            return Ok(Node::Group(rows.remove(0).remove(0)));
        }
        Ok(Node::Table { rows, kind })
    }
}

/// Whether `rest` starts with the command `\name` (not a longer name).
fn starts_with_command(rest: &str, name: &str) -> bool {
    rest.strip_prefix('\\')
        .and_then(|r| r.strip_prefix(name))
        .is_some_and(|after| !after.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// Upright characters (function names, `\text`) as one atom.
fn upright_word(text: &str, class: Class) -> Node {
    Node::Word {
        text: text.to_owned(),
        class,
    }
}

/// Parse TeX math source.
pub fn parse(src: &str) -> Result<Vec<Node>, TexError> {
    // JSON turns "\theta", "\nu", "\frac", "\beta", "\rho" written with one
    // backslash into a tab, newline, form feed, backspace or return followed
    // by letters. Refuse control characters instead of drawing the wrong
    // formula.
    if let Some((offset, c)) = src.char_indices().find(|(_, c)| c.is_control()) {
        return Err(TexError {
            message: format!(
                "control character U+{:04X} in TeX source; in JSON, double every backslash (write \"\\\\theta\", not \"\\theta\")",
                c as u32
            ),
            offset: Some(offset),
        });
    }
    let mut p = Parser {
        src,
        pos: 0,
        depth: 0,
        alphabet: None,
        bracket: 0,
        parts: Vec::new(),
    };
    // Rows and `&` at the top level make an aligned table.
    let mut rows = p.rows()?;
    p.skip_space();
    match p.peek() {
        None => {}
        Some('}') => return p.error("unmatched `}`", p.pos),
        Some(_) if starts_with_command(&p.src[p.pos..], "end") => {
            return p.error("`\\end` without a matching `\\begin`", p.pos);
        }
        Some(_) => return p.error("`\\right` without a matching `\\left`", p.pos),
    }
    if rows.len() == 1 && rows[0].len() == 1 {
        return Ok(rows.remove(0).remove(0));
    }
    Ok(vec![Node::Table {
        rows,
        kind: TableKind::Align,
    }])
}
