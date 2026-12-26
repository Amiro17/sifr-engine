//! A [`Canvas`] drawn on again and again must show, byte for byte, what a
//! renderer that starts from nothing and works on the whole frame shows:
//! the one kept here, as the rasteriser was before canvases. So clearing,
//! compositing and converting only where something is drawn never changes a
//! picture.

use sifr_core::Session;
use sifr_core::display::{
    DisplayItem, DisplayList, LineCap as SifrCap, LineJoin as SifrJoin, Paint as SifrPaint,
    Path as Outline, PathCmd, Transform as SifrTransform,
};
use sifr_raster::tiny_skia::{
    Color, FillRule, FilterQuality, LineCap, LineJoin, Paint, Path, PathBuilder, Pattern, Pixmap,
    PixmapPaint, Rect, SpreadMode, Stroke, Transform,
};
use sifr_raster::{Backdrop, Canvas, Images, yuv420_bt709};

fn paint(p: &SifrPaint) -> Paint<'static> {
    let [r, g, b, a] = p.rgba.map(|v| v.clamp(0.0, 1.0));
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba(r, g, b, a).unwrap_or(Color::BLACK));
    paint.anti_alias = true;
    paint
}

fn path(cmds: &[PathCmd]) -> Option<Path> {
    let mut b = PathBuilder::new();
    let f = |v: f64| v as f32;
    for cmd in cmds {
        match *cmd {
            PathCmd::MoveTo([x, y]) => b.move_to(f(x), f(y)),
            PathCmd::LineTo([x, y]) => b.line_to(f(x), f(y)),
            PathCmd::QuadTo([x1, y1], [x, y]) => b.quad_to(f(x1), f(y1), f(x), f(y)),
            PathCmd::CubicTo([x1, y1], [x2, y2], [x, y]) => {
                b.cubic_to(f(x1), f(y1), f(x2), f(y2), f(x), f(y))
            }
            PathCmd::Close => b.close(),
        }
    }
    b.finish()
}

fn transform(t: &SifrTransform) -> Transform {
    let [a, b, c, d, e, f] = t.0.map(|v| v as f32);
    Transform::from_row(a, b, c, d, e, f)
}

/// The whole frame, from nothing: a new pixmap, a whole pixmap for every
/// layer, each blended whole.
fn reference(list: &DisplayList, backdrop: Backdrop, images: &Images) -> Pixmap {
    let new_pixmap = || Pixmap::new(list.width.max(1), list.height.max(1)).unwrap();
    let mut base = new_pixmap();
    if let Backdrop::Opaque([r, g, b]) = backdrop {
        base.fill(Color::from_rgba8(r, g, b, 255));
    }
    let mut stack: Vec<(Pixmap, f32, Transform)> = Vec::new();
    for item in &list.items {
        match item {
            DisplayItem::PushLayer {
                opacity,
                transform: t,
                ..
            } => {
                let parent = stack.last().map_or(Transform::identity(), |l| l.2);
                stack.push((
                    new_pixmap(),
                    (*opacity as f32).clamp(0.0, 1.0),
                    parent.pre_concat(transform(t)),
                ));
            }
            DisplayItem::PopLayer => {
                let (layer, opacity, _) = stack.pop().unwrap();
                let target = stack.last_mut().map_or(&mut base, |l| &mut l.0);
                target.draw_pixmap(
                    0,
                    0,
                    layer.as_ref(),
                    &PixmapPaint {
                        opacity,
                        ..PixmapPaint::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
            DisplayItem::Image {
                src,
                path: p,
                size,
                opacity,
                ..
            } => {
                let (Some(bitmap), Some([a, b, c, d, e, f])) = (
                    images.get(src),
                    sifr_core::display::image_transform(p, *size),
                ) else {
                    continue;
                };
                let ts = stack.last().map_or(Transform::identity(), |l| l.2);
                let target = stack.last_mut().map_or(&mut base, |l| &mut l.0);
                let (w, h) = (bitmap.width() as f32, bitmap.height() as f32);
                let scale = Transform::from_scale(size[0] as f32 / w, size[1] as f32 / h);
                let place = ts
                    .pre_concat(Transform::from_row(
                        a as f32, b as f32, c as f32, d as f32, e as f32, f as f32,
                    ))
                    .pre_concat(scale);
                let paint = Paint {
                    shader: Pattern::new(
                        bitmap.as_ref(),
                        SpreadMode::Pad,
                        FilterQuality::Bicubic,
                        (*opacity as f32).clamp(0.0, 1.0),
                        Transform::identity(),
                    ),
                    ..Paint::default()
                };
                if let Some(rect) = Rect::from_xywh(0.0, 0.0, w, h) {
                    target.fill_rect(rect, &paint, place, None);
                }
            }
            DisplayItem::Fill {
                path: p,
                paint: c,
                rule,
                ..
            } => {
                let ts = stack.last().map_or(Transform::identity(), |l| l.2);
                let target = stack.last_mut().map_or(&mut base, |l| &mut l.0);
                let rule = match rule {
                    sifr_core::display::FillRule::Nonzero => FillRule::Winding,
                    sifr_core::display::FillRule::EvenOdd => FillRule::EvenOdd,
                };
                if let Some(p) = path(&p.0) {
                    target.fill_path(&p, &paint(c), rule, ts, None);
                }
            }
            DisplayItem::Stroke {
                path: p,
                paint: c,
                width,
                cap,
                join,
                ..
            } => {
                let ts = stack.last().map_or(Transform::identity(), |l| l.2);
                let target = stack.last_mut().map_or(&mut base, |l| &mut l.0);
                if let Some(p) = path(&p.0) {
                    let stroke = Stroke {
                        width: *width as f32,
                        line_cap: match cap {
                            SifrCap::Round => LineCap::Round,
                            SifrCap::Butt => LineCap::Butt,
                            SifrCap::Square => LineCap::Square,
                        },
                        line_join: match join {
                            SifrJoin::Round => LineJoin::Round,
                            SifrJoin::Miter => LineJoin::Miter,
                            SifrJoin::Bevel => LineJoin::Bevel,
                        },
                        miter_limit: 4.0,
                        ..Stroke::default()
                    };
                    target.stroke_path(&p, &paint(c), &stroke, ts, None);
                }
            }
        }
    }
    assert!(stack.is_empty());
    base
}

/// Every scene in the examples folder (plus the landing page in a full
/// checkout), as (name, text, the folder its files are in).
fn scenes() -> Vec<(String, String, std::path::PathBuf)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut folders = vec![root.join("examples")];
    let with_site = root.join("web/public").try_exists().unwrap();
    if with_site {
        folders.push(root.join("web/public/landing"));
    }
    let mut out = Vec::new();
    for dir in folders {
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        for path in files {
            let scene = if path.is_dir() {
                path.join("scene.json")
            } else {
                path.clone()
            };
            if scene.extension().is_some_and(|e| e == "json") && scene.is_file() {
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                let folder = scene.parent().unwrap().to_owned();
                out.push((name, std::fs::read_to_string(&scene).unwrap(), folder));
            }
        }
    }
    let minimum = if with_site { 31 } else { 28 };
    assert!(out.len() >= minimum, "the examples were not found");
    out
}

/// A scene with the files it draws handed over, as a host would.
fn with_files(json: &str, dir: &std::path::Path) -> Session {
    let mut s = Session::from_json(json).unwrap();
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

/// The first pixel two pictures differ at, for a failure's message.
fn first_difference(a: &[u8], b: &[u8], width: u32) -> Option<(u32, u32)> {
    let i = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .position(|(x, y)| x != y)? as u32;
    Some((i % width, i / width))
}

/// Draw every `of`-th example, from the `part`-th on, on canvases that are
/// used again, and compare each picture with the reference's.
fn reused_canvases_match(part: usize, of: usize) {
    // (size, backdrop, frames across the scene). An odd size too: its last
    // column and row of chroma have one pixel each way. Small, so the
    // unoptimised rasteriser gets through every example in seconds.
    let passes = [
        ((480u32, 270u32), Backdrop::Opaque([0, 0, 0]), 8),
        ((249, 141), Backdrop::Opaque([0, 0, 0]), 3),
        ((320, 180), Backdrop::Transparent, 3),
    ];
    for (name, json, dir) in scenes().into_iter().skip(part).step_by(of) {
        let s = with_files(&json, &dir);
        let images: Images = s
            .assets()
            .iter()
            .filter_map(|a| {
                let bytes = s.image_bytes(&a.src)?;
                Some((a.src.clone(), sifr_raster::decode(bytes).unwrap()))
            })
            .collect();
        let last = s.resolve_frame("end").unwrap();
        for ((w, h), backdrop, count) in passes {
            // Frames across the scene, and back to earlier ones: a canvas
            // must not depend on the order it is drawn in.
            let mut frames: Vec<u32> = (0..=count).map(|i| last * i / count).collect();
            frames.extend([last / 3, 0]);
            let mut canvas = Canvas::new(w, h, backdrop).unwrap();
            for &frame in &frames {
                let list = s.display_list(frame, w, h).unwrap();
                let fresh = reference(&list, backdrop, &images);
                canvas.draw(&list, &images).unwrap();
                assert!(
                    canvas.pixmap().data() == fresh.data(),
                    "{name} frame {frame} at {w}x{h} ({backdrop:?}): differs at {:?}",
                    first_difference(canvas.pixmap().data(), fresh.data(), w)
                );
                // The pictures of a video: kept and converted in part.
                if backdrop != Backdrop::Transparent {
                    let whole = yuv420_bt709(fresh.data(), w as usize, h as usize);
                    assert!(
                        canvas.yuv420() == whole,
                        "{name} frame {frame} at {w}x{h}: its Y'CbCr differs"
                    );
                }
            }
        }
    }
}

// In four tests, so they run side by side.
#[test]
fn a_canvas_reused_draws_every_example_as_a_new_one_would_1() {
    reused_canvases_match(0, 4);
}

#[test]
fn a_canvas_reused_draws_every_example_as_a_new_one_would_2() {
    reused_canvases_match(1, 4);
}

#[test]
fn a_canvas_reused_draws_every_example_as_a_new_one_would_3() {
    reused_canvases_match(2, 4);
}

#[test]
fn a_canvas_reused_draws_every_example_as_a_new_one_would_4() {
    reused_canvases_match(3, 4);
}

#[test]
fn a_canvas_follows_a_background_that_changes() {
    let (_, json, dir) = scenes()
        .into_iter()
        .find(|(name, ..)| name == "parabola")
        .unwrap();
    let s = with_files(&json, &dir);
    let (w, h) = (320u32, 180u32);
    let last = s.resolve_frame("end").unwrap();
    let at = |frame: u32| s.display_list(frame, w, h).unwrap();
    // The same scene with its background (the first item) another colour,
    // see-through, not filling the frame, or not there at all.
    let recoloured = |frame: u32, rgba: [f32; 4]| {
        let mut list = at(frame);
        let DisplayItem::Fill { paint, .. } = &mut list.items[0] else {
            panic!("a drawing begins with its background");
        };
        paint.rgba = rgba;
        list
    };
    let inset = |frame: u32| {
        let mut list = at(frame);
        let DisplayItem::Fill { path, .. } = &mut list.items[0] else {
            panic!("a drawing begins with its background");
        };
        *path = sifr_core::display::Path::rect(8.0, 8.0, 200.0, 100.0);
        list
    };
    let bare = |frame: u32| {
        let mut list = at(frame);
        list.items.remove(0);
        list
    };
    let lists = [
        at(0),
        at(last / 2),
        recoloured(last / 2, [0.9, 0.2, 0.1, 1.0]),
        recoloured(last, [0.9, 0.2, 0.1, 1.0]),
        // Black over the black backdrop: it changes no pixel.
        recoloured(last / 3, [0.0, 0.0, 0.0, 1.0]),
        bare(last / 2),
        recoloured(last, [0.0, 0.0, 0.0, 1.0]),
        recoloured(last / 4, [0.2, 0.4, 0.9, 0.5]),
        at(last),
        inset(last / 2),
        at(last / 2),
        bare(0),
        at(0),
    ];
    for backdrop in [Backdrop::Opaque([0, 0, 0]), Backdrop::Transparent] {
        let mut canvas = Canvas::new(w, h, backdrop).unwrap();
        for (i, list) in lists.iter().enumerate() {
            let fresh = reference(list, backdrop, &Images::new());
            canvas.draw(list, &Images::new()).unwrap();
            assert!(
                canvas.pixmap().data() == fresh.data(),
                "drawing {i} ({backdrop:?}): differs at {:?}",
                first_difference(canvas.pixmap().data(), fresh.data(), w)
            );
            if backdrop != Backdrop::Transparent {
                assert!(
                    canvas.yuv420() == yuv420_bt709(fresh.data(), w as usize, h as usize),
                    "drawing {i}: its Y'CbCr differs"
                );
            }
        }
    }
}

#[test]
fn a_canvas_recovers_from_a_drawing_it_could_not_finish() {
    let (_, json, dir) = scenes()
        .into_iter()
        .find(|(name, ..)| name == "groups")
        .unwrap();
    let s = with_files(&json, &dir);
    let (w, h) = (320, 180);
    // A frame with layers (a group fading in).
    let last = s.resolve_frame("end").unwrap();
    let layered = |list: &DisplayList| {
        list.items
            .iter()
            .any(|i| matches!(i, DisplayItem::PushLayer { .. }))
    };
    let frame = (0..=last)
        .step_by(5)
        .find(|f| layered(&s.display_list(*f, w, h).unwrap()))
        .expect("groups.json fades a group in");
    let good = s.display_list(frame, w, h).unwrap();
    let backdrop = Backdrop::Opaque([0, 0, 0]);
    let mut canvas = Canvas::new(w, h, backdrop).unwrap();
    canvas.draw(&good, &Images::new()).unwrap();

    // A layer left open: refused, part-way through.
    let mut broken = good.clone();
    let open = broken
        .items
        .iter()
        .rposition(|i| matches!(i, DisplayItem::PopLayer))
        .unwrap();
    broken.items.remove(open);
    assert!(canvas.draw(&broken, &Images::new()).is_err());
    // A drawing of another size is refused too.
    let other = s.display_list(frame, w * 2, h * 2).unwrap();
    assert!(canvas.draw(&other, &Images::new()).is_err());

    // The next picture is as if nothing had happened.
    let later = s.display_list(last, w, h).unwrap();
    canvas.draw(&later, &Images::new()).unwrap();
    let fresh = reference(&later, backdrop, &Images::new());
    assert!(canvas.pixmap().data() == fresh.data());
    assert!(canvas.yuv420() == yuv420_bt709(fresh.data(), w as usize, h as usize));
}

// ------------------------------------------------------------- layers
//
// A layer is blended and wiped only where its items drew, and one that
// shows nothing is passed over. Either must leave the picture as layers
// the size of the frame, each blended whole, leave it.

fn fill(path: Outline, rgba: [f32; 4]) -> DisplayItem {
    DisplayItem::Fill {
        node: "n".into(),
        path,
        paint: SifrPaint { rgba },
        rule: Default::default(),
    }
}

fn stroke(path: Outline, width: f64, cap: SifrCap, join: SifrJoin) -> DisplayItem {
    DisplayItem::Stroke {
        node: "n".into(),
        path,
        paint: SifrPaint {
            rgba: [0.9, 0.6, 0.2, 1.0],
        },
        width,
        cap,
        join,
    }
}

fn push(opacity: f64, transform: [f64; 6]) -> DisplayItem {
    DisplayItem::PushLayer {
        node: "n".into(),
        opacity,
        transform: SifrTransform(transform),
    }
}

const PLAIN: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Drawings whose layers are hard to bound, each 200 x 120.
fn hard_layers() -> Vec<(&'static str, Vec<DisplayItem>)> {
    let pop = || DisplayItem::PopLayer;
    // A sharp corner: its miter reaches well past the path's points.
    let spike = || Outline::polyline(&[[60.0, 100.0], [70.0, 30.0], [80.0, 100.0]]);
    let white = [1.0; 4];
    vec![
        (
            "a faint dot",
            vec![
                push(0.1, PLAIN),
                fill(Outline::circle([33.3, 47.7], 1.4), white),
                pop(),
            ],
        ),
        (
            "a miter spike and square caps",
            vec![
                push(0.6, PLAIN),
                stroke(spike(), 9.0, SifrCap::Square, SifrJoin::Miter),
                stroke(
                    Outline::polyline(&[[120.0, 20.0], [150.0, 25.0]]),
                    7.0,
                    SifrCap::Square,
                    SifrJoin::Round,
                ),
                pop(),
            ],
        ),
        (
            "hairlines and curves",
            vec![
                push(0.5, PLAIN),
                stroke(
                    Outline::circle([100.5, 60.25], 30.0),
                    0.4,
                    SifrCap::Round,
                    SifrJoin::Round,
                ),
                stroke(
                    Outline::polyline(&[[10.2, 10.7], [190.9, 11.1]]),
                    0.0,
                    SifrCap::Butt,
                    SifrJoin::Bevel,
                ),
                pop(),
            ],
        ),
        (
            "partly and wholly outside the frame",
            vec![
                push(0.7, PLAIN),
                fill(Outline::circle([-5.0, 115.0], 25.0), [0.2, 0.4, 0.9, 1.0]),
                pop(),
                push(0.7, PLAIN),
                fill(Outline::rect(500.0, -90.0, 40.0, 40.0), white),
                push(0.5, PLAIN),
                fill(Outline::rect(510.0, 10.0, 40.0, 40.0), white),
                pop(),
                pop(),
                fill(Outline::rect(20.0, 20.0, 10.0, 10.0), [0.0, 1.0, 0.0, 1.0]),
            ],
        ),
        (
            "nested, empty and unseen layers",
            vec![
                push(0.8, PLAIN),
                fill(Outline::rect(40.0, 40.0, 30.0, 20.0), [1.0, 0.0, 0.0, 1.0]),
                push(0.5, PLAIN),
                stroke(spike(), 5.0, SifrCap::Butt, SifrJoin::Miter),
                push(0.0, PLAIN),
                fill(Outline::rect(0.0, 0.0, 200.0, 120.0), white),
                push(0.9, PLAIN),
                fill(Outline::circle([100.0, 60.0], 40.0), white),
                pop(),
                pop(),
                push(0.5, PLAIN),
                pop(),
                pop(),
                pop(),
            ],
        ),
        (
            "layers that scale, turn and shear",
            vec![
                push(0.75, [2.0, 0.0, 0.0, 2.0, 10.0, -5.0]),
                stroke(spike(), 3.0, SifrCap::Square, SifrJoin::Miter),
                push(0.5, [0.8, 0.6, -0.6, 0.8, 30.0, 0.0]),
                fill(Outline::circle([20.0, 20.0], 12.0), [0.3, 0.8, 0.5, 1.0]),
                stroke(
                    Outline::rect(5.0, 5.0, 30.0, 10.0),
                    4.0,
                    SifrCap::Butt,
                    SifrJoin::Miter,
                ),
                pop(),
                pop(),
                push(0.6, [1.0, 0.0, 0.7, 1.0, 0.0, 0.0]),
                fill(Outline::rect(100.0, 60.0, 30.0, 30.0), [0.9, 0.9, 0.1, 1.0]),
                pop(),
            ],
        ),
    ]
}

#[test]
fn layers_reach_as_far_as_their_items_draw() {
    let cases = hard_layers();
    let none = Images::new();
    for backdrop in [Backdrop::Transparent, Backdrop::Opaque([20, 22, 26])] {
        // One canvas for them all, forwards and then backwards: each
        // picture after one that left other layers behind.
        let mut canvas = Canvas::new(200, 120, backdrop).unwrap();
        for (what, items) in cases.iter().chain(cases.iter().rev()) {
            let list = DisplayList {
                width: 200,
                height: 120,
                items: items.clone(),
            };
            let whole = reference(&list, backdrop, &none);
            if backdrop == Backdrop::Transparent {
                assert!(
                    whole.data().iter().any(|&v| v > 0),
                    "{what}: draws something"
                );
            }
            let alone = sifr_raster::render_with(&list, backdrop, &none).unwrap();
            assert!(
                alone.data() == whole.data(),
                "{what} ({backdrop:?}), on a new canvas: differs at {:?}",
                first_difference(alone.data(), whole.data(), 200)
            );
            canvas.draw(&list, &none).unwrap();
            assert!(
                canvas.pixmap().data() == whole.data(),
                "{what} ({backdrop:?}), on a kept canvas: differs at {:?}",
                first_difference(canvas.pixmap().data(), whole.data(), 200)
            );
        }
    }
}

#[test]
fn an_image_in_a_layer_covers_the_parallelogram_it_is_drawn_on() {
    // A quad that is not a parallelogram (a plane seen in perspective):
    // the image is drawn over the parallelogram of its first, second and
    // last corners, whose fourth corner lies past the quad.
    let quad = Outline(vec![
        PathCmd::MoveTo([20.0, 20.0]),
        PathCmd::LineTo([60.0, 30.0]),
        PathCmd::LineTo([40.0, 40.0]),
        PathCmd::LineTo([30.0, 60.0]),
        PathCmd::Close,
    ]);
    let image = DisplayItem::Image {
        node: "n".into(),
        src: "img".into(),
        path: quad,
        size: [4.0, 4.0],
        opacity: 1.0,
    };
    let mut bitmap = Pixmap::new(4, 4).unwrap();
    bitmap.fill(Color::from_rgba8(200, 120, 40, 255));
    let images = Images::from([("img".to_owned(), bitmap)]);
    let list = DisplayList {
        width: 120,
        height: 120,
        items: vec![push(0.5, PLAIN), image, DisplayItem::PopLayer],
    };
    let whole = reference(&list, Backdrop::Transparent, &images);
    // Towards the far corner, (70, 70), past the quad's own box.
    assert!(whole.pixel(65, 65).unwrap().alpha() > 0);
    let mut canvas = Canvas::new(120, 120, Backdrop::Transparent).unwrap();
    // Twice: the second finds the layer the first used, wiped.
    for _ in 0..2 {
        canvas.draw(&list, &images).unwrap();
        assert!(
            canvas.pixmap().data() == whole.data(),
            "differs at {:?}",
            first_difference(canvas.pixmap().data(), whole.data(), 120)
        );
    }
}

#[test]
fn layers_in_every_example_are_drawn_as_whole_frame_layers_are() {
    let (mut layered, mut layers) = (0, 0);
    let (w, h) = (320u32, 180u32);
    for (name, json, dir) in scenes() {
        let s = with_files(&json, &dir);
        let images: Images = s
            .assets()
            .iter()
            .filter_map(|a| {
                let bytes = s.image_bytes(&a.src)?;
                Some((a.src.clone(), sifr_raster::decode(bytes).unwrap()))
            })
            .collect();
        // Through every beat, where things fade, morph, crossfade and are
        // magnified: the frames with layers.
        let mut frames = vec![0];
        for beat in &s.document().beats {
            for at in ["@0.1", "@0.3", "@0.5", "@0.7", "@0.9"] {
                frames.push(s.resolve_frame(&format!("{}{at}", beat.id.0)).unwrap());
            }
        }
        frames.push(s.resolve_frame("end").unwrap());
        let mut canvas = Canvas::new(w, h, Backdrop::Transparent).unwrap();
        for frame in frames {
            let list = s.display_list(frame, w, h).unwrap();
            let pushed = list
                .items
                .iter()
                .filter(|i| matches!(i, DisplayItem::PushLayer { .. }))
                .count();
            if pushed == 0 {
                continue;
            }
            layered += 1;
            layers += pushed;
            let whole = reference(&list, Backdrop::Transparent, &images);
            canvas.draw(&list, &images).unwrap();
            assert!(
                canvas.pixmap().data() == whole.data(),
                "{name} frame {frame}: differs at {:?}",
                first_difference(canvas.pixmap().data(), whole.data(), w)
            );
        }
    }
    // Plenty of them.
    assert!(
        layered >= 15 && layers >= 50,
        "{layered} frames, {layers} layers"
    );
}
