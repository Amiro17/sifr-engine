//! `sifr studio`: the graphical editor (web/), in the browser. A downloaded
//! `sifr` holds the editor's page and serves it itself (host.rs). One built
//! from a source checkout without it runs the checkout's editor with Node.js,
//! so building the CLI never needs Node or the editor's files.

mod host;

use std::env;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf, absolute};
use std::process::{Command, ExitCode};

use serde_json::json;
use sifr_core::{Problem, Session};

use crate::{Failure, STARTER_SCENE, io_problem, read};

#[derive(clap::Args)]
pub(super) struct Studio {
    /// Scene to edit. A new file starts with the parabola example.
    #[arg(default_value = "sifr-scene.json")]
    scene: PathBuf,
    /// Port on the loopback interface.
    #[arg(long)]
    port: Option<u16>,
    /// Print the address without opening the browser.
    #[arg(long)]
    no_open: bool,
    /// View an existing scene without saving changes.
    #[arg(long)]
    view: bool,
}

impl Studio {
    pub(super) fn run(&self, json: bool) -> Result<ExitCode, Failure> {
        if host::built_in() {
            return self.serve(json);
        }
        let exe =
            env::current_exe().map_err(|e| io_problem("cannot locate", Path::new("sifr"), e))?;
        let mut command = launcher(&exe)?;
        let scene =
            absolute(&self.scene).map_err(|e| io_problem("cannot resolve", &self.scene, e))?;
        prepare_scene(&scene, self.view)?;
        command.arg("--scene").arg(scene).arg("--sifr").arg(exe);
        if let Some(port) = self.port {
            command.arg("--port").arg(port.to_string());
        }
        if self.no_open {
            command.arg("--no-open");
        }
        if self.view {
            command.arg("--view");
        }
        if json {
            command.arg("--json");
        }
        // The server owns stdout, including its JSON startup message and
        // problems. Return its exit code without emitting a second report.
        let status = command.status().map_err(|e| {
            Failure::Io(
                Problem::new("io", format!("cannot start local Studio: {e}"))
                    .with_hint("install Node.js 24 and check that node is on PATH"),
            )
        })?;
        Ok(ExitCode::from(
            status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(2),
        ))
    }

    /// With the page this program holds.
    fn serve(&self, json: bool) -> Result<ExitCode, Failure> {
        let scene =
            absolute(&self.scene).map_err(|e| io_problem("cannot resolve", &self.scene, e))?;
        prepare_scene(&scene, self.view)?;
        host::serve(&scene, !self.view, self.port, |url| {
            if json {
                println!(
                    "{}",
                    json!({ "ok": true, "url": url, "scene": scene, "editable": !self.view })
                );
            } else {
                eprintln!(
                    "Sifr Studio · {}\n{url}\nPress Ctrl+C to stop.",
                    scene.display()
                );
            }
            if !self.no_open && !crate::demo::open(url, None) {
                eprintln!("Open {url} in your browser.");
            }
        })
        .map_err(|e| {
            Failure::Io(
                Problem::new("io", format!("cannot start the editor: {e}"))
                    .with_hint("another program may use that port: leave out --port"),
            )
        })?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Only the checkout that built this program. A scene directory may be
/// untrusted and must never supply the script.
fn launcher(exe: &Path) -> Result<Command, Failure> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    if exe.starts_with(repo.join("target")) || cargo_installed(exe) {
        let script = repo.join("web/scripts/studio.mjs");
        if script.is_file() {
            let mut node = Command::new("node");
            node.arg(script);
            return Ok(node);
        }
    }
    Err(Failure::Io(
        Problem::new("studio-missing", "this sifr was built without the editor")
            .with_hint("install the ready-made one: https://engine.sifrstudio.app/guide/install/"),
    ))
}

/// Whether `cargo install` put this executable where it is: it was then built
/// on this computer, from the checkout it remembers.
fn cargo_installed(exe: &Path) -> bool {
    env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".cargo")))
        .is_some_and(|home| exe.parent() == Some(home.join("bin").as_path()))
}

fn prepare_scene(path: &Path, view: bool) -> Result<(), Failure> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err(Failure::Io(Problem::new(
            "usage",
            "choose a .json scene file",
        )));
    }
    match fs::symlink_metadata(path) {
        // Editors save by replacement, which would overwrite a symlink.
        Ok(meta) if !meta.is_file() => Err(Failure::Io(Problem::new(
            "io",
            format!("{} is not a regular scene file", path.display()),
        ))),
        Ok(_) => {
            Session::from_json(&read(path)?)?;
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::NotFound && !view => {
            let parent = path.parent().expect("absolute scene path with filename");
            fs::create_dir_all(parent).map_err(|e| io_problem("cannot create", parent, e))?;
            fs::File::create_new(path)
                .and_then(|mut file| file.write_all(STARTER_SCENE.as_bytes()))
                .map_err(|e| io_problem("cannot create", path, e))
        }
        Err(e) => Err(io_problem("cannot open", path, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workdir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("sifr-studio-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn create_only_editable_scenes_and_preserve_existing_files() {
        let dir = workdir("scene");
        let scene = dir.join("new folder/lesson.json");
        assert!(prepare_scene(&scene, true).is_err());
        assert!(!scene.parent().unwrap().exists());
        assert!(prepare_scene(&dir.join("lesson.txt"), false).is_err());
        assert!(prepare_scene(&scene, false).is_ok());
        assert_eq!(fs::read_to_string(&scene).unwrap(), STARTER_SCENE);

        let edited = format!("{STARTER_SCENE}\n");
        fs::write(&scene, &edited).unwrap();
        assert!(prepare_scene(&scene, true).is_ok());
        assert!(prepare_scene(&scene, false).is_ok());
        assert_eq!(fs::read_to_string(&scene).unwrap(), edited);
        fs::write(&scene, r#"{"unrelated":true}"#).unwrap();
        assert!(matches!(
            prepare_scene(&scene, false),
            Err(Failure::Invalid(_))
        ));
        assert_eq!(fs::read_to_string(&scene).unwrap(), r#"{"unrelated":true}"#);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_copy_elsewhere_never_runs_a_script_it_finds() {
        let dir = workdir("copy");
        fs::create_dir(dir.join("studio")).unwrap();
        fs::write(dir.join("studio/serve.mjs"), "").unwrap();
        assert!(
            matches!(launcher(&dir.join("sifr")), Err(Failure::Io(p)) if p.code == "studio-missing")
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
