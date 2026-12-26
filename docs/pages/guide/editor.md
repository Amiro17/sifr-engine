# The editor

Sifr comes with a graphical editor. It runs in your browser, from your own computer, and saves into the scene file.

![The editor: objects on the left, the canvas in the middle, properties on the right and the timeline below](../assets/editor.png)

## Set it up once

It needs [Node.js 24](https://nodejs.org/) and two Rust tools. Run this in the `sifr-engine` folder:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm --prefix web ci
```

## Open a scene

```sh
sifr studio scene.json
```

The first start builds the editor, which takes a few minutes. If the file does not exist yet, it starts with an example. Stop the editor with Ctrl+C in the terminal.

## What you can do

- **Add an object:** *Add object* shows every type as a picture.
- **Move things:** drag them. They snap to a grid and to each other; hold Alt to place them freely.
- **Change properties:** select something and use the panel on the right.
- **Change the timing:** drag a clip along the timeline, or pull its right edge.
- **Look around in 3D:** drag to turn the view, hold Shift to slide it, and use the wheel to zoom.
- **Present:** *Present* plays the steps like slides.
- **Export:** *Export* makes the video beside the scene.

## Keys

| Key | Does |
| --- | --- |
| Space | play and pause |
| ← and → | five seconds back or forward |
| Shift with ← or → | one frame back or forward |
| `[` and `]` | previous or next step |
| Home and End | the start or the end |
| Ctrl+Z | undo |
| Delete | remove what is selected |
| P | present |

## The file and the editor together

You can edit the file in a text editor at the same time. The page shows your change as soon as you save. If the file has a mistake, the editor says so and waits until it is fixed.
