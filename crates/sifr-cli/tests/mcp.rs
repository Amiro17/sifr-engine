//! Drive `sifr mcp` over stdio as a client would: JSON-RPC lines in, JSON-RPC
//! lines out.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Client {
    fn start(root: &PathBuf) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sifr"))
            .args(["mcp", "--root"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Client {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    /// Every line on stdout must be a JSON-RPC message; return the response
    /// with `id`.
    fn response(&mut self, id: u64) -> Value {
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).unwrap();
            assert!(n > 0, "server closed stdout");
            let msg: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("not JSON on stdout: {line:?} ({e})"));
            assert_eq!(msg["jsonrpc"], "2.0", "{msg}");
            if msg["id"] == id {
                return msg;
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        self.response(id)
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let r = self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        assert!(r.get("error").is_none(), "protocol error: {r}");
        r["result"].clone()
    }
}

fn text(result: &Value) -> Value {
    let t = result["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(t).unwrap_or_else(|_| Value::String(t.to_owned()))
}

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sifr-mcp-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_client_can_author_look_and_undo_over_mcp() {
    let root = workdir("session");
    let mut c = Client::start(&root);

    let init = c.request(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }),
    );
    let result = &init["result"];
    assert!(result["protocolVersion"].is_string(), "{init}");
    assert_eq!(result["serverInfo"]["name"], "sifr");
    assert!(result["capabilities"]["tools"].is_object());
    assert!(result["instructions"].as_str().unwrap().contains("guide"));
    c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    let tools = c.request("tools/list", json!({}));
    let mut names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "apply",
            "captions",
            "check",
            "eval",
            "export",
            "fit_audio",
            "guide",
            "info",
            "lint",
            "new_scene",
            "render",
            "set",
            "storyboard",
            "types"
        ]
    );
    // Tools have typed input schemas the client can show.
    let render = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "render")
        .unwrap();
    assert!(render["inputSchema"]["properties"]["scene"].is_object());

    // Create, check, look.
    let r = c.call("new_scene", json!({ "scene": "scenes/intro.json" }));
    assert_ne!(r["isError"], true, "{r}");
    assert!(root.join("scenes/intro.json").is_file());
    let r = c.call("check", json!({ "scene": "scenes/intro.json" }));
    assert_eq!(text(&r)["info"]["totalFrames"], 270);

    let r = c.call(
        "render",
        json!({ "scene": "scenes/intro.json", "frame": "b2@0.5", "width": 320 }),
    );
    assert_ne!(r["isError"], true, "{r}");
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("frame 120, beat b2")
    );
    let image = &r["content"][1];
    assert_eq!(image["type"], "image");
    assert_eq!(image["mimeType"], "image/png");
    let png = base64::engine::general_purpose::STANDARD
        .decode(image["data"].as_str().unwrap())
        .unwrap();
    let pixmap = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
    assert_eq!((pixmap.width(), pixmap.height()), (320, 180));

    let r = c.call(
        "storyboard",
        json!({ "scene": "scenes/intro.json", "count": 4 }),
    );
    assert_eq!(r["content"][1]["mimeType"], "image/png");

    // Edit, then undo with the returned inverse.
    let read_doc = || {
        sifr_core::Document::from_json(
            &std::fs::read_to_string(root.join("scenes/intro.json")).unwrap(),
        )
        .unwrap()
    };
    let before = read_doc();
    let r = c.call(
        "set",
        json!({ "scene": "scenes/intro.json", "path": "eq1.color", "value": "#ff0000" }),
    );
    let inverse = text(&r)["inverse"].clone();
    let after: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("scenes/intro.json")).unwrap())
            .unwrap();
    assert_eq!(after["nodes"][3]["props"]["color"], "#ff0000");
    let r = c.call(
        "apply",
        json!({ "scene": "scenes/intro.json", "transaction": inverse }),
    );
    assert_ne!(r["isError"], true, "{r}");
    // Same document (the file is now in canonical form, so compare parsed).
    assert_eq!(read_doc(), before);

    // Problems come back as readable tool errors, with a hint.
    let r = c.call(
        "set",
        json!({ "scene": "scenes/intro.json", "path": "a", "value": 1, "frame": "130" }),
    );
    assert_eq!(r["isError"], true);
    assert_eq!(text(&r)["problem"]["code"], "animating");
    let r = c.call("apply", json!({ "scene": "scenes/intro.json", "transaction": { "op": "setProp", "node": "eq1", "prop": "src", "value": "\\frac{1}{" } }));
    assert_eq!(text(&r)["problem"]["code"], "tex");

    // The sandbox: nothing outside the root, however it is spelled.
    for outside in [
        "../escape.json",
        "scenes/../../escape.json",
        "C:/Windows/win.ini",
        "/etc/passwd",
    ] {
        let r = c.call("check", json!({ "scene": outside }));
        assert_eq!(r["isError"], true, "{outside}: {r}");
        assert_eq!(text(&r)["problem"]["code"], "outside-root", "{outside}");
    }
    let r = c.call("new_scene", json!({ "scene": "../escape.json" }));
    assert_eq!(text(&r)["problem"]["code"], "outside-root");
    assert!(!root.parent().unwrap().join("escape.json").exists());

    // Closing stdin ends the server.
    drop(c.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = c.child.try_wait().unwrap() {
            assert!(status.success(), "{status}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "server did not exit after stdin closed"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
