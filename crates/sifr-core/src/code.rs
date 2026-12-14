//! Code blocks: source text set in the bundled monospaced face, coloured
//! by a small tokenizer per language, each line a formula part (`line1`,
//! `line2`, ...) so clips can bring lines in one by one or highlight them.

use crate::display::Paint;
use crate::document::Value;
use crate::font::mono;
use crate::scene::NodeState;
use crate::typeset::{Formula, FormulaPart, Item};

/// The languages the tokenizer knows.
pub const LANGUAGES: &[&str] = &[
    "plain",
    "rust",
    "python",
    "javascript",
    "typescript",
    "json",
    "c",
    "cpp",
    "java",
    "go",
    "bash",
];

/// What a piece of code is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Keyword,
    String,
    Number,
    Comment,
    Function,
    Type,
    Punct,
}

impl Kind {
    /// The colour of this kind of token; `None` for the node's own colour.
    fn paint(self) -> Option<Paint> {
        let hex = match self {
            Kind::Plain => return None,
            Kind::Keyword => "#f38fb6",
            Kind::String => "#a5dfa0",
            Kind::Number => "#f8b38a",
            Kind::Comment => "#7d8594",
            Kind::Function => "#8db8f8",
            Kind::Type => "#f3dca6",
            Kind::Punct => "#aab2c0",
        };
        Paint::parse(hex)
    }
}

fn keywords(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
            "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
            "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
            "trait", "true", "type", "unsafe", "use", "where", "while",
        ],
        "python" => &[
            "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
            "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
            "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise",
            "return", "try", "while", "with", "yield", "self",
        ],
        "javascript" => &[
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "debugger",
            "default",
            "delete",
            "do",
            "else",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "function",
            "if",
            "import",
            "in",
            "instanceof",
            "let",
            "new",
            "null",
            "of",
            "return",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "with",
            "yield",
        ],
        "typescript" => &[
            "abstract",
            "as",
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "declare",
            "default",
            "delete",
            "do",
            "else",
            "enum",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "function",
            "if",
            "implements",
            "import",
            "in",
            "instanceof",
            "interface",
            "let",
            "namespace",
            "new",
            "null",
            "of",
            "private",
            "protected",
            "public",
            "readonly",
            "return",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "type",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "yield",
        ],
        "c" => &[
            "auto", "break", "case", "char", "const", "continue", "default", "do", "double",
            "else", "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long",
            "register", "return", "short", "signed", "sizeof", "static", "struct", "switch",
            "typedef", "union", "unsigned", "void", "volatile", "while", "NULL",
        ],
        "cpp" => &[
            "auto",
            "bool",
            "break",
            "case",
            "catch",
            "char",
            "class",
            "const",
            "constexpr",
            "continue",
            "default",
            "delete",
            "do",
            "double",
            "else",
            "enum",
            "explicit",
            "extern",
            "false",
            "float",
            "for",
            "friend",
            "if",
            "inline",
            "int",
            "long",
            "namespace",
            "new",
            "nullptr",
            "operator",
            "private",
            "protected",
            "public",
            "return",
            "short",
            "signed",
            "sizeof",
            "static",
            "struct",
            "switch",
            "template",
            "this",
            "throw",
            "true",
            "try",
            "typedef",
            "typename",
            "union",
            "unsigned",
            "using",
            "virtual",
            "void",
            "volatile",
            "while",
        ],
        "java" => &[
            "abstract",
            "boolean",
            "break",
            "byte",
            "case",
            "catch",
            "char",
            "class",
            "continue",
            "default",
            "do",
            "double",
            "else",
            "enum",
            "extends",
            "false",
            "final",
            "finally",
            "float",
            "for",
            "if",
            "implements",
            "import",
            "instanceof",
            "int",
            "interface",
            "long",
            "new",
            "null",
            "package",
            "private",
            "protected",
            "public",
            "return",
            "short",
            "static",
            "super",
            "switch",
            "this",
            "throw",
            "throws",
            "true",
            "try",
            "var",
            "void",
            "while",
        ],
        "go" => &[
            "break",
            "case",
            "chan",
            "const",
            "continue",
            "default",
            "defer",
            "else",
            "fallthrough",
            "false",
            "for",
            "func",
            "go",
            "goto",
            "if",
            "import",
            "interface",
            "map",
            "nil",
            "package",
            "range",
            "return",
            "select",
            "struct",
            "switch",
            "true",
            "type",
            "var",
        ],
        "bash" => &[
            "case", "do", "done", "echo", "elif", "else", "esac", "exit", "export", "fi", "for",
            "function", "if", "in", "local", "return", "then", "while",
        ],
        "json" => &["true", "false", "null"],
        _ => &[],
    }
}

/// Built-in type names, coloured as types.
fn primitives(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &[
            "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
            "f32", "f64", "bool", "char", "str",
        ],
        "typescript" => &[
            "number", "string", "boolean", "any", "unknown", "never", "object",
        ],
        "go" => &[
            "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32",
            "uint64", "float32", "float64", "string", "bool", "byte", "rune", "error",
        ],
        "python" => &[
            "int", "float", "str", "bool", "list", "dict", "tuple", "set",
        ],
        _ => &[],
    }
}

/// The pieces of `src` with their kinds, as byte ranges in order; between
/// them is plain text (spaces, line breaks).
pub fn tokens(src: &str, language: &str) -> Vec<(Kind, std::ops::Range<usize>)> {
    let b = src.as_bytes();
    let n = b.len();
    let c_like = matches!(
        language,
        "rust" | "javascript" | "typescript" | "c" | "cpp" | "java" | "go"
    );
    let hash_comments = matches!(language, "python" | "bash");
    let single_quoted = matches!(language, "python" | "javascript" | "typescript" | "bash");
    let typed = !matches!(language, "plain" | "json" | "bash");
    let words = keywords(language);
    let mut out = Vec::new();
    let mut i = 0;
    let mut previous_word = String::new();
    while i < n {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if language == "plain" {
            let start = i;
            while i < n && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((Kind::Plain, start..i));
            continue;
        }
        let start = i;
        // Comments.
        if (c_like && src[i..].starts_with("//")) || (hash_comments && c == b'#') {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            out.push((Kind::Comment, start..i));
            continue;
        }
        if c_like && src[i..].starts_with("/*") {
            i = src[i + 2..].find("*/").map_or(n, |k| i + 2 + k + 2);
            out.push((Kind::Comment, start..i));
            continue;
        }
        // Strings (and Python's triple quotes).
        let quote = c == b'"'
            || (c == b'`' && matches!(language, "javascript" | "typescript"))
            || (c == b'\'' && single_quoted);
        // A character literal in Rust, C, C++, Java or Go ('a', '\n'), not
        // a lifetime ('a).
        let char_literal = c == b'\''
            && !single_quoted
            && src[i + 1..]
                .char_indices()
                .take(4)
                .any(|(k, ch)| ch == '\'' && k > 0);
        if quote || char_literal {
            let triple = language == "python"
                && (src[i..].starts_with("\"\"\"") || src[i..].starts_with("'''"));
            if triple {
                let close = &src[i..i + 3];
                i = src[i + 3..].find(close).map_or(n, |k| i + 3 + k + 3);
            } else {
                i += 1;
                while i < n && b[i] != c && (b[i] != b'\n' || c == b'`') {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(n);
            }
            // A JSON key is a string followed by a colon.
            let kind = if language == "json" && src[i..].trim_start().starts_with(':') {
                Kind::Type
            } else {
                Kind::String
            };
            out.push((kind, start..i));
            continue;
        }
        // Numbers.
        if c.is_ascii_digit() || (c == b'.' && i + 1 < n && b[i + 1].is_ascii_digit()) {
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            out.push((Kind::Number, start..i));
            continue;
        }
        // Words: keywords, functions, types, variables.
        if c.is_ascii_alphabetic() || c == b'_' || (c == b'$' && language == "bash") {
            i += 1;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            // Rust macros: `println!`.
            if language == "rust" && i < n && b[i] == b'!' {
                i += 1;
                out.push((Kind::Function, start..i));
                previous_word.clear();
                continue;
            }
            let word = &src[start..i];
            let next = src[i..].trim_start_matches([' ', '\t']).chars().next();
            let kind = if words.contains(&word) {
                Kind::Keyword
            } else if (primitives(language).contains(&word) && next != Some('(')) || c == b'$' {
                Kind::Type
            } else if next == Some('(')
                || matches!(previous_word.as_str(), "fn" | "def" | "function" | "func")
            {
                Kind::Function
            } else if typed
                && (word.starts_with(|ch: char| ch.is_ascii_uppercase())
                    || previous_word == "class")
            {
                Kind::Type
            } else {
                Kind::Plain
            };
            out.push((kind, start..i));
            previous_word = word.to_owned();
            continue;
        }
        // Anything else: one character of punctuation.
        let len = src[i..].chars().next().map_or(1, char::len_utf8);
        i += len;
        out.push((Kind::Punct, start..i));
    }
    out
}

/// The kind of every character of `src`, by byte index.
fn kinds(src: &str, language: &str) -> Vec<Kind> {
    let mut out = vec![Kind::Plain; src.len()];
    for (kind, range) in tokens(src, language) {
        for k in &mut out[range] {
            *k = kind;
        }
    }
    out
}

/// A code block: the node's `src` in the monospaced face, coloured for its
/// `language`, lines `1.35` em apart, centred on the math axis; with line
/// numbers in a gutter if `lineNumbers`, and a `background` panel.
pub fn layout(node: &NodeState) -> Option<Formula> {
    let text = |name| match node.prop(name) {
        Some(Value::Text(s)) => Some(s.as_str()),
        _ => None,
    };
    let src = text("src")?;
    let language = text("language").unwrap_or("plain");
    let tab = node
        .prop("tabSize")
        .and_then(Value::as_number)
        .map_or(4, |t| t.round().clamp(1.0, 16.0) as usize);
    let numbers = matches!(node.prop("lineNumbers"), Some(Value::Bool(true)));
    let background = text("background")
        .and_then(Paint::parse)
        .filter(|p| p.rgba[3] > 0.0);

    let font = mono();
    let advance = font.advance();
    let (ascent, descent) = font.extent();
    let leading = 1.35;
    let kinds = kinds(src, language);
    let lines: Vec<(usize, &str)> = {
        let mut at = 0;
        src.split('\n')
            .map(|line| {
                let start = at;
                at += line.len() + 1;
                (start, line.strip_suffix('\r').unwrap_or(line))
            })
            .collect()
    };
    let gutter = if numbers {
        lines.len().to_string().len() + 2
    } else {
        0
    };
    let dim = Paint::parse("#636b78");

    let mut f = Formula {
        width: 0.0,
        height: 0.0,
        depth: 0.0,
        items: Vec::new(),
        parts: Vec::new(),
    };
    let mut columns = 0usize;
    for (row, (start, line)) in lines.iter().enumerate() {
        let y = -(row as f64) * leading;
        let first = f.items.len();
        let glyph = |c: char, column: usize, color: Option<Paint>, items: &mut Vec<Item>| {
            if let Some(g) = font.glyph(c) {
                items.push(Item::Glyph {
                    glyph: g,
                    key: g,
                    x: column as f64 * advance,
                    y,
                    scale: 1.0,
                    color,
                });
            }
        };
        if numbers {
            let label = (row + 1).to_string();
            for (k, c) in label.chars().enumerate() {
                glyph(c, gutter - 2 - label.len() + k, dim, &mut f.items);
            }
        }
        let mut column = gutter;
        for (offset, c) in line.char_indices() {
            if c == '\t' {
                column += tab - (column - gutter) % tab;
                continue;
            }
            if !c.is_whitespace() {
                let kind = kinds.get(start + offset).copied().unwrap_or(Kind::Plain);
                glyph(c, column, kind.paint(), &mut f.items);
            }
            column += 1;
        }
        columns = columns.max(column);
        f.parts.push(FormulaPart {
            name: format!("line{}", row + 1),
            items: first..f.items.len(),
        });
    }
    let width = columns as f64 * advance;
    let top = ascent;
    let bottom = -((lines.len().max(1) - 1) as f64 * leading) - descent;
    // Centre the block on the math axis.
    let axis = crate::font::font().constants.axis_height;
    let dy = axis - (top + bottom) / 2.0;
    for item in &mut f.items {
        if let Item::Glyph { y, .. } = item {
            *y += dy;
        }
    }
    let pad = 0.6;
    if let Some(color) = background {
        // The panel goes first, behind the code; parts shift by one.
        f.items.insert(
            0,
            Item::Rule {
                x: -pad,
                y: bottom + dy - pad,
                w: width + 2.0 * pad,
                h: top - bottom + 2.0 * pad,
                color: Some(color),
            },
        );
        for p in &mut f.parts {
            p.items = p.items.start + 1..p.items.end + 1;
        }
    }
    f.width = width;
    f.height = top + dy;
    f.depth = -(bottom + dy);
    Some(f)
}
