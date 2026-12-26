# Install

This installs the open-source engine on your computer. If you don't want to install anything, [Sifr Studio](https://sifrstudio.app) is the hosted version, in your browser.

=== "Windows"

    In PowerShell:

    ```powershell
    irm https://engine.sifrstudio.app/install.ps1 | iex
    ```

=== "macOS and Linux"

    ```sh
    curl -fsSL https://engine.sifrstudio.app/install.sh | sh
    ```

Then make your first animation:

```sh
sifr demo
```

That writes `demo.json` and `demo.gif`, and opens the GIF. If `sifr` is not found, open a new terminal.

Change it by hand in [the editor](editor.md), which opens in your browser:

```sh
sifr studio demo.json
```

## FFmpeg

GIFs need nothing more. MP4, WebM and MOV videos, and timing a scene to a voice, need [FFmpeg](https://ffmpeg.org/download.html):

=== "Windows"

    ```powershell
    winget install Gyan.FFmpeg
    ```

    Open a new terminal afterwards, so it finds it.

=== "macOS"

    ```sh
    brew install ffmpeg
    ```

=== "Linux"

    ```sh
    sudo apt install ffmpeg
    ```

## Update

Run the same line again. It replaces the program with the latest release.

## What the installer does

It downloads the latest release from [GitHub](https://github.com/Amiro17/sifr-engine/releases), checks its SHA-256 sum, and puts it in one folder: `%LOCALAPPDATA%\Programs\sifr` on Windows, `~/.sifr` on macOS and Linux. It adds that folder to your `PATH`. It needs no administrator. To remove Sifr, delete the folder and its entry in `PATH`.

You can read the scripts first: [install.ps1](https://engine.sifrstudio.app/install.ps1) and [install.sh](https://engine.sifrstudio.app/install.sh).

Or do it by hand: [download the archive](https://github.com/Amiro17/sifr-engine/releases/latest) for your computer, unpack it anywhere and run `sifr` in it. Windows may warn about a program from the internet, because the file is not signed yet.

## From the source code

With [Rust 1.88 or newer](https://rustup.rs/):

```sh
git clone https://github.com/Amiro17/sifr-engine
cd sifr-engine
cargo install --path crates/sifr-cli --locked
```

This takes a few minutes. On Windows, Rust may ask for the Visual Studio C++ build tools. On Linux, install `build-essential` first. To update, run `git pull` and the last line again.

A `sifr` built like this runs [the editor](editor.md) from the source code, which needs [Node.js 24](https://nodejs.org/) and two Rust tools. Set them up once, in the same folder:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm --prefix web ci
```

The first `sifr studio` then builds the editor, which takes a few minutes. The ready-made download needs none of this.

## If something goes wrong

**`sifr` is not found.** Open a new terminal. If you built it from the source code: Rust puts programs in `.cargo/bin` in your home folder, and that folder must be on your `PATH`.

**`ffmpeg-missing`.** Sifr cannot find FFmpeg. Install it as above and open a new terminal, or say where it is: `sifr export scene.json --ffmpeg C:/tools/ffmpeg.exe`.

**Building from source runs out of disk space.** It needs a few gigabytes in the `target` folder. You can delete that folder after installing.
