# Install

This installs the open-source engine on your computer. If you don't want to install anything, [Sifr Studio](https://sifrstudio.app) is the hosted version, in your browser.

You need two things first:

- [Rust 1.88 or newer](https://rustup.rs/), which builds Sifr;
- [FFmpeg](https://ffmpeg.org/download.html), which writes the video file.

=== "Windows"

    ```powershell
    winget install Rustlang.Rustup
    winget install Gyan.FFmpeg
    ```

    Open a new terminal afterwards, so it finds both. If Rust asks for the Visual Studio C++ build tools, install them too.

=== "macOS"

    ```sh
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
    brew install ffmpeg
    ```

=== "Linux"

    ```sh
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
    sudo apt install ffmpeg build-essential
    ```

Then install Sifr itself:

```sh
git clone https://github.com/Amiro17/sifr-engine
cd sifr-engine
cargo install --path crates/sifr-cli --locked
```

This takes a few minutes, once. Check that it worked:

```sh
sifr --version
```

## Update

In the `sifr-engine` folder:

```sh
git pull
cargo install --path crates/sifr-cli --locked
```

## The editor

The graphical editor needs a few more tools. [Set it up](editor.md#set-it-up-once) when you want it. Making videos works without it.

## If something goes wrong

**`sifr` is not found.** Open a new terminal. Rust puts programs in `.cargo/bin` in your home folder, and that folder must be on your `PATH`.

**`ffmpeg-missing`.** Sifr cannot find FFmpeg. Install it as above and open a new terminal, or say where it is: `sifr export scene.json --ffmpeg C:/tools/ffmpeg.exe`.

**The build runs out of disk space.** It needs a few gigabytes in the `target` folder. You can delete that folder after installing.
