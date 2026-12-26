# The local editor

`sifr studio scene.json` opens a scene in the graphical editor, in the
browser. It serves one scene file and the files beside it, on this computer
only (127.0.0.1), and answers no other site's page. Changes save directly to
that file. Export runs the `sifr` command and writes a video beside the scene
(FFmpeg must be on PATH). There are no accounts and nothing is sent anywhere.

`--view` opens an existing scene without saving, `--no-open` prints the
address without opening a browser, `--port 5200` picks a port, and Ctrl+C
stops it.

## In a source checkout

You need Rust with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli`
0.2.130 and Node.js 24. Run `npm --prefix web ci` once, then
`cargo sifr studio scene.json` from the repository root. The first start
builds the engine for the browser. Changes to the editor's own source show in
the open page. After changing Rust code, start it again.

- `index.html`, `../src/main.ts` and `../src/editor/`: the page and its panels.
- `host.ts`: the file host: reading, saving, pictures and exports.
  A downloaded `sifr` has the same in Rust (`studio/host.rs` in `sifr-cli`).
- `live.ts` and `vite.config.ts`: that host in a checkout, on Vite.
- `../src/host.ts` and `../src/transport.ts`: what a page that embeds the
  editor may add or replace.

## Put it into `sifr`

A downloaded `sifr` holds the editor and serves it itself, without Node.js.
To build one, choose a new folder for the page and give its full path in
`SIFR_EDITOR`. The two npm scripts take paths from `web/`.

```sh
cargo fetch --locked
npm --prefix web run wasm
npm --prefix web run typecheck
npm --prefix web run editor:build -- ../target/editor
SIFR_EDITOR="$PWD/target/editor" cargo build --locked --release -p sifr-cli
npm --prefix web run editor:test -- ../target/release/sifr
```

On Windows use `../target/release/sifr.exe`, and in PowerShell set the folder
with `$env:SIFR_EDITOR = "$PWD\target\editor"` first. The builder runs Cargo
offline and keeps this computer's paths out of the WebAssembly. The test
checks local file changes, conflicts, pictures, stopping an export, an MP4
export (with FFmpeg) and read-only access in a temporary folder.
