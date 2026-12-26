//! The server behind `sifr studio`: the editor's page, which is part of this
//! program, and the one scene file it edits with the files beside it.
//!
//! It answers only this computer (127.0.0.1) and only its own page: another
//! site open in the same browser can neither read the scene nor change it.
//! `web/local/host.ts` answers the same requests while working on the editor.

use std::convert::Infallible;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use http_body_util::channel::Channel;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::broadcast;

use crate::assets;

include!(concat!(env!("OUT_DIR"), "/editor.rs"));

/// The largest picture that can be brought in, and the largest scene saved.
const PICTURE_LIMIT: usize = 20 * 1024 * 1024;
const SCENE_LIMIT: usize = 8 * 1024 * 1024;

const PAGE_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'";
/// An SVG opened on its own runs nothing.
const FILE_POLICY: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'";

type Body = http_body_util::combinators::UnsyncBoxBody<Bytes, Infallible>;
type Reply = Response<Body>;

/// Whether the editor's page is part of this program.
pub fn built_in() -> bool {
    !FILES.is_empty()
}

pub struct Host {
    scene: PathBuf,
    editable: bool,
    /// This program, which makes the videos.
    sifr: PathBuf,
    port: u16,
    events: broadcast::Sender<Bytes>,
    /// A save compares and replaces the file with nothing in between.
    saving: Mutex<()>,
    export: Mutex<Export>,
}

/// The video being made, and how the last one ended, for a page that
/// connects again.
#[derive(Default)]
struct Export {
    going: Option<Going>,
    ended: Value,
}

#[derive(Default)]
struct Going {
    child: Option<Child>,
    stopped: bool,
}

/// No holder of these locks can panic while the data is half changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Serve the editor until Ctrl+C. `ready` is told its address.
pub fn serve(
    scene: &Path,
    editable: bool,
    port: Option<u16>,
    ready: impl FnOnce(&str),
) -> std::io::Result<()> {
    let sifr = std::env::current_exe()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        // The usual port keeps what the browser remembers for this address
        // (the size of a pane, say); a second editor takes a free one.
        let listener = match port {
            Some(port) => TcpListener::bind(("127.0.0.1", port)).await?,
            None => match TcpListener::bind(("127.0.0.1", 5199)).await {
                Ok(listener) => listener,
                Err(_) => TcpListener::bind(("127.0.0.1", 0)).await?,
            },
        };
        let host = Arc::new(Host {
            scene: scene.to_owned(),
            editable,
            sifr,
            port: listener.local_addr()?.port(),
            events: broadcast::channel(1024).0,
            saving: Mutex::new(()),
            export: Mutex::new(Export::default()),
        });
        tokio::spawn(watch(Arc::clone(&host)));
        ready(&format!("http://127.0.0.1:{}/", host.port));
        let stop = stop_signal();
        tokio::pin!(stop);
        loop {
            let stream = tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => stream,
                    // One connection that failed is not the server's end.
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                },
                () = &mut stop => break,
            };
            let host = Arc::clone(&host);
            tokio::spawn(async move {
                let service = service_fn(move |request| {
                    let host = Arc::clone(&host);
                    async move { Ok::<_, Infallible>(host.answer(request).await) }
                });
                // A browser that hangs up is no problem of ours.
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
        host.stop_export();
        Ok(())
    });
    // Do not wait for pages that are still open.
    runtime.shutdown_background();
    result
}

async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut end) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = end.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Tell the page when the scene changes on disk, by a text editor or an
/// agent. Asking for the file by name also sees one that is replaced.
async fn watch(host: Arc<Host>) {
    let stamp = |path: &Path| {
        fs::metadata(path)
            .ok()
            .map(|m| (m.modified().ok(), m.len()))
    };
    let mut last = stamp(&host.scene);
    let mut tick = tokio::time::interval(Duration::from_millis(180));
    loop {
        tick.tick().await;
        let now = stamp(&host.scene);
        if now != last {
            last = now;
            let scene = host
                .scene_message()
                .unwrap_or_else(|e| json!({ "path": host.scene_name(), "error": e.to_string() }));
            host.tell("scene", &scene);
        }
    }
}

fn event(name: &str, value: &Value) -> Bytes {
    Bytes::from(format!("event: {name}\ndata: {value}\n\n"))
}

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into()).boxed_unsync()
}

fn status(code: StatusCode) -> Reply {
    let mut reply = Response::new(full(""));
    *reply.status_mut() = code;
    reply
}

fn send_json(code: StatusCode, value: &Value) -> Reply {
    let mut reply = Response::new(full(value.to_string()));
    *reply.status_mut() = code;
    set(&mut reply, header::CONTENT_TYPE, "application/json");
    reply
}

fn set(reply: &mut Reply, name: header::HeaderName, value: &'static str) {
    reply
        .headers_mut()
        .insert(name, HeaderValue::from_static(value));
}

/// An error with nothing more to say than what is wrong.
fn error(code: StatusCode, message: impl Into<String>) -> Reply {
    send_json(code, &json!({ "error": message.into() }))
}

/// One value of the address's query, decoded.
fn query(request: &Request<Incoming>, name: &str) -> String {
    form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

/// The whole body, or none when it is over the limit.
async fn read(request: Request<Incoming>, limit: usize) -> Result<Option<Bytes>, String> {
    match Limited::new(request.into_body(), limit).collect().await {
        Ok(body) => Ok(Some(body.to_bytes())),
        Err(e) if e.is::<LengthLimitError>() => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

impl Host {
    async fn answer(self: Arc<Self>, request: Request<Incoming>) -> Reply {
        let mut reply = if self.own_page(&request) {
            self.route(request).await
        } else {
            status(StatusCode::FORBIDDEN)
        };
        set(&mut reply, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        set(&mut reply, header::CACHE_CONTROL, "no-store");
        reply.headers_mut().insert(
            "cross-origin-resource-policy",
            HeaderValue::from_static("same-origin"),
        );
        if !reply
            .headers()
            .contains_key(header::CONTENT_SECURITY_POLICY)
        {
            set(&mut reply, header::CONTENT_SECURITY_POLICY, PAGE_POLICY);
        }
        reply
    }

    /// Only the page this server gave out may ask. The host name keeps out a
    /// site that points its own name at this computer.
    fn own_page<B>(&self, request: &Request<B>) -> bool {
        let host = format!("127.0.0.1:{}", self.port);
        let is = |name: &str, allowed: &[&str]| {
            request
                .headers()
                .get(name)
                .map(|value| allowed.iter().any(|a| value.as_bytes() == a.as_bytes()))
        };
        is("host", &[&host]) == Some(true)
            && is("origin", &[&format!("http://{host}")]) != Some(false)
            && is("sec-fetch-site", &["same-origin", "none"]) != Some(false)
    }

    async fn route(self: Arc<Self>, request: Request<Incoming>) -> Reply {
        let path = request.uri().path().to_owned();
        match (request.method(), path.as_str()) {
            (&Method::GET, "/__sifr/scene") => match self.scene_message() {
                Ok(scene) => send_json(StatusCode::OK, &scene),
                Err(e) => send_json(
                    StatusCode::NOT_FOUND,
                    &json!({ "path": self.scene_name(), "error": e.to_string() }),
                ),
            },
            (&Method::PUT, "/__sifr/scene") => self.save(request).await,
            (&Method::GET, "/__sifr/asset") => self.file(&query(&request, "src")),
            (&Method::POST, "/__sifr/asset") => {
                let name = query(&request, "name");
                match read(request, PICTURE_LIMIT).await {
                    Ok(body) => self.keep_picture(&name, body.as_deref()),
                    Err(e) => refuse(StatusCode::BAD_REQUEST, "io", e, None),
                }
            }
            (&Method::POST, "/__sifr/export") => match read(request, 4096).await {
                Ok(Some(body)) => self.start_export(&body),
                Ok(None) => error(StatusCode::PAYLOAD_TOO_LARGE, "too long"),
                Err(e) => error(StatusCode::BAD_REQUEST, e),
            },
            (&Method::DELETE, "/__sifr/export") => {
                if self.stop_export() {
                    send_json(StatusCode::OK, &json!({ "ok": true }))
                } else {
                    error(StatusCode::CONFLICT, "no export is running")
                }
            }
            (&Method::GET, "/__sifr/events") => self.listen(),
            (&Method::GET, path) => page(path),
            _ => status(StatusCode::METHOD_NOT_ALLOWED),
        }
    }

    fn scene_name(&self) -> String {
        let name = self.scene.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    fn scene_text(&self) -> std::io::Result<String> {
        // A link would be replaced by a file at the first save.
        if !fs::symlink_metadata(&self.scene)?.is_file() {
            return Err(std::io::Error::other("expected a regular scene file"));
        }
        fs::read_to_string(&self.scene)
    }

    fn scene_message(&self) -> std::io::Result<Value> {
        Ok(
            json!({ "path": self.scene_name(), "editable": self.editable, "text": self.scene_text()? }),
        )
    }

    /// A save says which text it changed, and is refused when the file holds
    /// another by now.
    async fn save(&self, request: Request<Incoming>) -> Reply {
        #[derive(Deserialize)]
        struct Save {
            base: String,
            text: String,
        }
        if !self.editable {
            return error(
                StatusCode::FORBIDDEN,
                "view-only: start the editor with sifr studio <scene.json> to edit a file",
            );
        }
        let save: Save = match read(request, SCENE_LIMIT).await {
            Ok(Some(body)) => match serde_json::from_slice(&body) {
                Ok(save) => save,
                Err(e) => return error(StatusCode::BAD_REQUEST, format!("expected a save: {e}")),
            },
            Ok(None) => return error(StatusCode::PAYLOAD_TOO_LARGE, "the scene is over 8 MB"),
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        };
        let _saving = lock(&self.saving);
        match self.scene_text() {
            Ok(now) if now != save.base => send_json(
                StatusCode::CONFLICT,
                &json!({ "error": "the file changed on disk", "text": now }),
            ),
            Ok(_) => match crate::write_atomic(&self.scene, save.text.as_bytes()) {
                Ok(()) => send_json(StatusCode::OK, &json!({ "ok": true })),
                Err(_) => error(StatusCode::BAD_REQUEST, "the scene file cannot be written"),
            },
            Err(e) => error(StatusCode::BAD_REQUEST, e.to_string()),
        }
    }

    fn folder(&self) -> &Path {
        self.scene.parent().unwrap_or(Path::new("."))
    }

    /// A file the scene draws or plays, inside the scene's folder.
    fn file(&self, src: &str) -> Reply {
        let plain = |code: StatusCode, message: String| {
            let mut reply = Response::new(full(message));
            *reply.status_mut() = code;
            set(
                &mut reply,
                header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            );
            reply
        };
        let ext = src.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let kind = match ext.as_str() {
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "ttc" => "font/collection",
            "wav" => "audio/wav",
            "mp3" => "audio/mpeg",
            _ => {
                return plain(
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    format!(
                        "`{src}`: only .svg, .png and .jpg files can be drawn, .ttf, .otf and .ttc fonts used, and .wav and .mp3 played"
                    ),
                );
            }
        };
        let path = match assets::locate(self.folder(), src) {
            Ok(path) => path,
            Err(why) if why.starts_with("not found") => return plain(StatusCode::NOT_FOUND, why),
            Err(why) => return plain(StatusCode::FORBIDDEN, why),
        };
        match fs::read(&path) {
            Ok(bytes) => {
                let mut reply = Response::new(full(bytes));
                set(&mut reply, header::CONTENT_TYPE, kind);
                set(&mut reply, header::CONTENT_SECURITY_POLICY, FILE_POLICY);
                reply
            }
            Err(e) => plain(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }

    /// A picture brought in from the editor: written into `files/` beside the
    /// scene under a clean form of its name, never over another file (one
    /// with the same bytes is used again).
    fn keep_picture(&self, name: &str, body: Option<&[u8]>) -> Reply {
        const CHOOSE: Option<&str> = Some("choose a PNG, JPEG or SVG file");
        if !self.editable {
            return refuse(
                StatusCode::FORBIDDEN,
                "view-only",
                "this editor is view-only".into(),
                Some("start it with sifr studio <scene.json> to edit a file"),
            );
        }
        let Some(body) = body else {
            let message = format!("the file is over {} MB", PICTURE_LIMIT / 1024 / 1024);
            return refuse(StatusCode::PAYLOAD_TOO_LARGE, "too-large", message, None);
        };
        let base = name.rsplit(['/', '\\']).next().unwrap_or("");
        let (stem, ext) = match base.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem, ext.to_ascii_lowercase()),
            _ => (base, String::new()),
        };
        let kind = match ext.as_str() {
            "png" => "a PNG",
            "jpg" | "jpeg" => "a JPEG",
            "svg" => "an SVG",
            _ => {
                let message = format!("`{base}`: only pictures can be brought in");
                return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "asset", message, CHOOSE);
            }
        };
        if !is_picture(&ext, body) {
            let message = format!("`{base}` is not {kind} file");
            return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "asset", message, CHOOSE);
        }
        match write_new(self.folder(), &clean(stem), &ext, body) {
            Ok(src) => send_json(StatusCode::OK, &json!({ "ok": true, "src": src })),
            Err(e) => refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "io",
                format!("cannot write the picture: {e}"),
                None,
            ),
        }
    }

    fn tell(&self, name: &str, value: &Value) {
        // Nobody listening is fine.
        let _ = self.events.send(event(name, value));
    }

    /// The stream of events a page keeps open.
    fn listen(&self) -> Reply {
        let (mut sender, body) = Channel::<Bytes, Infallible>::new(16);
        let (hello, mut events) = {
            let export = lock(&self.export);
            let going = if export.going.is_some() {
                "rendering"
            } else {
                ""
            };
            let hello = json!({ "version": "", "export": going, "exported": export.ended });
            (event("hello", &hello), self.events.subscribe())
        };
        tokio::spawn(async move {
            let mut next = Ok(hello);
            // A page too slow to follow is let go: it connects again and
            // reads everything afresh.
            while let Ok(bytes) = next {
                if sender.send_data(bytes).await.is_err() {
                    break;
                }
                next = events.recv().await;
            }
        });
        let mut reply = Response::new(body.boxed_unsync());
        set(&mut reply, header::CONTENT_TYPE, "text/event-stream");
        reply
    }

    fn start_export(self: &Arc<Self>, body: &[u8]) -> Reply {
        #[derive(Deserialize)]
        struct Wanted {
            #[serde(default = "mp4")]
            format: String,
            #[serde(default = "full_hd")]
            size: String,
        }
        fn mp4() -> String {
            "mp4".into()
        }
        fn full_hd() -> String {
            "1920x1080".into()
        }
        let body = if body.is_empty() { b"{}" } else { body };
        let wanted: Wanted = match serde_json::from_slice(body) {
            Ok(wanted) => wanted,
            Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
        };
        if !["mp4", "webm", "mov", "gif"].contains(&wanted.format.as_str()) {
            let message = format!("unknown format {}", wanted.format);
            return error(StatusCode::BAD_REQUEST, message);
        }
        let size = wanted
            .size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
        if !size.is_some_and(|(w, h)| (10..=7680).contains(&w) && (10..=4320).contains(&h)) {
            return error(StatusCode::BAD_REQUEST, format!("bad size {}", wanted.size));
        }
        {
            let mut export = lock(&self.export);
            if export.going.is_some() {
                return error(StatusCode::CONFLICT, "an export is already running");
            }
            export.going = Some(Going::default());
            export.ended = Value::Null;
        }
        let out = self.scene.with_extension(&wanted.format);
        let name = out.file_name().unwrap_or_default().to_string_lossy();
        let reply = send_json(
            StatusCode::ACCEPTED,
            &json!({ "started": true, "out": name }),
        );
        let host = Arc::clone(self);
        std::thread::spawn(move || {
            let message = host.export(&out, &wanted.size);
            let mut export = lock(&host.export);
            export.going = None;
            export.ended.clone_from(&message);
            // Told under the lock: a page connecting now hears it once.
            host.tell("export", &message);
        });
        reply
    }

    /// Make the video with this same program, as `sifr export` would, and say
    /// how it ended.
    fn export(&self, out: &Path, size: &str) -> Value {
        let failed = |code: &str, message: String| json!({ "state": "failed", "problem": { "code": code, "message": message } });
        self.tell(
            "export",
            &json!({ "state": "rendering", "done": 0, "total": 0 }),
        );
        let mut command = Command::new(&self.sifr);
        command
            .args(["--json", "export"])
            .arg(&self.scene)
            .arg("-o")
            .arg(out)
            .args(["-s", size, "--progress", "json"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => return failed("export", format!("cannot run sifr: {e}")),
        };
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        if let Some(going) = &mut lock(&self.export).going {
            if going.stopped {
                let _ = child.kill();
            }
            going.child = Some(child);
        }
        let report = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            text
        });
        let mut last = String::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            match serde_json::from_str::<Value>(&line) {
                Ok(told) if told["progress"].is_object() => {
                    let (done, total) = (&told["progress"]["done"], &told["progress"]["total"]);
                    let now = json!({ "state": "rendering", "done": done, "total": total });
                    self.tell("export", &now);
                }
                _ if !line.trim().is_empty() => last = line,
                _ => {}
            }
        }
        let report = report.join().unwrap_or_default();
        let (child, stopped) = match &mut lock(&self.export).going {
            Some(going) => (going.child.take(), going.stopped),
            None => (None, false),
        };
        let ended = child.map(|mut child| child.wait());
        if stopped {
            // `sifr` was killed, so the part it wrote is ours to remove.
            // ffmpeg ends by itself and may hold the file a moment.
            let part = out.with_file_name(format!(
                "{}.tmp~",
                out.file_name().unwrap_or_default().to_string_lossy()
            ));
            for _ in 0..20 {
                if fs::remove_file(&part).is_ok() || !part.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            return failed("cancelled", "The export was stopped.".into());
        }
        match serde_json::from_str::<Value>(&report) {
            Ok(report) if report["ok"] == true => {
                json!({ "state": "done", "report": report["export"] })
            }
            Ok(report) if report["problem"].is_object() => {
                json!({ "state": "failed", "problem": report["problem"] })
            }
            _ if !last.is_empty() => failed("export", last),
            _ => failed("export", format!("sifr ended early ({ended:?})")),
        }
    }

    /// Stop the video being made. False when there is none.
    fn stop_export(&self) -> bool {
        match &mut lock(&self.export).going {
            Some(going) if !going.stopped => {
                going.stopped = true;
                if let Some(child) = &mut going.child {
                    let _ = child.kill();
                }
                true
            }
            _ => false,
        }
    }
}

/// A Problem, with its message also as `error`, as the page reads it.
fn refuse(code: StatusCode, name: &str, message: String, hint: Option<&str>) -> Reply {
    let mut problem = json!({ "code": name, "message": message });
    if let Some(hint) = hint {
        problem["hint"] = hint.into();
    }
    send_json(
        code,
        &json!({ "ok": false, "problem": problem, "error": message }),
    )
}

/// A file of the editor's page: those built into this program, nothing else.
fn page(path: &str) -> Reply {
    let path = if path == "/" { "/index.html" } else { path };
    let Some((_, bytes)) = FILES.iter().find(|(name, _)| *name == path) else {
        return status(StatusCode::NOT_FOUND);
    };
    let kind = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    };
    let mut reply = Response::new(full(*bytes));
    set(&mut reply, header::CONTENT_TYPE, kind);
    reply
}

/// Whether the bytes are the kind of picture the name says.
fn is_picture(ext: &str, body: &[u8]) -> bool {
    match ext {
        "png" => body.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => body.starts_with(&[0xff, 0xd8, 0xff]),
        "svg" => std::str::from_utf8(body).is_ok_and(|text| {
            let text = text.trim_start_matches('\u{feff}').trim_start();
            text.starts_with('<') && text.contains("<svg")
        }),
        _ => false,
    }
}

/// A file name without surprises: letters, digits, `-` and `_`.
fn clean(stem: &str) -> String {
    let mut name = String::new();
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            name.push(c);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(60);
    let name = name.trim_matches(['-', '_']);
    if name.is_empty() { "picture" } else { name }.to_owned()
}

/// Write `files/<stem>.<ext>`, or `-2`, `-3`, ... when another file has that
/// name. Gives its `src`.
fn write_new(folder: &Path, stem: &str, ext: &str, body: &[u8]) -> std::io::Result<String> {
    let folder = fs::canonicalize(folder)?;
    let files = folder.join("files");
    fs::create_dir_all(&files)?;
    if fs::canonicalize(&files)? != files {
        return Err(std::io::Error::other(
            "`files` leads outside the scene's folder",
        ));
    }
    for n in 1..1000 {
        let name = match n {
            1 => format!("{stem}.{ext}"),
            n => format!("{stem}-{n}.{ext}"),
        };
        let path = files.join(&name);
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(body)?;
                return Ok(format!("files/{name}"));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let same = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
                    && fs::read(&path).is_ok_and(|there| there == body);
                if same {
                    return Ok(format!("files/{name}"));
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other(format!(
        "too many files named `{stem}`"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Host {
        Host {
            scene: PathBuf::from("scene.json"),
            editable: true,
            sifr: PathBuf::from("sifr"),
            port: 5199,
            events: broadcast::channel(4).0,
            saving: Mutex::new(()),
            export: Mutex::new(Export::default()),
        }
    }

    #[test]
    fn only_its_own_page_may_ask() {
        let host = host();
        let ask = |headers: &[(&str, &str)]| {
            let mut request = Request::builder();
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            host.own_page(&request.body(()).unwrap())
        };
        let me = ("host", "127.0.0.1:5199");
        assert!(ask(&[me]));
        assert!(ask(&[
            me,
            ("origin", "http://127.0.0.1:5199"),
            ("sec-fetch-site", "same-origin")
        ]));
        for other in [
            &[][..],
            &[("host", "evil.example:5199")],
            &[("host", "localhost:5199")],
            &[me, ("origin", "https://evil.example")],
            &[me, ("origin", "null")],
            &[me, ("origin", "http://127.0.0.1:8080")],
            &[me, ("sec-fetch-site", "cross-site")],
            &[me, ("sec-fetch-site", "same-site")],
        ] {
            assert!(!ask(other), "{other:?}");
        }
    }

    #[test]
    fn pictures_get_clean_names_and_never_replace_a_file() {
        assert_eq!(clean("My photo! (2)"), "My-photo-2");
        assert_eq!(clean("--.."), "picture");
        assert_eq!(clean("größe"), "gr-e");
        assert!(is_picture("svg", b"\xef\xbb\xbf <?xml?><svg/>"));
        assert!(!is_picture("png", b"<svg/>") && !is_picture("svg", b"plain"));

        let dir = std::env::temp_dir().join(format!("sifr-pictures-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let write = |body: &[u8]| write_new(&dir, "a", "svg", body).unwrap();
        assert_eq!(write(b"one"), "files/a.svg");
        assert_eq!(write(b"two"), "files/a-2.svg");
        assert_eq!(write(b"one"), "files/a.svg");
        assert_eq!(fs::read(dir.join("files/a.svg")).unwrap(), b"one");
        fs::remove_dir_all(dir).unwrap();
    }
}
