//! What a person or an AI agent meets when it calls `sifr` from a shell.

use std::io::Read;
use std::process::{Command, Output, Stdio};

fn sifr(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sifr"))
        .args(args)
        .output()
        .expect("sifr runs")
}

/// `sifr types | head` stops reading early. That is not an error.
#[test]
fn a_reader_that_stops_early_ends_it_quietly() {
    for args in [&["types"][..], &["types", "--json"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sifr"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("sifr runs");
        let mut start = [0; 16];
        let mut out = child.stdout.take().expect("a pipe");
        out.read_exact(&mut start).expect("the first bytes");
        drop(out);
        let done = child.wait_with_output().expect("it ends");
        assert_eq!(String::from_utf8_lossy(&done.stderr), "");
        assert!(done.status.success(), "{:?}", done.status);
    }
}

#[test]
fn types_takes_names_and_suggests_them() {
    let two = sifr(&["types", "sector", "dot", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&two.stdout).expect("JSON");
    let names: Vec<_> = listed
        .as_array()
        .expect("a list")
        .iter()
        .map(|t| t["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["sector", "dot"]);

    let wrong = sifr(&["types", "setcor", "--json"]);
    assert_eq!(wrong.status.code(), Some(2));
    let told: serde_json::Value = serde_json::from_slice(&wrong.stdout).expect("JSON");
    assert_eq!(told["problem"]["code"], "unknown-node-type");
    assert!(
        told["problem"]["hint"]
            .as_str()
            .is_some_and(|h| h.contains("sector"))
    );
}

#[test]
fn types_draws_figures() {
    let folder = std::env::temp_dir().join(format!("sifr-figures-{}", std::process::id()));
    let path = folder.to_str().expect("a path");
    assert!(
        sifr(&["types", "circle", "--figures", path])
            .status
            .success()
    );
    let svg = std::fs::read_to_string(folder.join("circle.svg")).expect("the picture");
    assert!(svg.starts_with("<svg"), "{}", &svg[..40]);
    assert_eq!(std::fs::read_dir(&folder).expect("the folder").count(), 1);
    std::fs::remove_dir_all(&folder).expect("clean up");
}

/// The first thing a new user runs: no scene to write, no ffmpeg to find.
#[test]
fn the_demo_needs_nothing_and_never_replaces_your_work() {
    let dir = std::env::temp_dir().join(format!("sifr-demo-{}", std::process::id()));
    std::fs::create_dir(&dir).expect("a folder");
    let demo = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_sifr"))
            .args(args)
            .current_dir(&dir)
            .env("PATH", "")
            .output()
            .expect("sifr runs")
    };
    std::fs::write(dir.join("demo.json"), "mine").expect("an edit");
    let refused = demo(&["demo", "--json"]);
    assert_eq!(refused.status.code(), Some(2));
    let told: serde_json::Value = serde_json::from_slice(&refused.stdout).expect("JSON");
    assert_eq!(told["problem"]["code"], "exists");
    let mine = std::fs::read_to_string(dir.join("demo.json")).expect("it");
    assert_eq!(mine, "mine");

    let scene = concat!(env!("CARGO_MANIFEST_DIR"), "/src/demo.json");
    assert!(sifr(&["lint", scene]).status.success(), "a clean layout");
    // Where it was made before, it is made again.
    std::fs::copy(scene, dir.join("demo.json")).expect("the scene");
    let made = demo(&["demo", "--no-open"]);
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    let gif = std::fs::File::open(dir.join("demo.gif")).expect("the GIF");
    let mut decoder = gif::DecodeOptions::new().read_info(gif).expect("a GIF");
    let (mut length, mut pictures) = (0, 0);
    while let Some(frame) = decoder.read_next_frame().expect("a picture") {
        length += u32::from(frame.delay);
        pictures += 1;
    }
    assert_eq!((length, pictures), (600, 150));
    std::fs::remove_dir_all(dir).expect("cleared");
}
