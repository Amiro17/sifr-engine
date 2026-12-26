//! Puts two things into `sifr`: the scene reference, and the graphical
//! editor's page when it has been built.
//!
//! `SIFR_EDITOR` names the folder that `npm --prefix web run editor:build`
//! made. Without it `sifr` builds just the same, with no need of Node.js, and
//! `sifr studio` runs the editor from the source checkout.

use std::env;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    scene_reference();
    editor();
}

/// Ship just the scene reference with the CLI. The rest of AGENTS.md is for
/// people working on the repository and must stay out of distributed binaries.
fn scene_reference() {
    const GUIDE: &str = "../../AGENTS.md";
    println!("cargo::rerun-if-changed={GUIDE}");
    let doc = fs::read_to_string(GUIDE).expect("read AGENTS.md");
    let mut lines = doc.split_inclusive('\n');
    let heading = lines
        .find(|line| line.trim_end() == "## Document format")
        .expect("missing Document format heading in AGENTS.md");
    let mut reference = heading.to_owned();
    for line in lines {
        if line.starts_with("## ") {
            assert!(
                line.trim_end() == "## Working on the code",
                "unexpected section after Document format in AGENTS.md"
            );
            let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
            fs::write(out.join("scene-reference.md"), reference).expect("write scene reference");
            return;
        }
        reference.push_str(line);
    }
    panic!("missing Working on the code heading in AGENTS.md");
}

/// The page, as a list of its files.
fn editor() {
    println!("cargo::rerun-if-env-changed=SIFR_EDITOR");
    let mut files = String::new();
    if let Some(folder) = env::var_os("SIFR_EDITOR").filter(|folder| !folder.is_empty()) {
        let folder = PathBuf::from(folder);
        assert!(
            folder.is_absolute() && folder.join("index.html").is_file(),
            "SIFR_EDITOR must be the full path of a built editor, but {} is not",
            folder.display()
        );
        println!("cargo::rerun-if-changed={}", folder.display());
        add(&folder, "", &mut files);
        add(&folder.join("assets"), "assets/", &mut files);
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(
        out.join("editor.rs"),
        format!("pub const FILES: &[(&str, &[u8])] = &[{files}];\n"),
    )
    .expect("OUT_DIR can be written");
}

/// The files of one folder of the page, by the address they are served at.
fn add(folder: &Path, prefix: &str, files: &mut String) {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", folder.display()))
        .map(|entry| entry.expect("a folder entry").path())
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    for path in found {
        let name = path.file_name().and_then(|n| n.to_str()).expect("a name");
        let path = path.to_str().expect("a path in UTF-8");
        writeln!(files, "(\"/{prefix}{name}\", include_bytes!({path:?})),").expect("a string");
    }
}
