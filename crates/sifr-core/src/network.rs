//! Networks (graphs): vertices joined by edges, laid out automatically
//! (on a circle, by forces, as a tree or on a grid) and drawn like a
//! formula. Each vertex and each edge is a part, so they come in, are
//! highlighted and morph one by one; a morph between two layouts of one
//! network moves every vertex and edge to its new place.
//!
//! The force layout uses only `+ - * /` and `sqrt`, which are exact in
//! IEEE arithmetic, so it settles the same way in the browser and in an
//! export.

use crate::charts::place;
use crate::display::Paint;
use crate::document::{Node, Prop, Value};
use crate::scene::NodeState;
use crate::typeset::{self, Formula, FormulaPart, Item, MarkShape};

/// At most this many vertices and edges.
pub const MAX_VERTICES: usize = 100;
pub const MAX_EDGES: usize = 1000;

/// The edges when none are given: a triangle.
pub const DEFAULT_EDGES: &str = "a-b, b-c, c-a";

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// Drawn as an arrow (`a->b`).
    pub directed: bool,
    /// TeX written beside it (`a-b: 4`).
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    pub vertices: Vec<String>,
    pub edges: Vec<Edge>,
}

impl Graph {
    /// An edge's part name: its ends joined by `_` (`a_b`).
    pub fn edge_part(&self, e: &Edge) -> String {
        format!("{}_{}", self.vertices[e.from], self.vertices[e.to])
    }
}

fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Read a network: `vertices` ("a, b, c"; default the ones the edges
/// name, in order) and `edges` ("a-b, b->c, c-a: 2").
pub fn parse(vertices: Option<&str>, edges: &str) -> Result<Graph, String> {
    let mut names: Vec<String> = Vec::new();
    if let Some(list) = vertices {
        for v in list.split(',').map(str::trim).filter(|v| !v.is_empty()) {
            if !is_name(v) {
                return Err(format!(
                    "vertex `{v}` is not a name: use letters, digits and _ (not starting with a digit), and give it a label in `labels`"
                ));
            }
            if names.iter().any(|n| n == v) {
                return Err(format!("vertex `{v}` is listed twice"));
            }
            names.push(v.to_owned());
        }
    }
    let listed = vertices.is_some();
    let mut out = Vec::new();
    for item in edges.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (spec, label) = match item.split_once(':') {
            Some((s, l)) => (
                s.trim(),
                Some(l.trim().to_owned()).filter(|l| !l.is_empty()),
            ),
            None => (item, None),
        };
        let (a, b, directed) = if let Some((a, b)) = spec.split_once("->") {
            (a.trim(), b.trim(), true)
        } else if let Some((a, b)) = spec.split_once('-') {
            (a.trim(), b.trim(), false)
        } else {
            return Err(format!(
                "edge `{item}` has no `-` or `->`: write `a-b` for a line or `a->b` for an arrow"
            ));
        };
        for v in [a, b] {
            if !is_name(v) {
                return Err(format!(
                    "edge `{item}`: `{v}` is not a vertex name (letters, digits and _); write `a-b`, `a->b` or `a-b: label`"
                ));
            }
            if !names.iter().any(|n| n == v) {
                if listed {
                    return Err(format!(
                        "edge `{item}` names `{v}`, which is not one of the vertices ({})",
                        names.join(", ")
                    ));
                }
                names.push(v.to_owned());
            }
        }
        let index = |v: &str| names.iter().position(|n| n == v).unwrap_or(0);
        out.push(Edge {
            from: index(a),
            to: index(b),
            directed,
            label,
        });
    }
    if names.len() > MAX_VERTICES {
        return Err(format!(
            "{} vertices: a network has at most {MAX_VERTICES}",
            names.len()
        ));
    }
    if out.len() > MAX_EDGES {
        return Err(format!(
            "{} edges: a network has at most {MAX_EDGES}",
            out.len()
        ));
    }
    let graph = Graph {
        vertices: names,
        edges: out,
    };
    // Part names: each vertex's own, each edge's ends joined by `_`.
    let mut seen = graph.vertices.clone();
    for e in &graph.edges {
        let part = graph.edge_part(e);
        if seen.contains(&part) {
            return Err(if graph.vertices.contains(&part) {
                format!("edge `{part}` would take the name of vertex `{part}`: rename the vertex")
            } else {
                format!("edge `{part}` is given twice")
            });
        }
        seen.push(part);
    }
    Ok(graph)
}

fn text_prop<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    match node.props.get(name) {
        Some(Prop::Const(Value::Text(s))) => Some(s.as_str()),
        _ => None,
    }
}

/// Validate a `network` node: its edges and vertices read, edge labels
/// typeset, its `root` is a vertex and it has one label per vertex.
pub fn check(node: &Node) -> Result<(), String> {
    let graph = parse(
        text_prop(node, "vertices"),
        text_prop(node, "edges").unwrap_or(DEFAULT_EDGES),
    )?;
    for e in &graph.edges {
        if let Some(label) = &e.label {
            typeset::typeset(label)
                .map_err(|err| format!("the label of edge `{}`: {err}", graph.edge_part(e)))?;
        }
    }
    if let Some(root) = text_prop(node, "root")
        && !graph.vertices.iter().any(|v| v == root)
    {
        return Err(format!(
            "root `{root}` is not a vertex ({})",
            graph.vertices.join(", ")
        ));
    }
    if let Some(labels) = text_prop(node, "labels") {
        let rows = typeset::table_cells(labels);
        if rows.len() > 1 {
            return Err("labels: one row, `&` between them (no `\\\\`)".into());
        }
        let count = rows.first().map_or(0, Vec::len);
        if count != graph.vertices.len() {
            return Err(format!(
                "{count} labels for {} vertices ({}): give one per vertex, `&` between them",
                graph.vertices.len(),
                graph.vertices.join(", ")
            ));
        }
    }
    Ok(())
}

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn text<'a>(node: &'a NodeState, name: &str) -> Option<&'a str> {
    match node.prop(name) {
        Some(Value::Text(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// On a circle, the first at the top, going clockwise.
fn circle(n: usize) -> Vec<[f64; 2]> {
    if n == 1 {
        return vec![[0.0, 0.0]];
    }
    (0..n)
        .map(|k| {
            let a = std::f64::consts::FRAC_PI_2 - std::f64::consts::TAU * k as f64 / n as f64;
            [a.cos(), a.sin()]
        })
        .collect()
}

/// Rows from the top left, as square as can be.
fn grid(n: usize) -> Vec<[f64; 2]> {
    let mut cols = 1;
    while cols * cols < n {
        cols += 1;
    }
    (0..n)
        .map(|k| [(k % cols) as f64, -((k / cols) as f64)])
        .collect()
}

/// Layers by distance from `root` (edges either way), each parent over the
/// middle of its children; vertices it does not reach start trees of
/// their own beside it.
fn tree(g: &Graph, root: usize) -> Vec<[f64; 2]> {
    let n = g.vertices.len();
    let mut next = vec![Vec::new(); n];
    for e in &g.edges {
        if e.from != e.to {
            next[e.from].push(e.to);
            next[e.to].push(e.from);
        }
    }
    let mut depth = vec![usize::MAX; n];
    let mut children = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for start in std::iter::once(root).chain(0..n) {
        if depth[start] != usize::MAX {
            continue;
        }
        roots.push(start);
        depth[start] = 0;
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(u) = queue.pop_front() {
            for &v in &next[u] {
                if depth[v] == usize::MAX {
                    depth[v] = depth[u] + 1;
                    children[u].push(v);
                    queue.push_back(v);
                }
            }
        }
    }
    // Leaves take the next slot from the left; parents sit over the middle
    // of their children (children are placed first, without recursion).
    let mut x = vec![0.0; n];
    let mut slot = 0.0;
    for &r in &roots {
        let mut stack = vec![(r, false)];
        while let Some((v, done)) = stack.pop() {
            if children[v].is_empty() {
                x[v] = slot;
                slot += 1.0;
            } else if done {
                let (first, last) = (children[v][0], children[v][children[v].len() - 1]);
                x[v] = (x[first] + x[last]) / 2.0;
            } else {
                stack.push((v, true));
                for &c in children[v].iter().rev() {
                    stack.push((c, false));
                }
            }
        }
    }
    (0..n).map(|v| [x[v], -(depth[v] as f64)]).collect()
}

/// Springs along the edges, every pair pushing apart, a weak pull to the
/// middle; from well spread starting points, cooling over a fixed number
/// of steps.
fn force(g: &Graph) -> Vec<[f64; 2]> {
    let n = g.vertices.len();
    if n == 1 {
        return vec![[0.0, 0.0]];
    }
    let frac = |v: f64| v - v.floor();
    let mut p: Vec<[f64; 2]> = (0..n)
        .map(|k| {
            let k = k as f64;
            [
                frac(0.5 + k * 0.754_877_666_246_692_7),
                frac(0.5 + k * 0.569_840_290_998_053_2),
            ]
        })
        .collect();
    let k = (1.0 / n as f64).sqrt();
    let steps = 300;
    for step in 0..steps {
        let heat = 0.1 * (1.0 - step as f64 / steps as f64);
        let mut push = vec![[0.0f64; 2]; n];
        for i in 0..n {
            for j in i + 1..n {
                let mut d = [p[i][0] - p[j][0], p[i][1] - p[j][1]];
                let mut len2 = d[0] * d[0] + d[1] * d[1];
                if len2 < 1e-18 {
                    d = [1e-6 * (i as f64 + 1.0), 1e-6 * (j as f64 + 1.0)];
                    len2 = d[0] * d[0] + d[1] * d[1];
                }
                // k^2 / distance, along the unit direction.
                let f = k * k / len2;
                push[i] = [push[i][0] + d[0] * f, push[i][1] + d[1] * f];
                push[j] = [push[j][0] - d[0] * f, push[j][1] - d[1] * f];
            }
        }
        for e in g.edges.iter().filter(|e| e.from != e.to) {
            let d = [p[e.from][0] - p[e.to][0], p[e.from][1] - p[e.to][1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
            // distance^2 / k, along the unit direction.
            let f = len / k;
            push[e.from] = [push[e.from][0] - d[0] * f, push[e.from][1] - d[1] * f];
            push[e.to] = [push[e.to][0] + d[0] * f, push[e.to][1] + d[1] * f];
        }
        for i in 0..n {
            let pull = 0.2 * k;
            let d = [
                push[i][0] - (p[i][0] - 0.5) * pull,
                push[i][1] - (p[i][1] - 0.5) * pull,
            ];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if len > 0.0 {
                let s = len.min(heat) / len;
                p[i] = [p[i][0] + d[0] * s, p[i][1] + d[1] * s];
            }
        }
    }
    p
}

/// Points scaled into a `w` x `h` box about the origin: each axis on its
/// own (`stretch`), or both alike, keeping the shape.
fn fit(raw: &[[f64; 2]], w: f64, h: f64, stretch: bool) -> Vec<[f64; 2]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in raw {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let span = [hi[0] - lo[0], hi[1] - lo[1]];
    let scale = |size: f64, span: f64| (span > 1e-12).then_some(size / span);
    let (sx, sy) = (scale(w, span[0]), scale(h, span[1]));
    let (sx, sy) = if stretch {
        (sx.unwrap_or(0.0), sy.unwrap_or(0.0))
    } else {
        let s = match (sx, sy) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => 0.0,
        };
        (s, s)
    };
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    raw.iter()
        .map(|p| [(p[0] - c[0]) * sx, (p[1] - c[1]) * sy])
        .collect()
}

/// A network laid out in `width` x `height` scene units about its
/// position, set in em of `size` (its labels' size). Parts: each vertex
/// (its circle and label) by its name, then each edge (its line, head
/// and label) as `a_b`.
pub fn layout(node: &NodeState) -> Option<Formula> {
    let graph = parse(
        text(node, "vertices"),
        text(node, "edges").unwrap_or(DEFAULT_EDGES),
    )
    .ok()?;
    let n = graph.vertices.len();
    if n == 0 {
        return None;
    }
    let em = number(node, "size", 0.4).max(1e-3);
    let (w, h) = (
        number(node, "width", 5.0).max(0.1),
        number(node, "height", 3.5).max(0.1),
    );
    let r = number(node, "radius", 0.3).max(0.0);
    let thick = number(node, "lineWidth", 0.04).max(0.0) / em;
    let kind = text(node, "layout").unwrap_or("circle");
    let root = text(node, "root")
        .and_then(|r| graph.vertices.iter().position(|v| v == r))
        .unwrap_or(0);
    let raw = match kind {
        "force" => force(&graph),
        "tree" => tree(&graph, root),
        "grid" => grid(n),
        _ => circle(n),
    };
    let stretch = matches!(kind, "tree" | "grid");
    let centres = fit(
        &raw,
        (w - 2.0 * r).max(0.0),
        (h - 2.0 * r).max(0.0),
        stretch,
    );

    let axis = crate::font::font().constants.axis_height;
    let at = |p: [f64; 2]| [(p[0] + w / 2.0) / em, p[1] / em + axis];
    let rr = r / em;
    let mut f = Formula {
        width: w / em,
        height: h / 2.0 / em + axis,
        depth: h / 2.0 / em - axis,
        items: Vec::new(),
        parts: Vec::new(),
    };
    let show = !matches!(node.prop("showLabels"), Some(Value::Bool(false)));
    let given: Vec<String> = text(node, "labels")
        .map(|src| {
            typeset::table_cells(src)
                .first()
                .map(|row| row.iter().map(|(_, c)| (*c).to_owned()).collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let edge_paint = text(node, "edgeColor").and_then(Paint::parse);
    // A label centred on a point (its own parts dropped: the network
    // names its parts).
    let label_at = |f: &mut Formula, src: &str, c: [f64; 2]| {
        if let Ok(mut l) = typeset::typeset(src) {
            l.parts.clear();
            let (lw, lh, ld) = (l.width, l.height, l.depth);
            place(f, l, c[0] - lw / 2.0, c[1] - (lh - ld) / 2.0);
        }
    };

    for (i, &c) in centres.iter().enumerate() {
        let start = f.items.len();
        let [cx, cy] = at(c);
        if show {
            f.items.push(Item::Mark {
                shape: MarkShape::Ellipse,
                x: cx - rr,
                y: cy - rr,
                w: 2.0 * rr,
                h: 2.0 * rr,
                thickness: thick,
                color: None,
            });
            let src = given
                .get(i)
                .map_or(graph.vertices[i].as_str(), String::as_str);
            label_at(&mut f, src, [cx, cy]);
        } else {
            // A filled dot: a circle stroked as wide as its radius.
            f.items.push(Item::Mark {
                shape: MarkShape::Ellipse,
                x: cx - rr / 2.0,
                y: cy - rr / 2.0,
                w: rr,
                h: rr,
                thickness: rr * 1.02,
                color: None,
            });
        }
        f.parts.push(FormulaPart {
            name: graph.vertices[i].clone(),
            items: start..f.items.len(),
        });
    }

    for e in &graph.edges {
        let start = f.items.len();
        let (p, q) = (at(centres[e.from]), at(centres[e.to]));
        let line = |f: &mut Formula, a: [f64; 2], b: [f64; 2]| {
            f.items.push(Item::Mark {
                shape: MarkShape::Line,
                x: a[0],
                y: a[1],
                w: b[0] - a[0],
                h: b[1] - a[1],
                thickness: thick,
                color: edge_paint,
            });
        };
        if e.from == e.to {
            // A loop above the vertex, its label above that.
            let lr = rr * 0.7;
            f.items.push(Item::Mark {
                shape: MarkShape::Ellipse,
                x: p[0] - lr,
                y: p[1] + rr * 0.6,
                w: 2.0 * lr,
                h: 2.0 * lr,
                thickness: thick,
                color: edge_paint,
            });
            if let Some(src) = &e.label {
                label_at(&mut f, src, [p[0], p[1] + rr * 0.6 + 2.0 * lr + 0.6]);
            }
        } else {
            let d = [q[0] - p[0], q[1] - p[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if len > 0.0 {
                let u = [d[0] / len, d[1] / len];
                // From outline to outline.
                let gap = rr + thick / 2.0;
                if len > 2.0 * gap {
                    let a = [p[0] + u[0] * gap, p[1] + u[1] * gap];
                    let b = [q[0] - u[0] * gap, q[1] - u[1] * gap];
                    line(&mut f, a, b);
                    if e.directed {
                        // Two strokes back from the tip, 28 degrees off.
                        let head = (0.2 / em).max(3.0 * thick).min((len - 2.0 * gap) * 0.5);
                        let (cos, sin) = (0.882_947_592_858_927, 0.469_471_562_785_890_8);
                        for s in [1.0, -1.0] {
                            let back = [-u[0] * cos + s * u[1] * sin, -u[1] * cos - s * u[0] * sin];
                            line(&mut f, b, [b[0] + back[0] * head, b[1] + back[1] * head]);
                        }
                    }
                }
                if let Some(src) = &e.label {
                    // Beside the middle, on the side facing up (or left).
                    let mut nrm = [-u[1], u[0]];
                    if nrm[1] < -1e-9 || (nrm[1].abs() <= 1e-9 && nrm[0] > 0.0) {
                        nrm = [-nrm[0], -nrm[1]];
                    }
                    let size =
                        typeset::typeset(src).map_or(0.0, |l| l.width.max(l.height + l.depth));
                    let off = 0.35 + size / 2.0;
                    let mid = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
                    label_at(&mut f, src, [mid[0] + nrm[0] * off, mid[1] + nrm[1] * off]);
                }
            }
        }
        f.parts.push(FormulaPart {
            name: graph.edge_part(e),
            items: start..f.items.len(),
        });
    }
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_edges_and_names_parts() {
        let g = parse(None, "a-b, b->c, c-a: 2").unwrap();
        assert_eq!(g.vertices, ["a", "b", "c"]);
        assert!(g.edges[1].directed);
        assert_eq!(g.edges[2].label.as_deref(), Some("2"));
        assert_eq!(g.edge_part(&g.edges[0]), "a_b");
        for bad in ["a--b", "a b", "a-b, a-b", "1-2", "a=b"] {
            assert!(parse(None, bad).is_err(), "{bad}");
        }
        assert!(parse(Some("a, b"), "a-c").is_err());
        assert!(parse(Some("a_b, a, b"), "a-b").is_err());
        assert_eq!(
            parse(Some("x, a, b"), "a-b").unwrap().vertices,
            ["x", "a", "b"]
        );
    }

    #[test]
    fn layouts_fill_their_box() {
        let g = parse(None, "r-a, r-b, a-c, a-d").unwrap();
        let t = fit(&tree(&g, 0), 4.0, 2.0, true);
        // The root on top, in the middle of its children.
        assert!((t[0][1] - 1.0).abs() < 1e-12);
        assert!((t[0][0] - (t[1][0] + t[2][0]) / 2.0).abs() < 1e-12);
        let p = fit(&force(&g), 4.0, 2.0, false);
        for q in &p {
            assert!(q[0].abs() <= 2.0 + 1e-9 && q[1].abs() <= 1.0 + 1e-9);
        }
        assert_eq!(
            grid(5),
            [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [0.0, -1.0], [1.0, -1.0]]
        );
    }
}
