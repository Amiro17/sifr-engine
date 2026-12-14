//! Hit testing and bounds on a display list, in frame pixels.
//!
//! Working on the display list (not on node types) keeps this generic: any
//! node that draws can be picked. Strokes are hit by distance to the line,
//! so a long curve does not swallow clicks inside its bounding box.
//!
//! Draw functions may also register hit regions (rectangles) beside the
//! display list, for shapes whose gaps should still pick the node, such as
//! formulas: a click between two glyphs selects the formula. A region is
//! tested at the node's topmost item, so drawing order is respected.

use serde::Serialize;

use crate::display::{DisplayItem, DisplayList, Path, PathCmd};
use crate::document::Id;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn contains(&self, p: [f64; 2], pad: f64) -> bool {
        p[0] >= self.x - pad
            && p[0] <= self.x + self.w + pad
            && p[1] >= self.y - pad
            && p[1] <= self.y + self.h + pad
    }

    fn union(self, other: Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect {
            x,
            y,
            w: (self.x + self.w).max(other.x + other.w) - x,
            h: (self.y + self.h).max(other.y + other.h) - y,
        }
    }

    pub(crate) fn of_points(points: impl IntoIterator<Item = [f64; 2]>) -> Option<Rect> {
        let mut it = points.into_iter();
        let first = it.next()?;
        let (mut x0, mut y0, mut x1, mut y1) = (first[0], first[1], first[0], first[1]);
        for [x, y] in it {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        Some(Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }

    fn inflate(self, by: f64) -> Rect {
        Rect {
            x: self.x - by,
            y: self.y - by,
            w: self.w + 2.0 * by,
            h: self.h + 2.0 * by,
        }
    }
}

/// A rectangle that picks `node`, registered by its draw function.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HitRegion {
    pub node: Id,
    pub rect: Rect,
    /// With an outline (and its stroke width), a point counts only near it:
    /// a dashed or dotted line is clickable along its gaps too.
    #[serde(skip)]
    pub outline: Option<(Path, f64)>,
}

/// A node's on-screen extent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeBounds {
    pub node: Id,
    pub rect: Rect,
}

/// Flatten a path into sub-polylines (curves sampled at 8 steps). The bool
/// says whether the sub-path was closed.
pub(crate) fn flatten(path: &Path) -> Vec<(Vec<[f64; 2]>, bool)> {
    let mut out: Vec<(Vec<[f64; 2]>, bool)> = Vec::new();
    let mut current: Vec<[f64; 2]> = Vec::new();
    let finish =
        |current: &mut Vec<[f64; 2]>, closed: bool, out: &mut Vec<(Vec<[f64; 2]>, bool)>| {
            if !current.is_empty() {
                out.push((std::mem::take(current), closed));
            }
        };
    for cmd in &path.0 {
        match *cmd {
            PathCmd::MoveTo(p) => {
                finish(&mut current, false, &mut out);
                current.push(p);
            }
            PathCmd::LineTo(p) => current.push(p),
            PathCmd::QuadTo(c, p) => {
                let s = *current.last().unwrap_or(&p);
                for i in 1..=8 {
                    let t = f64::from(i) / 8.0;
                    let u = 1.0 - t;
                    current.push([
                        u * u * s[0] + 2.0 * u * t * c[0] + t * t * p[0],
                        u * u * s[1] + 2.0 * u * t * c[1] + t * t * p[1],
                    ]);
                }
            }
            PathCmd::CubicTo(c1, c2, p) => {
                let s = *current.last().unwrap_or(&p);
                for i in 1..=8 {
                    let t = f64::from(i) / 8.0;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    current.push([
                        a * s[0] + b * c1[0] + c * c2[0] + d * p[0],
                        a * s[1] + b * c1[1] + c * c2[1] + d * p[1],
                    ]);
                }
            }
            PathCmd::Close => {
                let start = current.first().copied();
                finish(&mut current, true, &mut out);
                if let Some(start) = start {
                    current.push(start);
                }
            }
        }
    }
    finish(&mut current, false, &mut out);
    out
}

fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a[0] + t * dx, a[1] + t * dy);
    ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt()
}

fn polyline_distance(p: [f64; 2], points: &[[f64; 2]], closed: bool) -> f64 {
    let mut best = f64::INFINITY;
    for pair in points.windows(2) {
        best = best.min(segment_distance(p, pair[0], pair[1]));
    }
    if closed && points.len() > 2 {
        best = best.min(segment_distance(p, points[points.len() - 1], points[0]));
    }
    if points.len() == 1 {
        best = ((p[0] - points[0][0]).powi(2) + (p[1] - points[0][1]).powi(2)).sqrt();
    }
    best
}

/// Even-odd point-in-polygon.
fn inside(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut hit = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            hit = !hit;
        }
    }
    hit
}

/// The topmost node drawn within `tolerance` pixels of `p` (or whose hit
/// region contains it), ignoring the background (empty node id).
pub fn pick(list: &DisplayList, regions: &[HitRegion], p: [f64; 2], tolerance: f64) -> Option<Id> {
    let in_region = |node: &Id| {
        regions.iter().any(|r| {
            &r.node == node
                && r.rect.contains(p, tolerance)
                && r.outline.as_ref().is_none_or(|(path, width)| {
                    flatten(path).iter().any(|(poly, closed)| {
                        polyline_distance(p, poly, *closed) <= width / 2.0 + tolerance
                    })
                })
        })
    };
    for item in list.items.iter().rev() {
        if let DisplayItem::Fill { node, .. }
        | DisplayItem::Stroke { node, .. }
        | DisplayItem::Image { node, .. } = item
            && !node.as_str().is_empty()
            && in_region(node)
        {
            return Some(node.clone());
        }
        let hit = match item {
            DisplayItem::Fill { node, path, .. } | DisplayItem::Image { node, path, .. }
                if !node.as_str().is_empty() =>
            {
                flatten(path)
                    .iter()
                    .any(|(poly, _)| {
                        inside(p, poly) || polyline_distance(p, poly, true) <= tolerance
                    })
                    .then_some(node)
            }
            DisplayItem::Stroke {
                node, path, width, ..
            } if !node.as_str().is_empty() => flatten(path)
                .iter()
                .any(|(poly, closed)| {
                    polyline_distance(p, poly, *closed) <= width / 2.0 + tolerance
                })
                .then_some(node),
            _ => None,
        };
        if let Some(node) = hit {
            return Some(node.clone());
        }
    }
    None
}

/// The on-screen bounds of every drawn node, including its hit regions.
pub fn bounds(list: &DisplayList, regions: &[HitRegion]) -> Vec<NodeBounds> {
    let mut out: Vec<NodeBounds> = Vec::new();
    let extra = regions.iter().map(|r| (&r.node, Some(r.rect)));
    let drawn = list.items.iter().filter_map(|item| match item {
        DisplayItem::Fill { node, path, .. } | DisplayItem::Image { node, path, .. } => {
            Some((node, Rect::of_points(path_points(path))))
        }
        DisplayItem::Stroke {
            node, path, width, ..
        } => Some((
            node,
            Rect::of_points(path_points(path)).map(|r| r.inflate(width / 2.0)),
        )),
        _ => None,
    });
    for (node, rect) in drawn.chain(extra) {
        let Some(rect) = rect else { continue };
        if node.as_str().is_empty() {
            continue;
        }
        match out.iter_mut().find(|b| &b.node == node) {
            Some(b) => b.rect = b.rect.union(rect),
            None => out.push(NodeBounds {
                node: node.clone(),
                rect,
            }),
        }
    }
    out
}

/// The nodes drawn entirely inside `area` (frame pixels), in drawing order:
/// what a selection box takes. Entirely, so a backdrop under everything (a
/// plane, axes) is not swept up with what is on it; hit regions count, so a
/// formula is inside when its box is.
pub fn within(list: &DisplayList, regions: &[HitRegion], area: Rect) -> Vec<Id> {
    bounds(list, regions)
        .into_iter()
        .filter(|b| {
            b.rect.x >= area.x
                && b.rect.y >= area.y
                && b.rect.x + b.rect.w <= area.x + area.w
                && b.rect.y + b.rect.h <= area.y + area.h
        })
        .map(|b| b.node)
        .collect()
}

pub(crate) fn path_points(path: &Path) -> Vec<[f64; 2]> {
    flatten(path)
        .into_iter()
        .flat_map(|(points, _)| points)
        .collect()
}
