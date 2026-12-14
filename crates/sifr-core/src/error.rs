//! Error types.

use crate::document::{Id, SCHEMA_VERSION};

/// Why a document is not valid. Validation stops at the first problem.
///
/// `at` fields name the place in the document, e.g. ``node `dot` prop `pos` ``.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ValidationError {
    #[error("unsupported schema version {found} (this build reads {SCHEMA_VERSION})")]
    Schema { found: u32 },
    #[error("fps must be at least 1")]
    Fps,
    #[error("invalid id `{0}`: ids must match [A-Za-z_][A-Za-z0-9_]*")]
    InvalidId(String),
    #[error("id `{0}` is reserved for a built-in constant")]
    ReservedId(String),
    /// The message says which two things share the id.
    #[error("duplicate id: {0}")]
    DuplicateId(String),
    #[error("{at}: unknown node type `{ty}`")]
    UnknownNodeType { at: String, ty: String },
    #[error("{at}: node type `{ty}` has no property `{prop}`")]
    UnknownProp {
        at: String,
        ty: String,
        prop: String,
    },
    #[error("{at}: required property is missing")]
    MissingProp { at: String },
    #[error("{at}: unknown node `{id}`")]
    UnknownNode { at: String, id: String },
    #[error("{at}: unknown param `{id}`")]
    UnknownParam { at: String, id: String },
    #[error("{at}: unknown beat `{id}`")]
    UnknownBeat { at: String, id: String },
    #[error("{at}: expected {expected}, found {found}")]
    TypeMismatch {
        at: String,
        expected: String,
        found: String,
    },
    /// A parse or type error inside an expression.
    #[error("{at}: {message}")]
    Expr { at: String, message: String },
    /// A formula (TeX source) that does not parse or lay out.
    #[error("{at}: TeX: {message}")]
    Tex { at: String, message: String },
    /// Things that depend on each other in a loop (expressions, groups,
    /// attachments, clips placed by clips). The path starts and ends with
    /// the same property.
    #[error("cycle: {}", .0.join(" -> "))]
    Cycle(Vec<String>),
    #[error("{at}: value is not a finite number")]
    NonFinite { at: String },
    /// A clip names a part its formula does not have.
    #[error("{at}: formula `{node}` has no part `{part}`")]
    UnknownPart {
        at: String,
        node: String,
        part: String,
        known: Vec<String>,
    },
    /// A clip's cue names no word marked in a track's caption.
    #[error("{at}: no cue `{cue}`")]
    UnknownCue {
        at: String,
        cue: String,
        known: Vec<String>,
    },
    /// A clip placed `after` or `with` a clip its beat does not have.
    #[error("{at}: no clip `{id}` in beat `{beat}`")]
    UnknownClip {
        at: String,
        id: String,
        beat: String,
        /// The other clips of that beat.
        known: Vec<String>,
    },
    /// A track's caption whose delivery directions (`{whispers}`) do not
    /// parse: left open, empty, or mixed with a cue's brackets.
    #[error("{at}: {message}")]
    Caption { at: String, message: String },
    /// Anything else: bad clip ranges, overlapping tweens, and so on.
    #[error("{at}: {message}")]
    Invalid { at: String, message: String },
}

/// Why an operation could not be applied. The document is left unchanged.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OpError {
    #[error("no {kind} with id `{id}`")]
    NotFound { kind: &'static str, id: Id },
    #[error("id `{0}` is already in use")]
    DuplicateId(Id),
    #[error("index {index} is out of range (length {len})")]
    IndexOutOfRange { index: u32, len: usize },
    /// The operations applied, but the resulting document is invalid.
    #[error(transparent)]
    Invalid(#[from] ValidationError),
}

/// A failure while evaluating a valid document at a frame, such as a square
/// root of a negative number or a division by zero.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{}{message}", .at.as_ref().map(|at| format!("{at}: ")).unwrap_or_default())]
pub struct EvalError {
    pub at: Option<String>,
    pub message: String,
}

impl EvalError {
    pub fn new(message: impl Into<String>) -> Self {
        EvalError {
            at: None,
            message: message.into(),
        }
    }

    /// Attach a location, unless a more specific one is already set.
    pub fn at(mut self, at: impl FnOnce() -> String) -> Self {
        if self.at.is_none() {
            self.at = Some(at());
        }
        self
    }
}

/// Any error from the core's top-level functions.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Validation(#[from] ValidationError),
    #[error(transparent)]
    Op(#[from] OpError),
    #[error(transparent)]
    Eval(#[from] EvalError),
}

impl ValidationError {
    /// A stable, kebab-case code for tools to match on.
    pub fn code(&self) -> &'static str {
        match self {
            ValidationError::Schema { .. } => "schema-version",
            ValidationError::Fps => "invalid-fps",
            ValidationError::InvalidId(_) => "invalid-id",
            ValidationError::ReservedId(_) => "reserved-id",
            ValidationError::DuplicateId(_) => "duplicate-id",
            ValidationError::UnknownNodeType { .. } => "unknown-node-type",
            ValidationError::UnknownProp { .. } => "unknown-prop",
            ValidationError::MissingProp { .. } => "missing-prop",
            ValidationError::UnknownNode { .. } => "unknown-node",
            ValidationError::UnknownParam { .. } => "unknown-param",
            ValidationError::UnknownBeat { .. } => "unknown-beat",
            ValidationError::TypeMismatch { .. } => "type-mismatch",
            ValidationError::Expr { .. } => "expression",
            ValidationError::Tex { .. } => "tex",
            ValidationError::Cycle(_) => "cycle",
            ValidationError::NonFinite { .. } => "non-finite",
            ValidationError::UnknownPart { .. } => "unknown-part",
            ValidationError::UnknownCue { .. } => "unknown-cue",
            ValidationError::UnknownClip { .. } => "unknown-clip",
            ValidationError::Caption { .. } => "caption",
            ValidationError::Invalid { .. } => "invalid",
        }
    }

    /// Where in the document the problem is, if it has one place.
    pub fn at(&self) -> Option<&str> {
        match self {
            ValidationError::UnknownNodeType { at, .. }
            | ValidationError::UnknownProp { at, .. }
            | ValidationError::MissingProp { at }
            | ValidationError::UnknownNode { at, .. }
            | ValidationError::UnknownParam { at, .. }
            | ValidationError::UnknownBeat { at, .. }
            | ValidationError::TypeMismatch { at, .. }
            | ValidationError::Expr { at, .. }
            | ValidationError::Tex { at, .. }
            | ValidationError::NonFinite { at }
            | ValidationError::UnknownPart { at, .. }
            | ValidationError::UnknownCue { at, .. }
            | ValidationError::UnknownClip { at, .. }
            | ValidationError::Caption { at, .. }
            | ValidationError::Invalid { at, .. } => Some(at),
            _ => None,
        }
    }
}

/// One error in a uniform, serialisable shape, used by every tool surface
/// (CLI `--json`, WebAssembly, the preview overlay).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Problem {
    /// Stable kebab-case code, e.g. `unknown-node` or `json`.
    pub code: String,
    /// Where: e.g. ``node `dot` prop `pos` `` or `line 3, column 7`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    pub message: String,
    /// A suggestion for fixing it, such as the valid names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Problem {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Problem {
            code: code.to_owned(),
            at: None,
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| format!("{{\"code\":\"{}\"}}", self.code))
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "error[{}]: {}", self.code, self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, "\n  hint: {hint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Problem {}

impl From<&ValidationError> for Problem {
    fn from(e: &ValidationError) -> Self {
        Problem {
            code: e.code().to_owned(),
            at: e.at().map(str::to_owned),
            message: e.to_string(),
            hint: None,
        }
    }
}

impl From<&OpError> for Problem {
    fn from(e: &OpError) -> Self {
        match e {
            OpError::Invalid(v) => v.into(),
            OpError::NotFound { .. } => Problem::new("not-found", e.to_string()),
            OpError::DuplicateId(_) => Problem::new("duplicate-id", e.to_string()),
            OpError::IndexOutOfRange { .. } => Problem::new("index-out-of-range", e.to_string()),
        }
    }
}

impl From<&EvalError> for Problem {
    fn from(e: &EvalError) -> Self {
        Problem {
            code: "eval".into(),
            at: e.at.clone(),
            message: e.to_string(),
            hint: None,
        }
    }
}

impl From<&serde_json::Error> for Problem {
    fn from(e: &serde_json::Error) -> Self {
        Problem {
            code: "json".into(),
            at: Some(format!("line {}, column {}", e.line(), e.column())),
            message: e.to_string(),
            hint: None,
        }
    }
}

impl From<&Error> for Problem {
    fn from(e: &Error) -> Self {
        match e {
            Error::Validation(v) => v.into(),
            Error::Op(o) => o.into(),
            Error::Eval(v) => v.into(),
        }
    }
}
