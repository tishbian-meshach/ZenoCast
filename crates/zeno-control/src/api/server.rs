//! Dependency-free HTTP + WebSocket remote control server (default `127.0.0.1:4466`).
//!
//! The server never mutates studio state directly. Requests that change something are
//! validated and queued as [`ControlCommand`]s, which the studio drains once per frame and
//! executes through the same code paths as the UI. The studio publishes its real state
//! (active scene, scene list, streaming/recording) back into [`ControlState`] so status
//! endpoints and WebSocket events always reflect what is actually on air.
//!
//! Security: the server listens on loopback only and is meant for local tools (Stream Deck,
//! Companion, scripts), not web pages. It rejects requests that carry browser markers
//! (`Origin`, `Sec-Fetch-Site`), sends no CORS headers, accepts only a loopback `Host`
//! (DNS rebinding), requires a JSON content type on POST (no form/no-cors posts), compares
//! the bearer token in constant time, and caps connections.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use serde_json::json;
use tracing::{debug, info, warn};
use zeno_data::{DataStore, DataValue};

use crate::api::websocket::{compute_accept_key, encode_text_frame};

/// Maximum accepted request size (headers + body).
const MAX_REQUEST_BYTES: usize = 64 * 1024;
/// Concurrent HTTP connections being served.
const MAX_CONNECTIONS: usize = 32;
/// Connected WebSocket clients.
const MAX_WS_CLIENTS: usize = 16;

/// A studio action requested through the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlCommand {
    /// Switch the program to the named scene (uses the active transition).
    SwitchScene(String),
    /// Cut preview to program.
    Cut,
    /// Run the active transition from preview to program.
    Auto,
    StartStream,
    StopStream,
    StartRecord,
    StopRecord,
    /// Overlay lifecycle trigger (`play_in`, `play_out`, `toggle`…).
    OverlayTrigger {
        overlay_id: String,
        action: String,
    },
}

/// Shared state between the server threads and the studio.
#[derive(Clone)]
pub struct ControlState {
    /// Live data store (scoreboards, rosters…), shared with the studio and its overlays.
    pub store: Arc<DataStore>,
    /// Name of the scene on program (published by the studio).
    pub current_scene: Arc<RwLock<String>>,
    /// Scene names in project order (published by the studio).
    pub available_scenes: Arc<RwLock<Vec<String>>>,
    /// Streaming state (published by the studio).
    pub is_streaming: Arc<AtomicBool>,
    /// Recording state (published by the studio).
    pub is_recording: Arc<AtomicBool>,
    /// Optional bearer token required on every request.
    pub auth_token: Option<String>,
    /// Commands waiting for the studio to execute them.
    pub commands: Arc<Mutex<Vec<ControlCommand>>>,
    /// Connected WebSocket clients.
    pub ws_clients: Arc<RwLock<Vec<TcpStream>>>,
}

impl ControlState {
    /// Creates a control state backed by the given data store.
    pub fn new(store: Arc<DataStore>) -> Self {
        Self {
            store,
            current_scene: Arc::new(RwLock::new(String::new())),
            available_scenes: Arc::new(RwLock::new(Vec::new())),
            is_streaming: Arc::new(AtomicBool::new(false)),
            is_recording: Arc::new(AtomicBool::new(false)),
            auth_token: None,
            commands: Arc::new(Mutex::new(Vec::new())),
            ws_clients: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Requires `Authorization: Bearer <token>` on every request.
    /// An empty token disables authentication (tests only; the studio always sets one).
    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        self.auth_token = (!token.trim().is_empty()).then_some(token);
        self
    }

    /// Queues a command for the studio.
    pub fn push_command(&self, cmd: ControlCommand) {
        self.commands.lock().push(cmd);
    }

    /// Takes all queued commands (called by the studio once per frame).
    pub fn drain_commands(&self) -> Vec<ControlCommand> {
        std::mem::take(&mut *self.commands.lock())
    }

    /// Publishes the studio's real state, emitting WebSocket events for anything that changed.
    pub fn publish(&self, scene: &str, scenes: Vec<String>, streaming: bool, recording: bool) {
        if *self.current_scene.read() != scene {
            *self.current_scene.write() = scene.to_string();
            self.broadcast_ws("scene_change", json!({ "scene": scene }));
        }
        if *self.available_scenes.read() != scenes {
            *self.available_scenes.write() = scenes.clone();
            self.broadcast_ws("scenes_changed", json!({ "scenes": scenes }));
        }
        if self.is_streaming.swap(streaming, Ordering::Relaxed) != streaming {
            self.broadcast_ws("stream_status", json!({ "streaming": streaming }));
        }
        if self.is_recording.swap(recording, Ordering::Relaxed) != recording {
            self.broadcast_ws("record_status", json!({ "recording": recording }));
        }
    }

    /// Broadcasts a JSON event to all connected WebSocket clients, dropping dead ones.
    pub fn broadcast_ws(&self, event_name: &str, data: serde_json::Value) {
        let msg = json!({ "event": event_name, "data": data }).to_string();
        let frame = encode_text_frame(&msg);
        // Write outside the lock so a slow client cannot stall the studio thread.
        let mut clients = std::mem::take(&mut *self.ws_clients.write());
        clients.retain_mut(|stream| stream.write_all(&frame).is_ok());
        let mut shared = self.ws_clients.write();
        clients.append(&mut shared);
        *shared = clients;
    }
}

/// Standalone HTTP and WebSocket control server.
pub struct ControlServer {
    local_addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    state: ControlState,
    thread_handle: Option<JoinHandle<()>>,
}

impl ControlServer {
    /// Binds and starts the server (e.g. `127.0.0.1:4466`, or `127.0.0.1:0` for any port).
    pub fn bind(addr: &str, state: ControlState) -> Result<Self, std::io::Error> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;
        let shutdown = Arc::new(AtomicBool::new(false));

        let shutdown_clone = shutdown.clone();
        let state_clone = state.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let port = local_addr.port();
        let thread_handle =
            thread::Builder::new()
                .name("zc-control-api".into())
                .spawn(move || {
                    info!("Control server listening on {}", local_addr);
                    while !shutdown_clone.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((stream, client_addr)) => {
                                debug!("Control connection from {}", client_addr);
                                if !client_addr.ip().is_loopback()
                                    || active.load(Ordering::Relaxed) >= MAX_CONNECTIONS
                                {
                                    continue; // dropped
                                }
                                let _ = stream.set_nonblocking(false);
                                let s_state = state_clone.clone();
                                let counter = active.clone();
                                counter.fetch_add(1, Ordering::Relaxed);
                                let spawned = thread::Builder::new()
                                    .name("zc-control-conn".into())
                                    .spawn(move || {
                                        handle_connection(stream, s_state, port);
                                        counter.fetch_sub(1, Ordering::Relaxed);
                                    });
                                if spawned.is_err() {
                                    active.fetch_sub(1, Ordering::Relaxed);
                                }
                            }
                            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(10));
                            }
                            Err(e) => {
                                warn!("Control accept error: {}", e);
                                thread::sleep(Duration::from_millis(50));
                            }
                        }
                    }
                    info!("Control server stopped");
                })?;

        Ok(Self {
            local_addr,
            shutdown,
            state,
            thread_handle: Some(thread_handle),
        })
    }

    /// Returns the bound socket address.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the shared control state.
    pub fn state(&self) -> &ControlState {
        &self.state
    }

    /// Stops the server and joins the listener thread.
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
        for client in self.state.ws_clients.write().drain(..) {
            let _ = client.shutdown(std::net::Shutdown::Both);
        }
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A parsed HTTP request.
struct Request {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn query_param(&self, name: &str) -> Option<String> {
        self.query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == name).then(|| percent_decode(v))
        })
    }

    fn json(&self) -> Option<serde_json::Value> {
        if self.body.trim().is_empty() {
            Some(json!({}))
        } else {
            serde_json::from_str(&self.body).ok()
        }
    }
}

/// Reads one request, waiting for the full body announced by `Content-Length`.
fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > MAX_REQUEST_BYTES {
            return None;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.lines();
    let mut parts = lines.next()?.split_whitespace();
    let method = parts.next()?.to_string();
    let uri = parts.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();

    let content_length = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_REQUEST_BYTES);
    while buf.len() < header_end + content_length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body_end = (header_end + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[header_end..body_end]).into_owned();

    let (path, query) = match uri.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (uri.clone(), String::new()),
    };
    Some(Request {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Why a request is refused before routing, if it is.
fn reject_reason(req: &Request, state: &ControlState, port: u16) -> Option<(u16, &'static str)> {
    // Web pages: browsers always mark their requests; local tools do not.
    if req.header("origin").is_some()
        || req
            .header("sec-fetch-site")
            .is_some_and(|v| !v.eq_ignore_ascii_case("none"))
    {
        return Some((403, "Browser requests are not allowed"));
    }
    // DNS rebinding: the Host must be the loopback address we listen on.
    let host_ok = req.header("host").is_some_and(|h| {
        let h = h.to_ascii_lowercase();
        [
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
        ]
        .contains(&h)
    });
    if !host_ok {
        return Some((403, "Invalid Host"));
    }
    if req.method == "POST"
        && !req
            .header("content-type")
            .is_some_and(|c| c.to_ascii_lowercase().starts_with("application/json"))
    {
        return Some((415, "Content-Type must be application/json"));
    }
    if let Some(expected) = &state.auth_token {
        let bearer = req
            .header("authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .unwrap_or("");
        if !constant_time_eq(bearer.as_bytes(), expected.as_bytes()) {
            return Some((401, "Unauthorized"));
        }
    }
    None
}

/// Compares secrets without leaking the position of the first difference.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Handles a single HTTP request or WebSocket upgrade.
fn handle_connection(mut stream: TcpStream, state: ControlState, port: u16) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(req) = read_request(&mut stream) else {
        return;
    };

    if let Some((code, msg)) = reject_reason(&req, &state, port) {
        send_json_response(&mut stream, code, &json!({ "error": msg }));
        return;
    }

    if let Some(key) = req.header("sec-websocket-key") {
        if state.ws_clients.read().len() >= MAX_WS_CLIENTS {
            send_json_response(&mut stream, 503, &json!({ "error": "Too many clients" }));
            return;
        }
        let handshake = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            compute_accept_key(key)
        );
        if stream.write_all(handshake.as_bytes()).is_ok() {
            let _ = stream.set_read_timeout(None);
            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
            state.ws_clients.write().push(stream);
        }
        return;
    }

    // `/api/v1/...` is canonical; the unprefixed form is accepted for older clients.
    let route = req
        .path
        .strip_prefix("/api/v1")
        .unwrap_or(&req.path)
        .trim_end_matches('/')
        .to_string();

    let (status, body) = route_request(&req, &route, &state);
    send_json_response(&mut stream, status, &body);
}

fn route_request(req: &Request, route: &str, state: &ControlState) -> (u16, serde_json::Value) {
    let bad = |msg: &str| (400, json!({ "error": msg }));
    match (req.method.as_str(), route) {
        ("GET", "/status") => (
            200,
            json!({
                "status": "ok",
                "version": env!("CARGO_PKG_VERSION"),
                "current_scene": *state.current_scene.read(),
                "is_streaming": state.is_streaming.load(Ordering::Relaxed),
                "is_recording": state.is_recording.load(Ordering::Relaxed),
                "store_keys": state.store.len(),
            }),
        ),

        ("GET", "/scenes") => (
            200,
            json!({
                "scenes": *state.available_scenes.read(),
                "active_scene": *state.current_scene.read(),
            }),
        ),

        ("POST", "/scene/switch") => {
            let Some(name) = req.json().and_then(|v| {
                v.get("scene_name")
                    .and_then(|s| s.as_str())
                    .map(String::from)
            }) else {
                return bad("Expected JSON body {\"scene_name\": \"…\"}");
            };
            let known = state.available_scenes.read().clone();
            if !known.is_empty() && !known.iter().any(|s| s == &name) {
                return (
                    404,
                    json!({ "error": "Unknown scene", "scene": name, "scenes": known }),
                );
            }
            state.push_command(ControlCommand::SwitchScene(name.clone()));
            (200, json!({ "status": "queued", "scene": name }))
        }

        ("POST", "/transition") => {
            let kind = req
                .json()
                .and_then(|v| v.get("type").and_then(|s| s.as_str()).map(String::from))
                .unwrap_or_else(|| "auto".into());
            let cmd = match kind.as_str() {
                "cut" => ControlCommand::Cut,
                "auto" => ControlCommand::Auto,
                _ => return bad("type must be \"cut\" or \"auto\""),
            };
            state.push_command(cmd);
            (200, json!({ "status": "queued", "type": kind }))
        }

        ("POST", "/stream/start") => queue(state, ControlCommand::StartStream),
        ("POST", "/stream/stop") => queue(state, ControlCommand::StopStream),
        ("POST", "/record/start") => queue(state, ControlCommand::StartRecord),
        ("POST", "/record/stop") => queue(state, ControlCommand::StopRecord),

        ("POST", "/data/set") => {
            let parsed = req.json();
            let path = parsed
                .as_ref()
                .and_then(|v| v.get("path").and_then(|p| p.as_str()));
            let value = parsed.as_ref().and_then(|v| v.get("value"));
            match (path, value) {
                (Some(path), Some(value)) => {
                    state.store.set(path, DataValue::from_json(value));
                    state.broadcast_ws("data_change", json!({ "path": path, "value": value }));
                    (200, json!({ "status": "ok", "path": path, "value": value }))
                }
                _ => bad("Expected JSON body {\"path\": \"…\", \"value\": …}"),
            }
        }

        ("GET", "/data/get") => match req.query_param("path") {
            Some(p) => match state.store.get(&p) {
                Some(val) => (
                    200,
                    json!({ "status": "ok", "path": p, "value": val.to_json() }),
                ),
                None => (404, json!({ "error": "Key not found", "path": p })),
            },
            None => bad("Missing 'path' query parameter"),
        },

        ("POST", "/overlay/trigger") => {
            let parsed = req.json();
            let id = parsed
                .as_ref()
                .and_then(|v| v.get("overlay_id").and_then(|s| s.as_str()));
            let action = parsed
                .as_ref()
                .and_then(|v| v.get("action").and_then(|s| s.as_str()));
            match (id, action) {
                (Some(id), Some(action)) => {
                    state.push_command(ControlCommand::OverlayTrigger {
                        overlay_id: id.to_string(),
                        action: action.to_string(),
                    });
                    state.broadcast_ws(
                        "overlay_trigger",
                        json!({ "overlay_id": id, "action": action }),
                    );
                    (
                        200,
                        json!({ "status": "queued", "overlay_id": id, "action": action }),
                    )
                }
                _ => bad("Expected JSON body {\"overlay_id\": \"…\", \"action\": \"…\"}"),
            }
        }

        _ => (404, json!({ "error": "Not Found", "path": req.path })),
    }
}

fn queue(state: &ControlState, cmd: ControlCommand) -> (u16, serde_json::Value) {
    let label = format!("{cmd:?}");
    state.push_command(cmd);
    (200, json!({ "status": "queued", "command": label }))
}

/// Writes a JSON response (no CORS headers: web pages are not clients).
fn send_json_response(stream: &mut TcpStream, status_code: u16, body: &serde_json::Value) {
    let body_bytes = body.to_string().into_bytes();
    let status_line = match status_code {
        200 => "HTTP/1.1 200 OK",
        400 => "HTTP/1.1 400 Bad Request",
        401 => "HTTP/1.1 401 Unauthorized",
        403 => "HTTP/1.1 403 Forbidden",
        404 => "HTTP/1.1 404 Not Found",
        415 => "HTTP/1.1 415 Unsupported Media Type",
        503 => "HTTP/1.1 503 Service Unavailable",
        _ => "HTTP/1.1 500 Internal Server Error",
    };
    let head = format!(
        "{}\r\nContent-Type: application/json\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status_line,
        body_bytes.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body_bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_query_values() {
        assert_eq!(percent_decode("team%201+score"), "team 1 score");
        assert_eq!(percent_decode("a.b.c"), "a.b.c");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
