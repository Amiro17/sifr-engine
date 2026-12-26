# How Sifr works inside

This page is for people who want to change Sifr or build on it.

## From a file to a picture

```text
scene.json → check → the values at frame 130 → shapes → pixels → video
```

1. **Check.** The scene is read and checked as a whole: names, types, expressions and timing.
2. **Evaluate.** For one frame, Sifr works out the value of every property. Nothing is remembered from the frame before.
3. **Draw.** Objects become a list of shapes: outlines, fills and pictures. Text and formulas become outlines too.
4. **Paint.** A renderer turns that list into pixels, an SVG or the editor's canvas. It knows nothing about object types, so all of them agree.
5. **Encode.** Frames are drawn on several processor cores and passed to FFmpeg.

Because a frame depends only on the file and the frame number, Sifr can jump to any moment, and it draws a run of still frames just once.

## Where things are

| Folder | What is in it |
| --- | --- |
| `crates/sifr-core` | the scene format, checking, expressions, timing, drawing, formulas, SVG |
| `crates/sifr-raster` | shapes to pixels |
| `crates/sifr-cli` | the `sifr` command, video export and the MCP server |
| `crates/sifr-wasm` | the engine for the browser |
| `web` | the editor, in TypeScript |
| `examples` | scenes that are also used as tests |
| `docs` | this site |

In `sifr-core`, `document.rs` is the file format, `compile.rs` checks a scene, `draw.rs` draws objects, and `ops.rs` holds the edits with their undo.

## Rules the code keeps

- The file is the only truth. Values that can be worked out are never stored in it.
- Every edit can be undone, and there is a test for each one.
- The core reads no files, no clock and no random numbers.
- Every error has a stable code, a place and, where it helps, a hint.

## Try a change

```sh
cargo sifr render examples/parabola.json -f b2@0.5 -o frame.png
cargo test --locked --workspace
```

`cargo sifr` builds and runs the version in the folder. [Contributing](https://github.com/Amiro17/sifr-engine/blob/main/CONTRIBUTING.md) explains how to send a change.

## Build this site

```sh
cargo build --release -p sifr-cli
python -m pip install -r docs/requirements.txt
python docs/build.py
```

The site is written to `target/docs/site`. The builder checks every scene in these pages and makes its video, so an example that stops working stops the build.
