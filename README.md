<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/sifr-dark.svg">
    <img src="docs/sifr-light.svg" alt="Sifr Engine" width="246">
  </picture>
</p>

<p align="center">
  <strong>A Rust engine for mathematical animation in 2D and 3D.</strong><br>
  Describe a scene in JSON. Render any frame directly, from the command line or through an AI agent.
</p>

<p align="center">
  <a href="#your-first-3d-animation"><strong>Quickstart</strong></a> ·
  <a href="examples/gallery/">Gallery</a> ·
  <a href="AGENTS.md#document-format">Scene reference</a> ·
  <a href="#edit-it-by-hand">Editor</a> ·
  <a href="#work-with-an-ai-agent">MCP</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <a href="LICENSING.md"><img src="docs/badges.svg" width="428" alt="Version 0.1.0 · Rust 1.88+ · 61 node types · AGPL-3.0-only"></a>
</p>

<p align="center">
  <a href="examples/gallery/ribbon.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/ribbon.png"><img src="docs/gallery/ribbon.gif" alt="A Möbius band with three half-twists turns through a spectrum of colors" width="32%"></picture></a>
  <a href="examples/gallery/calculus.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/calculus.png"><img src="docs/gallery/calculus.gif" alt="A moving tangent to sine tracks the height of cosine below" width="32%"></picture></a>
  <a href="examples/gallery/attractor.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/attractor.png"><img src="docs/gallery/attractor.gif" alt="Two tracers follow the lobes of the Lorenz attractor in 3D" width="32%"></picture></a><br>
  <a href="examples/gallery/pythagoras.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/pythagoras.png"><img src="docs/gallery/pythagoras.gif" alt="Four right triangles slide around the square on their hypotenuse" width="32%"></picture></a>
  <a href="examples/gallery/torus.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/torus.png"><img src="docs/gallery/torus.gif" alt="Villarceau circles sweep out a torus as its tube narrows and widens" width="32%"></picture></a>
  <a href="examples/gallery/helix.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/helix.png"><img src="docs/gallery/helix.gif" alt="A camera circles two helices joined by evenly spaced rungs" width="32%"></picture></a><br>
  <a href="examples/gallery/flow.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/flow.png"><img src="docs/gallery/flow.gif" alt="Particles follow the streamlines of two vortices" width="32%"></picture></a>
  <a href="examples/gallery/fourier.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/fourier.png"><img src="docs/gallery/fourier.gif" alt="Three rotating vectors trace a seven-petal Fourier curve" width="32%"></picture></a>
  <a href="examples/gallery/ripple.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/ripple.png"><img src="docs/gallery/ripple.gif" alt="Two circular waves meet on a three-dimensional surface" width="32%"></picture></a>
</p>

<p align="center"><em>Each animation is rendered by Sifr. Click one to open its scene file.</em></p>

## Your first 3D animation

Install [Rust 1.88 or newer](https://rustup.rs/) and open a terminal at the
repository root. This command builds the CLI and renders the first frame of
[a rotating icosahedron](examples/gallery/icosahedron.json).

```sh
cargo sifr render examples/gallery/icosahedron.json -f 0 -o orbit.png
```

Here’s the entire scene. The solid stays still while the camera turns 360°
in six seconds. Change `"icosahedron"` to `"dodecahedron"` to swap twenty
triangular faces for twelve pentagons.

```json
{
  "schema": 1, "fps": 25, "aspect": [1, 1],
  "nodes": [
    { "id": "frame", "type": "camera", "props": { "width": 2.6, "background": "#0d1117" } },
    { "id": "eye", "type": "view3d", "props": { "yaw": 0, "pitch": 20 } },
    { "id": "gem", "type": "polyhedron", "props": {
      "view": "eye", "kind": "icosahedron", "color": "#278ed4", "edges": "#9aefff"
    } }
  ],
  "beats": [{ "id": "orbit", "frames": 150, "clips": [
    { "id": "spin", "type": "tween", "target": "eye.yaw", "to": 360, "ease": "linear" }
  ] }]
}
```

With [FFmpeg](https://ffmpeg.org/download.html) on your `PATH`, export the loop.

```sh
cargo run --release --locked -p sifr-cli -- export examples/gallery/icosahedron.json -s 512x512 -o orbit.gif
```

<p align="center">
  <a href="examples/gallery/icosahedron.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/icosahedron.png"><img src="docs/gallery/icosahedron.gif" alt="A blue icosahedron rotating against a dark background" width="240"></picture></a>
</p>

The extension selects GIF, MP4, WebM or ProRes MOV. For example, replace
`orbit.gif` with `orbit.mp4` to make a video.

## Animate a relationship

In [the parabola scene](examples/parabola.json), a single parameter `a`
controls the dot. Its position is an expression, `[a, a^2]`, so the dot
stays on the curve as the parameter changes.

<p align="center">
  <a href="examples/parabola.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/parabola.png"><img alt="A dot follows a parabola as the formula changes to its derivative" src="docs/parabola.gif" width="620"></picture></a>
</p>

Create a working copy and render the midpoint of the second beat.
A beat is a section of the timeline. `b2@0.5` jumps straight to its midpoint.

```sh
cargo sifr new scratch/scene.json
cargo sifr check scratch/scene.json
cargo sifr render scratch/scene.json -f b2@0.5 -o scratch/frame.png
```

Change the final value of `a` and check where the dot lands.

```sh
cargo sifr set scratch/scene.json a 1.5 --frame end --write
cargo sifr eval scratch/scene.json -f end -p dot.pos
cargo sifr lint scratch/scene.json
cargo sifr storyboard scratch/scene.json -o scratch/board.png
```

The result is `[1.5, 2.25]`. Open `scratch/board.png` to see the beginning,
middle and end of every beat.

## Edit it by hand

Sifr comes with a graphical editor: a canvas to drag things on, a timeline,
an inspector for every property and a dialog to add new objects. It runs in
your browser, from your computer, and saves to the scene file.

It needs a few tools besides Rust: [Node.js 24](https://nodejs.org/), the
WebAssembly target and the matching `wasm-bindgen`. Install them once.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm --prefix web ci
```

Then open a scene. A new file starts with the parabola.

```sh
cargo sifr studio scratch/scene.json
```

The first start builds the editor's engine, which takes a few minutes.
Changes to the file from anywhere else (a text editor, `sifr set`, an AI
agent) show up in the open page at once. Stop it with Ctrl+C. To build the
editor as a folder that sits beside the `sifr` executable, see
[its README](web/local/README.md).

## Explore the examples

| What to try | Scene | What to change |
| --- | --- | --- |
| Shape a surface | [Wave interference](examples/gallery/ripple.json) | Move the two wave sources closer together in `waves.fn`. |
| Trace a curve | [Fourier epicycles](examples/gallery/fourier.json) | Change the three radii and watch the petals reshape. |
| Follow a trajectory | [Lorenz attractor](examples/gallery/attractor.json) | Change one starting point and compare the paths. |
| Refine an approximation | [Riemann sums](examples/riemann.json) | Increase the final rectangle count. |
| Time a lesson to speech | [The derivative](examples/derivative/scene.json) | Add narration files or export silently with `--no-audio`. |

Browse [all examples](examples/) or run `cargo sifr types --json` for the
available nodes, their properties and defaults.

## Work with an AI agent

Sifr includes a [Model Context Protocol](https://modelcontextprotocol.io/)
server. An agent can inspect a scene, edit it, check the layout, and see
the frames it rendered. The [authoring guide](AGENTS.md) explains the
document format, expressions, cameras and timeline.

Build the CLI once and start the server with the scene folder you created above.

```sh
cargo build --release --locked -p sifr-cli
target/release/sifr mcp --root scratch
```

For an MCP client, set the command to the absolute path of
`target/release/sifr` (`sifr.exe` on Windows). Pass `mcp`, `--root` and the
absolute path of your scene folder as three arguments. The server uses
standard input and output and can read and write files in that folder.

Try asking your agent to make and verify a change.

> Open scene.json. Add a tangent that follows the dot on the parabola.
> Render the start, middle and end of its motion. Check that the line
> touches the dot in all three frames.

## Build and test

```sh
cargo test --locked --workspace
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

Video tests use `ffmpeg` and `ffprobe` when available.

| Crate | Role |
| --- | --- |
| [sifr-core](crates/sifr-core) | Scene documents, validation, editing, frame evaluation and SVG |
| [sifr-raster](crates/sifr-raster) | PNG images and video frames |
| [sifr-cli](crates/sifr-cli) | The `sifr` command, FFmpeg export and MCP server |
| [sifr-wasm](crates/sifr-wasm) | The engine in the browser, for the editor |
| [web](web) | The graphical editor, in TypeScript |

Everything here works without an account or an API key. The CLI needs
neither Node.js nor a browser.

## License

Sifr Engine, its editor included, is available under the [GNU Affero General Public License,
version 3 only](LICENSE) (`AGPL-3.0-only`). You can use it to create
commercial videos. For separate paid integration terms, contact
[Amir Alayoubi](mailto:contact@sifrstudio.app?subject=Sifr%20Engine%20licensing).

Read [Licensing](LICENSING.md) for details on output, distribution,
network use and bundled fonts. See [Contributing](CONTRIBUTING.md)
before sending patches and [Security](SECURITY.md) for private reports.
