//! `sifr demo`: the first animation, with nothing to write and nothing else
//! to install.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::Args;
use serde_json::json;
use sifr_core::{Problem, Session};

use crate::{Failure, export, io_problem, print_json, shell_word, write_atomic};

const SCENE: &str = include_str!("demo.json");

#[derive(Args)]
pub struct Demo {
    /// The scene file to write; the GIF goes beside it.
    #[arg(default_value = "demo.json")]
    path: PathBuf,
    /// Do not open the GIF.
    #[arg(long)]
    no_open: bool,
}

impl Demo {
    pub fn run(&self, json: bool) -> Result<(), Failure> {
        if !self
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err(Failure::Io(Problem::new(
                "usage",
                "choose a .json scene file",
            )));
        }
        let gif = self.path.with_extension("gif");
        // Running it twice is fine. What someone changed is theirs.
        if fs::read_to_string(&self.path).ok().as_deref() != Some(SCENE)
            && let Some(theirs) = [&self.path, &gif].into_iter().find(|p| p.exists())
        {
            return Err(Failure::Io(
                Problem::new("exists", format!("{} already exists", theirs.display())).with_hint(
                    "give the demo another name, such as `sifr demo first.json`; to make your changed scene again: `sifr export demo.json -o demo.gif`",
                ),
            ));
        }
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| io_problem("cannot create", parent, e))?;
        }
        write_atomic(&self.path, SCENE.as_bytes())?;
        let session = Session::from_json(SCENE)?;
        let terminal = io::stderr().is_terminal();
        let report = export::export(
            &session,
            Path::new("."),
            &export::Options {
                out: gif.clone(),
                width: 800,
                height: 450,
                range: (0, session.total_frames()),
                crf: None,
                gif_fps: 25,
                threads: 0,
                ffmpeg: PathBuf::from("ffmpeg"),
                progress: if terminal && !json {
                    export::Progress::Human
                } else {
                    export::Progress::None
                },
                audio: false,
                captions: false,
                burn_captions: false,
                watermark: false,
            },
        )?;
        let opened = !json && !self.no_open && io::stdout().is_terminal()
            // Preview shows a GIF's frames side by side; a browser plays it.
            && std::path::absolute(&gif).is_ok_and(|path| open(path, Some("Safari")));
        if json {
            print_json(
                &json!({ "ok": true, "scene": self.path, "written": gif, "report": report }),
            );
        } else {
            println!("{}", gif.display());
            let (scene, gif) = (shell_word(&self.path), shell_word(&gif));
            eprintln!(
                "made from {scene} in {:.1} s{}

next:
  change it by hand, in the editor in your browser:
    sifr studio {scene}
  or change {scene} in a text editor, then make it again:
    sifr export {scene} -o {gif}
  make a video (needs ffmpeg):
    sifr export {scene}
  start a scene of your own:
    sifr new",
                report.elapsed_seconds,
                if opened { ", and opened" } else { "" },
            );
        }
        Ok(())
    }
}

/// Open a file or an address in what this computer uses for it, or on macOS
/// in `mac_app`. Whether that shows it is not known here.
pub fn open(target: impl AsRef<OsStr>, mac_app: Option<&str>) -> bool {
    let mut opener = if cfg!(windows) {
        Command::new("explorer.exe")
    } else if cfg!(target_os = "macos") {
        let mut open = Command::new("open");
        open.args(mac_app.iter().flat_map(|app| ["-a", app]));
        open
    } else {
        Command::new("xdg-open")
    };
    opener
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}
