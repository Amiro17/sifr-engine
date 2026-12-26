<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/sifr-dark.svg">
    <img src="docs/sifr-light.svg" alt="Sifr Engine" width="246">
  </picture>
</p>

<p align="center">
  <strong>The AI-native animation engine.</strong><br>
  Your AI agent writes a scene as JSON, looks at the frames, fixes what it sees and exports the video.<br>
  Math, graphs and 3D, drawn by a Rust engine on your own computer.
</p>

<p align="center">
  <a href="#made-for-ai-agents"><strong>Use it with AI</strong></a> ·
  <a href="#from-json-to-mp4"><strong>Quickstart</strong></a> ·
  <a href="https://engine.sifrstudio.app">Documentation</a> ·
  <a href="examples/gallery/">Gallery</a> ·
  <a href="AGENTS.md#document-format">Scene reference</a> ·
  <a href="#edit-it-by-hand">Editor</a> ·
  <a href="#connect-it-over-mcp">MCP</a> ·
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

## Start in a minute

**Windows** (PowerShell)

```powershell
irm https://engine.sifrstudio.app/install.ps1 | iex
```

**macOS and Linux**

```sh
curl -fsSL https://engine.sifrstudio.app/install.sh | sh
```

Then make your first animation:

```sh
sifr demo
```

It writes a scene, `demo.json`, and an animation, `demo.gif`, and opens it.
Now change it by hand, in the editor in your browser:

```sh
sifr studio demo.json
```

Nothing else is needed for GIFs. For MP4 videos, [install FFmpeg](https://engine.sifrstudio.app/guide/install/#ffmpeg) too.

You can also [download it yourself](https://github.com/Amiro17/sifr-engine/releases/latest).
Run the install line again to update.

<p align="center">Don't want to install anything? <a href="https://sifrstudio.app">Sifr Studio</a> is the hosted version: it runs in your browser, with the AI included.</p>

## Made for AI agents

Give this to an agent that can run commands on your computer:

```text
Install Sifr (https://engine.sifrstudio.app/guide/install/) and read its guide,
https://engine.sifrstudio.app/llms-full.txt. Then make scene.json: show why the
area of a circle is pi r squared. Run sifr check and sifr lint, look at the
picture from sifr storyboard, and fix what you see. Then export the video.
```

An agent can work with Sifr because it never has to guess:

| The agent needs to | Sifr gives it |
| --- | --- |
| write a scene | one JSON file: data, not a program to debug |
| know what exists | `sifr types --json`: every object, property and default |
| understand a mistake | `sifr check --json`: the place, the reason and a hint |
| find layout problems | `sifr lint --json`: text that overlaps, is cut off or too small |
| see its work | `sifr storyboard` and `sifr render`: pictures of any moment |
| change one thing | `sifr set` and `sifr apply`: checked edits that can be undone |
| work beside you | `sifr studio`: its changes appear in your open editor |

A misspelled property, for example, comes back as something it can act on:

```text
$ sifr check scene.json --json
{"ok":false,"problem":{"at":"node `ball`","code":"unknown-prop",
 "hint":"`circle` props are: axes, pos, radius, color, fill, width, ...",
 "message":"node `ball`: node type `circle` has no property `radus`"}}
```

[AGENTS.md](AGENTS.md) is the complete guide to writing scenes, made for
agents to read. The engine itself contains no AI and needs no API key: you
bring the agent you like, or write the JSON yourself.

### Connect it over MCP

Sifr is also a [Model Context Protocol](https://modelcontextprotocol.io/)
server, for AI apps that do not run commands. The agent gets tools to write,
check, edit and export scenes, and the frames come back as images it can
look at. Add it to your app, with the full path of your own folder:

```text
{
  "mcpServers": {
    "sifr": { "command": "sifr", "args": ["mcp", "--root", "/path/to/scenes"] }
  }
}
```

If the app does not find `sifr`, give its absolute path. The server uses
standard input and output, and reads and writes only inside that folder.
Then ask for a change and for proof:

> Open scene.json. Add a tangent that follows the dot on the parabola.
> Render the start, middle and end of its motion. Check that the line
> touches the dot in all three frames.

## From JSON to MP4

**1. Install it, once.** [One line](#start-in-a-minute) does it. MP4 also needs
FFmpeg: `winget install Gyan.FFmpeg` on Windows, `brew install ffmpeg` on
macOS, `sudo apt install ffmpeg` on Ubuntu.

**2. Write a scene.** Save this as `scene.json`:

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

**3. Make the video.**

```sh
sifr export scene.json
```

That writes `scene.mp4`: an icosahedron, seen by a camera that circles it
in six seconds.

<p align="center">
  <a href="examples/gallery/icosahedron.json"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/gallery/icosahedron.png"><img src="docs/gallery/icosahedron.gif" alt="A blue icosahedron rotating against a dark background" width="240"></picture></a>
</p>

Now change `"icosahedron"` to `"dodecahedron"` and export again. For a GIF
instead of a video, name the file: `sifr export scene.json -o scene.gif`.

### The commands you need

| To | Run |
| --- | --- |
| see it work | `sifr demo` |
| start from an example | `sifr new` |
| make the video | `sifr export scene.json` |
| find out what is wrong with a scene | `sifr check scene.json` |
| see the whole animation as one picture | `sifr storyboard scene.json` |
| edit by hand, in the browser | `sifr studio scene.json` |

`sifr --help` lists the rest, and `sifr export --help` shows every option of
one command.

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
sifr new scratch/scene.json
sifr check scratch/scene.json
sifr render scratch/scene.json -f b2@0.5 -o scratch/frame.png
```

Change the final value of `a` and check where the dot lands.

```sh
sifr set scratch/scene.json a 1.5 --frame end --write
sifr eval scratch/scene.json -f end -p dot.pos
sifr lint scratch/scene.json
sifr storyboard scratch/scene.json -o scratch/board.png
```

The result is `[1.5, 2.25]`. Open `scratch/board.png` to see the beginning,
middle and end of every beat.

## Edit it by hand

Sifr comes with a graphical editor: a canvas to drag things on, a timeline,
an inspector for every property and a dialog to add new objects. It runs in
your browser, from your computer, and saves to the scene file.

<p align="center">
  <img src="docs/editor.png" width="860" alt="The Sifr editor: the scene's objects on the left, the canvas with a secant line on a curve in the middle, the selected graph's function and settings on the right, and the timeline below">
</p>

It is part of the download. Open a scene; a new file starts with the parabola:

```sh
sifr studio scene.json
```

Changes to the file from anywhere else (a text editor, `sifr set`, an AI
agent) show up in the open page at once. Stop it with Ctrl+C. To change the
editor itself, see [its README](web/local/README.md).

## Explore the examples

| What to try | Scene | What to change |
| --- | --- | --- |
| Shape a surface | [Wave interference](examples/gallery/ripple.json) | Move the two wave sources closer together in `waves.fn`. |
| Trace a curve | [Fourier epicycles](examples/gallery/fourier.json) | Change the three radii and watch the petals reshape. |
| Follow a trajectory | [Lorenz attractor](examples/gallery/attractor.json) | Change one starting point and compare the paths. |
| Refine an approximation | [Riemann sums](examples/riemann.json) | Increase the final rectangle count. |
| Time a lesson to speech | [The derivative](examples/derivative/scene.json) | Add narration files or export silently with `--no-audio`. |

Browse [all examples](examples/) or run `sifr types --json` for the
available nodes, their properties and defaults.

## Build and test

With [Rust 1.88 or newer](https://rustup.rs/), in a clone of this repository:

```sh
cargo test --locked --workspace
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

While changing the code, `cargo sifr <command>` builds and runs the CLI from
the checkout without installing it. That build is slower at making videos.

Video tests use `ffmpeg` and `ffprobe` when available.

| Crate | Role |
| --- | --- |
| [sifr-core](crates/sifr-core) | Scene documents, validation, editing, frame evaluation and SVG |
| [sifr-raster](crates/sifr-raster) | PNG images and video frames |
| [sifr-cli](crates/sifr-cli) | The `sifr` command, FFmpeg export and MCP server |
| [sifr-wasm](crates/sifr-wasm) | The engine in the browser, for the editor |
| [web](web) | The graphical editor, in TypeScript |

Everything here works without an account or an API key.

## License

Sifr Engine, its editor included, is available under the [GNU Affero General Public License,
version 3 only](LICENSE) (`AGPL-3.0-only`). You can use it to create
commercial videos. For separate paid integration terms, contact
[Amir Alayoubi](mailto:contact@sifrstudio.app?subject=Sifr%20Engine%20licensing).

Read [Licensing](LICENSING.md) for details on output, distribution,
network use and bundled fonts. See [Contributing](CONTRIBUTING.md)
before sending patches and [Security](SECURITY.md) for private reports.
