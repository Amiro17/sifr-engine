//! Layout checks: common mistakes in how a scene looks, found by drawing
//! settled frames and measuring them, so an author (or an agent) can fix
//! them without looking at every frame.
//!
//! Checks, each with a stable code:
//! - `offscreen`: a node is drawn entirely outside the frame;
//! - `clipped`: part of a node is cut off by the frame edge;
//! - `overlap`: two formulas or labels cover each other;
//! - `crossing`: a line or outline runs through a formula or label;
//! - `small-text`: a formula or label is too small to read at the export
//!   size;
//! - `orphan`: a node attached to another is shown while that one is not;
//! - `under-caption`: something is drawn where a caption (subtitle) shows,
//!   checked at the middle of every caption cue.
//!
//! Frames are checked where things have settled: frame 0 and the last
//! frame of every beat (or the frames asked for). Mid-animation states,
//! where overlaps are expected, are not checked.

use serde::Serialize;

use crate::display::DisplayItem;
use crate::document::{Id, Value};
use crate::draw::{self, DrawContext, View};
use crate::error::Problem;
use crate::hit::{self, Rect};
use crate::scene::SceneState;
use crate::session::Session;

/// One layout problem.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub code: String,
    /// The nodes involved.
    pub nodes: Vec<Id>,
    /// The first checked frame where it shows.
    pub frame: u32,
    /// How many checked frames show it.
    pub frames: u32,
    pub message: String,
    pub hint: String,
}

/// What to check and at what size.
#[derive(Debug, Clone, PartialEq)]
pub struct LintOptions {
    /// Frame size the scene will be exported at.
    pub width: u32,
    pub height: u32,
    /// Frames to check; `None`: frame 0 and the last frame of every beat.
    pub frames: Option<Vec<u32>>,
    /// Smallest readable font size (one em), as a share of the frame's
    /// shorter side, and never below 14 px. Default 0.018: about 19 px at
    /// 1080p.
    pub min_text: f64,
}

impl Default for LintOptions {
    fn default() -> Self {
        LintOptions {
            width: 1920,
            height: 1080,
            frames: None,
            min_text: 0.018,
        }
    }
}

/// Frame 0 and the last frame of every beat.
pub fn settled_frames(session: &Session) -> Vec<u32> {
    let mut frames = vec![0];
    if let Ok(info) = session.info() {
        frames.extend(info.beats.iter().map(|b| b.end.saturating_sub(1)));
    }
    frames.sort_unstable();
    frames.dedup();
    frames
}

/// Check the layout of `session`'s scene.
pub fn lint(session: &Session, opts: &LintOptions) -> Result<Vec<Finding>, Problem> {
    let frames = opts
        .frames
        .clone()
        .unwrap_or_else(|| settled_frames(session));
    let mut found: Vec<Finding> = Vec::new();
    let mut add = |f: Finding| match found
        .iter_mut()
        .find(|g| g.code == f.code && g.nodes == f.nodes)
    {
        Some(g) => g.frames += 1,
        None => found.push(f),
    };
    for frame in frames {
        let scene = session.evaluate(frame)?;
        check_frame(session, &scene, opts)
            .into_iter()
            .for_each(&mut add);
    }
    // Captions cover the bottom of the frame (burnt in, or drawn by a
    // player): nothing should be there while one shows. Tracks are taken to
    // speak to the end of their beat (the core measures no audio).
    let fps = f64::from(session.document().fps);
    let cues = crate::captions::cues(&session.compiled()?, &std::collections::HashMap::new());
    for cue in &cues {
        let frame = ((cue.start + cue.end) / 2.0 * fps) as u32;
        let scene = session.evaluate(frame)?;
        under_caption(session, &scene, &cue.text, opts)
            .into_iter()
            .for_each(&mut add);
    }
    Ok(found)
}

/// A drawn node: its box and what kind of thing it is.
struct Drawn {
    id: Id,
    rect: Rect,
    glyphs: bool,
}

fn finding(code: &str, nodes: Vec<Id>, frame: u32, message: String, hint: &str) -> Finding {
    Finding {
        code: code.into(),
        nodes,
        frame,
        frames: 1,
        message,
        hint: hint.into(),
    }
}

fn check_frame(session: &Session, scene: &SceneState, opts: &LintOptions) -> Vec<Finding> {
    let registry = session.registry();
    let (w, h) = (opts.width, opts.height);
    let drawing = draw::build_drawing(registry, scene, w, h);
    let frame = scene.frame;
    let glyph_node = |id: &Id| {
        scene
            .node(id.as_str())
            .and_then(|n| registry.get(&n.ty))
            .is_some_and(|t| t.family == Some("glyphs"))
    };
    // The background, and backdrops (a grid across the frame), are not
    // laid out.
    let camera = |id: &Id| {
        id.as_str().is_empty()
            || scene.node(id.as_str()).is_some_and(|n| {
                n.ty == "camera" || registry.get(&n.ty).is_some_and(|t| t.backdrop)
            })
    };
    let drawn: Vec<Drawn> = hit::bounds(&drawing.list, &drawing.regions)
        .into_iter()
        .filter(|b| !camera(&b.node))
        .map(|b| Drawn {
            glyphs: glyph_node(&b.node),
            id: b.node,
            rect: b.rect,
        })
        .collect();
    let mut out = Vec::new();

    // Off-screen and clipped (a small tolerance for stroke ends and glyph
    // overhang).
    let (fw, fh) = (f64::from(w), f64::from(h));
    let slack = fh * 0.005;
    for d in &drawn {
        let r = d.rect;
        let outside = r.x + r.w < 0.0 || r.x > fw || r.y + r.h < 0.0 || r.y > fh;
        if outside {
            out.push(finding(
                "offscreen",
                vec![d.id.clone()],
                frame,
                format!("`{}` is drawn outside the frame", d.id),
                "move it into view (the default camera shows x from -8 to 8 and y from -4.5 to 4.5), or hide it until it is needed",
            ));
        } else if r.x < -slack || r.y < -slack || r.x + r.w > fw + slack || r.y + r.h > fh + slack {
            out.push(finding(
                "clipped",
                vec![d.id.clone()],
                frame,
                format!("part of `{}` is cut off by the edge of the frame", d.id),
                "move or shrink it so it fits; keep a margin of about half a unit from the edge",
            ));
        }
    }

    // Formulas and labels covering each other.
    let glyphs: Vec<&Drawn> = drawn.iter().filter(|d| d.glyphs).collect();
    for (i, a) in glyphs.iter().enumerate() {
        for b in &glyphs[i + 1..] {
            let shared = intersection(a.rect, b.rect);
            let smaller = (a.rect.w * a.rect.h).min(b.rect.w * b.rect.h);
            if smaller > 0.0 && shared > 0.15 * smaller {
                out.push(finding(
                    "overlap",
                    vec![a.id.clone(), b.id.clone()],
                    frame,
                    format!("`{}` and `{}` overlap", a.id, b.id),
                    "move one of them, or show them at different times (a morph or opacity tween)",
                ));
            }
        }
    }

    // Opaque strokes of other nodes running through a formula or label,
    // and the whole outline of a dashed or dotted line (its dots are fills,
    // and its gaps could straddle a label).
    let strokes = drawing.list.items.iter().filter_map(|item| match item {
        DisplayItem::Stroke {
            node, path, paint, ..
        } if paint.alpha() >= 0.5 => Some((node, path)),
        _ => None,
    });
    let outlines = drawing
        .regions
        .iter()
        .filter_map(|r| r.outline.as_ref().map(|(path, _)| (&r.node, path)));
    for (node, path) in strokes.chain(outlines) {
        if camera(node) || glyph_node(node) {
            continue;
        }
        let lines = hit::flatten(path);
        // A node that goes around another (a box) is not checked against it.
        let around = scene
            .node(node.as_str())
            .and_then(|n| n.prop("target"))
            .and_then(|v| match v {
                Value::Text(t) => Some(t.as_str()),
                _ => None,
            });
        for g in &glyphs {
            if &g.id == node
                || around == Some(g.id.as_str())
                || out
                    .iter()
                    .any(|f| f.code == "crossing" && f.nodes == [node.clone(), g.id.clone()])
            {
                continue;
            }
            let inner = shrink(g.rect, 0.2);
            let crosses = lines.iter().any(|(points, closed)| {
                let n = points.len();
                let segments = if *closed { n } else { n.saturating_sub(1) };
                (0..segments).any(|k| segment_hits(points[k], points[(k + 1) % n], inner))
            });
            if crosses {
                out.push(finding(
                    "crossing",
                    vec![node.clone(), g.id.clone()],
                    frame,
                    format!("a line of `{node}` runs through `{}`", g.id),
                    "move the label off the line (attach it with an offset to the side), or fade the line",
                ));
            }
        }
    }

    // Text too small to read at the export size.
    let ctx = DrawContext {
        scene,
        view: View::of(scene, w, h),
        registry,
    };
    // Relative to the frame's shorter side (its height at 16:9, its width
    // in a vertical frame), but never below 14 px on small exports.
    let min_px = (opts.min_text * fh.min(f64::from(w))).max(14.0);
    for n in scene.nodes.iter().filter(|n| n.visible) {
        if !registry
            .get(&n.ty)
            .is_some_and(|t| t.family == Some("glyphs"))
        {
            continue;
        }
        let size = n.prop("size").and_then(Value::as_number).unwrap_or(0.6);
        let scale = n.prop("scale").and_then(Value::as_number).unwrap_or(1.0);
        let em = ctx.view.px(size) * scale * ctx.frame(n).scale;
        if em.abs() < min_px {
            out.push(finding(
                "small-text",
                vec![n.id.clone()],
                frame,
                format!(
                    "`{}` is set {:.0} px tall at {w}x{h}, below a readable {:.0} px",
                    n.id,
                    em.abs(),
                    min_px
                ),
                "raise its size (0.4 scene units or more at the default camera)",
            ));
        }
    }

    // Attached nodes shown without what they are attached to.
    for n in scene.nodes.iter().filter(|n| n.visible) {
        let Some(Value::Text(target)) = n.prop("attach") else {
            continue;
        };
        if scene.node(target).is_some_and(|t| !t.visible) {
            out.push(finding(
                "orphan",
                vec![n.id.clone(), Id::from(target.as_str())],
                frame,
                format!(
                    "`{}` is shown while `{target}`, which it is attached to, is not",
                    n.id
                ),
                "create it in the same beat as what it labels, or later",
            ));
        }
    }
    out
}

/// Nodes drawn where the caption `text` shows at this frame.
fn under_caption(
    session: &Session,
    scene: &SceneState,
    text: &str,
    opts: &LintOptions,
) -> Vec<Finding> {
    let (w, h) = (opts.width, opts.height);
    let caption = draw::caption_items(text, w, h);
    let Some(DisplayItem::Fill { path, .. }) = caption.first() else {
        return Vec::new();
    };
    let points: Vec<[f64; 2]> = hit::flatten(path)
        .into_iter()
        .flat_map(|(p, _)| p)
        .collect();
    let (x0, x1) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p[0]), b.max(p[0]))
        });
    let (y0, y1) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p[1]), b.max(p[1]))
        });
    let band = Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    };
    let drawing = draw::build_drawing(session.registry(), scene, w, h);
    hit::bounds(&drawing.list, &drawing.regions)
        .into_iter()
        .filter(|b| {
            // The background and backdrops (a grid) may run behind captions.
            !b.node.as_str().is_empty()
                && scene.node(b.node.as_str()).is_some_and(|n| {
                    n.ty != "camera"
                        && !session.registry().get(&n.ty).is_some_and(|t| t.backdrop)
                })
                && intersection(b.rect, band) > 0.0
        })
        .map(|b| {
            finding(
                "under-caption",
                vec![b.node.clone()],
                scene.frame,
                format!("`{}` is drawn where the caption shows", b.node),
                "keep the bottom fifth of the frame clear while captions show (scene y above about -2.5 at the default camera)",
            )
        })
        .collect()
}

fn intersection(a: Rect, b: Rect) -> f64 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

/// A box shrunk by `share` of its size on every side.
fn shrink(r: Rect, share: f64) -> Rect {
    Rect {
        x: r.x + r.w * share,
        y: r.y + r.h * share,
        w: r.w * (1.0 - 2.0 * share),
        h: r.h * (1.0 - 2.0 * share),
    }
}

/// Whether the segment from `a` to `b` touches the box (clipped against
/// it, Liang–Barsky).
fn segment_hits(a: [f64; 2], b: [f64; 2], r: Rect) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let mut t0: f64 = 0.0;
    let mut t1: f64 = 1.0;
    for (p, q) in [
        (-dx, a[0] - r.x),
        (dx, r.x + r.w - a[0]),
        (-dy, a[1] - r.y),
        (dy, r.y + r.h - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}
