//! Operations, transactions and undo.
//!
//! Every change to a document is an [`Op`]. Ops are grouped into a
//! [`Transaction`] (one undo step). [`apply`] runs a transaction on a copy of
//! the document, validates the result once, and returns the new document
//! with the inverse transaction. Applying the inverse restores the original
//! document exactly, including the order of every list; applying the inverse
//! of the inverse redoes the change.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::compile::{Prepared, prepare};
use crate::document::{AudioTrack, Beat, Clip, Document, Id, Node, Param, Prop, Value};
use crate::error::OpError;
use crate::registry::Registry;

/// One invertible change.
///
/// `index` fields insert at a position (default: the end). Removal ops are
/// the inverses of the add ops and restore the original position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Op {
    AddParam {
        param: Param,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
    },
    RemoveParam {
        id: Id,
    },
    SetParam {
        id: Id,
        value: Value,
    },
    AddNode {
        node: Node,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
    },
    RemoveNode {
        id: Id,
    },
    /// Set a node property; `value: null` unsets it (back to its default).
    /// `value` must be present, so a misspelt key cannot unset by accident.
    SetProp {
        node: Id,
        prop: String,
        #[serde(deserialize_with = "required_nullable")]
        value: Option<Prop>,
    },
    AddBeat {
        beat: Beat,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
    },
    RemoveBeat {
        id: Id,
    },
    ResizeBeat {
        id: Id,
        frames: u32,
    },
    AddClip {
        beat: Id,
        clip: Clip,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
    },
    RemoveClip {
        id: Id,
    },
    /// Replace the clip with the same id, in place.
    SetClip {
        clip: Clip,
    },
    AddAudio {
        track: AudioTrack,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u32>,
    },
    RemoveAudio {
        id: Id,
    },
    /// Replace the audio track with the same id, in place.
    SetAudio {
        track: AudioTrack,
    },
    /// Set the frame's shape (`[9, 16]`), or `null` for the original 16:9.
    SetAspect {
        aspect: Option<[u32; 2]>,
    },
    /// Set what the video explains (the document's `description`), or `null`
    /// to clear it.
    SetDescription {
        description: Option<String>,
    },
    /// Set a beat's name or caption: a missing field is left alone, `null`
    /// clears it.
    SetBeat {
        id: Id,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        name: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        caption: Option<Option<String>>,
    },
}

/// A field that may be missing (outer `None`), `null` (`Some(None)`) or a
/// value.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// A field that must be present but may be `null`. (Plain `Option` fields
/// are silently `None` when missing.)
fn required_nullable<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Prop>, D::Error> {
    Option::<Prop>::deserialize(d)
}

/// A group of ops applied together: one undo step.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transaction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub ops: Vec<Op>,
}

impl Transaction {
    pub fn new(ops: Vec<Op>) -> Self {
        Transaction { label: None, ops }
    }

    pub fn labelled(label: impl Into<String>, ops: Vec<Op>) -> Self {
        Transaction {
            label: Some(label.into()),
            ops,
        }
    }
}

impl From<Op> for Transaction {
    fn from(op: Op) -> Self {
        Transaction::new(vec![op])
    }
}

/// The result of [`apply`].
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub doc: Document,
    /// Applying this to `doc` gives back the original document.
    pub inverse: Transaction,
}

/// Apply a transaction. On any error the input is untouched and no partial
/// result escapes: either every op applies and the result validates, or
/// nothing happens.
pub fn apply(registry: &Registry, doc: &Document, tx: &Transaction) -> Result<Applied, OpError> {
    apply_prepared(registry, doc, tx).map(|(applied, _)| applied)
}

/// [`apply`], also giving what validating the new document prepared, so a
/// session does not validate it a second time.
pub(crate) fn apply_prepared(
    registry: &Registry,
    doc: &Document,
    tx: &Transaction,
) -> Result<(Applied, Prepared), OpError> {
    let mut next = doc.clone();
    let mut inverse = Vec::with_capacity(tx.ops.len());
    for op in &tx.ops {
        inverse.push(apply_op(&mut next, op)?);
    }
    inverse.reverse();
    let prepared = prepare(registry, &next)?;
    Ok((
        Applied {
            doc: next,
            inverse: Transaction {
                label: tx.label.clone(),
                ops: inverse,
            },
        },
        prepared,
    ))
}

fn position<T>(
    items: &[T],
    id: &Id,
    kind: &'static str,
    get: impl Fn(&T) -> &Id,
) -> Result<usize, OpError> {
    items
        .iter()
        .position(|item| get(item) == id)
        .ok_or_else(|| OpError::NotFound {
            kind,
            id: id.clone(),
        })
}

fn insert<T>(items: &mut Vec<T>, index: Option<u32>, item: T) -> Result<(), OpError> {
    let len = items.len();
    let at = match index {
        None => len,
        Some(i) if (i as usize) <= len => i as usize,
        Some(index) => return Err(OpError::IndexOutOfRange { index, len }),
    };
    items.insert(at, item);
    Ok(())
}

fn index(i: usize) -> Option<u32> {
    Some(u32::try_from(i).expect("list longer than u32::MAX"))
}

/// Ids an add op introduces.
fn new_ids(op: &Op) -> Vec<&Id> {
    match op {
        Op::AddParam { param, .. } => vec![&param.id],
        Op::AddNode { node, .. } => vec![&node.id],
        Op::AddBeat { beat, .. } => std::iter::once(&beat.id)
            .chain(beat.clips.iter().map(|c| &c.id))
            .collect(),
        Op::AddClip { clip, .. } => vec![&clip.id],
        Op::AddAudio { track, .. } => vec![&track.id],
        _ => Vec::new(),
    }
}

/// Reject an add whose id is already taken. This must hold after every op,
/// not just at the end of the transaction: inverses find things by id, so a
/// transient duplicate would make undo remove the wrong item.
fn ensure_unused(doc: &Document, op: &Op) -> Result<(), OpError> {
    let new = new_ids(op);
    if new.is_empty() {
        return Ok(());
    }
    let mut seen: HashSet<&str> = doc.ids().map(Id::as_str).collect();
    for id in new {
        if !seen.insert(id.as_str()) {
            return Err(OpError::DuplicateId(id.clone()));
        }
    }
    Ok(())
}

/// Apply one op in place and return its inverse.
fn apply_op(doc: &mut Document, op: &Op) -> Result<Op, OpError> {
    ensure_unused(doc, op)?;
    Ok(match op {
        Op::AddParam { param, index: at } => {
            insert(&mut doc.params, *at, param.clone())?;
            Op::RemoveParam {
                id: param.id.clone(),
            }
        }
        Op::RemoveParam { id } => {
            let i = position(&doc.params, id, "param", |p| &p.id)?;
            Op::AddParam {
                param: doc.params.remove(i),
                index: index(i),
            }
        }
        Op::SetParam { id, value } => {
            let i = position(&doc.params, id, "param", |p| &p.id)?;
            let old = std::mem::replace(&mut doc.params[i].value, value.clone());
            Op::SetParam {
                id: id.clone(),
                value: old,
            }
        }
        Op::AddNode { node, index: at } => {
            insert(&mut doc.nodes, *at, node.clone())?;
            Op::RemoveNode {
                id: node.id.clone(),
            }
        }
        Op::RemoveNode { id } => {
            let i = position(&doc.nodes, id, "node", |n| &n.id)?;
            Op::AddNode {
                node: doc.nodes.remove(i),
                index: index(i),
            }
        }
        Op::SetProp { node, prop, value } => {
            let i = position(&doc.nodes, node, "node", |n| &n.id)?;
            let props = &mut doc.nodes[i].props;
            let old = match value {
                Some(value) => props.insert(prop.clone(), value.clone()),
                None => props.remove(prop),
            };
            Op::SetProp {
                node: node.clone(),
                prop: prop.clone(),
                value: old,
            }
        }
        Op::AddBeat { beat, index: at } => {
            insert(&mut doc.beats, *at, beat.clone())?;
            Op::RemoveBeat {
                id: beat.id.clone(),
            }
        }
        Op::RemoveBeat { id } => {
            let i = position(&doc.beats, id, "beat", |b| &b.id)?;
            Op::AddBeat {
                beat: doc.beats.remove(i),
                index: index(i),
            }
        }
        Op::ResizeBeat { id, frames } => {
            let i = position(&doc.beats, id, "beat", |b| &b.id)?;
            let old = std::mem::replace(&mut doc.beats[i].frames, *frames);
            Op::ResizeBeat {
                id: id.clone(),
                frames: old,
            }
        }
        Op::AddClip {
            beat,
            clip,
            index: at,
        } => {
            let i = position(&doc.beats, beat, "beat", |b| &b.id)?;
            insert(&mut doc.beats[i].clips, *at, clip.clone())?;
            Op::RemoveClip {
                id: clip.id.clone(),
            }
        }
        Op::RemoveClip { id } => {
            let (bi, ci) = find_clip(doc, id)?;
            let beat = &mut doc.beats[bi];
            Op::AddClip {
                beat: beat.id.clone(),
                clip: beat.clips.remove(ci),
                index: index(ci),
            }
        }
        Op::SetClip { clip } => {
            let (bi, ci) = find_clip(doc, &clip.id)?;
            let old = std::mem::replace(&mut doc.beats[bi].clips[ci], clip.clone());
            Op::SetClip { clip: old }
        }
        Op::AddAudio { track, index: at } => {
            insert(&mut doc.audio, *at, track.clone())?;
            Op::RemoveAudio {
                id: track.id.clone(),
            }
        }
        Op::RemoveAudio { id } => {
            let i = position(&doc.audio, id, "audio track", |a| &a.id)?;
            Op::AddAudio {
                track: doc.audio.remove(i),
                index: index(i),
            }
        }
        Op::SetAudio { track } => {
            let i = position(&doc.audio, &track.id, "audio track", |t| &t.id)?;
            let old = std::mem::replace(&mut doc.audio[i], track.clone());
            Op::SetAudio { track: old }
        }
        Op::SetAspect { aspect } => {
            let inverse = Op::SetAspect { aspect: doc.aspect };
            doc.aspect = *aspect;
            inverse
        }
        Op::SetDescription { description } => Op::SetDescription {
            description: std::mem::replace(&mut doc.description, description.clone()),
        },
        Op::SetBeat { id, name, caption } => {
            let i = position(&doc.beats, id, "beat", |b| &b.id)?;
            let beat = &mut doc.beats[i];
            let inverse = Op::SetBeat {
                id: id.clone(),
                name: name.as_ref().map(|_| beat.name.clone()),
                caption: caption.as_ref().map(|_| beat.caption.clone()),
            };
            if let Some(name) = name {
                beat.name = name.clone();
            }
            if let Some(caption) = caption {
                beat.caption = caption.clone();
            }
            inverse
        }
    })
}

fn find_clip(doc: &Document, id: &Id) -> Result<(usize, usize), OpError> {
    doc.beats
        .iter()
        .enumerate()
        .find_map(|(bi, beat)| {
            beat.clips
                .iter()
                .position(|c| &c.id == id)
                .map(|ci| (bi, ci))
        })
        .ok_or_else(|| OpError::NotFound {
            kind: "clip",
            id: id.clone(),
        })
}

/// Undo and redo stacks of transactions.
#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
}

impl History {
    pub fn new() -> Self {
        History::default()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The inverse of the most recent transaction: what `undo` would apply.
    pub fn last_inverse(&self) -> Option<&Transaction> {
        self.undo.last()
    }

    /// Apply a new transaction. Clears the redo stack.
    pub fn apply(
        &mut self,
        registry: &Registry,
        doc: &Document,
        tx: &Transaction,
    ) -> Result<Document, OpError> {
        self.apply_prepared(registry, doc, tx).map(|(doc, _)| doc)
    }

    /// [`History::apply`], also giving what validation prepared.
    pub(crate) fn apply_prepared(
        &mut self,
        registry: &Registry,
        doc: &Document,
        tx: &Transaction,
    ) -> Result<(Document, Prepared), OpError> {
        let (applied, prepared) = apply_prepared(registry, doc, tx)?;
        self.undo.push(applied.inverse);
        self.redo.clear();
        Ok((applied.doc, prepared))
    }

    /// Replace the last step with `tx`: undo it and apply `tx`, as one
    /// step validated once. A gesture (a drag) is many of these and one
    /// undo step. With nothing to undo it is [`History::apply`]. On an
    /// error nothing changes: the last step stays.
    pub(crate) fn amend_prepared(
        &mut self,
        registry: &Registry,
        doc: &Document,
        tx: &Transaction,
    ) -> Result<(Document, Prepared), OpError> {
        let Some(last) = self.undo.last() else {
            return self.apply_prepared(registry, doc, tx);
        };
        // Back to the document before the last step: it was valid then, so
        // only the result is validated.
        let mut before = doc.clone();
        for op in &last.ops {
            apply_op(&mut before, op)?;
        }
        let (applied, prepared) = apply_prepared(registry, &before, tx)?;
        self.undo.pop();
        self.undo.push(applied.inverse);
        self.redo.clear();
        Ok((applied.doc, prepared))
    }

    /// Undo the last transaction; `None` if there is nothing to undo.
    pub fn undo(
        &mut self,
        registry: &Registry,
        doc: &Document,
    ) -> Result<Option<Document>, OpError> {
        Ok(Self::step(registry, doc, &mut self.undo, &mut self.redo)?.map(|(doc, _)| doc))
    }

    /// Redo the last undone transaction; `None` if there is nothing to redo.
    pub fn redo(
        &mut self,
        registry: &Registry,
        doc: &Document,
    ) -> Result<Option<Document>, OpError> {
        Ok(Self::step(registry, doc, &mut self.redo, &mut self.undo)?.map(|(doc, _)| doc))
    }

    /// [`History::undo`] (or, with `undo` false, [`History::redo`]), also
    /// giving what validation prepared.
    pub(crate) fn step_prepared(
        &mut self,
        registry: &Registry,
        doc: &Document,
        undo: bool,
    ) -> Result<Option<(Document, Prepared)>, OpError> {
        if undo {
            Self::step(registry, doc, &mut self.undo, &mut self.redo)
        } else {
            Self::step(registry, doc, &mut self.redo, &mut self.undo)
        }
    }

    fn step(
        registry: &Registry,
        doc: &Document,
        from: &mut Vec<Transaction>,
        to: &mut Vec<Transaction>,
    ) -> Result<Option<(Document, Prepared)>, OpError> {
        let Some(tx) = from.last() else {
            return Ok(None);
        };
        let (applied, prepared) = apply_prepared(registry, doc, tx)?;
        from.pop();
        to.push(applied.inverse);
        Ok(Some((applied.doc, prepared)))
    }
}
