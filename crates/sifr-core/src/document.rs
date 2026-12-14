//! The scene document: the single source of truth for an animation.
//!
//! Everything here is plain data with a stable JSON form. Nothing in the
//! document is derived: beat start frames, tween start values and expression
//! results are all computed from it (see [`crate::scene`]).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// The schema version this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The most characters a document's `description` may have.
pub const MAX_DESCRIPTION: usize = 5000;

/// A stable identifier for a param, node, beat, clip or audio track.
///
/// Ids are identifiers (`[A-Za-z_][A-Za-z0-9_]*`) and unique across the whole
/// document. Expressions and clips refer to params and nodes by id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub String);

impl Id {
    pub fn new(id: impl Into<String>) -> Self {
        Id(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Id {
    fn from(id: &str) -> Self {
        Id(id.to_owned())
    }
}

impl PartialEq<str> for Id {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Id {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// True if `s` is a valid id / expression identifier.
pub fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A concrete value. In JSON: a number, an array of numbers, a string or a
/// boolean. A vector's length is its dimension tag (`[x, y]` is 2D,
/// `[x, y, z]` is 3D).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(f64),
    Vector(Vec<f64>),
    Text(String),
    Bool(bool),
}

impl Value {
    /// Human-readable type name, used in error messages.
    pub fn type_name(&self) -> String {
        match self {
            Value::Number(_) => "number".into(),
            Value::Vector(v) => format!("vec{}", v.len()),
            Value::Text(_) => "text".into(),
            Value::Bool(_) => "bool".into(),
        }
    }

    /// False if the value holds a NaN or an infinity.
    pub fn is_finite(&self) -> bool {
        match self {
            Value::Number(n) => n.is_finite(),
            Value::Vector(v) => v.iter().all(|n| n.is_finite()),
            Value::Text(_) | Value::Bool(_) => true,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_vector(&self) -> Option<&[f64]> {
        match self {
            Value::Vector(v) => Some(v),
            _ => None,
        }
    }

    /// Linear interpolation from `self` (t = 0) to `other` (t = 1). `None`
    /// if the two values are not numbers or vectors of the same dimension.
    pub fn lerp(&self, other: &Value, t: f64) -> Option<Value> {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => Some(Value::Number(a + (b - a) * t)),
            (Value::Vector(a), Value::Vector(b)) if a.len() == b.len() => Some(Value::Vector(
                a.iter().zip(b).map(|(a, b)| a + (b - a) * t).collect(),
            )),
            _ => None,
        }
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Number(n)
    }
}

impl<const N: usize> From<[f64; N]> for Value {
    fn from(v: [f64; N]) -> Self {
        Value::Vector(v.to_vec())
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.to_owned())
    }
}

/// A node property as written in the document: a constant, or an expression
/// (`{ "expr": "[a, a^2]" }`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Prop {
    Expr(ExprSource),
    Const(Value),
}

/// The JSON form of an expression-valued property: `{ "expr": "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExprSource {
    pub expr: String,
}

impl Prop {
    pub fn expr(source: impl Into<String>) -> Self {
        Prop::Expr(ExprSource {
            expr: source.into(),
        })
    }
}

impl<T: Into<Value>> From<T> for Prop {
    fn from(value: T) -> Self {
        Prop::Const(value.into())
    }
}

/// Address of something that holds a value: a param (`"a"`) or a node
/// property (`"dot.pos"`). Serialised as that string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum PropPath {
    Param(Id),
    NodeProp { node: Id, prop: String },
}

impl PropPath {
    pub fn param(id: &str) -> Self {
        PropPath::Param(Id::from(id))
    }

    pub fn node(node: &str, prop: &str) -> Self {
        PropPath::NodeProp {
            node: Id::from(node),
            prop: prop.to_owned(),
        }
    }
}

impl fmt::Display for PropPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PropPath::Param(id) => write!(f, "{id}"),
            PropPath::NodeProp { node, prop } => write!(f, "{node}.{prop}"),
        }
    }
}

impl FromStr for PropPath {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = s.split('.').collect();
        if !parts.iter().all(|p| is_identifier(p)) {
            return Err(format!("invalid property path `{s}`"));
        }
        match parts[..] {
            [param] => Ok(PropPath::param(param)),
            [node, prop] => Ok(PropPath::node(node, prop)),
            _ => Err(format!(
                "invalid property path `{s}`: expected `param` or `node.prop`"
            )),
        }
    }
}

impl TryFrom<String> for PropPath {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<PropPath> for String {
    fn from(path: PropPath) -> String {
        path.to_string()
    }
}

/// A named value that expressions can read and tweens can animate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Param {
    pub id: Id,
    /// Display name. Purely cosmetic: expressions use the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A number or a vector.
    pub value: Value,
}

/// An object in the scene. `ty` names a node type in the
/// [`Registry`](crate::registry::Registry), which declares the allowed props.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Node {
    pub id: Id,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub props: BTreeMap<String, Prop>,
}

/// A section of the timeline. Beats play in document order; a beat's start
/// frame is the sum of the lengths before it and is never stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Beat {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// On-screen text for this beat (subtitles), shown for the whole beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// Length in frames (at least 1).
    pub frames: u32,
    #[serde(default)]
    pub clips: Vec<Clip>,
}

/// Something that happens during a beat.
///
/// A clip covers `frames` frames starting `offset` frames into its beat; with
/// `frames` omitted it runs to the end of the beat, so it follows the beat
/// when the beat is resized. With an anchor (`after` or `with` another clip
/// of the same beat) its `offset` counts from that clip's end or start
/// instead, and may be negative.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "RawClip")]
pub struct Clip {
    pub id: Id,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<u32>,
    /// Start on a word of the narration instead of at `offset`:
    /// `"vo.slope"` is the cue `[slope]` in the caption of audio track
    /// `vo`. Without `frames` the clip lasts as long as the words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<String>,
    /// Start when this clip (of the same beat) ends, plus `offset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Id>,
    /// Start when this clip (of the same beat) starts, plus `offset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<Id>,
    #[serde(flatten)]
    pub kind: ClipKind,
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

/// Where an anchored clip counts its `offset` from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// The anchor clip's end (`after`).
    End,
    /// The anchor clip's start (`with`).
    Start,
}

impl Clip {
    /// The clip this one is placed by, and from which of its ends.
    pub fn anchor(&self) -> Option<(&Id, Anchor)> {
        match (&self.after, &self.with) {
            (Some(id), _) => Some((id, Anchor::End)),
            (None, Some(id)) => Some((id, Anchor::Start)),
            (None, None) => None,
        }
    }
}

/// The strict JSON form of a clip. A flattened enum cannot reject unknown
/// fields, so clips are read through this struct instead: unknown fields
/// (say `"easing"` or `"duration"`) are errors, and so are fields that do
/// not belong to the clip's type.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawClip {
    id: Id,
    #[serde(default)]
    offset: i32,
    #[serde(default)]
    frames: Option<u32>,
    after: Option<Id>,
    with: Option<Id>,
    repeat: Option<u32>,
    alternate: Option<bool>,
    #[serde(rename = "type")]
    kind: String,
    node: Option<Id>,
    target: Option<PropPath>,
    to: Option<Value>,
    from: Option<Id>,
    #[serde(rename = "match")]
    match_rule: Option<MatchRule>,
    ease: Option<Ease>,
    scale: Option<f64>,
    color: Option<String>,
    wiggle: Option<f64>,
    lag: Option<f64>,
    part: Option<String>,
    style: Option<String>,
    shift: Option<[f64; 2]>,
    cue: Option<String>,
    origin: Option<serde_json::Value>,
}

impl TryFrom<RawClip> for Clip {
    type Error = String;

    fn try_from(raw: RawClip) -> Result<Self, String> {
        let id = raw.id.clone();
        let ty = raw.kind.clone();
        let missing = |field: &str| format!("clip `{id}`: a {ty} clip needs `{field}`");
        let reject = |fields: &[(&str, bool)]| match fields.iter().find(|(_, set)| *set) {
            Some((field, _)) => Err(format!("clip `{id}`: a {ty} clip has no `{field}` field")),
            None => Ok(()),
        };
        let ease = raw.ease.unwrap_or_default();
        let lag = raw.lag.unwrap_or(0.0);
        if raw.kind == "morph" {
            reject(&[("lag", raw.lag.is_some())])?;
        }
        if raw.kind == "morph" || raw.kind == "tween" {
            reject(&[("part", raw.part.is_some())])?;
        }
        let part = raw.part;
        if raw.kind != "indicate" {
            reject(&[
                ("scale", raw.scale.is_some()),
                ("color", raw.color.is_some()),
                ("wiggle", raw.wiggle.is_some()),
            ])?;
        }
        if raw.kind != "indicate" && raw.kind != "create" && raw.kind != "exit" {
            reject(&[("style", raw.style.is_some())])?;
        }
        if raw.kind != "create" && raw.kind != "exit" {
            reject(&[
                ("shift", raw.shift.is_some()),
                ("origin", raw.origin.is_some()),
            ])?;
        }
        // Plays: a tween or a highlight can run several times in its clip;
        // only a tween can run every other time backwards.
        if raw.kind != "tween" && raw.kind != "indicate" {
            reject(&[("repeat", raw.repeat.is_some())])?;
        }
        if raw.kind != "tween" {
            reject(&[("alternate", raw.alternate.is_some())])?;
        }
        let repeat = raw.repeat.unwrap_or(1);
        if repeat == 0 {
            return Err(format!(
                "clip `{id}`: `repeat` is how many times it plays (at least 1, the default)"
            ));
        }
        let alternate = raw.alternate.unwrap_or(false);
        if alternate && repeat < 2 {
            return Err(format!(
                "clip `{id}`: `alternate` runs every other play backwards; give it `repeat` 2 or more (2 goes there and back)"
            ));
        }
        let kind = match raw.kind.as_str() {
            "create" | "exit" => {
                reject(&[
                    ("target", raw.target.is_some()),
                    ("to", raw.to.is_some()),
                    ("from", raw.from.is_some()),
                    ("match", raw.match_rule.is_some()),
                ])?;
                let node = raw.node.ok_or_else(|| missing("node"))?;
                let style = match raw.style.as_deref() {
                    None => AppearStyle::Auto,
                    Some(name) => AppearStyle::parse(name).ok_or_else(|| {
                        format!(
                            "clip `{id}`: unknown {ty} style `{name}`; use {}",
                            AppearStyle::NAMES.join(", ")
                        )
                    })?,
                };
                let shift = raw.shift;
                if shift.is_some_and(|s| !s.iter().all(|c| c.is_finite())) {
                    return Err(format!("clip `{id}`: `shift` must be finite"));
                }
                let origin = match &raw.origin {
                    None => None,
                    Some(v) => Some(Origin::parse(v).ok_or_else(|| {
                        format!(
                            "clip `{id}`: `origin` is center, left, right, top, bottom or an [x, y] point, found {v}"
                        )
                    })?),
                };
                if origin.is_some() && style != AppearStyle::Grow {
                    return Err(format!(
                        "clip `{id}`: `origin` is where style `grow` grows from; set \"style\": \"grow\""
                    ));
                }
                if raw.kind == "exit" {
                    ClipKind::Exit {
                        node,
                        part,
                        style,
                        shift,
                        origin,
                        ease,
                        lag,
                    }
                } else {
                    ClipKind::Create {
                        node,
                        part,
                        style,
                        shift,
                        origin,
                        ease,
                        lag,
                    }
                }
            }
            "tween" => {
                reject(&[
                    ("node", raw.node.is_some()),
                    ("from", raw.from.is_some()),
                    ("match", raw.match_rule.is_some()),
                ])?;
                ClipKind::Tween {
                    target: raw.target.ok_or_else(|| missing("target"))?,
                    to: raw.to.ok_or_else(|| missing("to"))?,
                    ease,
                    lag,
                    repeat,
                    alternate,
                }
            }
            "morph" => {
                reject(&[
                    ("node", raw.node.is_some()),
                    ("target", raw.target.is_some()),
                ])?;
                let to = match raw.to {
                    Some(Value::Text(id)) => Id(id),
                    Some(_) => return Err(format!("clip `{id}`: a morph's `to` is a node id")),
                    None => return Err(missing("to")),
                };
                ClipKind::Morph {
                    from: raw.from.ok_or_else(|| missing("from"))?,
                    to,
                    match_rule: raw.match_rule.unwrap_or_default(),
                    ease,
                }
            }
            "indicate" => {
                reject(&[
                    ("target", raw.target.is_some()),
                    ("to", raw.to.is_some()),
                    ("from", raw.from.is_some()),
                    ("match", raw.match_rule.is_some()),
                ])?;
                let style = match raw.style.as_deref() {
                    None => IndicateStyle::Pulse,
                    Some(name) => IndicateStyle::parse(name).ok_or_else(|| {
                        format!(
                            "clip `{id}`: unknown indicate style `{name}`; use {}",
                            IndicateStyle::NAMES.join(", ")
                        )
                    })?,
                };
                ClipKind::Indicate {
                    node: raw.node.ok_or_else(|| missing("node"))?,
                    part,
                    scale: raw.scale.unwrap_or(INDICATE_SCALE),
                    color: raw.color.unwrap_or_else(|| INDICATE_COLOR.to_owned()),
                    wiggle: raw.wiggle.unwrap_or(0.0),
                    style,
                    ease,
                    lag,
                    repeat,
                }
            }
            other => {
                return Err(format!(
                    "clip `{id}`: unknown clip type `{other}`; use create, exit, tween, morph or indicate"
                ));
            }
        };
        if raw.cue.is_some() && raw.offset != 0 {
            return Err(format!(
                "clip `{id}`: a clip starts on its `cue` or at its `offset`, not both"
            ));
        }
        if raw.after.is_some() && raw.with.is_some() {
            return Err(format!(
                "clip `{id}`: a clip starts `after` one clip or `with` one, not both"
            ));
        }
        if raw.cue.is_some() && (raw.after.is_some() || raw.with.is_some()) {
            return Err(format!(
                "clip `{id}`: a clip starts on its `cue` or by another clip (`after`, `with`), not both"
            ));
        }
        Ok(Clip {
            id: raw.id,
            offset: raw.offset,
            frames: raw.frames,
            cue: raw.cue,
            after: raw.after,
            with: raw.with,
            kind,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClipKind {
    /// Bring a node on screen. The node is hidden before the clip starts.
    /// With `lag`, a group's members (or a repeated node's copies) start one
    /// after another; see [`stagger`].
    Create {
        node: Id,
        /// A named part of a formula (`\part{name}{...}` in its TeX) instead
        /// of the whole node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        /// How it appears (or leaves): see [`Appear`].
        #[serde(default, skip_serializing_if = "AppearStyle::is_auto")]
        style: AppearStyle,
        /// Slide in from this far away (scene units), or out to it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shift: Option<[f64; 2]>,
        /// Where `grow` grows from (shrinks to, on an exit).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Origin>,
        #[serde(default)]
        ease: Ease,
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        lag: f64,
    },
    /// Take a node off screen: the reverse of `create` (outlines draw off,
    /// text fades out). The node is hidden after the clip ends.
    Exit {
        node: Id,
        /// A named part of a formula (`\part{name}{...}` in its TeX) instead
        /// of the whole node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        /// How it appears (or leaves): see [`Appear`].
        #[serde(default, skip_serializing_if = "AppearStyle::is_auto")]
        style: AppearStyle,
        /// Slide in from this far away (scene units), or out to it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shift: Option<[f64; 2]>,
        /// Where `grow` grows from (shrinks to, on an exit).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Origin>,
        #[serde(default)]
        ease: Ease,
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        lag: f64,
    },
    /// Animate a constant param or node property to `to`. There is no stored
    /// start value: it is whatever the target held when the clip began.
    Tween {
        target: PropPath,
        to: Value,
        #[serde(default)]
        ease: Ease,
        /// For a prop of a repeated node: the copies start one after another.
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        lag: f64,
        /// How many times it plays in its clip (1, the default): each play
        /// takes an equal share of the clip's frames and starts again from
        /// the value it began with. See [`plays`].
        #[serde(default = "one", skip_serializing_if = "is_one")]
        repeat: u32,
        /// Every other play runs backwards, so it goes there and back. With
        /// an even `repeat` it ends where it began.
        #[serde(default, skip_serializing_if = "is_false")]
        alternate: bool,
    },
    /// Turn one node into another. `from` is hidden once the clip ends and
    /// `to` is hidden until it starts.
    Morph {
        from: Id,
        to: Id,
        #[serde(default, rename = "match")]
        match_rule: MatchRule,
        #[serde(default)]
        ease: Ease,
    },
    /// Draw attention to a node. With `style` `pulse` (the default) it
    /// swells to `scale`, takes on `color` and, with `wiggle` (degrees),
    /// rocks from side to side, then settles back; the other styles draw
    /// something around it in `color` (see [`IndicateStyle`]). It changes
    /// nothing outside the clip.
    Indicate {
        node: Id,
        /// A named part of a formula (`\part{name}{...}` in its TeX) instead
        /// of the whole node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        #[serde(default = "indicate_scale", skip_serializing_if = "is_indicate_scale")]
        scale: f64,
        #[serde(default = "indicate_color", skip_serializing_if = "is_indicate_color")]
        color: String,
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        wiggle: f64,
        #[serde(default, skip_serializing_if = "IndicateStyle::is_pulse")]
        style: IndicateStyle,
        #[serde(default)]
        ease: Ease,
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        lag: f64,
        /// How many times it plays in its clip (1, the default), each play
        /// an equal share of its frames.
        #[serde(default = "one", skip_serializing_if = "is_one")]
        repeat: u32,
    },
}

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl ClipKind {
    /// How many times the clip plays (tweens and highlights; 1 for the
    /// rest).
    pub fn repeat(&self) -> u32 {
        match self {
            ClipKind::Tween { repeat, .. } | ClipKind::Indicate { repeat, .. } => *repeat,
            _ => 1,
        }
    }

    /// A tween that ends where it began: it alternates an even number of
    /// times. Once it ends, the target holds the value from before it.
    pub fn returns(&self) -> bool {
        matches!(self, ClipKind::Tween { repeat, alternate: true, .. } if repeat % 2 == 0)
    }
}

/// How a create clip brings a node in (an exit takes it away the same way,
/// backwards).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppearStyle {
    /// The type's own way: outlines draw on, dots grow, text fades in.
    #[default]
    Auto,
    /// Each glyph's outline draws on, then fills, letter by letter.
    /// Outline types draw on as with `auto`.
    Write,
    /// Fade in, drawn whole.
    Fade,
    /// Grow from nothing about its centre, drawn whole.
    Grow,
}

impl AppearStyle {
    pub const NAMES: [&'static str; 4] = ["auto", "write", "fade", "grow"];

    pub fn parse(name: &str) -> Option<AppearStyle> {
        Some(match name {
            "auto" => AppearStyle::Auto,
            "write" => AppearStyle::Write,
            "fade" => AppearStyle::Fade,
            "grow" => AppearStyle::Grow,
            _ => return None,
        })
    }

    pub fn is_auto(&self) -> bool {
        *self == AppearStyle::Auto
    }
}

/// Where a `grow` grows from: the centre of the node, the middle of one of
/// its edges, or a point (scene units).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Origin {
    Edge(Edge),
    Point([f64; 2]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

impl Origin {
    /// From JSON: `"left"` (or center, right, top, bottom) or `[x, y]`.
    pub fn parse(value: &serde_json::Value) -> Option<Origin> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// How a node (or part) is coming or going while its create or exit runs:
/// the clip's style, shift and grow origin.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Appear {
    pub style: AppearStyle,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl Appear {
    pub fn is_plain(&self) -> bool {
        self.style == AppearStyle::Auto && self.shift.is_none()
    }
}

/// How an indicate clip draws attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IndicateStyle {
    /// Swell, tint and (with `wiggle`) rock, then settle back.
    #[default]
    Pulse,
    /// A box draws itself around the node, then draws itself away.
    Box,
    /// The same with an ellipse.
    Circle,
    /// Short rays burst out from around the node.
    Flash,
    /// A highlight runs along the node's own outline.
    Trace,
    /// A soft disc closes in on the node.
    Spotlight,
}

impl IndicateStyle {
    pub const NAMES: [&'static str; 6] = ["pulse", "box", "circle", "flash", "trace", "spotlight"];

    pub fn parse(name: &str) -> Option<IndicateStyle> {
        Some(match name {
            "pulse" => IndicateStyle::Pulse,
            "box" => IndicateStyle::Box,
            "circle" => IndicateStyle::Circle,
            "flash" => IndicateStyle::Flash,
            "trace" => IndicateStyle::Trace,
            "spotlight" => IndicateStyle::Spotlight,
            _ => return None,
        })
    }

    fn is_pulse(&self) -> bool {
        *self == IndicateStyle::Pulse
    }
}

/// Progress of part `k` of `parts` in a staggered clip at overall linear
/// progress `t`. Each part runs for the same time `d`, and part `k` starts
/// `k * lag * d` after the first, so the last one ends with the clip:
/// `d = 1 / (1 + (parts - 1) * lag)`. `lag` 0 runs them together, 1 one
/// after another.
pub fn stagger(t: f64, k: usize, parts: usize, lag: f64) -> f64 {
    if parts <= 1 || lag <= 0.0 {
        return t.clamp(0.0, 1.0);
    }
    let d = 1.0 / (1.0 + (parts - 1) as f64 * lag);
    let start = k as f64 * lag * d;
    ((t - start) / d).clamp(0.0, 1.0)
}

/// Progress through the current play of a clip that plays `repeat` times,
/// at linear progress `t` through the whole clip (or a part's turn of it).
/// Each play takes an equal share and starts again from 0; with `alternate`
/// every other play (the second, the fourth, ...) runs from 1 back to 0.
/// The end of the clip (`t` = 1) is the end of the last play.
pub fn plays(t: f64, repeat: u32, alternate: bool) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if repeat <= 1 {
        return t;
    }
    let n = f64::from(repeat);
    let x = t * n;
    let (play, u) = if x >= n {
        (repeat - 1, 1.0)
    } else {
        (x.floor() as u32, x - x.floor())
    };
    if alternate && play % 2 == 1 {
        1.0 - u
    } else {
        u
    }
}

/// Default size of an indicate clip's swell.
pub const INDICATE_SCALE: f64 = 1.2;
/// Default tint of an indicate clip.
pub const INDICATE_COLOR: &str = "#ffff00";

fn indicate_scale() -> f64 {
    INDICATE_SCALE
}
fn is_indicate_scale(v: &f64) -> bool {
    *v == INDICATE_SCALE
}
fn indicate_color() -> String {
    INDICATE_COLOR.to_owned()
}
fn is_indicate_color(v: &String) -> bool {
    v == INDICATE_COLOR
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// How the parts of two nodes are paired up in a morph. Only recorded here;
/// the pairing itself belongs to the math layout step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchRule {
    /// Pair equal parts, fade the rest.
    #[default]
    Auto,
    /// No pairing: fade one out and the other in.
    Crossfade,
}

/// Easing curve, mapping linear progress `t` in `[0, 1]` to eased progress.
///
/// Every ease starts at 0 and ends at exactly 1, so a finished tween shows
/// its `to` (which editing at a frame relies on). Some pass the ends on the
/// way (`overshoot`, back, elastic): tweened values, a pulse's swell and a
/// morph's blended turn and scale go past, while create, exit, opacity and
/// a morph's outlines and glyphs are held between the two.
///
/// The `*In`, `*Out` and `*InOut` families are the widely used set (sine,
/// quad, cubic, quart, quint, expo, circ, back, elastic, bounce). The cubic
/// ones are `easeIn`, `easeOut` and `easeInOut`, and the back-out one is
/// `overshoot`; their family names are read as those.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ease {
    /// `t`
    Linear,
    /// Smoothstep: `3t² − 2t³`
    #[default]
    Smooth,
    /// Smootherstep: `6t⁵ − 15t⁴ + 10t³`, flat at both ends to the second
    /// derivative.
    Smoother,
    /// `t³`
    #[serde(alias = "easeInCubic")]
    EaseIn,
    /// `1 − (1 − t)³`
    #[serde(alias = "easeOutCubic")]
    EaseOut,
    /// Cubic in then out: `4t³` below one half, `1 − (2 − 2t)³ / 2` above.
    #[serde(alias = "easeInOutCubic")]
    EaseInOut,
    /// Smooth to the middle, a pause, then smooth to the end.
    DoubleSmooth,
    /// Starts gently and speeds into the end (the first half of `smooth`,
    /// stretched).
    RushInto,
    /// Starts fast and slows into the end (the second half of `smooth`,
    /// stretched).
    RushFrom,
    /// Passes the end value by about 10% and settles back onto it.
    #[serde(alias = "easeOutBack")]
    Overshoot,
    EaseInSine,
    EaseOutSine,
    EaseInOutSine,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseInQuart,
    EaseOutQuart,
    EaseInOutQuart,
    EaseInQuint,
    EaseOutQuint,
    EaseInOutQuint,
    EaseInExpo,
    EaseOutExpo,
    EaseInOutExpo,
    EaseInCirc,
    EaseOutCirc,
    EaseInOutCirc,
    /// Pulls back about 10% below the start before going.
    EaseInBack,
    /// Pulls back at the start and passes the end, both by about 10%.
    EaseInOutBack,
    /// Winds up in growing swings below the start (down to about −0.37).
    EaseInElastic,
    /// Springs past the end (up to about 1.37) and rings down onto it.
    EaseOutElastic,
    EaseInOutElastic,
    /// Bounces up off the start, higher each time.
    EaseInBounce,
    /// Falls onto the end and bounces, lower each time.
    EaseOutBounce,
    EaseInOutBounce,
}

/// The back eases' overshoot constant: about 10%.
const BACK: f64 = 1.70158;

/// The bounces of `easeOutBounce`: four parabolas, each a quarter as high
/// as the one before.
fn bounce_out(t: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if t < 1.0 / D {
        N * t * t
    } else if t < 2.0 / D {
        let u = t - 1.5 / D;
        N * u * u + 0.75
    } else if t < 2.5 / D {
        let u = t - 2.25 / D;
        N * u * u + 0.9375
    } else {
        let u = t - 2.625 / D;
        N * u * u + 0.984375
    }
}

/// An ease in, mirrored into an ease out and joined into an in-out.
fn out_of(ease_in: impl Fn(f64) -> f64, t: f64) -> f64 {
    1.0 - ease_in(1.0 - t)
}

fn in_out_of(ease_in: impl Fn(f64) -> f64, t: f64) -> f64 {
    if t < 0.5 {
        ease_in(2.0 * t) / 2.0
    } else {
        1.0 - ease_in(2.0 - 2.0 * t) / 2.0
    }
}

impl Ease {
    /// Every ease, in the order the editor lists them.
    pub const ALL: [Ease; 36] = [
        Ease::Smooth,
        Ease::Linear,
        Ease::Smoother,
        Ease::EaseIn,
        Ease::EaseOut,
        Ease::EaseInOut,
        Ease::DoubleSmooth,
        Ease::RushInto,
        Ease::RushFrom,
        Ease::Overshoot,
        Ease::EaseInSine,
        Ease::EaseOutSine,
        Ease::EaseInOutSine,
        Ease::EaseInQuad,
        Ease::EaseOutQuad,
        Ease::EaseInOutQuad,
        Ease::EaseInQuart,
        Ease::EaseOutQuart,
        Ease::EaseInOutQuart,
        Ease::EaseInQuint,
        Ease::EaseOutQuint,
        Ease::EaseInOutQuint,
        Ease::EaseInExpo,
        Ease::EaseOutExpo,
        Ease::EaseInOutExpo,
        Ease::EaseInCirc,
        Ease::EaseOutCirc,
        Ease::EaseInOutCirc,
        Ease::EaseInBack,
        Ease::EaseInOutBack,
        Ease::EaseInElastic,
        Ease::EaseOutElastic,
        Ease::EaseInOutElastic,
        Ease::EaseInBounce,
        Ease::EaseOutBounce,
        Ease::EaseInOutBounce,
    ];

    pub fn apply(self, t: f64) -> f64 {
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        let t = t.clamp(0.0, 1.0);
        // The ends are exact for every ease (expo and elastic only come
        // close on their own).
        if t == 0.0 {
            return 0.0;
        }
        if t == 1.0 {
            return 1.0;
        }
        let expo = |t: f64| 2f64.powf(10.0 * t - 10.0);
        let circ = |t: f64| 1.0 - (1.0 - t * t).max(0.0).sqrt();
        let back = |t: f64| t * t * ((BACK + 1.0) * t - BACK);
        let elastic = |t: f64| -expo(t) * ((10.0 * t - 10.75) * TAU / 3.0).sin();
        match self {
            Ease::Linear => t,
            Ease::Smooth => t * t * (3.0 - 2.0 * t),
            Ease::Smoother => t * t * t * (t * (6.0 * t - 15.0) + 10.0),
            Ease::EaseIn => t * t * t,
            Ease::EaseOut => 1.0 - (1.0 - t).powi(3),
            Ease::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (2.0 - 2.0 * t).powi(3) / 2.0
                }
            }
            Ease::DoubleSmooth => {
                if t < 0.5 {
                    0.5 * Ease::Smooth.apply(2.0 * t)
                } else {
                    0.5 + 0.5 * Ease::Smooth.apply(2.0 * t - 1.0)
                }
            }
            Ease::RushInto => 2.0 * Ease::Smooth.apply(t / 2.0),
            Ease::RushFrom => 2.0 * Ease::Smooth.apply(0.5 + t / 2.0) - 1.0,
            Ease::Overshoot => {
                // A cubic through (0, 0) and (1, 1) with zero slope at the
                // end, peaking near 1.1 at t ≈ 0.58.
                let u = t - 1.0;
                1.0 + (BACK + 1.0) * u * u * u + BACK * u * u
            }
            Ease::EaseInSine => 1.0 - (t * FRAC_PI_2).cos(),
            Ease::EaseOutSine => (t * FRAC_PI_2).sin(),
            Ease::EaseInOutSine => (1.0 - (PI * t).cos()) / 2.0,
            Ease::EaseInQuad => t * t,
            Ease::EaseOutQuad => out_of(|t| t * t, t),
            Ease::EaseInOutQuad => in_out_of(|t| t * t, t),
            Ease::EaseInQuart => t.powi(4),
            Ease::EaseOutQuart => out_of(|t| t.powi(4), t),
            Ease::EaseInOutQuart => in_out_of(|t| t.powi(4), t),
            Ease::EaseInQuint => t.powi(5),
            Ease::EaseOutQuint => out_of(|t| t.powi(5), t),
            Ease::EaseInOutQuint => in_out_of(|t| t.powi(5), t),
            Ease::EaseInExpo => expo(t),
            Ease::EaseOutExpo => out_of(expo, t),
            Ease::EaseInOutExpo => in_out_of(expo, t),
            Ease::EaseInCirc => circ(t),
            Ease::EaseOutCirc => out_of(circ, t),
            Ease::EaseInOutCirc => in_out_of(circ, t),
            Ease::EaseInBack => back(t),
            // The usual in-out back pulls further (1.525 times), so each
            // half overshoots by about 10% as `overshoot` does.
            Ease::EaseInOutBack => {
                let k = BACK * 1.525;
                in_out_of(|t| t * t * ((k + 1.0) * t - k), t)
            }
            Ease::EaseInElastic => elastic(t),
            Ease::EaseOutElastic => out_of(elastic, t),
            Ease::EaseInOutElastic => {
                // Its own period (4.5 rather than 3), as usually given.
                let half = |t: f64| -expo(t) * ((10.0 * t - 11.125) * TAU / 4.5).sin();
                in_out_of(half, t)
            }
            Ease::EaseInBounce => out_of(bounce_out, t),
            Ease::EaseOutBounce => bounce_out(t),
            Ease::EaseInOutBounce => in_out_of(|t| out_of(bounce_out, t), t),
        }
    }
}

/// An audio file anchored to a beat, so it moves with the beat when earlier
/// beats are resized.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioTrack {
    pub id: Id,
    pub src: String,
    pub beat: Id,
    /// Frames from the start of the beat; may be negative.
    #[serde(default)]
    pub offset: i32,
    #[serde(default = "unit_gain")]
    pub gain: f64,
    /// What the track says (subtitles), shown while it plays. Words in
    /// brackets are cues clips can start on: `[slope]`, or
    /// `[tan: tangent line]` for a cue named `tan`. The brackets are not
    /// shown or spoken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// How long the audio file is, in seconds (written by `fit-audio`).
    /// Without it the track is taken to last to the end of its beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

fn unit_gain() -> f64 {
    1.0
}

/// The whole scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Document {
    pub schema: u32,
    pub fps: u32,
    /// The frame's shape as `[width, height]`, e.g. `[9, 16]` for vertical
    /// video. Absent: 16:9 with the original framing (16 units across the
    /// frame, whatever its size).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect: Option<[u32; 2]>,
    /// What the video explains, in a sentence or two for its viewers (at
    /// most [`MAX_DESCRIPTION`] characters): written by its author with the
    /// scene, and shown where it is published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub beats: Vec<Beat>,
    #[serde(default)]
    pub audio: Vec<AudioTrack>,
}

impl Document {
    /// A frame size for this document whose shorter side is `short`
    /// pixels: 16:9 without an `aspect`. Both sides are even (as video
    /// encoders need).
    pub fn frame_size(&self, short: u32) -> (u32, u32) {
        let [w, h] = self.aspect.unwrap_or([16, 9]).map(|v| f64::from(v.max(1)));
        let short = f64::from(short.max(2));
        let even = |v: f64| ((v / 2.0).round() * 2.0).max(2.0) as u32;
        if w >= h {
            (even(short * w / h), even(short))
        } else {
            (even(short), even(short * h / w))
        }
    }

    /// An empty document at the current schema version.
    pub fn new(fps: u32) -> Self {
        Document {
            schema: SCHEMA_VERSION,
            fps,
            aspect: None,
            description: None,
            params: Vec::new(),
            nodes: Vec::new(),
            beats: Vec::new(),
            audio: Vec::new(),
        }
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Every id in the document: params, nodes, beats, clips, audio tracks.
    pub fn ids(&self) -> impl Iterator<Item = &Id> {
        self.params
            .iter()
            .map(|p| &p.id)
            .chain(self.nodes.iter().map(|n| &n.id))
            .chain(self.beats.iter().map(|b| &b.id))
            .chain(self.beats.iter().flat_map(|b| &b.clips).map(|c| &c.id))
            .chain(self.audio.iter().map(|a| &a.id))
    }

    pub fn param(&self, id: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.id == id)
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn beat(&self, id: &str) -> Option<&Beat> {
        self.beats.iter().find(|b| b.id == id)
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.beats
            .iter()
            .flat_map(|b| &b.clips)
            .find(|c| c.id == id)
    }
}
