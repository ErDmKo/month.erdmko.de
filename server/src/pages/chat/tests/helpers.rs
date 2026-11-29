pub(super) use super::super::*;
pub(super) use crate::chat::db as chat_db;
pub(super) use crate::chat::service::WS_MAX_PAYLOAD_BYTES;
pub(super) use actix_web::{App, HttpServer};
pub(super) use futures_util::{SinkExt, Stream, StreamExt};
pub(super) use prost::Message as ProstMessage;
pub(super) use r2d2_sqlite::SqliteConnectionManager;
pub(super) use std::net::TcpListener;
pub(super) use std::path::PathBuf;
pub(super) use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::generated::chat::{
    ClientDelete, ClientDownloadRequest, ClientFrame, ClientJoin, ClientLeaveRoom, ClientMessage,
    ClientPing, ClientUploadEnd, ClientUploadStart, ClientVoiceIce, ClientVoiceJoin,
    ClientVoiceLeave, ClientVoiceOffer, ServerFrame, UploadChunk, client_frame, server_frame,
};

// ── DB / server setup ─────────────────────────────────────────────────────────

pub(super) fn setup_ctx() -> actix_web::web::Data<crate::app::AppCtx> {
    static TEST_WS_DB_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = TEST_WS_DB_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let unique_suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time should be valid")
        .as_nanos();
    let mut db_path = std::env::temp_dir();
    db_path.push(format!("month_chat_ws_db_{unique_suffix}_{count}.sqlite"));

    let manager = SqliteConnectionManager::file(db_path);
    let pool = crate::app::Pool::new(manager).expect("pool should be created");
    let ctx = actix_web::web::Data::new(crate::app::AppCtx {
        static_path: PathBuf::new(),
        pool,
        css: serde_json::Value::Object(serde_json::Map::new()),
    });
    prepare_chat_schema(&ctx, (count as i64 + 1) * 1000);
    ctx
}

pub(super) fn prepare_chat_schema(
    ctx: &actix_web::web::Data<crate::app::AppCtx>,
    room_id_base: i64,
) {
    let conn = ctx.pool.get().expect("pool connection should be available");
    conn.execute("PRAGMA foreign_keys = ON", ())
        .expect("foreign keys should be enabled");
    conn.execute(
        format!(
            "CREATE TABLE IF NOT EXISTS {} (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                slug TEXT NOT NULL UNIQUE,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            )",
            chat_db::CHAT_ROOMS_TABLE
        )
        .as_str(),
        (),
    )
    .expect("rooms table should be created");
    conn.execute(
        format!(
            "CREATE TABLE IF NOT EXISTS {} (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                room_id INTEGER NOT NULL,
                sender_id TEXT NOT NULL,
                sender_name TEXT NOT NULL,
                body TEXT NOT NULL CHECK(length(body) <= {}),
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(room_id) REFERENCES {}(id) ON DELETE CASCADE
            )",
            chat_db::CHAT_MESSAGES_TABLE,
            crate::chat::service::MAX_MESSAGE_LEN,
            chat_db::CHAT_ROOMS_TABLE
        )
        .as_str(),
        (),
    )
    .expect("messages table should be created");
    conn.execute(
        format!(
            "CREATE INDEX IF NOT EXISTS idx_messages_room_created_at ON {}(room_id, created_at)",
            chat_db::CHAT_MESSAGES_TABLE
        )
        .as_str(),
        (),
    )
    .expect("messages index should be created");
    crate::attachments::db::init_attachments_schema(&conn)
        .expect("attachments schema should be initialized");
    crate::auth::db::init_auth_schema(&conn).expect("auth schema should be initialized");
    // Isolate room_id sequences across parallel test DBs sharing process-wide
    // CHAT_ROOMS / VOICE_REGISTRY / VOICE_GST registries.
    conn.execute(
        "INSERT OR REPLACE INTO sqlite_sequence (name, seq) VALUES (?1, ?2)",
        (chat_db::CHAT_ROOMS_TABLE, room_id_base),
    )
    .expect("sqlite_sequence should be seeded for test isolation");
}

static TEST_CTX_BY_ADDR: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::HashMap<std::net::SocketAddr, actix_web::web::Data<crate::app::AppCtx>>,
    >,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub(super) fn register_test_ctx(
    addr: std::net::SocketAddr,
    ctx: actix_web::web::Data<crate::app::AppCtx>,
) {
    TEST_CTX_BY_ADDR.lock().unwrap().insert(addr, ctx);
}

pub(super) fn wallet_for_label(label: &str) -> String {
    let hash = crate::auth::siwe::keccak256(label.trim().to_ascii_lowercase().as_bytes());
    format!("0x{}", hex::encode(&hash[12..]))
}

pub(super) fn wallet_for_addr(addr: std::net::SocketAddr, label: &str) -> String {
    wallet_for_label(&format!(
        "{}:{}",
        addr.port(),
        label.trim().to_ascii_lowercase()
    ))
}

pub(super) fn issue_test_session_cookie_with_nickname(
    ctx: &actix_web::web::Data<crate::app::AppCtx>,
    wallet_address: &str,
    paid: bool,
    nickname: Option<&str>,
) -> String {
    static TX_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let now_unix = chrono::Utc::now().timestamp();
    let conn = ctx.pool.get().expect("pool connection should be available");
    if paid {
        let seq = TX_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tx_hash = format!("0x{seq:064x}");
        crate::auth::db::record_payment_and_extend_access(
            &conn,
            wallet_address,
            &tx_hash,
            "1000000000000000",
            now_unix,
            crate::auth::DEFAULT_ACCESS_DURATION_SECS,
        )
        .expect("test payment claim should succeed");
    }
    if let Some(nick) = nickname {
        crate::auth::db::set_wallet_nickname(&conn, wallet_address, nick, now_unix)
            .expect("test wallet nickname should be set");
    }
    let session = crate::auth::db::create_session(
        &conn,
        wallet_address,
        now_unix,
        crate::auth::SESSION_TTL_SECS,
    )
    .expect("test session should be created");
    format!("{}={}", crate::auth::SESSION_COOKIE_NAME, session.token)
}

pub(super) fn issue_test_session_cookie(
    ctx: &actix_web::web::Data<crate::app::AppCtx>,
    wallet_address: &str,
    paid: bool,
) -> String {
    issue_test_session_cookie_with_nickname(ctx, wallet_address, paid, None)
}

pub(super) fn issue_paid_cookie_for_addr(addr: std::net::SocketAddr, nick: &str) -> String {
    let ctx = TEST_CTX_BY_ADDR
        .lock()
        .unwrap()
        .get(&addr)
        .cloned()
        .expect("test context registered for server address");
    let norm_nick = nick.trim().to_ascii_lowercase();
    let wallet = wallet_for_addr(addr, &norm_nick);
    issue_test_session_cookie_with_nickname(&ctx, &wallet, true, Some(&norm_nick))
}

// ── ClientFrame encode ────────────────────────────────────────────────────────

pub(super) fn encode_join(request_id: &str, room_slug: &str) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::Join(ClientJoin {
            request_id: request_id.to_string(),
            room_slug: room_slug.to_string(),
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_leave_room(request_id: &str, room_id: i64) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::LeaveRoom(ClientLeaveRoom {
            request_id: request_id.to_string(),
            room_id,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_message(request_id: &str, room_id: i64, body: &str) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::Message(ClientMessage {
            request_id: request_id.to_string(),
            body: body.to_string(),
            room_id,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_delete(request_id: &str, room_id: i64, message_id: i64) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::Delete(ClientDelete {
            request_id: request_id.to_string(),
            message_id,
            room_id,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_upload_start(
    request_id: &str,
    room_id: i64,
    message_id: i64,
    filename: &str,
    size: u32,
    mime_type: &str,
) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::UploadStart(ClientUploadStart {
            request_id: request_id.to_string(),
            message_id,
            filename: filename.to_string(),
            size,
            mime_type: mime_type.to_string(),
            room_id,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_upload_end(request_id: &str, upload_id: u32) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::UploadEnd(ClientUploadEnd {
            request_id: request_id.to_string(),
            upload_id,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_upload_chunk_frame(upload_id: u32, index: u32, data: &[u8]) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::UploadChunk(UploadChunk {
            upload_id,
            index,
            data: data.to_vec(),
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_download_request(
    request_id: &str,
    room_id: i64,
    attachment_id: i64,
) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::DownloadRequest(
            ClientDownloadRequest {
                request_id: request_id.to_string(),
                attachment_id,
                room_id,
            },
        )),
    }
    .encode_to_vec()
}

pub(super) fn encode_voice_join(request_id: &str, room_id: i64) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::VoiceJoin(ClientVoiceJoin {
            request_id: request_id.to_string(),
            room_id,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_voice_leave(request_id: &str, room_id: i64) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::VoiceLeave(ClientVoiceLeave {
            request_id: request_id.to_string(),
            room_id,
        })),
    }
    .encode_to_vec()
}

#[allow(dead_code)]
pub(super) fn encode_voice_offer(request_id: &str, sdp: &str) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::VoiceOffer(ClientVoiceOffer {
            request_id: request_id.to_string(),
            sdp: sdp.to_string(),
        })),
    }
    .encode_to_vec()
}

#[allow(dead_code)]
pub(super) fn encode_voice_ice(
    request_id: &str,
    candidate: &str,
    sdp_mid: &str,
    sdp_mline_idx: u32,
) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::VoiceIce(ClientVoiceIce {
            request_id: request_id.to_string(),
            candidate: candidate.to_string(),
            sdp_mid: sdp_mid.to_string(),
            sdp_mline_idx,
        })),
    }
    .encode_to_vec()
}

pub(super) fn encode_ping(request_id: &str) -> Vec<u8> {
    ClientFrame {
        payload: Some(client_frame::Payload::Ping(ClientPing {
            request_id: request_id.to_string(),
        })),
    }
    .encode_to_vec()
}

// ── ServerFrame decode ────────────────────────────────────────────────────────

pub(super) fn decode_frame(bytes: &[u8]) -> server_frame::Payload {
    ServerFrame::decode(bytes)
        .expect("server frame should decode")
        .payload
        .expect("server frame should have payload")
}

pub(super) async fn read_next_binary<S>(socket: &mut S) -> server_frame::Payload
where
    S: Stream<Item = Result<awc::ws::Frame, awc::error::WsProtocolError>> + Unpin,
{
    loop {
        let frame = actix_web::rt::time::timeout(Duration::from_secs(2), socket.next())
            .await
            .expect("frame timeout")
            .expect("socket should stay open")
            .expect("frame should be valid");
        if let awc::ws::Frame::Binary(b) = frame {
            return decode_frame(&b);
        }
    }
}

pub(super) async fn find_binary<S, F>(
    socket: &mut S,
    max: usize,
    pred: F,
) -> Option<server_frame::Payload>
where
    S: Stream<Item = Result<awc::ws::Frame, awc::error::WsProtocolError>> + Unpin,
    F: Fn(&server_frame::Payload) -> bool,
{
    for _ in 0..max {
        let frame = actix_web::rt::time::timeout(Duration::from_secs(3), socket.next())
            .await
            .ok()??
            .ok()?;
        if let awc::ws::Frame::Binary(b) = frame {
            let p = decode_frame(&b);
            if pred(&p) {
                return Some(p);
            }
        }
    }
    None
}

pub(super) fn unwrap_error(p: server_frame::Payload) -> crate::generated::chat::ServerError {
    match p {
        server_frame::Payload::Error(e) => e,
        other => panic!("expected Error frame, got {:?}", other),
    }
}

// ── Macros ────────────────────────────────────────────────────────────────────

macro_rules! spawn_server {
    ($ctx:expr) => {{
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        register_test_ctx(addr, $ctx.clone());
        let sctx = $ctx.clone();
        let server = HttpServer::new(move || {
            App::new()
                .app_data(sctx.clone())
                .service(chat_ws_page_handler)
        })
        // Tests never rely on graceful drain of in-flight connections — all
        // assertions run before `handle.stop(true)` is called. Without this,
        // actix-web's default 30s shutdown_timeout makes every test that
        // still has an open WS connection at teardown take ~30s longer.
        .shutdown_timeout(0)
        .listen(listener)
        .unwrap()
        .run();
        let handle = server.handle();
        actix_web::rt::spawn(server);
        (addr, handle)
    }};
}
pub(super) use spawn_server;

macro_rules! ws_join {
    ($addr:expr, $room:expr, $nick:expr) => {{
        let norm_nick = ($nick).trim().to_ascii_lowercase();
        let cookie = issue_paid_cookie_for_addr($addr, &norm_nick);
        let (_r, mut ws) = awc::Client::new()
            .ws(format!("ws://{}/ws/chat", $addr))
            .set_header("Origin", "http://localhost:8080")
            .set_header("Cookie", cookie)
            .connect()
            .await
            .unwrap();
        ws.send(awc::ws::Message::Binary(encode_join("j", &$room).into()))
            .await
            .unwrap();
        let joined = match read_next_binary(&mut ws).await {
            crate::generated::chat::server_frame::Payload::Joined(j) => j,
            other => panic!("expected Joined frame, got {other:?}"),
        };
        let _ = read_next_binary(&mut ws).await; // history
        (ws, joined.room_id)
    }};
}
pub(super) use ws_join;
