# Sifr Engine

Sifr is a Rust engine for animating explanations. Describe a scene in JSON,
draw a graph, move a point along it, and morph an equation as the explanation
unfolds. Sifr can render any frame directly from the document and frame number
without replaying the animation.

![A parabola draws itself, a dot follows the curve, and the formula changes to its derivative](docs/parabola.gif)

The [source for this animation](examples/parabola.json) uses one parameter, `a`.
The dot's position is `[a, a^2]`, so changing the motion of `a` keeps the
dot on the curve. You can edit the document yourself or let an AI agent
make a change and inspect the [rendered frame](docs/parabola.png).

[Quickstart](#render-your-first-scene) · [Examples](examples/) · [Scene reference](AGENTS.md#document-format) · [Contributing](CONTRIBUTING.md) · [Licensing](LICENSING.md)

## Render your first scene

Install [Rust](https://rustup.rs/) 1.88 or newer with Cargo. Run these commands from the repository
root in PowerShell or a POSIX shell. The first command builds the CLI and
creates a working copy of the parabola example.

```sh
cargo sifr new scratch/scene.json
cargo sifr check scratch/scene.json
cargo sifr render scratch/scene.json -f b2@0.5 -o scratch/frame.png
```

Open `scratch/frame.png`. Halfway through the second beat (`b2@0.5`), the
dot passes through the origin. Change its destination and inspect the result.

```sh
cargo sifr set scratch/scene.json a 1.5 --frame end --write
cargo sifr eval scratch/scene.json -f end -p dot.pos
cargo sifr lint scratch/scene.json
cargo sifr storyboard scratch/scene.json -o scratch/board.png
```

The dot now ends at `[1.5, 2.25]`. The layout check looks for issues such as
clipped labels and overlapping formulas at settled frames. Open
`scratch/board.png` to see the motion between them.

For video, install [FFmpeg](https://ffmpeg.org/download.html) on your `PATH`
and use a release build.

```sh
cargo run --release -p sifr-cli -- export scratch/scene.json -o scratch/scene.mp4
```

The output extension selects MP4, WebM, MOV or GIF. For an example with
timed narration, see [the derivative lesson](examples/derivative/scene.json).
Its audio files are omitted. Use `--no-audio` to export it silently.

## Work with an AI agent

Run `cargo sifr types --json` to discover the available objects and their
properties. The [authoring guide](AGENTS.md) covers expressions, beats,
clips, cameras, audio cues and edits. For more scenes, try
[Riemann sums](examples/riemann.json), [vector fields](examples/fields.json)
or [a 3D surface](examples/surface3d.json).

For a client that supports the Model Context Protocol (MCP), build the
server once and try it with the folder you created above.

```sh
cargo build --release --locked -p sifr-cli
target/release/sifr mcp --root scratch
```

The server waits for messages on standard input. In the client, configure
the absolute path to `target/release/sifr` (`sifr.exe` on Windows) as the
command, with `mcp`, `--root` and the absolute path to your scene folder as
three separate arguments. The agent can read and write files in that folder.
Ask it to change the dot's color, render the last frame and check the layout.

## Build and test

```sh
cargo test --locked --workspace
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

The video export tests use `ffmpeg` and `ffprobe` when available.

| Crate | Role |
| --- | --- |
| [sifr-core](crates/sifr-core) | Scene documents, validation, editing, frame evaluation and SVG |
| [sifr-raster](crates/sifr-raster) | PNG images and video frames |
| [sifr-cli](crates/sifr-cli) | The `sifr` command, FFmpeg export and MCP server |

The CLI works without a browser, account or API key. The optional
`sifr studio` command opens a separately installed proprietary graphical
editor. The editor is outside this source distribution.

## License

Sifr Engine is available under the [GNU Affero General Public License,
version 3 only](LICENSE) (`AGPL-3.0-only`). You can use it to create
commercial videos. For separate paid integration terms, contact
[Amir Alayoubi](mailto:contact@sifrstudio.app?subject=Sifr%20Engine%20licensing).

Read [Licensing](LICENSING.md) for details on output, distribution,
network use and bundled fonts. See [Contributing](CONTRIBUTING.md)
before sending patches and [Security](SECURITY.md) for private reports.
