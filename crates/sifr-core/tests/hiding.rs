//! What an opaque solid hides, checked against plain geometry: for a
//! pixel, the body a ray from the camera meets first must be the one the
//! view drew there.

use sifr_core::display::PathCmd;
use sifr_core::space::{Camera3, V3};
use sifr_core::{DisplayItem, DisplayList, Session};

const W: u32 = 1280;
const H: u32 = 720;
/// Pixels per scene unit at this size (16 units across).
const PX: f64 = 80.0;

fn ok(nodes: &str) -> Session {
    Session::from_json(&format!(
        r#"{{"schema": 1, "fps": 30, "params": [], "nodes": [{nodes}], "beats": [], "audio": []}}"#
    ))
    .unwrap_or_else(|p| panic!("{p:?}"))
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn along(a: V3, d: V3, t: f64) -> V3 {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

/// A body the test knows the shape of.
#[derive(Clone, Copy)]
enum Body {
    /// A box about `centre`, `half` its size each way.
    Box(&'static str, V3, V3),
    Ball(&'static str, V3, f64),
    /// The flat sheet z = `0` over x and y from -`1` to `1`.
    Sheet(&'static str, f64, f64),
}

impl Body {
    fn id(&self) -> &'static str {
        match self {
            Body::Box(id, ..) | Body::Ball(id, ..) | Body::Sheet(id, ..) => id,
        }
    }

    /// Where the line `o + t w` first meets it, as t.
    fn met(&self, o: V3, w: V3) -> Option<f64> {
        match *self {
            Body::Box(_, centre, half) => {
                let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
                for k in 0..3 {
                    let (lo, hi) = (centre[k] - half[k], centre[k] + half[k]);
                    if w[k].abs() < 1e-12 {
                        if o[k] < lo || o[k] > hi {
                            return None;
                        }
                        continue;
                    }
                    let (a, b) = ((lo - o[k]) / w[k], (hi - o[k]) / w[k]);
                    t0 = t0.max(a.min(b));
                    t1 = t1.min(a.max(b));
                }
                (t0 < t1).then_some(t0)
            }
            Body::Ball(_, centre, r) => {
                let oc = sub(o, centre);
                let (a, b, c) = (dot(w, w), 2.0 * dot(oc, w), dot(oc, oc) - r * r);
                let disc = b * b - 4.0 * a * c;
                (disc > 0.0).then(|| (-b - disc.sqrt()) / (2.0 * a))
            }
            Body::Sheet(_, z, half) => {
                if w[2].abs() < 1e-12 {
                    return None;
                }
                let t = (z - o[2]) / w[2];
                let p = along(o, w, t);
                (p[0].abs() < half && p[1].abs() < half).then_some(t)
            }
        }
    }
}

struct Seen {
    camera: Camera3,
    list: DisplayList,
}

impl Seen {
    fn of(s: &Session) -> Seen {
        Seen {
            camera: Camera3::of(s.evaluate(0).unwrap().node("v").unwrap()).unwrap(),
            list: s.display_list(0, W, H).unwrap(),
        }
    }

    /// The ray through a pixel, and whether only what is ahead of its
    /// origin counts (a camera with perspective).
    fn ray(&self, px: [f64; 2]) -> (V3, V3, bool) {
        let s = [px[0] / PX - 8.0, 4.5 - px[1] / PX];
        let (o, w) = self.camera.ray(s);
        (o, w, self.camera.distance > 0.0)
    }

    fn pixel(&self, p: V3) -> [f64; 2] {
        let (s, _) = self.camera.project(p).expect("in front of the camera");
        [(s[0] + 8.0) * PX, (4.5 - s[1]) * PX]
    }

    /// The body a ray through the pixel meets first.
    fn first(&self, bodies: &[Body], px: [f64; 2]) -> Option<&'static str> {
        let (o, w, ahead) = self.ray(px);
        bodies
            .iter()
            .filter_map(|b| Some((b.met(o, w).filter(|t| !ahead || *t > 0.0)?, b.id())))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    /// [`Seen::first`], or `None` if the answer changes within a few
    /// pixels (an edge, where the faces of a ball differ from a ball).
    fn surely(&self, bodies: &[Body], px: [f64; 2]) -> Option<Option<&'static str>> {
        let here = self.first(bodies, px);
        for d in [[-2.5, -2.5], [2.5, -2.5], [-2.5, 2.5], [2.5, 2.5]] {
            if self.first(bodies, [px[0] + d[0], px[1] + d[1]]) != here {
                return None;
            }
        }
        Some(here)
    }

    fn drawn(&self, px: [f64; 2]) -> Option<String> {
        sifr_core::hit::pick(&self.list, &[], px, 0.0).map(|id| id.to_string())
    }

    /// Every pixel of a grid over the middle of the frame shows the body
    /// the ray meets first there. Returns how many pixels showed each.
    fn agrees(&self, bodies: &[Body], what: &str) -> Vec<(&'static str, usize)> {
        let mut counts: Vec<(&'static str, usize)> = bodies.iter().map(|b| (b.id(), 0)).collect();
        let mut wrong = Vec::new();
        for y in (100..620).step_by(11) {
            for x in (240..1040).step_by(11) {
                let px = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                let Some(expected) = self.surely(bodies, px) else {
                    continue;
                };
                let drawn = self.drawn(px);
                if drawn.as_deref() != expected {
                    wrong.push((px, expected, drawn));
                } else if let Some(id) = expected {
                    counts.iter_mut().find(|c| c.0 == id).unwrap().1 += 1;
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{what}: {} pixels differ, e.g. {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
        counts
    }

    /// Whether the point `p` is seen: nothing opaque is met before it.
    fn clear(&self, bodies: &[Body], p: V3) -> bool {
        let (o, w, ahead) = self.ray(self.pixel(p));
        let at = dot(sub(p, o), w) / dot(w, w);
        !bodies.iter().any(|b| {
            b.met(o, w)
                .filter(|t| !ahead || *t > 0.0)
                .is_some_and(|t| t < at - 1e-6)
        })
    }
}

const VIEWS: [&str; 4] = [
    r#""yaw": 35, "pitch": 22"#,
    r#""yaw": 35, "pitch": 22, "distance": 9"#,
    r#""yaw": 200, "pitch": -30"#,
    r#""yaw": -70, "pitch": 55, "distance": 12, "roll": 20"#,
];

#[test]
fn a_cube_through_a_sphere_shows_whichever_is_in_front() {
    let bodies = [
        Body::Ball("ball", [0.0; 3], 1.3),
        Body::Box("box", [1.0, 0.6, 0.2], [0.8; 3]),
    ];
    for view in VIEWS {
        let s = ok(&format!(
            r##"{{"id": "v", "type": "view3d", "props": {{{view}}}}},
               {{"id": "ball", "type": "sphere", "props": {{"view": "v", "radius": 1.3, "resolution": 48}}}},
               {{"id": "box", "type": "cube", "props": {{"view": "v", "pos": [1.0, 0.6, 0.2], "size": [1.6, 1.6, 1.6], "edges": "#ffffff"}}}}"##
        ));
        let counts = Seen::of(&s).agrees(&bodies, view);
        assert!(counts.iter().all(|c| c.1 > 15), "{view}: {counts:?}");
    }
    // Whichever comes first in the document.
    let s = ok(
        r#"{"id": "v", "type": "view3d", "props": {"yaw": 35, "pitch": 22}},
           {"id": "box", "type": "cube", "props": {"view": "v", "pos": [1.0, 0.6, 0.2], "size": [1.6, 1.6, 1.6]}},
           {"id": "ball", "type": "sphere", "props": {"view": "v", "radius": 1.3, "resolution": 48}}"#,
    );
    Seen::of(&s).agrees(&bodies, "the box first");
}

#[test]
fn three_bodies_and_a_line_behind_the_small_one() {
    for view in [VIEWS[0], VIEWS[1]] {
        let probe = ok(&format!(
            r#"{{"id": "v", "type": "view3d", "props": {{{view}}}}}"#
        ));
        let camera = Seen::of(&probe).camera;
        // A big ball; a small box nearer the camera, over the ball's rim;
        // a line farther than the box, from inside the ball out past the
        // box.
        let from_camera = |near: f64, right: f64, up: f64| {
            along(
                along(along([0.0; 3], camera.toward, near), camera.right, right),
                camera.up,
                up,
            )
        };
        let small = from_camera(1.2, 1.3, 0.1);
        let (a, b) = (from_camera(0.3, 0.6, -0.1), from_camera(0.3, 2.6, 0.25));
        let s = ok(&format!(
            r##"{{"id": "v", "type": "view3d", "props": {{{view}}}}},
               {{"id": "line", "type": "line3d", "props": {{"view": "v", "from": {a:?}, "to": {b:?}, "color": "#ffff00", "width": 0.06}}}},
               {{"id": "big", "type": "sphere", "props": {{"view": "v", "radius": 1.5, "resolution": 48}}}},
               {{"id": "small", "type": "cube", "props": {{"view": "v", "pos": {small:?}, "size": [0.7, 0.7, 0.7]}}}}"##
        ));
        let seen = Seen::of(&s);
        let bodies = [
            Body::Ball("big", [0.0; 3], 1.5),
            Body::Box("small", small, [0.35; 3]),
        ];
        // The two solids, wherever the line is not.
        let (mut shown, mut hidden) = (0, 0);
        for k in 0..=120 {
            let t = f64::from(k) / 120.0;
            let p = along(a, sub(b, a), t);
            // Sure only where the line is as clear, or as covered, a
            // little either way along it.
            let clear = seen.clear(&bodies, p);
            if [-0.04, 0.04]
                .iter()
                .any(|d| seen.clear(&bodies, along(a, sub(b, a), (t + d).clamp(0.0, 1.0))) != clear)
            {
                continue;
            }
            let drawn = seen.drawn(seen.pixel(p));
            if clear {
                assert_eq!(drawn.as_deref(), Some("line"), "{view}: seen at {t}");
                shown += 1;
            } else {
                assert_ne!(drawn.as_deref(), Some("line"), "{view}: covered at {t}");
                hidden += 1;
            }
        }
        assert!(
            shown > 10 && hidden > 30,
            "{view}: {shown} seen, {hidden} covered"
        );
    }
}

#[test]
fn what_rests_on_a_face_is_seen_and_what_is_behind_is_not() {
    for view in VIEWS {
        let s = ok(&format!(
            r##"{{"id": "v", "type": "view3d", "props": {{{view}}}}},
               {{"id": "slab", "type": "cube", "props": {{"view": "v", "size": [2.4, 2.4, 1]}}}},
               {{"id": "on", "type": "line3d", "props": {{"view": "v", "from": [-1, 1, 0.5], "to": [1, -1, 0.5], "width": 0.06}}}},
               {{"id": "under", "type": "line3d", "props": {{"view": "v", "from": [-1, 1, -0.5], "to": [1, -1, -0.5], "width": 0.06}}}},
               {{"id": "through", "type": "line3d", "props": {{"view": "v", "from": [-2.5, 0.3, 0.1], "to": [2.5, -0.2, -0.2], "width": 0.06}}}}"##
        ));
        let seen = Seen::of(&s);
        let slab = [Body::Box("slab", [0.0; 3], [1.2, 1.2, 0.5])];
        for (id, a, b) in [
            ("on", [-1.0, 1.0, 0.5], [1.0, -1.0, 0.5]),
            ("under", [-1.0, 1.0, -0.5], [1.0, -1.0, -0.5]),
            ("through", [-2.5, 0.3, 0.1], [2.5, -0.2, -0.2]),
        ] {
            let mut shown = 0;
            for k in 1..40 {
                let t = f64::from(k) / 40.0;
                let p = along(a, sub(b, a), t);
                let clear = seen.clear(&slab, p);
                if [-0.03, 0.03]
                    .iter()
                    .any(|d| seen.clear(&slab, along(a, sub(b, a), t + d)) != clear)
                {
                    continue;
                }
                let drawn = seen.drawn(seen.pixel(p));
                assert_eq!(drawn.as_deref() == Some(id), clear, "{view}: `{id}` at {t}");
                shown += usize::from(clear);
            }
            // Each is seen somewhere from one side or the other; the one
            // through the slab always outside it.
            if id == "through" {
                assert!(shown > 5, "{view}: {shown}");
            }
        }
        // Points on the corners of the face turned to the camera, the far
        // corner too, and one in the middle of the body.
        let top = if seen.camera.toward[2] > 0.0 {
            0.5
        } else {
            -0.5
        };
        let corners = [[-1.1, -1.1], [1.1, -1.1], [-1.1, 1.1], [1.1, 1.1]];
        let nodes: Vec<String> = corners
            .iter()
            .enumerate()
            .map(|(k, c)| {
                format!(
                    r##"{{"id": "p{k}", "type": "point3d", "props": {{"view": "v", "pos": [{}, {}, {top}], "radius": 0.07}}}}"##,
                    c[0], c[1]
                )
            })
            .collect();
        let s = ok(&format!(
            r##"{{"id": "v", "type": "view3d", "props": {{{view}}}}},
               {{"id": "slab", "type": "cube", "props": {{"view": "v", "size": [2.4, 2.4, 1]}}}},
               {{"id": "inside", "type": "point3d", "props": {{"view": "v", "pos": [0.2, 0.1, 0], "radius": 0.07}}}},
               {}"##,
            nodes.join(",")
        ));
        let seen = Seen::of(&s);
        for (k, c) in corners.iter().enumerate() {
            let at = seen.pixel([c[0], c[1], top]);
            assert_eq!(
                seen.drawn(at).as_deref(),
                Some(format!("p{k}").as_str()),
                "{view}"
            );
        }
        assert_eq!(
            seen.drawn(seen.pixel([0.2, 0.1, 0.0])).as_deref(),
            Some("slab"),
            "{view}"
        );
    }
}

#[test]
fn a_surface_through_a_sphere_is_cut_at_its_rim_without_an_outline() {
    let bodies = [
        Body::Ball("ball", [0.0; 3], 1.2),
        Body::Sheet("floor", 0.0, 2.5),
    ];
    for view in VIEWS {
        let s = ok(&format!(
            r##"{{"id": "v", "type": "view3d", "props": {{{view}}}}},
               {{"id": "floor", "type": "surface", "props": {{"view": "v", "fn": {{"expr": "0"}}, "xRange": [-2.5, 2.5], "yRange": [-2.5, 2.5], "resolution": [20, 20]}}}},
               {{"id": "ball", "type": "sphere", "props": {{"view": "v", "radius": 1.2, "resolution": 48}}}}"##
        ));
        let seen = Seen::of(&s);
        let counts = seen.agrees(&bodies, view);
        assert!(counts.iter().all(|c| c.1 > 15), "{view}: {counts:?}");
        if seen.camera.distance > 0.0 {
            continue;
        }
        // The floor's mesh lines all run along x or along y, as drawn:
        // none follows the ball's rim where cells were cut.
        let origin = seen.pixel([0.0; 3]);
        let ways = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|d| {
            let p = seen.pixel(d);
            [p[0] - origin[0], p[1] - origin[1]]
        });
        let mut lines = 0;
        for item in &seen.list.items {
            let DisplayItem::Stroke { node, path, .. } = item else {
                continue;
            };
            if node != "floor" {
                continue;
            }
            let mut start = [0.0; 2];
            let mut at = [0.0; 2];
            let mut check = |a: [f64; 2], b: [f64; 2]| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let len = d[0].hypot(d[1]);
                if len < 1e-6 {
                    return;
                }
                let along_one = ways
                    .iter()
                    .any(|w| ((d[0] * w[1] - d[1] * w[0]) / (len * w[0].hypot(w[1]))).abs() < 1e-6);
                assert!(along_one, "{view}: a mesh line from {a:?} to {b:?}");
                lines += 1;
            };
            for cmd in &path.0 {
                match cmd {
                    PathCmd::MoveTo(p) => {
                        start = *p;
                        at = *p;
                    }
                    PathCmd::LineTo(p) => {
                        check(at, *p);
                        at = *p;
                    }
                    PathCmd::Close => check(at, start),
                    _ => panic!("a curve in a mesh line"),
                }
            }
        }
        assert!(lines > 400, "{view}: {lines} lines");
    }
}
