//! The pictures of a video, for every exporter: the CLI's (which pipes them
//! to ffmpeg) and the browser's (through `sifr-wasm-export`, which hands
//! them to WebCodecs). Both draw their frames with a [`Painter`] and take
//! their runs of still frames from [`shots`], so a video looks the same
//! wherever it is made.

use sifr_core::assets::AssetKind;
use sifr_core::captions::{self, Cue};
use sifr_core::compile::Prepared;
use sifr_core::{Compiled, Problem, Registry, Session};

use crate::{Backdrop, Canvas, Images, decode};

/// What an export draws over a frame of the scene.
#[derive(Debug, Clone, Copy, Default)]
pub struct Overlay<'a> {
    /// The caption on screen (burnt-in captions).
    pub caption: Option<&'a str>,
    /// Sifr's wordmark in the bottom right.
    pub watermark: bool,
}

/// The scene's bitmaps, decoded for the rasteriser (PNG stills and video).
/// One that cannot be decoded is a Problem (code `asset`).
pub fn bitmaps(session: &Session) -> Result<Images, Problem> {
    let mut out = Images::new();
    for asset in session.assets() {
        if asset.kind != AssetKind::Image {
            continue;
        }
        if let Some(bytes) = session.image_bytes(&asset.src) {
            let pixmap = decode(bytes).map_err(|e| {
                Problem::new("asset", format!("`{}` cannot be decoded: {e}", asset.src))
            })?;
            out.insert(asset.src.clone(), pixmap);
        }
    }
    Ok(out)
}

/// The first file the scene cannot draw, as a Problem (code `asset`).
pub fn asset_problem(session: &Session) -> Option<Problem> {
    let failed: Vec<_> = session
        .assets()
        .into_iter()
        .filter(|a| a.status != "ready")
        .collect();
    let first = failed.first()?;
    Some(
        Problem::new(
            "asset",
            format!(
                "`{}` (drawn by {}): {}",
                first.src,
                first.nodes.join(", "),
                first.problem.as_deref().unwrap_or("not loaded")
            ),
        )
        .with_hint(if failed.len() > 1 {
            format!(
                "{} files cannot be drawn: {}",
                failed.len(),
                failed
                    .iter()
                    .map(|a| a.src.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else {
            "a `src` is relative to the scene file, inside its folder".to_owned()
        }),
    )
}

/// The pictures to draw for the frames `[first, end)`, each as `(frame,
/// repeats)`: a run of frames in which nothing moves is one picture, shown
/// for all its frames. With `cues` (captions drawn into the frames), a
/// caption starts a new picture where it changes.
pub fn shots(
    prepared: &Prepared,
    first: u32,
    end: u32,
    cues: Option<&[Cue]>,
    fps: u32,
) -> Vec<(u32, u32)> {
    let runs = prepared.distinct_frames(first, end);
    let Some(cues) = cues else {
        return runs;
    };
    let fps = f64::from(fps);
    let caption = |f: u32| captions::at(cues, f64::from(f) / fps).map(std::ptr::from_ref);
    runs.into_iter()
        .flat_map(|(frame, repeats)| {
            let mut cut = vec![(frame, 1)];
            for f in frame + 1..frame + repeats {
                if caption(f) == caption(f - 1) {
                    cut.last_mut().expect("not empty").1 += 1;
                } else {
                    cut.push((f, 1));
                }
            }
            cut
        })
        .collect()
}

/// The caption a frame shows, for [`Overlay::caption`].
pub fn caption_at(cues: &[Cue], frame: u32, fps: u32) -> Option<&str> {
    captions::at(cues, f64::from(frame) / f64::from(fps)).map(|cue| cue.text.as_str())
}

/// The pictures of a video of one size, drawn one after another on a canvas
/// kept between them, so each costs what it shows and not the size of the
/// frame (see [`Canvas`]). Every picture is what [`picture`] gives for that
/// frame, byte for byte, in whatever order they are drawn. One for each
/// thread that draws.
pub struct Painter {
    canvas: Canvas,
}

impl Painter {
    /// For pictures of `width` x `height` pixels, over black (video has no
    /// alpha).
    pub fn new(width: u32, height: u32) -> Result<Painter, Problem> {
        Canvas::new(width, height, Backdrop::Opaque([0, 0, 0]))
            .map(|canvas| Painter { canvas })
            .map_err(|e| Problem::new("render", e.to_string()))
    }

    /// Draw one frame of the scene in place of the last one, with what the
    /// export draws over it. A frame that fails to evaluate is a Problem of
    /// code `eval`; one that cannot be drawn, `render`.
    pub fn draw(
        &mut self,
        compiled: &Compiled<'_>,
        registry: &Registry,
        frame: u32,
        overlay: Overlay<'_>,
        images: &Images,
    ) -> Result<(), Problem> {
        let (width, height) = (self.canvas.width(), self.canvas.height());
        let scene = compiled.evaluate(frame).map_err(|e| Problem::from(&e))?;
        let mut list = sifr_core::draw::build(registry, &scene, width, height);
        if let Some(text) = overlay.caption {
            list.items
                .extend(sifr_core::draw::caption_items(text, width, height));
        }
        if overlay.watermark {
            list.items
                .extend(sifr_core::draw::watermark_items(width, height));
        }
        self.canvas
            .draw(&list, images)
            .map_err(|e| Problem::new("render", e.to_string()))
    }

    /// The picture drawn last: RGBA bytes, row by row, every pixel opaque.
    pub fn rgba(&self) -> &[u8] {
        self.canvas.pixmap().data()
    }

    /// The picture drawn last as planar Y'CbCr 4:2:0 with the BT.709 matrix
    /// at TV range (see [`crate::yuv420_bt709`]): what video encoders take.
    pub fn yuv420(&mut self) -> &[u8] {
        self.canvas.yuv420()
    }
}

/// One frame of a video at `width` x `height`, composited over black (video
/// has no alpha): RGBA bytes, row by row. A frame that fails to evaluate is
/// a Problem of code `eval`; one that cannot be drawn, `render`. For frame
/// after frame, keep a [`Painter`].
pub fn picture(
    compiled: &Compiled<'_>,
    registry: &Registry,
    frame: u32,
    width: u32,
    height: u32,
    overlay: Overlay<'_>,
    images: &Images,
) -> Result<Vec<u8>, Problem> {
    let mut painter = Painter::new(width, height)?;
    painter.draw(compiled, registry, frame, overlay, images)?;
    Ok(painter.canvas.into_pixmap().take())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Two beats in which nothing moves, each with its own caption.
    const STILL: &str = r#"{"schema": 1, "fps": 10, "params": [{"id": "a", "value": 4.0}],
        "nodes": [{"id": "dot", "type": "dot", "props": {"pos": {"expr": "[sqrt(a), 0]"}}}],
        "beats": [{"id": "b1", "frames": 10, "caption": "First.", "clips": []},
                  {"id": "b2", "frames": 10, "caption": "Second.", "clips": []}],
        "audio": []}"#;

    #[test]
    fn a_caption_drawn_into_the_frames_starts_a_new_picture() {
        let session = Session::from_json(STILL).unwrap();
        let fps = session.document().fps;
        // Nothing moves: one picture for all twenty frames.
        assert_eq!(shots(session.prepared(), 0, 20, None, fps), [(0, 20)]);
        let cues = captions::cues(&session.compiled().unwrap(), &HashMap::new());
        assert_eq!(
            shots(session.prepared(), 0, 20, Some(&cues), fps),
            [(0, 10), (10, 10)]
        );
        assert_eq!(caption_at(&cues, 3, fps), Some("First."));
        assert_eq!(caption_at(&cues, 10, fps), Some("Second."));
        // A range cuts the runs, and every frame of it is shown once.
        assert_eq!(
            shots(session.prepared(), 5, 15, Some(&cues), fps),
            [(5, 5), (10, 5)]
        );
    }

    #[test]
    fn a_picture_is_opaque_and_carries_what_the_export_draws_over_it() {
        let session = Session::from_json(STILL).unwrap();
        let compiled = session.compiled().unwrap();
        let (w, h) = (320, 180);
        let draw = |overlay| {
            picture(
                &compiled,
                session.registry(),
                0,
                w,
                h,
                overlay,
                &Images::new(),
            )
            .unwrap()
        };
        let plain = draw(Overlay::default());
        assert_eq!(plain.len(), (w * h * 4) as usize);
        assert!(plain.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        // The same frame again is the same picture, byte for byte.
        assert_eq!(plain, draw(Overlay::default()));

        // Sifr's mark changes pixels in the bottom right only.
        let marked = draw(Overlay {
            watermark: true,
            ..Overlay::default()
        });
        let changed: Vec<(u32, u32)> = (0..w * h)
            .filter(|i| plain[*i as usize * 4..][..4] != marked[*i as usize * 4..][..4])
            .map(|i| (i % w, i / w))
            .collect();
        assert!(!changed.is_empty());
        assert!(
            changed.iter().all(|(x, y)| *x > w / 2 && *y > h / 2),
            "{changed:?}"
        );

        // A caption changes pixels in the bottom part.
        let captioned = draw(Overlay {
            caption: Some("First."),
            watermark: false,
        });
        let rows: Vec<u32> = (0..w * h)
            .filter(|i| plain[*i as usize * 4..][..4] != captioned[*i as usize * 4..][..4])
            .map(|i| i / w)
            .collect();
        assert!(
            !rows.is_empty() && rows.iter().all(|y| *y > h / 2),
            "{rows:?}"
        );
    }

    #[test]
    fn a_painter_draws_frame_after_frame_what_a_picture_alone_shows() {
        let scene = include_str!("../../../examples/groups.json");
        let session = Session::from_json(scene).unwrap();
        let compiled = session.compiled().unwrap();
        let (w, h) = (256, 144);
        let last = session.total_frames() - 1;
        let mut painter = Painter::new(w, h).unwrap();
        let none = Images::new();
        // Forwards, with Sifr's mark on some, then back again.
        let frames: Vec<u32> = (0..=12)
            .map(|i| last * i / 12)
            .chain([last / 2, 0])
            .collect();
        for (i, &frame) in frames.iter().enumerate() {
            let overlay = Overlay {
                caption: (i % 4 == 1).then_some("A caption."),
                watermark: i % 3 == 0,
            };
            let alone =
                picture(&compiled, session.registry(), frame, w, h, overlay, &none).unwrap();
            painter
                .draw(&compiled, session.registry(), frame, overlay, &none)
                .unwrap();
            assert!(painter.rgba() == alone, "frame {frame}");
            assert!(
                painter.yuv420() == crate::yuv420_bt709(&alone, w as usize, h as usize),
                "frame {frame} as Y'CbCr"
            );
        }
    }

    #[test]
    fn a_painter_goes_on_after_a_frame_that_fails() {
        // sqrt(a) fails once a tween takes a below zero.
        let scene = r#"{"schema": 1, "fps": 10, "params": [{"id": "a", "value": 4.0}],
            "nodes": [{"id": "dot", "type": "dot", "props": {"pos": {"expr": "[sqrt(a), 0]"}}}],
            "beats": [{"id": "b1", "frames": 10, "clips": [
                {"id": "c", "type": "tween", "target": "a", "to": -4.0, "ease": "linear"}]}],
            "audio": []}"#;
        let session = Session::from_json(scene).unwrap();
        let compiled = session.compiled().unwrap();
        let (w, h) = (160, 90);
        let none = Images::new();
        let mut painter = Painter::new(w, h).unwrap();
        let reg = session.registry();
        painter
            .draw(&compiled, reg, 2, Overlay::default(), &none)
            .unwrap();
        let failed = painter.draw(&compiled, reg, 9, Overlay::default(), &none);
        assert_eq!(failed.unwrap_err().code, "eval");
        painter
            .draw(&compiled, reg, 1, Overlay::default(), &none)
            .unwrap();
        let alone = picture(&compiled, reg, 1, w, h, Overlay::default(), &none).unwrap();
        assert!(painter.rgba() == alone);
    }

    #[test]
    fn a_frame_that_fails_is_a_problem_with_its_code() {
        let failing = STILL.replace(r#""value": 4.0"#, r#""value": -1.0"#);
        let session = Session::from_json(&failing).unwrap();
        let compiled = session.compiled().unwrap();
        let err = picture(
            &compiled,
            session.registry(),
            0,
            320,
            180,
            Overlay::default(),
            &Images::new(),
        )
        .unwrap_err();
        assert_eq!(err.code, "eval");
    }

    #[test]
    fn a_file_not_handed_over_is_an_asset_problem() {
        let scene = r#"{"schema": 1, "fps": 10, "params": [],
            "nodes": [{"id": "pic", "type": "image", "props": {"src": "a.png"}}],
            "beats": [{"id": "b1", "frames": 10, "clips": []}], "audio": []}"#;
        let mut session = Session::from_json(scene).unwrap();
        let problem = asset_problem(&session).expect("the file is missing");
        assert_eq!(problem.code, "asset");
        assert!(problem.message.contains("a.png"), "{}", problem.message);
        // A file that is no image is refused, and stays a problem.
        assert!(
            session
                .set_image("a.png", b"not an image".to_vec())
                .is_err()
        );
        assert!(asset_problem(&session).is_some());
        assert!(bitmaps(&session).unwrap().is_empty());
    }
}
