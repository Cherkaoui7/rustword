use crate::document::{Document, TextStyle};
use base64::Engine;
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as WebSocketMessage;

pub const DEFAULT_SHARING_PORT: u16 = 47831;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharingMode {
    Lan,
    Remote,
}

#[derive(Clone, Debug)]
pub struct SharingConfig {
    pub default_port: u16,
    pub relay_url: String,
}

impl Default for SharingConfig {
    fn default() -> Self {
        Self {
            default_port: DEFAULT_SHARING_PORT,
            relay_url: std::env::var("RUSTWORD_RELAY_URL").unwrap_or_default(),
        }
    }
}

pub fn generate_share_url(ip: &str, port: u16) -> String {
    if ip.contains(':') && !ip.starts_with('[') {
        format!("http://[{ip}]:{port}")
    } else {
        format!("http://{ip}:{port}")
    }
}

pub struct Session {
    outgoing: SyncSender<Document>,
    incoming: Receiver<Document>,
    connected: Arc<AtomicBool>,
    awaiting_initial: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    description: String,
    browser_token: Option<String>,
    remote_invite: Option<String>,
    mode: SharingMode,
    latest_document: Arc<Mutex<Option<Document>>>,
    port: u16,
}

impl Session {
    pub fn host(port: u16) -> Result<Self, String> {
        let mut token_bytes = [0u8; 24];
        SystemRandom::new()
            .fill(&mut token_bytes)
            .map_err(|_| "Could not generate a browser sharing link.".to_owned())?;
        let browser_token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(token_bytes);
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|error| format!("Could not open sharing port {port}: {error}"))?;
        let bound_port = listener.local_addr().map_err(|error| error.to_string())?.port();
        listener.set_nonblocking(true).map_err(|error| error.to_string())?;
        let (outgoing, outgoing_rx) = mpsc::sync_channel(1);
        let (incoming_tx, incoming) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(false));
        let awaiting_initial = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let latest_document = Arc::new(Mutex::new(None));
        let worker_connected = connected.clone();
        let worker_stop = stop.clone();
        let worker_token = browser_token.clone();
        let worker_latest_document = latest_document.clone();
        let worker = thread::Builder::new().name("rustword-share-host".into()).spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        worker_connected.store(true, Ordering::Relaxed);
                        bridge_host(stream, &outgoing_rx, &incoming_tx, &worker_stop, &worker_token, &worker_latest_document);
                        worker_connected.store(false, Ordering::Relaxed);
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(8)),
                    Err(_) => break,
                }
            }
        }).map_err(|error| error.to_string())?;
        Ok(Self { outgoing, incoming, connected, awaiting_initial, stop, worker: Some(worker), description: format!("Host · port {bound_port}"), browser_token: Some(browser_token), remote_invite: None, mode: SharingMode::Lan, latest_document, port: bound_port })
    }

    pub fn host_remote(relay_url: &str) -> Result<Self, String> {
        let mut room_bytes = [0u8; 18];
        let mut token_bytes = [0u8; 32];
        let random = SystemRandom::new();
        random.fill(&mut room_bytes).map_err(|_| "Could not create a relay room.".to_owned())?;
        random.fill(&mut token_bytes).map_err(|_| "Could not create a relay invitation.".to_owned())?;
        let room_id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(room_bytes);
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(token_bytes);
        let invite = relay_invitation(relay_url, &room_id, &token)?;
        Self::connect_remote(invite, false)
    }

    pub fn join(address: &str) -> Result<Self, String> {
        let address = address.trim();
        if address.starts_with("ws://") || address.starts_with("wss://") {
            return Self::connect_remote(address.to_owned(), true);
        }
        let address = normalize_join_address(address)?;
        let socket = address.to_socket_addrs().map_err(|error| format!("Invalid host address: {error}"))?
            .next().ok_or_else(|| "Enter a host address and port, for example 192.168.1.20:47831".to_owned())?;
        let stream = TcpStream::connect_timeout(&socket, Duration::from_secs(4)).map_err(|error| format!("Could not connect to {address}: {error}"))?;
        let (outgoing, outgoing_rx) = mpsc::sync_channel(1);
        let (incoming_tx, incoming) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(true));
        let awaiting_initial = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let latest_document = Arc::new(Mutex::new(None));
        let worker_connected = connected.clone();
        let worker_stop = stop.clone();
        let worker = thread::Builder::new().name("rustword-share-peer".into()).spawn(move || {
            bridge_native(stream, &outgoing_rx, &incoming_tx, &worker_stop, None, Vec::new());
            worker_connected.store(false, Ordering::Relaxed);
        }).map_err(|error| error.to_string())?;
        Ok(Self { outgoing, incoming, connected, awaiting_initial, stop, worker: Some(worker), description: format!("Peer · {address}"), browser_token: None, remote_invite: None, mode: SharingMode::Lan, latest_document, port: socket.port() })
    }

    fn connect_remote(invite: String, awaiting_initial: bool) -> Result<Self, String> {
        validate_relay_invite(&invite)?;
        let (outgoing, outgoing_rx) = mpsc::sync_channel(1);
        let (incoming_tx, incoming) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(false));
        let awaiting = Arc::new(AtomicBool::new(awaiting_initial));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_connected = connected.clone();
        let worker_stop = stop.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let worker_invite = invite.clone();
        let worker = thread::Builder::new().name("rustword-remote-relay".into()).spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => { let _ = ready_tx.send(Err(format!("Could not start relay runtime: {error}"))); return; }
            };
            let connected_socket = runtime.block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio_tungstenite::connect_async(&worker_invite),
                )
                .await
            });
            let (socket, _) = match connected_socket {
                Ok(Ok(result)) => result,
                Ok(Err(error)) => { let _ = ready_tx.send(Err(format!("Could not connect to relay: {error}"))); return; }
                Err(_) => { let _ = ready_tx.send(Err("Timed out while connecting to relay.".to_owned())); return; }
            };
            worker_connected.store(true, Ordering::Relaxed);
            let _ = ready_tx.send(Ok(()));
            runtime.block_on(async move {
                let (mut sender, mut receiver) = socket.split();
                while !worker_stop.load(Ordering::Relaxed) {
                    match outgoing_rx.try_recv() {
                        Ok(document) => {
                            let message = serde_json::json!({ "type": "document", "document": document });
                            if sender.send(WebSocketMessage::Text(message.to_string().into())).await.is_err() { break; }
                        }
                        Err(TryRecvError::Disconnected) => break,
                        Err(TryRecvError::Empty) => {}
                    }
                    tokio::select! {
                        incoming_message = receiver.next() => match incoming_message {
                            Some(Ok(WebSocketMessage::Text(text))) => {
                                if let Ok(value) = serde_json::from_str::<serde_json::Value>(text.as_str()) {
                                    if let Some(document) = value.get("document") {
                                        if let Ok(document) = serde_json::from_value::<Document>(document.clone()) {
                                            if incoming_tx.send(document).is_err() { break; }
                                        }
                                    }
                                }
                            }
                            Some(Ok(WebSocketMessage::Ping(payload))) => {
                                if sender.send(WebSocketMessage::Pong(payload)).await.is_err() { break; }
                            }
                            Some(Ok(WebSocketMessage::Close(_))) | None | Some(Err(_)) => break,
                            Some(Ok(WebSocketMessage::Binary(_))) | Some(Ok(WebSocketMessage::Pong(_))) | Some(Ok(WebSocketMessage::Frame(_))) => {}
                        },
                        _ = tokio::time::sleep(Duration::from_millis(25)) => {}
                    }
                }
                let _ = sender.send(WebSocketMessage::Close(None)).await;
            });
            worker_connected.store(false, Ordering::Relaxed);
        }).map_err(|error| error.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(12)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(error),
            Err(_) => return Err("Timed out while connecting to the relay.".to_owned()),
        }
        let port = url::Url::parse(&invite).ok().and_then(|url| url.port_or_known_default()).unwrap_or(DEFAULT_SHARING_PORT);
        Ok(Self {
            outgoing,
            incoming,
            connected,
            awaiting_initial: awaiting,
            stop,
            worker: Some(worker),
            description: "Remote relay session".to_owned(),
            browser_token: None,
            remote_invite: Some(invite),
            mode: SharingMode::Remote,
            latest_document: Arc::new(Mutex::new(None)),
            port,
        })
    }

    pub fn send(&self, document: Document) -> bool {
        if let Ok(mut latest) = self.latest_document.lock() {
            *latest = Some(document.clone());
        }
        match self.outgoing.try_send(document) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => false,
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn receive_latest(&self) -> Option<Document> {
        let mut latest = None;
        loop {
            match self.incoming.try_recv() {
                Ok(document) => {
                    self.awaiting_initial.store(false, Ordering::Relaxed);
                    latest = Some(document);
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return latest,
            }
        }
    }

    pub fn connected(&self) -> bool { self.connected.load(Ordering::Relaxed) }
    pub fn awaiting_initial(&self) -> bool { self.awaiting_initial.load(Ordering::Relaxed) }
    pub fn description(&self) -> &str { &self.description }
    pub fn browser_token(&self) -> Option<&str> { self.browser_token.as_deref() }
    pub fn remote_invite(&self) -> Option<&str> { self.remote_invite.as_deref() }
    pub fn mode(&self) -> SharingMode { self.mode }
    pub fn port(&self) -> u16 { self.port }
}

fn relay_invitation(relay_url: &str, room_id: &str, token: &str) -> Result<String, String> {
    let mut url = url::Url::parse(relay_url.trim())
        .map_err(|_| "Enter a valid relay URL, such as https://name.trycloudflare.com".to_owned())?;
    if url.host_str().is_none() {
        return Err("The relay URL must include a host name.".to_owned());
    }
    match url.scheme() {
        "https" => url
            .set_scheme("wss")
            .map_err(|_| "The relay URL must use HTTPS or WSS.".to_owned())?,
        "http" => url
            .set_scheme("ws")
            .map_err(|_| "The relay URL must use HTTP or WebSocket.".to_owned())?,
        "ws" | "wss" => {}
        _ => return Err("The relay URL must use HTTPS or WSS.".to_owned()),
    }
    if url.scheme() == "ws" && !is_loopback_host(url.host_str().unwrap_or_default()) {
        return Err("Remote relay connections require wss://; ws:// is allowed only for local testing.".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Credentials do not belong in the relay URL.".to_owned());
    }
    let prefix = url.path().trim_end_matches('/');
    url.set_path(&format!("{prefix}/ws/{room_id}"));
    url.set_query(None);
    url.query_pairs_mut().append_pair("token", token);
    url.set_fragment(None);
    Ok(url.to_string())
}

fn validate_relay_invite(invite: &str) -> Result<(), String> {
    let url = url::Url::parse(invite).map_err(|_| "Invalid relay invitation URL".to_owned())?;
    if !matches!(url.scheme(), "ws" | "wss") {
        return Err("Relay invitations must use ws:// or wss://".to_owned());
    }
    if url.scheme() == "ws" && !is_loopback_host(url.host_str().unwrap_or_default()) {
        return Err("Remote relay invitations must use wss://.".to_owned());
    }
    if !url.path().contains("/ws/") || !url.query_pairs().any(|(key, value)| key == "token" && !value.is_empty()) {
        return Err("The relay invitation is missing its room or access token.".to_owned());
    }
    Ok(())
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn normalize_join_address(address: &str) -> Result<String, String> {
    let input = address.trim();
    if input.is_empty() {
        return Err("Please enter a sharing address".to_owned());
    }
    let normalized = if input.contains("://") {
        let url = url::Url::parse(input).map_err(|_| "Invalid sharing URL".to_owned())?;
        let host = url.host_str().ok_or_else(|| "Missing host".to_owned())?;
        let port = url.port().unwrap_or(DEFAULT_SHARING_PORT);
        if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        }
    } else if input.starts_with('[') {
        let Some(end) = input.find(']') else {
            return Err("Invalid IPv6 host address".to_owned());
        };
        if input[end + 1..].is_empty() {
            format!("{input}:{DEFAULT_SHARING_PORT}")
        } else {
            input.to_owned()
        }
    } else if !input.contains(':') {
        format!("{input}:{DEFAULT_SHARING_PORT}")
    } else {
        input.to_owned()
    };
    normalized
        .to_socket_addrs()
        .map_err(|_| "Invalid host address or port".to_owned())?;
    Ok(normalized)
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn bridge_host(
    mut stream: TcpStream,
    outgoing: &Receiver<Document>,
    incoming: &mpsc::Sender<Document>,
    stop: &AtomicBool,
    token: &str,
    latest_document: &Arc<Mutex<Option<Document>>>,
) {
    if stream.set_nonblocking(true).is_err() { return; }
    let mut request = Vec::new();
    let mut first_document = None;
    let mut first_document_at = None;
    let mut read_buffer = [0u8; 8192];
    while !stop.load(Ordering::Relaxed) {
        match stream.read(&mut read_buffer) {
            Ok(0) => return,
            Ok(count) => {
                request.extend_from_slice(&read_buffer[..count]);
                if request.len() > 16 * 1024 { return; }
                if request.starts_with(b"GET ") {
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        handle_browser_http(stream, &request, outgoing, incoming, stop, token, latest_document);
                        return;
                    }
                } else if !request.is_empty() {
                    bridge_native(stream, outgoing, incoming, stop, first_document, request);
                    return;
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        if first_document.is_none() {
            if let Ok(document) = outgoing.try_recv() {
                first_document = Some(document);
                first_document_at = Some(Instant::now());
            }
        }
        if first_document.is_some()
            && first_document_at.is_some_and(|started| started.elapsed() > Duration::from_millis(300))
        {
            bridge_native(stream, outgoing, incoming, stop, first_document, request);
            return;
        }
        thread::sleep(Duration::from_millis(8));
    }
}

fn handle_browser_http(
    mut stream: TcpStream,
    request: &[u8],
    outgoing: &Receiver<Document>,
    incoming: &mpsc::Sender<Document>,
    stop: &AtomicBool,
    token: &str,
    latest_document: &Arc<Mutex<Option<Document>>>,
) {
    let request = String::from_utf8_lossy(request);
    let request_line = request.lines().next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let _method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let supplied_token = path
        .split_once("token=")
        .map(|(_, value)| value.split('&').next().unwrap_or_default())
        .unwrap_or_default();
    if supplied_token != token {
        let _ = stream.set_nonblocking(false);
        let body = "This RustWord sharing link is invalid or expired.";
        let response = format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(), body
        );
        let _ = stream.write_all(response.as_bytes());
        return;
    }
    if path.starts_with("/collab?") {
        let websocket_key = request.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("Sec-WebSocket-Key").then_some(value.trim())
        });
        let Some(websocket_key) = websocket_key else { return };
        let accept_input = format!("{websocket_key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = base64::engine::general_purpose::STANDARD
            .encode(digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, accept_input.as_bytes()));
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if stream.set_nonblocking(false).is_err() || stream.write_all(response.as_bytes()).is_err() { return; }
        let _ = stream.set_nonblocking(true);
        bridge_browser(stream, outgoing, incoming, stop, latest_document);
        return;
    }
    if path == "/" || path.starts_with("/?") || path.starts_with("/index.html?") {
        let _ = stream.set_nonblocking(false);
        let page = include_str!("../assets/rustword-browser.html");
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            page.len(), page
        );
        let _ = stream.write_all(response.as_bytes());
        return;
    }
    let _ = stream.set_nonblocking(false);
    let body = "Not found";
    let response = format!(
        "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(), body
    );
    let _ = stream.write_all(response.as_bytes());
}

#[derive(serde::Deserialize)]
struct BrowserEdit {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    document: Option<Document>,
}

fn browser_document_snapshot(document: &Document) -> Document {
    Document {
        paragraphs: document.paragraphs.clone(),
        theme: document.theme.clone(),
        page_layout: document.page_layout,
        read_only: document.read_only,
        ..Document::default()
    }
}

fn bridge_browser(
    mut stream: TcpStream,
    outgoing: &Receiver<Document>,
    incoming: &mpsc::Sender<Document>,
    stop: &AtomicBool,
    shared_latest: &Arc<Mutex<Option<Document>>>,
) {
    let mut received = Vec::new();
    let mut fragmented = Vec::new();
    let mut fragmented_opcode: Option<u8> = None;
    let mut pending = Vec::new();
    let mut write_at = 0usize;
    let _ = stream.set_nodelay(true);
    let mut latest_document = shared_latest.lock().ok().and_then(|latest| latest.clone());
    if let Some(document) = &latest_document {
        let message = serde_json::json!({ "type": "document", "document": browser_document_snapshot(document) });
        pending = websocket_frame(message.to_string().as_bytes());
    }
    let mut read_buffer = [0u8; 8192];
    while !stop.load(Ordering::Relaxed) {
        if pending.is_empty() {
            if let Ok(document) = outgoing.try_recv() {
                let message = serde_json::json!({ "type": "document", "document": browser_document_snapshot(&document) });
                pending = websocket_frame(message.to_string().as_bytes());
                latest_document = Some(document);
                if let (Ok(mut shared), Some(latest)) = (shared_latest.lock(), latest_document.as_ref()) {
                    *shared = Some(latest.clone());
                }
                write_at = 0;
            }
        }
        if write_at < pending.len() {
            match stream.write(&pending[write_at..]) {
                Ok(0) => return,
                Ok(count) => {
                    write_at += count;
                    if write_at == pending.len() { pending.clear(); write_at = 0; }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
        match stream.read(&mut read_buffer) {
            Ok(0) => return,
            Ok(count) => received.extend_from_slice(&read_buffer[..count]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        loop {
            let (fin, opcode, payload) = match take_websocket_frame(&mut received) {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(()) => return,
            };
            let (opcode, payload) = match opcode {
                0 => {
                    let Some(start_opcode) = fragmented_opcode else { continue; };
                    if fragmented.len().saturating_add(payload.len()) > 64 * 1024 * 1024 {
                        fragmented.clear();
                        fragmented_opcode = None;
                        continue;
                    }
                    fragmented.extend_from_slice(&payload);
                    if !fin { continue; }
                    fragmented_opcode = None;
                    (start_opcode, std::mem::take(&mut fragmented))
                }
                9 | 10 => (opcode, payload),
                _ if !fin => {
                    fragmented.clear();
                    fragmented.extend_from_slice(&payload);
                    fragmented_opcode = Some(opcode);
                    continue;
                }
                _ => {
                    fragmented_opcode = None;
                    fragmented.clear();
                    (opcode, payload)
                }
            };
            match opcode {
                1 => {
                    let Ok(edit) = serde_json::from_slice::<BrowserEdit>(&payload) else { continue };
                    if edit.kind != "edit" { continue; }
                    let mut document = latest_document.clone().unwrap_or_default();
                    if document.read_only { continue; }
                    if let Some(browser_document) = edit.document {
                        if payload.len() > 64 * 1024 * 1024 { continue; }
                        // Browser guests can edit document content and presentation, but cannot
                        // change desktop-side protection, properties, or collaboration history.
                        document.paragraphs = browser_document.paragraphs;
                        document.theme = browser_document.theme;
                        document.page_layout = browser_document.page_layout;
                    } else if let Some(text) = edit.text {
                        if text.len() > 64 * 1024 * 1024 { continue; }
                        document.paragraphs = Document::from_text(&text, TextStyle::default()).paragraphs;
                    } else {
                        continue;
                    }
                    document.sanitize();
                    latest_document = Some(document.clone());
                    if let Ok(mut shared) = shared_latest.lock() {
                        *shared = Some(document.clone());
                    }
                    if incoming.send(document).is_err() { return; }
                }
                8 => return,
                9 => { let _ = stream.write(&websocket_control_frame(10, &payload)); }
                _ => {}
            }
        }
        if received.len() > 96 * 1024 * 1024 { return; }
        thread::sleep(Duration::from_millis(4));
    }
}

fn websocket_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 10);
    frame.push(0x81);
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else if payload.len() <= u16::MAX as usize {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    frame
}

fn websocket_control_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x80 | opcode, payload.len() as u8];
    frame.extend_from_slice(payload);
    frame
}

fn take_websocket_frame(buffer: &mut Vec<u8>) -> Result<Option<(bool, u8, Vec<u8>)>, ()> {
    if buffer.len() < 2 { return Ok(None); }
    let fin = buffer[0] & 0x80 != 0;
    let opcode = buffer[0] & 0x0f;
    let masked = buffer[1] & 0x80 != 0;
    let mut length = (buffer[1] & 0x7f) as usize;
    let mut header: usize = 2;
    if length == 126 {
        if buffer.len() < 4 { return Ok(None); }
        length = u16::from_be_bytes([buffer[2], buffer[3]]) as usize;
        header = 4;
    } else if length == 127 {
        if buffer.len() < 10 { return Ok(None); }
        let length64 = u64::from_be_bytes(buffer[2..10].try_into().map_err(|_| ())?);
        length = usize::try_from(length64).map_err(|_| ())?;
        header = 10;
    }
    if length > 64 * 1024 * 1024 { return Err(()); }
    let mask_start = header;
    if masked { header += 4; }
    let total = header.checked_add(length).ok_or(())?;
    if buffer.len() < total { return Ok(None); }
    let mut payload = buffer[header..total].to_vec();
    if masked {
        let mask = &buffer[mask_start..mask_start + 4];
        for (index, byte) in payload.iter_mut().enumerate() { *byte ^= mask[index % 4]; }
    }
    buffer.drain(..total);
    Ok(Some((fin, opcode, payload)))
}

pub fn local_ipv4_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

fn bridge_native(mut stream: TcpStream, outgoing: &Receiver<Document>, incoming: &mpsc::Sender<Document>, stop: &AtomicBool, first_document: Option<Document>, initial_received: Vec<u8>) {
    if stream.set_nonblocking(true).is_err() { return; }
    let mut pending = first_document
        .and_then(|document| serde_json::to_vec(&document).ok())
        .unwrap_or_default();
    if !pending.is_empty() { pending.push(b'\n'); }
    let mut write_at = 0usize;
    let mut read_buffer = [0u8; 8192];
    let mut received = initial_received;
    while !stop.load(Ordering::Relaxed) {
        if pending.is_empty() {
            if let Ok(document) = outgoing.try_recv() {
                if let Ok(json) = serde_json::to_vec(&document) {
                    pending.extend_from_slice(&json);
                    pending.push(b'\n');
                    write_at = 0;
                }
            }
        }
        if write_at < pending.len() {
            match stream.write(&pending[write_at..]) {
                Ok(0) => break,
                Ok(written) => {
                    write_at += written;
                    if write_at == pending.len() { pending.clear(); write_at = 0; }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
        match stream.read(&mut read_buffer) {
            Ok(0) => break,
            Ok(count) => {
                received.extend_from_slice(&read_buffer[..count]);
                while let Some(newline) = received.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = received.drain(..=newline).collect();
                    if let Ok(document) = serde_json::from_slice::<Document>(&line[..line.len() - 1]) {
                        if incoming.send(document).is_err() { return; }
                    }
                }
                if received.len() > 64 * 1024 * 1024 { received.clear(); }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
        thread::sleep(Duration::from_millis(12));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_accepts_addresses_and_browser_sharing_links() {
        assert_eq!(normalize_join_address("192.168.1.114"), Ok("192.168.1.114:47831".to_owned()));
        assert_eq!(normalize_join_address("192.168.1.114:5000"), Ok("192.168.1.114:5000".to_owned()));
        assert_eq!(normalize_join_address("http://192.168.1.114/?token=abc"), Ok("192.168.1.114:47831".to_owned()));
        assert_eq!(normalize_join_address("http://192.168.1.114:5000/?token=abc"), Ok("192.168.1.114:5000".to_owned()));
        assert_eq!(normalize_join_address("https://192.168.1.105:47831/?token=abc"), Ok("192.168.1.105:47831".to_owned()));
        assert!(normalize_join_address("").is_err());
        assert!(normalize_join_address("not an address").is_err());
    }

    #[test]
    fn generated_share_url_includes_the_listening_port() {
        assert_eq!(generate_share_url("192.168.1.105", DEFAULT_SHARING_PORT), "http://192.168.1.105:47831");
    }

    #[test]
    fn remote_invitation_uses_a_secure_websocket_room_and_token() {
        let invite = relay_invitation("wss://relay.example.com", "room_abcdefghijklmnopqr", "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345",).unwrap();
        assert!(invite.starts_with("wss://relay.example.com/ws/room_abcdefghijklmnopqr?token="));
        assert!(validate_relay_invite(&invite).is_ok());
        assert!(validate_relay_invite("wss://relay.example.com/ws/room").is_err());
        assert!(relay_invitation("http://relay.example.com", "room", "token").is_err());
        assert!(relay_invitation("ws://relay.example.com", "room", "token").is_err());
        assert!(relay_invitation("ws://127.0.0.1:47832", "room", "token").is_ok());
    }

    #[test]
    fn quick_tunnel_https_url_is_converted_to_secure_websocket() {
        let invitation = relay_invitation(
            "https://seasonal-deck.trycloudflare.com",
            "abcdefghijklmnopqrstuvwx",
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345",
        )
        .unwrap();
        assert!(invitation.starts_with("wss://seasonal-deck.trycloudflare.com/ws/"));
        assert!(invitation.ends_with("?token=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345"));
    }

    #[test]
    fn remote_session_sends_and_receives_a_document_over_websocket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                if let Some(Ok(WebSocketMessage::Text(message))) = socket.next().await {
                    socket.send(WebSocketMessage::Text(message)).await.unwrap();
                }
            });
        });
        let invitation = format!("ws://127.0.0.1:{port}/ws/abcdefghijklmnopqrstuvwx?token=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345");
        let session = Session::join(&invitation).unwrap();
        let document = Document::from_text("Remote relay round trip", TextStyle::default());
        assert!(session.send(document));
        let deadline = Instant::now() + Duration::from_secs(2);
        let received = loop {
            if let Some(document) = session.receive_latest() { break document; }
            assert!(Instant::now() < deadline, "remote relay did not return the document");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(received.plain_text(), "Remote relay round trip");
        drop(session);
        server.join().unwrap();
    }

    #[test]
    fn browser_guest_receives_page_and_shared_document_over_websocket() {
        let session = Session::host(0).expect("start a local sharing session");
        let mut document = Document::from_text("Browser collaboration works", TextStyle::default());
        document.properties.author = "Shared author".to_owned();
        assert!(session.send(document));
        let token = session.browser_token().unwrap();

        let mut page = TcpStream::connect(("127.0.0.1", session.port())).unwrap();
        page.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(page, "GET /?token={token} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut page_response = String::new();
        page.read_to_string(&mut page_response).unwrap();
        assert!(page_response.starts_with("HTTP/1.1 200 OK"));
        assert!(page_response.contains("RustWord browser editor"));

        let mut socket = TcpStream::connect(("127.0.0.1", session.port())).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(
            socket,
            "GET /collab?token={token} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .unwrap();
        let mut data = Vec::new();
        let mut buffer = [0u8; 4096];
        let header_end = loop {
            let count = socket.read(&mut buffer).unwrap();
            assert_ne!(count, 0, "server closed before sending the browser document");
            data.extend_from_slice(&buffer[..count]);
            if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                let header_end = end + 4;
                if data.len() >= header_end + 2 { break header_end; }
            }
        };
        let response = String::from_utf8_lossy(&data[..header_end]);
        assert!(response.starts_with("HTTP/1.1 101 Switching Protocols"));
        let mut frame_bytes = data[header_end..].to_vec();
        let (fin, opcode, payload) = loop {
            if let Some(frame) = take_websocket_frame(&mut frame_bytes).unwrap() { break frame; }
            let count = socket.read(&mut buffer).unwrap();
            assert_ne!(count, 0, "server closed before sending the browser document");
            frame_bytes.extend_from_slice(&buffer[..count]);
        };
        assert!(fin);
        assert_eq!(opcode, 1);
        let message: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(message["type"], "document");
        assert_eq!(message["document"]["paragraphs"][0]["chars"][0]["ch"], "B");
        assert!(message.get("text").is_none(), "document should not be duplicated in the browser payload");

        let edit = serde_json::json!({ "type": "edit", "text": "Edited in the browser" })
            .to_string()
            .into_bytes();
        let mask = [13u8, 29, 47, 61];
        let mut edit_frame = vec![0x81, 0x80 | edit.len() as u8];
        edit_frame.extend_from_slice(&mask);
        edit_frame.extend(
            edit.iter()
                .enumerate()
                .map(|(index, byte)| *byte ^ mask[index % 4]),
        );
        socket.write_all(&edit_frame).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        let edited_document = loop {
            if let Some(document) = session.receive_latest() { break document; }
            assert!(Instant::now() < deadline, "browser edit was not forwarded to RustWord");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(edited_document.plain_text(), "Edited in the browser");
        assert_eq!(edited_document.properties.author, "Shared author");
    }



    #[test]
    fn browser_edit_reassembles_fragmented_websocket_messages() {
        let session = Session::host(0).expect("start sharing");
        let seed = Document::from_text("Seed", TextStyle::default());
        assert!(session.send(seed));
        let token = session.browser_token().unwrap().to_owned();
        let mut socket = TcpStream::connect(("127.0.0.1", session.port())).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(socket, "GET /collab?token={token} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
        let mut data = Vec::new();
        let mut buffer = [0u8; 65536];
        let header_end = loop {
            let count = socket.read(&mut buffer).unwrap();
            assert_ne!(count, 0);
            data.extend_from_slice(&buffer[..count]);
            if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") { if data.len() >= end + 4 + 2 { break end + 4; } }
        };
        let mut frame_bytes = data[header_end..].to_vec();
        loop {
            if let Some(_frame) = take_websocket_frame(&mut frame_bytes).unwrap() { break; }
            let count = socket.read(&mut buffer).unwrap();
            assert_ne!(count, 0);
            frame_bytes.extend_from_slice(&buffer[..count]);
        }
        let document = Document::from_text("Fragmented browser edit arrives", TextStyle::default());
        let payload = serde_json::to_vec(&serde_json::json!({ "type": "edit", "document": document })).unwrap();
        let mask = [7u8, 19, 31, 43];
        let chunks: Vec<&[u8]> = payload.chunks(19).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            let first = index == 0;
            let last = index + 1 == chunks.len();
            let opcode: u8 = if first { 1 } else { 0 };
            let mut frame = vec![(if last { 0x80 } else { 0 }) | opcode, 0x80 | (chunk.len() as u8)];
            frame.extend_from_slice(&mask);
            frame.extend(chunk.iter().enumerate().map(|(i, b)| *b ^ mask[i % 4]));
            socket.write_all(&frame).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let edited = loop {
            if let Some(document) = session.receive_latest() { break document; }
            assert!(Instant::now() < deadline, "fragmented edit was not forwarded");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(edited.plain_text(), "Fragmented browser edit arrives");
    }
}
