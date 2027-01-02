use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc};

const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROOMS: usize = 10_000;
const MAX_PEERS_PER_ROOM: usize = 2;
const MAX_QUEUED_MESSAGES_PER_PEER: usize = 4;
const ROOM_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const RATE_WINDOW: Duration = Duration::from_secs(60);
const MAX_CONNECTS_PER_WINDOW: usize = 60;
const MAX_TRACKED_IPS: usize = 10_000;

#[derive(Clone, Default)]
struct RelayState {
    rooms: Arc<Mutex<HashMap<String, Arc<Room>>>>,
    attempts: Arc<Mutex<HashMap<IpAddr, (Instant, usize)>>>,
}

struct Room {
    token_digest: [u8; 32],
    clients: Mutex<HashMap<u64, mpsc::Sender<String>>>,
    latest_document: Mutex<Option<String>>,
    last_seen: Mutex<Instant>,
}

#[derive(Deserialize)]
struct JoinQuery {
    token: String,
}

#[derive(serde::Serialize)]
struct Health {
    service: &'static str,
    status: &'static str,
    rooms: usize,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind =
        std::env::var("RUSTWORD_RELAY_BIND").unwrap_or_else(|_| "127.0.0.1:47832".to_owned());
    let address: SocketAddr = bind.parse()?;
    let state = RelayState::default();
    let cleanup_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            cleanup_expired_rooms(&cleanup_state).await;
        }
    });

    let app = app(state);
    let listener = TcpListener::bind(address).await?;
    eprintln!("RustWord relay listening on {address}; place TLS termination in front of it");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

fn app(state: RelayState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ws/{room_id}", get(join_room))
        .with_state(state)
}

async fn health(State(state): State<RelayState>) -> Json<Health> {
    let rooms = state.rooms.lock().await.len();
    Json(Health {
        service: "rustword-relay",
        status: "ok",
        rooms,
    })
}

async fn join_room(
    State(state): State<RelayState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(room_id): Path<String>,
    Query(query): Query<JoinQuery>,
    websocket: WebSocketUpgrade,
) -> Response {
    if !valid_room_id(&room_id) || !valid_token(&query.token) {
        return (StatusCode::BAD_REQUEST, "Invalid room invitation").into_response();
    }
    // The relay is intended to sit behind Caddy on loopback. In that setup,
    // use Caddy's forwarded client address for per-user throttling. If the
    // service is reached directly, ignore forwarded headers supplied by users.
    let forwarded_for = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok());
    let source_ip = effective_client_ip(peer.ip(), forwarded_for);
    if !rate_allowed(&state, source_ip).await {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "Too many connection attempts",
        )
            .into_response();
    }

    let mut rooms = state.rooms.lock().await;
    let room = if let Some(room) = rooms.get(&room_id) {
        room.clone()
    } else {
        cleanup_expired_locked(&mut rooms).await;
        if rooms.len() >= MAX_ROOMS {
            return (StatusCode::SERVICE_UNAVAILABLE, "Relay room limit reached").into_response();
        }
        let mut token_digest = [0; 32];
        token_digest
            .copy_from_slice(digest::digest(&digest::SHA256, query.token.as_bytes()).as_ref());
        let room = Arc::new(Room {
            token_digest,
            clients: Mutex::new(HashMap::new()),
            latest_document: Mutex::new(None),
            last_seen: Mutex::new(Instant::now()),
        });
        rooms.insert(room_id.clone(), room.clone());
        room
    };
    let supplied_digest = digest::digest(&digest::SHA256, query.token.as_bytes());
    if !bool::from(room.token_digest.ct_eq(supplied_digest.as_ref())) {
        return (StatusCode::UNAUTHORIZED, "Invalid room invitation").into_response();
    }
    if room.clients.lock().await.len() >= MAX_PEERS_PER_ROOM {
        return (
            StatusCode::CONFLICT,
            "This room already has two participants",
        )
            .into_response();
    }
    drop(rooms);

    let room_id = room_id.clone();
    let (peer_tx, peer_rx) = mpsc::channel(MAX_QUEUED_MESSAGES_PER_PEER);
    websocket
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| {
            serve_peer(socket, state, room_id, room, source_ip, peer_tx, peer_rx)
        })
        .into_response()
}

async fn serve_peer(
    socket: WebSocket,
    state: RelayState,
    room_id: String,
    room: Arc<Room>,
    source_ip: IpAddr,
    peer_tx: mpsc::Sender<String>,
    mut peer_rx: mpsc::Receiver<String>,
) {
    let peer_id = random_peer_id();
    let initial_document = room.latest_document.lock().await.clone();
    {
        let mut clients = room.clients.lock().await;
        if clients.len() >= MAX_PEERS_PER_ROOM {
            return;
        }
        if let Some(document) = initial_document {
            let _ = peer_tx.try_send(document);
        }
        clients.insert(peer_id, peer_tx);
    }
    eprintln!("relay peer joined room {room_id} from {source_ip}");
    let (mut sender, mut receiver) = socket.split();
    loop {
        tokio::select! {
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.as_str();
                        if text.len() > MAX_MESSAGE_BYTES || !valid_relay_message(text) {
                            let _ = sender.send(Message::Close(None)).await;
                            break;
                        }
                        if serde_json::from_str::<Value>(text).ok().and_then(|value| value.get("type").and_then(Value::as_str).map(str::to_owned)).as_deref() == Some("document") {
                            *room.latest_document.lock().await = Some(text.to_owned());
                        }
                        *room.last_seen.lock().await = Instant::now();
                        let mut clients = room.clients.lock().await;
                        let mut slow_clients = Vec::new();
                        for (id, client) in clients.iter() {
                            if *id != peer_id && client.try_send(text.to_owned()).is_err() {
                                slow_clients.push(*id);
                            }
                        }
                        // Disconnect a peer that cannot keep up instead of
                        // retaining an unbounded backlog. It can rejoin and
                        // receive the latest document snapshot.
                        for id in slow_clients {
                            clients.remove(&id);
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => { if sender.send(Message::Pong(payload)).await.is_err() { break; } }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(Message::Binary(_))) => { let _ = sender.send(Message::Close(None)).await; break; }
                    Some(Ok(Message::Pong(_))) => {}
                }
            }
            outgoing = peer_rx.recv() => {
                match outgoing {
                    Some(text) => if sender.send(Message::Text(text.into())).await.is_err() { break; },
                    None => break,
                }
            }
        }
    }
    room.clients.lock().await.remove(&peer_id);
    *room.last_seen.lock().await = Instant::now();
    cleanup_expired_rooms(&state).await;
    eprintln!("relay peer left room {room_id} from {source_ip}");
}

fn valid_relay_message(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(object) = value.as_object() else {
        return false;
    };
    object
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| matches!(kind, "document" | "edit" | "presence" | "cursor"))
}

fn valid_room_id(value: &str) -> bool {
    (20..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn valid_token(value: &str) -> bool {
    (40..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn effective_client_ip(peer_ip: IpAddr, forwarded_for: Option<&str>) -> IpAddr {
    if !peer_ip.is_loopback() {
        return peer_ip;
    }
    forwarded_for
        .and_then(|value| value.rsplit(',').next())
        .and_then(|value| value.trim().parse::<IpAddr>().ok())
        .unwrap_or(peer_ip)
}

fn random_peer_id() -> u64 {
    let mut bytes = [0; 8];
    let _ = SystemRandom::new().fill(&mut bytes);
    u64::from_be_bytes(bytes)
}

async fn rate_allowed(state: &RelayState, ip: IpAddr) -> bool {
    let mut attempts = state.attempts.lock().await;
    let now = Instant::now();
    attempts.retain(|_, (started, _)| started.elapsed() <= RATE_WINDOW);
    if !attempts.contains_key(&ip) && attempts.len() >= MAX_TRACKED_IPS {
        return false;
    }
    let entry = attempts.entry(ip).or_insert((now, 0));
    if entry.0.elapsed() > RATE_WINDOW {
        *entry = (Instant::now(), 0);
    }
    entry.1 += 1;
    entry.1 <= MAX_CONNECTS_PER_WINDOW
}

async fn cleanup_expired_rooms(state: &RelayState) {
    let mut rooms = state.rooms.lock().await;
    cleanup_expired_locked(&mut rooms).await;
}

async fn cleanup_expired_locked(rooms: &mut HashMap<String, Arc<Room>>) {
    let mut expired = Vec::new();
    for (room_id, room) in rooms.iter() {
        if room.clients.lock().await.is_empty() && room.last_seen.lock().await.elapsed() > ROOM_TTL
        {
            expired.push(room_id.clone());
        }
    }
    for room_id in expired {
        rooms.remove(&room_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    #[test]
    fn relay_message_validation_accepts_collaboration_envelopes_only() {
        assert!(valid_relay_message(r#"{"type":"document","document":{}}"#));
        assert!(valid_relay_message(
            r#"{"type":"presence","user":"editor"}"#
        ));
        assert!(!valid_relay_message(
            r#"{"type":"admin","command":"delete"}"#
        ));
        assert!(!valid_relay_message("not json"));
        assert!(!valid_relay_message("[]"));
    }

    #[test]
    fn room_and_token_ids_are_bounded_url_safe_strings() {
        assert!(valid_room_id("abcdefghijklmnopqrstuvwx"));
        assert!(!valid_room_id("bad/path"));
        assert!(valid_token(
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345"
        ));
        assert!(!valid_token("short"));
    }

    #[test]
    fn forwarded_client_ip_is_used_only_for_a_loopback_proxy() {
        let proxy = "127.0.0.1".parse().unwrap();
        let remote = "203.0.113.14".parse().unwrap();
        assert_eq!(
            effective_client_ip(proxy, Some("198.51.100.3, 203.0.113.14")),
            remote
        );
        assert_eq!(effective_client_ip(remote, Some("198.51.100.3")), remote);
        assert_eq!(effective_client_ip(proxy, Some("not-an-ip")), proxy);
    }

    #[tokio::test]
    async fn connection_attempt_limit_is_enforced_per_address() {
        let state = RelayState::default();
        let ip = "203.0.113.8".parse().unwrap();
        for _ in 0..MAX_CONNECTS_PER_WINDOW {
            assert!(rate_allowed(&state, ip).await);
        }
        assert!(!rate_allowed(&state, ip).await);
    }

    #[tokio::test]
    async fn room_forwards_document_updates_and_replays_only_the_latest_snapshot() {
        let state = RelayState::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                app(state).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let url = format!(
            "ws://{address}/ws/abcdefghijklmnopqrstuvwx?token=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345"
        );
        let (mut host, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        let first = r#"{"type":"document","document":{"paragraphs":[]}}"#;
        host.send(ClientMessage::Text(first.into())).await.unwrap();
        let (mut guest, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        let replay = tokio::time::timeout(Duration::from_secs(2), guest.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(replay.into_text().unwrap(), first);

        let update = r#"{"type":"document","document":{"paragraphs":[{"text":"updated"}]}}"#;
        host.send(ClientMessage::Text(update.into())).await.unwrap();
        let forwarded = tokio::time::timeout(Duration::from_secs(2), guest.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(forwarded.into_text().unwrap(), update);

        let bad_token = url.replace(
            "token=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345",
            "token=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ000000",
        );
        assert!(tokio_tungstenite::connect_async(&bad_token).await.is_err());
        server.abort();
    }
}
