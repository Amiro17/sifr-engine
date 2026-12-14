//! Ship just the scene reference with the CLI. The rest of AGENTS.md is for
//! people working on the repository and must stay out of distributed binaries.

use std::{env, fs, path::PathBuf};

fn main() {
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
