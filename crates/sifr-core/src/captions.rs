//! Captions and audio-driven timing.
//!
//! Captions come from beats (`caption`: shown for the whole beat) and audio
//! tracks (`caption`: what the track says, shown while it plays). Track
//! lengths are not in the document: the caller measures the audio files
//! (the core reads no files) and passes their lengths in seconds. Long
//! captions are split into cues of at most two lines of [`LINE`]
//! characters, timed by length.

use std::collections::HashMap;

use crate::compile::Compiled;
use crate::document::Document;
use crate::ops::{Op, Transaction};

/// Characters per caption line.
pub const LINE: usize = 42;

/// A cue in a caption: `[slope]` (named `slope`) or `[tan: tangent line]`
/// (named `tan`), as the range of spoken words it covers.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub name: String,
    /// Index of its first word among the spoken words, and how many.
    pub word: usize,
    pub words: usize,
}

/// A delivery direction in a track's caption: `{whispers}` or
/// `{warmly, unhurried}`. It tells an expressive voice how to say the words
/// after it, and is neither shown nor counted as words.
#[derive(Debug, Clone, PartialEq)]
pub struct Direction {
    /// Its words, trimmed.
    pub text: String,
    /// Index of the spoken word it comes before.
    pub word: usize,
}

/// A caption without its cue brackets and delivery directions: what is
/// shown and spoken.
pub fn spoken(text: &str) -> String {
    parse(text).spoken
}

/// The cues marked in a caption.
pub fn marks(text: &str) -> Vec<Mark> {
    parse(text).marks
}

/// The delivery directions in a caption, in order.
pub fn directions(text: &str) -> Vec<Direction> {
    parse(text).directions
}

/// A caption as an expressive voice reads it: the spoken words, with each
/// direction as an audio tag in square brackets (`{whispers}` becomes
/// `[whispers]`). Cue brackets are gone, so the only brackets left are the
/// directions.
pub fn directed(text: &str) -> String {
    parse(text).directed
}

/// Whether a caption's directions parse: every `{` closed, none empty, and
/// none inside a cue's brackets (nor a cue inside one). The message says
/// what is wrong, for [`crate::error::ValidationError::Caption`].
pub fn check(text: &str) -> Result<(), String> {
    #[derive(PartialEq)]
    enum In {
        Text,
        Cue,
        Direction(usize),
    }
    let mut state = In::Text;
    for (i, c) in text.char_indices() {
        state = match (state, c) {
            (In::Text, '[') => In::Cue,
            (In::Text, '{') => In::Direction(i + 1),
            (In::Text, '}') => return Err("a `}` closes no direction".into()),
            (In::Cue, '{' | '}') => {
                return Err(
                    "a direction inside a cue's brackets: put `{...}` before the `[`".into(),
                );
            }
            (In::Cue, ']') => In::Text,
            (In::Direction(from), '}') => {
                if text[from..i].trim().is_empty() {
                    return Err("an empty direction `{}`".into());
                }
                In::Text
            }
            (In::Direction(_), '{') => return Err("a `{` inside a direction".into()),
            (In::Direction(_), '[' | ']') => {
                return Err(
                    "brackets inside a direction: write `{whispers}`, not `{[whispers]}`".into(),
                );
            }
            (state, _) => state,
        };
    }
    if let In::Direction(_) = state {
        return Err("a direction `{` is never closed".into());
    }
    Ok(())
}

#[derive(Default)]
struct Parsed {
    spoken: String,
    directed: String,
    marks: Vec<Mark>,
    directions: Vec<Direction>,
}

fn parse(text: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut rest = text;
    // How many words `p.spoken` holds, not counting a word still open at
    // its end (one a cue's words join without a space).
    let words = |out: &str| {
        out.split_whitespace().count()
            - usize::from(!out.is_empty() && !out.ends_with(char::is_whitespace))
    };
    while let Some(open) = rest.find(['[', '{']) {
        let close = if rest[open..].starts_with('[') {
            ']'
        } else {
            '}'
        };
        let Some(len) = rest[open..].find(close) else {
            break;
        };
        p.spoken.push_str(&rest[..open]);
        p.directed.push_str(&rest[..open]);
        let inner = &rest[open + 1..open + len];
        rest = &rest[open + len + 1..];
        if close == '}' {
            let text = inner.trim();
            p.directed.push('[');
            p.directed.push_str(text);
            p.directed.push(']');
            p.directions.push(Direction {
                text: text.to_owned(),
                word: p.spoken.split_whitespace().count(),
            });
            continue;
        }
        let (name, said) = match inner.split_once(':') {
            Some((name, said)) => (name.trim().to_owned(), said.trim()),
            None => (cue_name(inner), inner.trim()),
        };
        let word = words(&p.spoken);
        p.spoken.push_str(said);
        p.directed.push_str(said);
        p.marks.push(Mark {
            name,
            word,
            words: said.split_whitespace().count().max(1),
        });
    }
    p.spoken.push_str(rest);
    p.directed.push_str(rest);
    if !p.directions.is_empty() {
        // A direction leaves the spaces on both sides of it.
        p.spoken = p.spoken.split_whitespace().collect::<Vec<_>>().join(" ");
        p.directed = p.directed.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    p
}

/// A cue's name from its words: lower case, spaces as `_`.
fn cue_name(words: &str) -> String {
    words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .to_lowercase()
}

/// When each word of `text` (spoken, without brackets) is said, as
/// `(start, end)` seconds from the start of `duration` seconds of speech:
/// in proportion to its letters, with pauses after punctuation (a comma
/// three letters long, a full stop six).
pub fn word_times(text: &str, duration: f64) -> Vec<(f64, f64)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let letters = |w: &str| w.chars().filter(|c| c.is_alphanumeric()).count().max(1) as f64;
    let pause = |w: &str| match w.chars().last() {
        Some(',' | ';' | ':') => 3.0,
        Some('.' | '!' | '?') => 6.0,
        _ => 0.0,
    };
    let total: f64 = words.iter().map(|w| letters(w) + 1.0 + pause(w)).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let unit = duration / total;
    let mut at = 0.0;
    words
        .iter()
        .map(|w| {
            let start = at;
            let end = start + (letters(w) + 1.0) * unit;
            at = end + pause(w) * unit;
            (start, end)
        })
        .collect()
}

/// One caption on screen from `start` to `end` seconds; lines are separated
/// by `\n`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Every caption cue of the document, in time order. `seconds` holds the
/// measured length of audio tracks by id; a captioned track whose length is
/// not given is shown to the end of its beat.
pub fn cues(c: &Compiled<'_>, seconds: &HashMap<String, f64>) -> Vec<Cue> {
    let doc = c.document();
    let fps = f64::from(doc.fps);
    let starts = c.timeline().beat_starts();
    let total = f64::from(c.timeline().total_frames()) / fps;
    let mut out = Vec::new();
    for (bi, beat) in doc.beats.iter().enumerate() {
        if let Some(text) = beat.caption.as_deref() {
            let start = f64::from(starts[bi]) / fps;
            split(text, start, start + f64::from(beat.frames) / fps, &mut out);
        }
    }
    for track in &doc.audio {
        let (Some(text), Some(bi)) = (
            track.caption.as_deref(),
            doc.beats.iter().position(|b| b.id == track.beat),
        ) else {
            continue;
        };
        let start = (f64::from(starts[bi]) + f64::from(track.offset)) / fps;
        let end = match seconds.get(track.id.as_str()).or(track.seconds.as_ref()) {
            Some(len) => start + len,
            None => f64::from(starts[bi] + doc.beats[bi].frames) / fps,
        };
        split(&spoken(text), start.max(0.0), end.min(total), &mut out);
    }
    out.retain(|cue| cue.end > cue.start);
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// One line of a video's transcript: what a narration track (or a beat's
/// own caption) says, whole, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// The beat it is said in.
    pub beat: String,
    /// The audio track that says it; none for a beat's caption.
    pub track: Option<String>,
    /// The words as said and shown: without cue brackets and directions.
    pub text: String,
}

/// What the video says, in time order: each captioned audio track's words
/// and each beat's own caption, whole (where [`cues`] splits them for the
/// screen), timed as `cues` times them.
pub fn transcript(c: &Compiled<'_>, seconds: &HashMap<String, f64>) -> Vec<Line> {
    let doc = c.document();
    let fps = f64::from(doc.fps);
    let starts = c.timeline().beat_starts();
    let total = f64::from(c.timeline().total_frames()) / fps;
    let mut out = Vec::new();
    for (bi, beat) in doc.beats.iter().enumerate() {
        if let Some(text) = beat.caption.as_deref() {
            let start = f64::from(starts[bi]) / fps;
            out.push(Line {
                start,
                end: start + f64::from(beat.frames) / fps,
                beat: beat.id.to_string(),
                track: None,
                text: text.trim().to_owned(),
            });
        }
    }
    for track in &doc.audio {
        let (Some(text), Some(bi)) = (
            track.caption.as_deref(),
            doc.beats.iter().position(|b| b.id == track.beat),
        ) else {
            continue;
        };
        let start = (f64::from(starts[bi]) + f64::from(track.offset)) / fps;
        let end = match seconds.get(track.id.as_str()).or(track.seconds.as_ref()) {
            Some(len) => start + len,
            None => f64::from(starts[bi] + doc.beats[bi].frames) / fps,
        };
        out.push(Line {
            start: start.max(0.0),
            end: end.min(total),
            beat: track.beat.to_string(),
            track: Some(track.id.to_string()),
            text: spoken(text).trim().to_owned(),
        });
    }
    out.retain(|l| !l.text.is_empty());
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// The cue on screen at `seconds`, if any (the latest to start).
pub fn at(cues: &[Cue], seconds: f64) -> Option<&Cue> {
    cues.iter()
        .filter(|c| c.start <= seconds && seconds < c.end)
        .max_by(|a, b| a.start.total_cmp(&b.start))
}

/// Break `text` into cues of about equal length, each at most two lines of
/// about [`LINE`] characters (split at the word nearest the middle), sharing
/// `[start, end)` in proportion to their length.
fn split(text: &str, start: f64, end: f64, out: &mut Vec<Cue>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let length = |ws: &[&str]| {
        ws.iter()
            .map(|w| w.chars().count() + 1)
            .sum::<usize>()
            .saturating_sub(1)
    };
    let total = length(&words);
    if total == 0 {
        return;
    }
    let count = total.div_ceil(2 * LINE);
    let target = total as f64 / count as f64;
    let mut chunks: Vec<Vec<&str>> = vec![Vec::new()];
    for word in words {
        let room = chunks.len() < count;
        let current = chunks.last_mut().expect("one chunk");
        let grown = length(current) + 1 + word.chars().count();
        if !current.is_empty() && grown as f64 > target * 1.1 && room {
            chunks.push(vec![word]);
        } else {
            current.push(word);
        }
    }
    let lines = |ws: &[&str]| -> String {
        if length(ws) <= LINE || ws.len() < 2 {
            return ws.join(" ");
        }
        // Two lines, broken where they come out most even.
        let half = length(ws) as f64 / 2.0;
        let cut = (1..ws.len())
            .min_by(|&a, &b| {
                let d = |i: usize| (length(&ws[..i]) as f64 - half).abs();
                d(a).total_cmp(&d(b))
            })
            .unwrap_or(1);
        format!(
            "{}
{}",
            ws[..cut].join(" "),
            ws[cut..].join(" ")
        )
    };
    // Shares of the chunks' own lengths, so the last cue ends with `end`.
    let sum: usize = chunks.iter().map(|c| length(c)).sum::<usize>().max(1);
    let mut t = start;
    for chunk in &chunks {
        let share = (end - start) * length(chunk) as f64 / sum as f64;
        out.push(Cue {
            start: t,
            end: t + share,
            text: lines(chunk),
        });
        t += share;
    }
}

fn stamp(seconds: f64, separator: char) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02}{separator}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// SubRip (`.srt`) text.
pub fn srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            stamp(cue.start, ','),
            stamp(cue.end, ','),
            cue.text
        ));
    }
    out
}

/// WebVTT (`.vtt`) text.
pub fn vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for cue in cues {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            stamp(cue.start, '.'),
            stamp(cue.end, '.'),
            cue.text
        ));
    }
    out
}

/// How [`fit_beats`] fits.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Fit {
    /// Seconds of quiet after the audio.
    pub pad: f64,
    /// Only lengthen beats, never shorten them.
    pub grow_only: bool,
    /// Scale each fitted beat's clips (their offsets and set lengths) with
    /// the beat, so the animation spreads over the narration instead of
    /// running early and waiting.
    pub stretch: bool,
}

/// A transaction resizing every beat that has audio so it lasts until its
/// audio ends plus `fit.pad` seconds. `seconds` holds each track's measured
/// length by id; beats whose tracks are all unmeasured are left alone.
///
/// A beat never becomes shorter than its clips need (without `stretch`), so
/// fitting cannot cut a clip off.
pub fn fit_beats(doc: &Document, seconds: &HashMap<String, f64>, fit: Fit) -> Transaction {
    let fps = f64::from(doc.fps);
    let mut ops = Vec::new();
    // Record each measured length, so cued clips follow the words.
    for track in &doc.audio {
        if let Some(&len) = seconds.get(track.id.as_str())
            && track.seconds != Some(len)
        {
            let mut t = track.clone();
            t.seconds = Some(len);
            ops.push(Op::SetAudio { track: t });
        }
    }
    // Where each clip placed by another clip starts now, in frames into its
    // beat (the others start at their offset).
    let anchored: HashMap<(usize, usize), u32> = crate::timeline::Timeline::new(doc)
        .map(|t| {
            t.spans()
                .iter()
                .filter(|s| doc.beats[s.beat].clips[s.clip].anchor().is_some())
                .map(|s| ((s.beat, s.clip), s.start - t.beat_starts()[s.beat]))
                .collect()
        })
        .unwrap_or_default();
    let start_of = |bi: usize, ci: usize, clip: &crate::document::Clip| {
        anchored
            .get(&(bi, ci))
            .copied()
            .unwrap_or(clip.offset.max(0) as u32)
    };
    for (bi, beat) in doc.beats.iter().enumerate() {
        let Some(needed) = doc
            .audio
            .iter()
            .filter(|t| t.beat == beat.id)
            .filter_map(|t| {
                let len = seconds.get(t.id.as_str())?;
                Some(f64::from(t.offset) / fps + len + fit.pad)
            })
            .fold(None::<f64>, |acc, end| {
                Some(acc.map_or(end, |a| a.max(end)))
            })
        else {
            continue;
        };
        // Less a hair, so 1.9 s at 30 fps is 57 frames, not 58.
        let mut frames = ((needed * fps - 1e-6).ceil() as i64).clamp(1, i64::from(u32::MAX)) as u32;
        if fit.grow_only {
            frames = frames.max(beat.frames);
        }
        if !fit.stretch {
            let clips_end = beat
                .clips
                .iter()
                .enumerate()
                .map(|(ci, c)| start_of(bi, ci, c) + c.frames.unwrap_or(1))
                .max()
                .unwrap_or(1);
            frames = frames.max(clips_end);
        }
        if frames == beat.frames {
            continue;
        }
        ops.push(Op::ResizeBeat {
            id: beat.id.clone(),
            frames,
        });
        if fit.stretch {
            let ratio = f64::from(frames) / f64::from(beat.frames);
            // Scale start and end (not offset and length), so clips that
            // meet still meet after rounding instead of overlapping.
            let scale = |f: u32| ((f64::from(f) * ratio).round() as u32).min(frames);
            for (ci, clip) in beat.clips.iter().enumerate() {
                let base = start_of(bi, ci, clip);
                let start = scale(base).min(frames - 1);
                let mut scaled = clip.clone();
                // A clip placed by another keeps its anchor: the distance
                // from it scales like everything else.
                scaled.offset = if clip.anchor().is_some() {
                    (f64::from(clip.offset) * ratio).round() as i32
                } else {
                    start as i32
                };
                scaled.frames = clip.frames.map(|f| {
                    scale(base + f)
                        .saturating_sub(start)
                        .clamp(1, frames - start)
                });
                if scaled != *clip {
                    ops.push(Op::SetClip { clip: scaled });
                }
            }
        }
    }
    Transaction::labelled("fit beats to audio", ops)
}
