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
