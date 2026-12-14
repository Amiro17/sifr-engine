//! Sifr core: the scene document, its operations, validation, evaluation
//! and drawing.
//!
//! - [`document`]: the declarative scene document, the single source of truth.
//! - [`registry`]: node types as data (plug-in descriptors with draw functions).
//! - [`expr`]: the small, pure expression language.
//! - [`compile`]: validation, producing a [`Compiled`] document.
//! - [`ops`]: invertible operations, transactions, [`apply`] and undo.
//! - [`timeline`]: computed beat and clip timing.
//! - [`scene`]: `evaluate(document, frame)`, with no replay from frame 0.
//! - [`draw`]: scene state to display list, through each type's draw function.
//! - [`display`]: the display-list types handed to renderers.
//! - [`edit`]: edits at a frame, drag solving, adding and removing nodes.
//! - [`hit`]: picking and bounds on a display list.
//! - [`svg`]: display list to SVG.
//! - [`tex`], [`typeset`], [`font`]: TeX math parsing and layout with the
//!   bundled Latin Modern Math font, drawn as glyph outlines.
//! - [`session`]: an owned registry + document + history, shared by the
//!   WebAssembly bindings and the CLI.
//!
//! The core is deterministic and does no I/O, so it builds unchanged for
//! WebAssembly.

pub mod assets;
pub mod bend;
pub mod boolean;
pub mod captions;
pub mod catalogue;
pub mod charts;
pub mod code;
pub mod compile;
pub mod display;
pub mod document;
pub mod draw;
pub mod edit;
pub mod error;
pub mod expr;
pub mod fields;
pub mod figures;
pub mod font;
pub mod hit;
pub mod lens;
pub mod lint;
pub mod mathview;
pub mod mesh;
pub mod morph3d;
pub mod network;
pub mod ode;
pub mod ops;
pub mod registry;
pub mod scene;
pub mod session;
pub mod shape;
pub mod solids;
pub mod space;
pub mod svg;
pub mod svgfile;
pub mod tex;
pub mod text;
pub mod timeline;
pub mod typeset;
pub mod world;

pub use compile::{Compiled, compile, validate};
pub use display::{DisplayItem, DisplayList, Paint};
pub use document::{
    AudioTrack, Beat, Clip, ClipKind, Document, Ease, Id, MatchRule, Node, Param, Prop, PropPath,
    SCHEMA_VERSION, Value,
};
pub use error::{Error, EvalError, OpError, Problem, ValidationError};
pub use ops::{Applied, History, Op, Transaction, apply};
pub use registry::{NodeType, PropSpec, Registry, ValueType};
pub use scene::{EmphasisState, FunctionState, MorphState, NodeState, SceneState};
pub use session::{Info, Session};
pub use timeline::{ClipSpan, Timeline};

/// Validate `doc` and evaluate it at `frame`. To evaluate many frames,
/// [`compile`] once and call [`Compiled::evaluate`] for each.
pub fn evaluate(registry: &Registry, doc: &Document, frame: u32) -> Result<SceneState, Error> {
    Ok(compile(registry, doc)?.evaluate(frame)?)
}
