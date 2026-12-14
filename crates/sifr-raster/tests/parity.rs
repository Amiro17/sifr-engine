//! The direct rasteriser must agree with rendering the same display list
//! through SVG and resvg (the path the storyboard uses), and must draw the
//! colours the document asks for.

use sifr_core::Session;
use sifr_raster::{Backdrop, render};

const EXAMPLE: &str = include_str!("../../../examples/parabola.json");
const W: u32 = 640;
const H: u32 = 360;

/// An example with the files it draws handed over (from the examples
/// folder), as a host would.
fn with_files(json: &str) -> Session {
    let mut s = Session::from_json(json).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for asset in s.assets() {
        let path = dir.join(&asset.src);
        match asset.kind {
            sifr_core::assets::AssetKind::Vector => s
                .set_svg(&asset.src, &std::fs::read_to_string(&path).unwrap())
                .unwrap(),
            sifr_core::assets::AssetKind::Image => s
                .set_image(&asset.src, std::fs::read(&path).unwrap())
                .unwrap(),
            sifr_core::assets::AssetKind::Font => s
                .set_font(&asset.src, &std::fs::read(&path).unwrap())
                .unwrap(),
        }
    }
    s
}

fn via_resvg(svg: &str) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(W, H).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap.data().to_vec()
}

/// (mean absolute difference per channel, share of channels off by > 8).
fn difference(a: &[u8], b: &[u8]) -> (f64, f64) {
    assert_eq!(a.len(), b.len());
    let mut total = 0u64;
    let mut off = 0usize;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y);
        total += u64::from(d);
        if d > 8 {
            off += 1;
        }
    }
    (total as f64 / a.len() as f64, off as f64 / a.len() as f64)
}

#[test]
fn matches_resvg_on_plain_morph_and_layered_frames() {
    let mut s = Session::from_json(EXAMPLE).unwrap();
    let mut frames = vec![
        (0, "frame 0"),
        (30, "plot half drawn"),
        (130, "frame 130"),
        (225, "glyph morph"),
    ];
    for (frame, what) in frames.drain(..) {
        let list = s.display_list(frame, W, H).unwrap();
        let ours = render(&list, Backdrop::Transparent).unwrap();
        let theirs = via_resvg(&sifr_core::svg::to_svg(&list));
        let (mean, share) = difference(ours.data(), &theirs);
        assert!(
            mean < 0.5 && share < 0.005,
            "{what}: mean {mean:.3}, {:.3}% off",
            share * 100.0
        );
    }
    // Opacity layers (a crossfade morph) are composited as groups in both.
    s.apply_json(r#"{"op": "setClip", "clip": {"id": "c3", "type": "morph", "from": "eq1", "to": "eq2", "match": "crossfade"}}"#)
        .unwrap();
    let list = s.display_list(225, W, H).unwrap();
    assert!(
        list.items
            .iter()
            .any(|i| matches!(i, sifr_core::DisplayItem::PushLayer { .. }))
    );
    let ours = render(&list, Backdrop::Transparent).unwrap();
    let theirs = via_resvg(&sifr_core::svg::to_svg(&list));
    let (mean, share) = difference(ours.data(), &theirs);
    assert!(
        mean < 0.5 && share < 0.005,
        "layers: mean {mean:.3}, {:.3}% off",
        share * 100.0
    );
}

#[test]
fn matches_resvg_on_shapes_graph_extras_and_indicate() {
    let scenes = [
        (
            include_str!("../../../examples/shapes.json"),
            // drawing on, labels fading in, mid path and glyph morph, rotating
            // hexagon, wiggling indicate, settled
            &[
                "draw@0.5",
                "name@0.5",
                "square@0.5",
                "side@0.6",
                "point@0.8",
                "end",
            ][..],
        ),
        (
            include_str!("../../../examples/riemann.json"),
            &[
                "boxes@0.5",
                "refine@0.5",
                "limit@0.5",
                "slide@0.5",
                "hold+15",
            ][..],
        ),
        (
            // copies growing in turns, a rippling indicate, a group fading
            // in and turning, a group morph
            include_str!("../../../examples/groups.json"),
            &[
                "grow@0.5",
                "ripple@0.5",
                "show@0.5",
                "spin@0.5",
                "swap@0.5",
                "end",
            ][..],
        ),
        (
            // grid, tips and axis labels, vectors, a number line with a dot
            // and live readouts
            include_str!("../../../examples/graphs.json"),
            &["draw@0.5", "vectors@0.5", "slide@0.5", "end"][..],
        ),
        (
            // Dotted drops, a secant turning into a tangent through calls to
            // the plot's function, an implicit circle, an angle mark and a
            // dashed projection
            include_str!("../../../examples/curves.json"),
            &["points@0.8", "close@0.5", "angle@0.9", "turn@0.6"][..],
        ),
        (
            // A plane sweeping in, sheared and stretched by a group's matrix
            // with the basis vectors riding on it, and a grid bent by z^2
            include_str!("../../../examples/transform.json"),
            &[
                "plane@0.6",
                "shearing@0.5",
                "stretching@0.5",
                "complex@0.6",
                "squaring@0.5",
                "end",
            ][..],
        ),
        (
            // A pendulum solved in its phase plane, its bob trailing; the
            // Lorenz system drawing on in 3D with a point at its head
            include_str!("../../../examples/motion.json"),
            &[
                "setup@0.8",
                "swing@0.4",
                "swing@0.9",
                "lorenz@0.5",
                "chaos@0.6",
                "end",
            ][..],
        ),
        (
            // Arrows of a field growing in, then stream lines flowing
            include_str!("../../../examples/fields.json"),
            &["arrows_in@0.6", "flowing@0.3", "flowing@0.8", "end"][..],
        ),
        (
            // An SVG file growing in from its base (strokes, rounded
            // rects, an even-odd ring), and a recoloured copy
            include_str!("../../../examples/files.json"),
            &["show@0.4", "show@0.9", "tint@0.5", "photos@0.4", "end"][..],
        ),
        (
            // A table filled row by row, code written out in the
            // monospaced face, then morphed, rows and a line boxed
            include_str!("../../../examples/tables.json"),
            &["rows@0.6", "code@0.5", "finding@0.2", "finding@0.6", "end"][..],
        ),
        (
            // The five regular solids growing in, then turning, with edges
            include_str!("../../../examples/solids.json"),
            &["appear@0.5", "turn@0.3", "round@0.3", "end"][..],
        ),
        (
            // A sheared box from its corners, a hull, an open roof; the
            // camera rolls, then the hull morphs into a ball
            include_str!("../../../examples/mesh.json"),
            &["appear@0.5", "shear@0.5", "turn@0.6", "round@0.5", "end"][..],
        ),
        (
            // A group3d shearing, stretching and turning a cube, its basis
            // arrows and its grid, with labels riding the arrows' tips
            include_str!("../../../examples/linear3d.json"),
            &["appear@0.6", "shear@0.7", "stretch@0.7", "turn@0.5", "end"][..],
        ),
        (
            // 2D nodes on planes of a 3D view: a floor grid under a bowl
            // coloured by height, a graph on a wall, a formula on a face
            include_str!("../../../examples/planes3d.json"),
            &["appear@0.7", "wall_up@0.6", "turn@0.5", "end"][..],
        ),
        (
            // A bar chart growing from its base, its values moving and a
            // bar highlighted, beside a plot on a log axis
            include_str!("../../../examples/charts.json"),
            &["bars@0.5", "change@0.4", "change@0.8", "end"][..],
        ),
        (
            // A Venn overlap shaded, following a moving circle, then
            // morphing through union, difference and exclusive or
            include_str!("../../../examples/venn.json"),
            &["overlap@0.5", "follow@0.4", "union@0.5", "xor@0.5", "end"][..],
        ),
        (
            // A network written on, a path highlighted, morphed into a
            // tree, then into a weighted directed network
            include_str!("../../../examples/networks.json"),
            &["draw@0.5", "path@0.5", "as_tree@0.5", "weighted@0.4", "end"][..],
        ),
        (
            // Text in three faces, a wrapped paragraph with markup, a list
            // coming in item by item, right-to-left scripts written, a
            // title morphing
            include_str!("../../../examples/text.json"),
            &["intro@0.5", "items@0.5", "scripts@0.5", "outro@0.4", "end"][..],
        ),
        (
            // A vertical (9:16) scene: a tangent sliding along a curve
            include_str!("../../../examples/vertical.json"),
            &["draw@0.6", "slide@0.5", "end"][..],
        ),
        (
            // Two magnifiers: a box enlarging a curve, a label, a fading
            // ring and an image; a round lens sweeping along the curve
            include_str!("../../../examples/magnifier.json"),
            &["look@0.5", "move@0.5", "end"][..],
        ),
        (
            // Every arrowhead, bowed arrows round a cycle (one dashed), dots
            // racing with springy eases, an arrow bending with its label
            include_str!("../../../examples/arrows.json"),
            &["heads_in@0.7", "cycle@0.8", "race@0.6", "bend@0.5", "end"][..],
        ),
        (
            // Writing, a box drawing on and moving between formula parts,
            // shapes growing in, traces, a morph by parts, a spotlight
            include_str!("../../../examples/emphasis.json"),
            &[
                "write@0.4",
                "whole@0.5",
                "picture@0.5",
                "middle@0.3",
                "middle@0.8",
                "sum@0.6",
                "focus@0.5",
            ][..],
        ),
        (
            // 3D: a curve drawing on, a point and arrow travelling, a sphere
            // hiding the points behind it
            include_str!("../../../examples/space3d.json"),
            &["draw@0.5", "helix_on@0.5", "travel@0.5", "end"][..],
        ),
        (
            // 3D: drawing on, a shaded surface rising, the camera orbiting
            include_str!("../../../examples/surface3d.json"),
            &["draw@0.5", "rise@0.5", "orbit@0.5", "flip@0.9"][..],
        ),
        (
            // the explainer: groups, braces, readouts, exits, the graph
            include_str!("../../../examples/derivative/scene.json"),
            &[
                "grow@0.5",
                "parts@0.6",
                "shrink@0.5",
                "result@0.8",
                "graph@0.5",
                "end",
            ][..],
        ),
        (
            // aligned rows, matrices, cases and colour, mid-morph
            include_str!("../../../examples/algebra.json"),
            &["show@0.5", "expand@0.5", "cases@0.5", "hold+15", "end"][..],
        ),
        (
            include_str!("../../../examples/groups.json"),
            &[
                "grow@0.5",
                "ripple@0.5",
                "show@0.5",
                "spin@0.5",
                "swap@0.5",
                "end",
            ][..],
        ),
    ];
    for (json, frames) in scenes {
        let s = with_files(json);
        // Bitmaps decoded for us, embedded in the SVG for resvg.
        let images: sifr_raster::Images = s
            .assets()
            .iter()
            .filter_map(|a| {
                let bytes = s.image_bytes(&a.src)?;
                Some((a.src.clone(), sifr_raster::decode(bytes).unwrap()))
            })
            .collect();
        for spec in frames {
            let frame = s.resolve_frame(spec).unwrap();
            let list = s.display_list(frame, W, H).unwrap();
            let ours = sifr_raster::render_with(&list, Backdrop::Transparent, &images).unwrap();
            let theirs = via_resvg(&sifr_core::svg::to_svg_with(&list, &|src| {
                s.image_href(src)
            }));
            let (mean, share) = difference(ours.data(), &theirs);
            assert!(
                mean < 0.5 && share < 0.005,
                "{spec}: mean {mean:.3}, {:.3}% off",
                share * 100.0
            );
        }
    }
}

#[test]
fn draws_the_documents_colours() {
    let s = Session::from_json(EXAMPLE).unwrap();
    let list = s.display_list(130, 1280, 720).unwrap();
    let pixmap = render(&list, Backdrop::Opaque([0, 0, 0])).unwrap();
    let px = |x: u32, y: u32| {
        let p = pixmap.pixel(x, y).unwrap().demultiply();
        [p.red(), p.green(), p.blue(), p.alpha()]
    };
    // Background (#14161a) in a corner.
    assert_eq!(px(5, 5), [0x14, 0x16, 0x1a, 255]);
    // The dot's centre (#ffd75e): axes point (a, a^2) at frame 130, mapped
    // as in the drawing tests.
    let a = 107.0 / 216.0;
    let sx = -3.0 + ((a + 3.0) / 6.0 - 0.5) * 7.0;
    let sy = ((a * a + 1.0) / 10.0 - 0.5) * 7.0;
    let (cx, cy) = ((sx * 80.0 + 640.0) as u32, (360.0 - sy * 80.0) as u32);
    assert_eq!(px(cx, cy), [0xff, 0xd7, 0x5e, 255]);
}

#[test]
fn transparent_backgrounds_survive_in_png_and_become_opaque_for_video() {
    let mut s = Session::from_json(EXAMPLE).unwrap();
    s.apply_json(r#"{"op": "addNode", "node": {"id": "cam", "type": "camera", "props": {"background": "transparent"}}}"#)
        .unwrap();
    let list = s.display_list(0, W, H).unwrap();
    let png = render(&list, Backdrop::Transparent).unwrap();
    assert_eq!(png.pixel(2, 2).unwrap().alpha(), 0);
    let video = render(&list, Backdrop::Opaque([0, 0, 0])).unwrap();
    let p = video.pixel(2, 2).unwrap();
    assert_eq!((p.red(), p.green(), p.blue(), p.alpha()), (0, 0, 0, 255));
}
