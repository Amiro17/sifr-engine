//! Timing derived from the document: where each beat and clip starts.
//!
//! Conventions:
//! - Frames are `u32`. Beat `i` covers the half-open range
//!   `[start_i, start_i + frames_i)`, so the first frame of a beat is its
//!   own and the frame after its last belongs to the next beat.
//! - A clip covers `[start, end)` with progress `(frame - start) / (end - start)`,
//!   0 at its first frame and 1 from `end` on.
//! - Frames past the end of the timeline are clamped to the last frame.

use std::collections::BTreeMap;

use crate::document::{Anchor, ClipKind, Document, Id, PropPath};
use crate::error::ValidationError;

/// Where one clip sits on the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipSpan {
    /// Index of the beat in `Document::beats`.
    pub beat: usize,
    /// Index of the clip in that beat's `clips`.
    pub clip: usize,
    /// First frame of the clip.
    pub start: u32,
    /// First frame after the clip.
    pub end: u32,
}

impl ClipSpan {
    pub fn frames(&self) -> u32 {
        self.end - self.start
    }

    /// Linear progress in `[0, 1]` at `frame`.
    pub fn progress(&self, frame: u32) -> f64 {
        if frame <= self.start {
            0.0
        } else if frame >= self.end {
            1.0
        } else {
            f64::from(frame - self.start) / f64::from(self.frames())
        }
    }

    pub fn contains(&self, frame: u32) -> bool {
        (self.start..self.end).contains(&frame)
    }
}

/// Computed timing for a document. Building it is O(beats + clips); looking
/// up a frame never replays earlier frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    beat_starts: Vec<u32>,
    total: u32,
    spans: Vec<ClipSpan>,
    /// Tween spans per target, sorted by start frame.
    tweens: BTreeMap<PropPath, Vec<usize>>,
    /// Create spans per node.
    creates: BTreeMap<Id, Vec<usize>>,
    /// Exit spans per node.
    exits: BTreeMap<Id, Vec<usize>>,
    /// Create and exit clips on a part of a formula, by node.
    part_clips: BTreeMap<Id, Vec<usize>>,
    morphs: Vec<usize>,
    indicates: Vec<usize>,
}

/// A track's marked words and the time of each of its words, worked out
/// once however many clips start on it.
type Spoken = (Vec<crate::captions::Mark>, Vec<(f64, f64)>);

/// The frame a cue (`"track.mark"`) is said at, and how many frames its
/// words take. `spoken` keeps each track's words by its index.
fn cue_time(
    doc: &Document,
    starts: &[u32],
    cue: &str,
    at: &dyn Fn() -> String,
    spoken: &mut BTreeMap<usize, Spoken>,
) -> Result<(u32, u32), ValidationError> {
    let known = || {
        doc.audio
            .iter()
            .flat_map(|t| {
                crate::captions::marks(t.caption.as_deref().unwrap_or(""))
                    .into_iter()
                    .map(move |m| format!("{}.{}", t.id, m.name))
            })
            .collect::<Vec<_>>()
    };
    let unknown = || ValidationError::UnknownCue {
        at: at(),
        cue: cue.to_owned(),
        known: known(),
    };
    let (track_id, name) = cue.split_once('.').ok_or_else(unknown)?;
    let ti = doc
        .audio
        .iter()
        .position(|t| t.id.as_str() == track_id)
        .ok_or_else(unknown)?;
    let track = &doc.audio[ti];
    let caption = track.caption.as_deref().ok_or_else(unknown)?;
    let bi = doc
        .beats
        .iter()
        .position(|b| b.id == track.beat)
        .ok_or_else(unknown)?;
    let fps = f64::from(doc.fps);
    let track_start = f64::from(starts[bi]) + f64::from(track.offset);
    let beat_end = f64::from(starts[bi]) + f64::from(doc.beats[bi].frames);
    let (marks, times) = spoken.entry(ti).or_insert_with(|| {
        let seconds = track
            .seconds
            .unwrap_or(((beat_end - track_start) / fps).max(0.0));
        (
            crate::captions::marks(caption),
            crate::captions::word_times(&crate::captions::spoken(caption), seconds),
        )
    });
    let mark = marks.iter().find(|m| m.name == name).ok_or_else(unknown)?;
    let (Some(first), Some(last)) = (times.get(mark.word), times.get(mark.word + mark.words - 1))
    else {
        return Err(unknown());
    };
    let frame = (track_start + first.0 * fps).round().max(0.0);
    let length = ((last.1 - first.0) * fps).round().max(1.0);
    Ok((frame as u32, length as u32))
}

/// Where each clip of beat `bi` (starting at frame `beat_start`) sits, as
/// `[start, end)` in frames into the beat, in document order. A clip is
/// placed by its cue, by another clip of the beat (`after` its end or
/// `with` its start, plus `offset`), or at its `offset`; without `frames`
/// it lasts as long as its words, or runs to the end of the beat.
fn place_clips(
    doc: &Document,
    bi: usize,
    beat_start: u32,
    all_starts: &[u32],
    spoken: &mut BTreeMap<usize, Spoken>,
) -> Result<Vec<(u32, u32)>, ValidationError> {
    let beat = &doc.beats[bi];
    let by_id: BTreeMap<&str, usize> = beat
        .clips
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.as_str(), i))
        .collect();
    let mut placed: Vec<Option<(u32, u32)>> = vec![None; beat.clips.len()];
    let mut on_chain = vec![false; beat.clips.len()];
    for first in 0..beat.clips.len() {
        if placed[first].is_some() {
            continue;
        }
        // Follow the anchors back to a clip that is placed, or placed by
        // nothing else; then place the chain from there.
        let mut chain = vec![first];
        on_chain[first] = true;
        loop {
            let clip = &beat.clips[*chain.last().expect("not empty")];
            let Some((anchor, _)) = clip.anchor() else {
                break;
            };
            let Some(&ai) = by_id.get(anchor.as_str()) else {
                let at = format!("clip `{}`", clip.id);
                if let Some(other) = doc
                    .beats
                    .iter()
                    .find(|b| b.clips.iter().any(|c| c.id == *anchor))
                {
                    return Err(ValidationError::Invalid {
                        at,
                        message: format!(
                            "starts by clip `{anchor}`, which is in beat `{}`; a clip starts `after` or `with` a clip of its own beat `{}`",
                            other.id, beat.id
                        ),
                    });
                }
                return Err(ValidationError::UnknownClip {
                    at,
                    id: anchor.to_string(),
                    beat: beat.id.to_string(),
                    known: beat
                        .clips
                        .iter()
                        .filter(|c| c.id != clip.id)
                        .map(|c| c.id.to_string())
                        .collect(),
                });
            };
            if placed[ai].is_some() {
                break;
            }
            if on_chain[ai] {
                let from = chain.iter().position(|&c| c == ai).expect("on the chain");
                let field = |c: usize| {
                    let clip = &beat.clips[c];
                    let which = if clip.after.is_some() {
                        "after"
                    } else {
                        "with"
                    };
                    format!("{}.{which}", clip.id)
                };
                let mut path: Vec<String> = chain[from..].iter().map(|&c| field(c)).collect();
                path.push(field(ai));
                return Err(ValidationError::Cycle(path));
            }
            on_chain[ai] = true;
            chain.push(ai);
        }
        for &ci in chain.iter().rev() {
            placed[ci] = Some(place_clip(
                doc, bi, ci, beat_start, all_starts, &placed, &by_id, spoken,
            )?);
        }
    }
    Ok(placed
        .into_iter()
        .map(|p| p.expect("every clip placed"))
        .collect())
}

/// Place clip `ci` of beat `bi`, whose anchor (if any) is placed already.
#[allow(clippy::too_many_arguments)]
fn place_clip(
    doc: &Document,
    bi: usize,
    ci: usize,
    beat_start: u32,
    all_starts: &[u32],
    placed: &[Option<(u32, u32)>],
    by_id: &BTreeMap<&str, usize>,
    spoken: &mut BTreeMap<usize, Spoken>,
) -> Result<(u32, u32), ValidationError> {
    let beat = &doc.beats[bi];
    let len = beat.frames;
    let clip = &beat.clips[ci];
    let at = || format!("clip `{}`", clip.id);
    let invalid = |message: String| ValidationError::Invalid { at: at(), message };
    let beat_end = beat_start + len;
    // A cued clip starts on its word and, by default, lasts as long as the
    // words take to say (to the end of the beat at most).
    let (offset, natural) = if let Some(cue) = &clip.cue {
        let (frame, length) = cue_time(doc, all_starts, cue, &at, spoken)?;
        if frame < beat_start || frame >= beat_end {
            return Err(invalid(format!(
                "starts on `{cue}` at frame {frame}, outside its beat `{}` (frames {beat_start}-{}); put it in the beat where the word is said",
                beat.id,
                beat_end - 1
            )));
        }
        let offset = frame - beat_start;
        (offset, length.clamp(1, len - offset))
    } else if let Some((anchor, side)) = clip.anchor() {
        let ai = by_id[anchor.as_str()];
        let (a_start, a_end) = placed[ai].expect("anchor placed first");
        let (point, word) = match side {
            Anchor::End => (a_end, "end"),
            Anchor::Start => (a_start, "start"),
        };
        let at_frame = i64::from(point) + i64::from(clip.offset);
        if at_frame < 0 {
            return Err(invalid(format!(
                "starts {} frames before its beat: offset {} from the {word} of `{anchor}` (frame {point} of the beat)",
                -at_frame, clip.offset
            )));
        }
        if at_frame >= i64::from(len) {
            let runs_on = beat.clips[ai].frames.is_none() && beat.clips[ai].cue.is_none();
            return Err(invalid(format!(
                "starts at frame {at_frame} of its beat, past its end ({len} frames): offset {} from the {word} of `{anchor}` (frame {point}){}",
                clip.offset,
                if runs_on && side == Anchor::End {
                    format!(
                        "; `{anchor}` has no `frames`, so it runs to the end of the beat: give it a length"
                    )
                } else {
                    String::new()
                }
            )));
        }
        let offset = at_frame as u32;
        (offset, len - offset)
    } else {
        if clip.offset < 0 || clip.offset as u32 >= len {
            return Err(invalid(format!(
                "offset {} is not inside its beat ({len} frames){}",
                clip.offset,
                if clip.offset < 0 {
                    "; a negative offset counts back from another clip, with `after` or `with`"
                } else {
                    ""
                }
            )));
        }
        let offset = clip.offset as u32;
        (offset, len - offset)
    };
    let frames = clip.frames.unwrap_or(natural);
    if frames == 0 {
        return Err(invalid("a clip must be at least 1 frame long".into()));
    }
    if u64::from(offset) + u64::from(frames) > u64::from(len) {
        return Err(invalid(format!(
            "runs past the end of its beat (it starts at frame {offset} of the beat and lasts {frames} frames; the beat has {len})"
        )));
    }
    Ok((offset, offset + frames))
}

impl Timeline {
    /// Compute timing, checking that beats are non-empty, clips fit inside
    /// their beats and the total length fits in a `u32`.
    pub fn new(doc: &Document) -> Result<Timeline, ValidationError> {
        let mut beat_starts = Vec::with_capacity(doc.beats.len());
        let mut spans = Vec::new();
        let mut tweens: BTreeMap<PropPath, Vec<usize>> = BTreeMap::new();
        let mut creates: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        let mut exits: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        let mut part_clips: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        let mut morphs = Vec::new();
        let mut indicates = Vec::new();
        let mut start = 0u32;
        let mut spoken = BTreeMap::new();

        // Where every beat starts, first: a clip may start on a word of a
        // track in any beat.
        let mut all_starts = Vec::with_capacity(doc.beats.len());
        let mut s = 0u32;
        for beat in &doc.beats {
            all_starts.push(s);
            s = s.saturating_add(beat.frames);
        }

        for (bi, beat) in doc.beats.iter().enumerate() {
            let at = || format!("beat `{}`", beat.id);
            if beat.frames == 0 {
                return Err(ValidationError::Invalid {
                    at: at(),
                    message: "a beat must be at least 1 frame long".into(),
                });
            }
            let beat_end =
                start
                    .checked_add(beat.frames)
                    .ok_or_else(|| ValidationError::Invalid {
                        at: at(),
                        message: "the timeline is longer than u32::MAX frames".into(),
                    })?;
            beat_starts.push(start);
            let placed = place_clips(doc, bi, start, &all_starts, &mut spoken)?;
            for (ci, clip) in beat.clips.iter().enumerate() {
                let (offset, end) = placed[ci];
                let index = spans.len();
                spans.push(ClipSpan {
                    beat: bi,
                    clip: ci,
                    start: start + offset,
                    end: start + end,
                });
                match &clip.kind {
                    ClipKind::Create {
                        node,
                        part: Some(_),
                        ..
                    }
                    | ClipKind::Exit {
                        node,
                        part: Some(_),
                        ..
                    } => part_clips.entry(node.clone()).or_default().push(index),
                    ClipKind::Create { node, .. } => {
                        creates.entry(node.clone()).or_default().push(index)
                    }
                    ClipKind::Exit { node, .. } => {
                        exits.entry(node.clone()).or_default().push(index)
                    }
                    ClipKind::Tween { target, .. } => {
                        tweens.entry(target.clone()).or_default().push(index)
                    }
                    ClipKind::Morph { .. } => morphs.push(index),
                    ClipKind::Indicate { .. } => indicates.push(index),
                }
            }
            start = beat_end;
        }
        for list in tweens.values_mut() {
            list.sort_by_key(|&i| (spans[i].start, spans[i].end));
        }
        Ok(Timeline {
            beat_starts,
            total: start,
            spans,
            tweens,
            creates,
            exits,
            part_clips,
            morphs,
            indicates,
        })
    }

    /// Total length in frames.
    pub fn total_frames(&self) -> u32 {
        self.total
    }

    /// The start frame of every beat, in document order.
    pub fn beat_starts(&self) -> &[u32] {
        &self.beat_starts
    }

    /// The index of the beat that contains `frame`, if any.
    pub fn beat_at(&self, frame: u32) -> Option<usize> {
        if frame >= self.total {
            return None;
        }
        Some(self.beat_starts.partition_point(|&s| s <= frame) - 1)
    }

    /// Clamp a frame to the timeline: frames past the end show the last frame.
    pub fn clamp(&self, frame: u32) -> u32 {
        frame.min(self.total.saturating_sub(1))
    }

    /// Every clip's span, in document order.
    pub fn spans(&self) -> &[ClipSpan] {
        &self.spans
    }

    /// Spans of the tweens on `target`, sorted by start frame.
    pub fn tweens(&self, target: &PropPath) -> impl Iterator<Item = &ClipSpan> {
        self.tweens
            .get(target)
            .into_iter()
            .flatten()
            .map(|&i| &self.spans[i])
    }

    /// All tween targets, each with its tweens as indices into
    /// [`Timeline::spans`], sorted by start frame.
    pub fn tween_lists(&self) -> impl Iterator<Item = (&PropPath, &[usize])> {
        self.tweens
            .iter()
            .map(|(target, list)| (target, list.as_slice()))
    }

    /// All tween targets with their spans, sorted by start frame.
    pub fn tween_targets(&self) -> impl Iterator<Item = (&PropPath, Vec<&ClipSpan>)> {
        self.tweens
            .iter()
            .map(|(target, list)| (target, list.iter().map(|&i| &self.spans[i]).collect()))
    }

    /// Spans of the create clips for `node`.
    /// Spans of the exit clips of `node`.
    pub fn exits(&self, node: &str) -> impl Iterator<Item = &ClipSpan> {
        self.exits
            .get(&Id::from(node))
            .into_iter()
            .flatten()
            .map(|&i| &self.spans[i])
    }

    pub fn creates(&self, node: &str) -> impl Iterator<Item = &ClipSpan> {
        self.creates
            .get(&Id::from(node))
            .into_iter()
            .flatten()
            .map(|&i| &self.spans[i])
    }

    /// Spans of the create and exit clips on parts of `node`'s formula.
    pub fn part_clips(&self, node: &str) -> impl Iterator<Item = &ClipSpan> {
        self.part_clips
            .get(&Id::from(node))
            .into_iter()
            .flatten()
            .map(|&i| &self.spans[i])
    }

    /// Spans of all morph clips, in document order.
    pub fn morphs(&self) -> impl Iterator<Item = &ClipSpan> {
        self.morphs.iter().map(|&i| &self.spans[i])
    }

    /// Spans of all indicate clips, in document order.
    pub fn indicates(&self) -> impl Iterator<Item = &ClipSpan> {
        self.indicates.iter().map(|&i| &self.spans[i])
    }
}
