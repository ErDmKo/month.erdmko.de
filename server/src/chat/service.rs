use actix::{Actor, Addr};
use actix_web::web;
use chrono::Utc;
use prost::Message;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use super::db::{self, ChatMessage};
use super::error::{ChatError, ChatResult};
use crate::app::AppCtx;
use crate::generated::chat::{
    AttachmentItem, CallEndReason, ChatItem, ClientFrame, DownloadChunk, ServerCallAccepted,
    ServerCallEnded, ServerCallIncoming, ServerCallRinging, ServerDeleted, ServerDownloadEnd,
    ServerDownloadStart, ServerError, ServerFrame, ServerHistory, ServerJoined, ServerLeftRoom,
    ServerMessage, ServerUploadDone, ServerUploadReady, client_frame, server_frame,
};

pub const MAX_MESSAGE_LEN: usize = 200;
pub const MAX_NICKNAME_LEN: usize = 32;
pub const MAX_ROOM_SLUG_LEN: usize = 64;
pub const HISTORY_LIMIT: usize = 50;
pub const WS_MAX_PAYLOAD_BYTES: usize = 64 * 1024;
pub const MAX_MESSAGES_BYTES_PER_USER: usize = 5 * 1024 * 1024;
pub const MAX_MESSAGES_STORAGE_BYTES: usize = 100 * 1024 * 1024;
pub const MAX_ROOMS_STORAGE_BYTES: usize = 1024 * 1024;
pub const WS_FRAME_MAX_BYTES: usize = 64 * 1024;
pub const MAX_CONNECTIONS_PER_USER: usize = 8;
pub const MAX_OPEN_CONNECTIONS: usize = 100;
pub const RATE_LIMIT_MAX_MESSAGES: usize = 5;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionLimitError {
    UserLimitExceeded,
    GlobalLimitExceeded,
}

pub fn validate_room_slug(raw: &str) -> ChatResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ROOM_SLUG_LEN
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ChatError::validation(
            "Room slug must be 1 to 64 ASCII letters, digits, hyphens, or underscores.",
        ));
    }
    Ok(trimmed.to_string())
}

struct RegistryState<A: Actor> {
    users: HashMap<String, Vec<Addr<A>>>,
    rooms: HashMap<i64, Vec<Addr<A>>>,
}

pub struct UserConnectionRegistry<A: Actor> {
    state: Arc<RwLock<RegistryState<A>>>,
}

impl<A: Actor> UserConnectionRegistry<A> {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(RegistryState {
                users: HashMap::new(),
                rooms: HashMap::new(),
            })),
        }
    }

    fn prune_disconnected(state: &mut RegistryState<A>) {
        for conns in state.users.values_mut() {
            conns.retain(Addr::connected);
        }
        state.users.retain(|_, conns| !conns.is_empty());

        for members in state.rooms.values_mut() {
            members.retain(Addr::connected);
        }
        state.rooms.retain(|_, members| !members.is_empty());
    }

    pub fn try_register_connection(
        &self,
        wallet: &str,
        addr: Addr<A>,
        max_per_user: usize,
        max_total: usize,
    ) -> Result<(), ConnectionLimitError> {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        Self::prune_disconnected(&mut state);

        if let Some(existing) = state.users.get(wallet) {
            if existing.contains(&addr) {
                return Ok(());
            }
            if existing.len() >= max_per_user {
                return Err(ConnectionLimitError::UserLimitExceeded);
            }
        } else if max_per_user == 0 {
            return Err(ConnectionLimitError::UserLimitExceeded);
        }

        let total_open: usize = state.users.values().map(Vec::len).sum();
        if total_open >= max_total {
            return Err(ConnectionLimitError::GlobalLimitExceeded);
        }

        state
            .users
            .entry(wallet.to_string())
            .or_default()
            .push(addr);
        Ok(())
    }

    pub fn register_room_member(&self, room_id: i64, addr: Addr<A>) {
        if !addr.connected() {
            return;
        }
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        let room = state.rooms.entry(room_id).or_default();
        room.retain(Addr::connected);
        if !room.contains(&addr) {
            room.push(addr);
        }
    }

    pub fn remove_room_member(&self, room_id: i64, addr: &Addr<A>) {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        if let Some(addresses) = state.rooms.get_mut(&room_id) {
            addresses.retain(|a| a != addr && a.connected());
            if addresses.is_empty() {
                state.rooms.remove(&room_id);
            }
        }
    }

    pub fn remove_connection(
        &self,
        wallet: &str,
        joined_rooms: impl IntoIterator<Item = i64>,
        addr: &Addr<A>,
    ) {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        if let Some(conns) = state.users.get_mut(wallet) {
            conns.retain(|a| a != addr && a.connected());
            if conns.is_empty() {
                state.users.remove(wallet);
            }
        }
        for room_id in joined_rooms {
            if let Some(addresses) = state.rooms.get_mut(&room_id) {
                addresses.retain(|a| a != addr && a.connected());
                if addresses.is_empty() {
                    state.rooms.remove(&room_id);
                }
            }
        }
    }

    pub fn cleanup_room(&self, room_id: i64) {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        Self::prune_disconnected(&mut state);
        if let Some(addresses) = state.rooms.get_mut(&room_id) {
            addresses.retain(Addr::connected);
            if addresses.is_empty() {
                state.rooms.remove(&room_id);
            }
        }
    }

    pub fn is_user_online(&self, wallet: &str) -> bool {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        let Some(conns) = state.users.get_mut(wallet) else {
            return false;
        };
        conns.retain(Addr::connected);
        let online = !conns.is_empty();
        if !online {
            state.users.remove(wallet);
        }
        online
    }

    pub fn user_connections(&self, wallet: &str) -> Vec<Addr<A>> {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        let Some(conns) = state.users.get_mut(wallet) else {
            return Vec::new();
        };
        conns.retain(Addr::connected);
        let cloned = conns.clone();
        if cloned.is_empty() {
            state.users.remove(wallet);
        }
        cloned
    }

    pub fn other_user_connections(&self, wallet: &str, except: &Addr<A>) -> Vec<Addr<A>> {
        self.user_connections(wallet)
            .into_iter()
            .filter(|a| a != except)
            .collect()
    }

    pub fn connected_recipients(&self, room_id: i64) -> Vec<Addr<A>> {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        let Some(addresses) = state.rooms.get_mut(&room_id) else {
            return Vec::new();
        };
        addresses.retain(Addr::connected);
        let cloned = addresses.clone();
        if cloned.is_empty() {
            state.rooms.remove(&room_id);
        }
        cloned
    }

    pub fn active_room_ids(&self) -> Vec<i64> {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        Self::prune_disconnected(&mut state);
        state.rooms.keys().copied().collect()
    }

    pub fn all_connected_recipients(&self) -> Vec<Addr<A>> {
        let mut state = self
            .state
            .write()
            .expect("chat rooms lock should be available");
        Self::prune_disconnected(&mut state);
        state
            .users
            .values()
            .flat_map(|conns| conns.iter().cloned())
            .collect()
    }
}

// ── Incoming client event (parsed from ClientFrame protobuf) ──────────────────

pub enum ClientEvent {
    Join {
        request_id: Option<String>,
        room_slug: String,
    },
    LeaveRoom {
        request_id: Option<String>,
        room_id: i64,
    },
    Message {
        request_id: Option<String>,
        room_id: i64,
        body: String,
    },
    Delete {
        request_id: Option<String>,
        room_id: i64,
        message_id: i64,
    },
    UploadStart {
        request_id: Option<String>,
        room_id: i64,
        message_id: i64,
        filename: String,
        size: usize,
        mime_type: String,
    },
    UploadEnd {
        request_id: Option<String>,
        upload_id: u32,
    },
    DownloadRequest {
        request_id: Option<String>,
        room_id: i64,
        attachment_id: i64,
    },
    UploadChunk {
        upload_id: u32,
        index: u32,
        data: Vec<u8>,
    },
    VoiceJoin {
        request_id: Option<String>,
        room_id: i64,
    },
    VoiceLeave {
        request_id: Option<String>,
        room_id: i64,
    },
    VoiceOffer {
        request_id: Option<String>,
        sdp: String,
    },
    VoiceIce {
        request_id: Option<String>,
        candidate: String,
        sdp_mid: String,
        sdp_mline_idx: u32,
    },
    Ping {
        request_id: Option<String>,
    },
    CallInitiate {
        request_id: Option<String>,
        target_wallet: String,
    },
    CallAccept {
        request_id: Option<String>,
        call_id: u32,
    },
    CallDecline {
        request_id: Option<String>,
        call_id: u32,
    },
    CallCancel {
        request_id: Option<String>,
        call_id: u32,
    },
}

pub fn parse_client_event(buf: &[u8]) -> ChatResult<ClientEvent> {
    let frame =
        ClientFrame::decode(buf).map_err(|_| ChatError::bad_payload("Malformed client frame."))?;

    match frame.payload {
        Some(client_frame::Payload::Join(msg)) => Ok(ClientEvent::Join {
            request_id: opt_string(msg.request_id),
            room_slug: msg.room_slug,
        }),
        Some(client_frame::Payload::LeaveRoom(msg)) => Ok(ClientEvent::LeaveRoom {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
        }),
        Some(client_frame::Payload::Message(msg)) => Ok(ClientEvent::Message {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
            body: msg.body,
        }),
        Some(client_frame::Payload::Delete(msg)) => Ok(ClientEvent::Delete {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
            message_id: msg.message_id,
        }),
        Some(client_frame::Payload::UploadStart(msg)) => Ok(ClientEvent::UploadStart {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
            message_id: msg.message_id,
            filename: msg.filename,
            size: msg.size as usize,
            mime_type: msg.mime_type,
        }),
        Some(client_frame::Payload::UploadEnd(msg)) => Ok(ClientEvent::UploadEnd {
            request_id: opt_string(msg.request_id),
            upload_id: msg.upload_id,
        }),
        Some(client_frame::Payload::DownloadRequest(msg)) => Ok(ClientEvent::DownloadRequest {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
            attachment_id: msg.attachment_id,
        }),
        Some(client_frame::Payload::UploadChunk(msg)) => Ok(ClientEvent::UploadChunk {
            upload_id: msg.upload_id,
            index: msg.index,
            data: msg.data,
        }),
        Some(client_frame::Payload::VoiceJoin(msg)) => Ok(ClientEvent::VoiceJoin {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
        }),
        Some(client_frame::Payload::VoiceLeave(msg)) => Ok(ClientEvent::VoiceLeave {
            request_id: opt_string(msg.request_id),
            room_id: msg.room_id,
        }),
        Some(client_frame::Payload::VoiceOffer(msg)) => Ok(ClientEvent::VoiceOffer {
            request_id: opt_string(msg.request_id),
            sdp: msg.sdp,
        }),
        Some(client_frame::Payload::VoiceIce(msg)) => Ok(ClientEvent::VoiceIce {
            request_id: opt_string(msg.request_id),
            candidate: msg.candidate,
            sdp_mid: msg.sdp_mid,
            sdp_mline_idx: msg.sdp_mline_idx,
        }),
        Some(client_frame::Payload::Ping(msg)) => Ok(ClientEvent::Ping {
            request_id: opt_string(msg.request_id),
        }),
        Some(client_frame::Payload::CallInitiate(msg)) => Ok(ClientEvent::CallInitiate {
            request_id: opt_string(msg.request_id),
            target_wallet: msg.target_wallet,
        }),
        Some(client_frame::Payload::CallAccept(msg)) => Ok(ClientEvent::CallAccept {
            request_id: opt_string(msg.request_id),
            call_id: msg.call_id,
        }),
        Some(client_frame::Payload::CallDecline(msg)) => Ok(ClientEvent::CallDecline {
            request_id: opt_string(msg.request_id),
            call_id: msg.call_id,
        }),
        Some(client_frame::Payload::CallCancel(msg)) => Ok(ClientEvent::CallCancel {
            request_id: opt_string(msg.request_id),
            call_id: msg.call_id,
        }),
        None => Err(ChatError::bad_payload("Empty client frame.")),
    }
}

fn opt_string(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

pub struct ChatSessionState {
    nickname: Option<String>,
    message_timestamps: VecDeque<Instant>,
    pub voice: Option<crate::voice::service::VoiceSessionState>,
}

impl ChatSessionState {
    pub fn new() -> Self {
        Self {
            nickname: None,
            message_timestamps: VecDeque::new(),
            voice: None,
        }
    }

    pub fn validate_nickname(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        let len = trimmed.chars().count();
        if len == 0 || len > MAX_NICKNAME_LEN {
            return None;
        }
        Some(trimmed.to_string())
    }

    pub fn set_nickname(&mut self, nickname: String) {
        self.nickname = Some(nickname);
    }

    pub fn sender_name(&self) -> Option<String> {
        self.nickname.clone()
    }

    pub fn is_rate_limited(&mut self) -> bool {
        let now = Instant::now();
        while let Some(oldest) = self.message_timestamps.front() {
            if now.duration_since(*oldest) > RATE_LIMIT_WINDOW {
                self.message_timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.message_timestamps.len() >= RATE_LIMIT_MAX_MESSAGES {
            return true;
        }
        self.message_timestamps.push_back(now);
        false
    }
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn is_valid_binary_payload_size(payload_len: usize) -> bool {
    payload_len <= WS_MAX_PAYLOAD_BYTES
}

pub fn is_allowed_origin(origin: &str) -> bool {
    let normalized = origin.trim().trim_end_matches('/').to_ascii_lowercase();
    let Some(host) = normalized
        .strip_prefix("http://")
        .or_else(|| normalized.strip_prefix("https://"))
        .and_then(|rest| rest.split('/').next())
    else {
        return false;
    };
    crate::auth::siwe::is_allowed_siwe_domain(host)
}

// ── Server → Client payload builders ─────────────────────────────────────────
// Every builder wraps its payload in ServerFrame and encodes to Vec<u8>.

fn server_frame(payload: server_frame::Payload) -> Vec<u8> {
    ServerFrame {
        payload: Some(payload),
    }
    .encode_to_vec()
}

pub fn error_payload(request_id: Option<&str>, code: &str, message: &str) -> Vec<u8> {
    server_frame(server_frame::Payload::Error(ServerError {
        request_id: request_id.unwrap_or("").to_string(),
        code: code.to_string(),
        message: message.to_string(),
    }))
}

pub fn error_payload_from_error(request_id: Option<&str>, err: &ChatError) -> Vec<u8> {
    error_payload(request_id, err.code(), err.message())
}

pub fn joined_payload(
    request_id: Option<String>,
    sender_id: &str,
    sender_name: &str,
    room_slug: &str,
    room_id: i64,
) -> Vec<u8> {
    server_frame(server_frame::Payload::Joined(ServerJoined {
        request_id: request_id.unwrap_or_default(),
        sender_id: sender_id.to_string(),
        sender_name: sender_name.to_string(),
        room_slug: room_slug.to_string(),
        room_id,
    }))
}

pub fn left_room_payload(request_id: Option<&str>, room_id: i64) -> Vec<u8> {
    server_frame(server_frame::Payload::LeftRoom(ServerLeftRoom {
        request_id: request_id.unwrap_or("").to_string(),
        room_id,
    }))
}

fn chat_item_proto(item: &ChatMessage) -> ChatItem {
    ChatItem {
        id: item.id,
        room_id: item.room_id,
        sender_id: item.sender_id.clone(),
        sender_name: item.sender_name.clone(),
        body: item.body.clone(),
        created_at: item.created_at.clone(),
        attachments: item
            .attachments
            .iter()
            .map(|a| AttachmentItem {
                id: a.id,
                filename: a.filename.clone(),
                size: a.size,
                mime_type: a.mime_type.clone(),
            })
            .collect(),
    }
}

pub fn history_payload(room_id: i64, items: &[ChatMessage]) -> Vec<u8> {
    let proto_items: Vec<ChatItem> = items.iter().map(chat_item_proto).collect();
    server_frame(server_frame::Payload::History(ServerHistory {
        items: proto_items,
        room_id,
    }))
}

pub fn message_payload(item: &ChatMessage, request_id: Option<&str>) -> Vec<u8> {
    server_frame(server_frame::Payload::Message(ServerMessage {
        item: Some(chat_item_proto(item)),
        request_id: request_id.unwrap_or("").to_string(),
    }))
}

pub fn deleted_payload(room_id: i64, message_id: i64) -> Vec<u8> {
    server_frame(server_frame::Payload::Deleted(ServerDeleted {
        message_id,
        room_id,
    }))
}

pub fn upload_ready_payload(request_id: Option<&str>, upload_id: u32) -> Vec<u8> {
    server_frame(server_frame::Payload::UploadReady(ServerUploadReady {
        request_id: request_id.unwrap_or("").to_string(),
        upload_id,
    }))
}

pub fn upload_done_payload(
    request_id: Option<&str>,
    room_id: i64,
    attachment_id: i64,
    filename: &str,
    size: i64,
    mime_type: &str,
    message_id: i64,
) -> Vec<u8> {
    server_frame(server_frame::Payload::UploadDone(ServerUploadDone {
        request_id: request_id.unwrap_or("").to_string(),
        attachment_id,
        filename: filename.to_string(),
        size,
        mime_type: mime_type.to_string(),
        message_id,
        room_id,
    }))
}

pub fn download_start_payload(
    request_id: Option<&str>,
    attachment_id: i64,
    filename: &str,
    size: i64,
    mime_type: &str,
    total_chunks: u32,
) -> Vec<u8> {
    server_frame(server_frame::Payload::DownloadStart(ServerDownloadStart {
        request_id: request_id.unwrap_or("").to_string(),
        attachment_id,
        filename: filename.to_string(),
        size,
        mime_type: mime_type.to_string(),
        total_chunks,
    }))
}

pub fn download_end_payload(request_id: Option<&str>, attachment_id: i64) -> Vec<u8> {
    server_frame(server_frame::Payload::DownloadEnd(ServerDownloadEnd {
        request_id: request_id.unwrap_or("").to_string(),
        attachment_id,
    }))
}

pub fn download_chunk_payload(attachment_id: i64, index: u32, data: Vec<u8>) -> Vec<u8> {
    server_frame(server_frame::Payload::DownloadChunk(DownloadChunk {
        attachment_id,
        index,
        data,
    }))
}

pub fn call_ringing_payload(
    request_id: Option<&str>,
    call_id: u32,
    target_wallet: &str,
) -> Vec<u8> {
    server_frame(server_frame::Payload::CallRinging(ServerCallRinging {
        request_id: request_id.unwrap_or("").to_string(),
        call_id,
        target_wallet: target_wallet.to_string(),
    }))
}

pub fn call_incoming_payload(call_id: u32, caller_wallet: &str) -> Vec<u8> {
    server_frame(server_frame::Payload::CallIncoming(ServerCallIncoming {
        call_id,
        caller_wallet: caller_wallet.to_string(),
    }))
}

pub fn call_accepted_payload(
    request_id: Option<&str>,
    call_id: u32,
    room_slug: &str,
    peer_wallet: &str,
) -> Vec<u8> {
    server_frame(server_frame::Payload::CallAccepted(ServerCallAccepted {
        request_id: request_id.unwrap_or("").to_string(),
        call_id,
        room_slug: room_slug.to_string(),
        peer_wallet: peer_wallet.to_string(),
    }))
}

pub fn call_end_reason_message(reason: CallEndReason) -> &'static str {
    match reason {
        CallEndReason::NotRegistered => "Wallet not registered yet.",
        CallEndReason::Offline => "User is offline.",
        CallEndReason::Busy => "User is busy.",
        CallEndReason::Declined => "Call declined.",
        CallEndReason::Canceled => "Call canceled.",
        CallEndReason::Timeout => "No answer.",
        CallEndReason::HandledElsewhere => "",
        CallEndReason::Unspecified => "Call ended.",
    }
}

pub fn call_ended_payload(
    request_id: Option<&str>,
    call_id: u32,
    reason: CallEndReason,
) -> Vec<u8> {
    server_frame(server_frame::Payload::CallEnded(ServerCallEnded {
        request_id: request_id.unwrap_or("").to_string(),
        call_id,
        reason: reason as i32,
        message: call_end_reason_message(reason).to_string(),
    }))
}

pub async fn join_room_and_get_history(
    app_ctx: &web::Data<AppCtx>,
    room_slug: &str,
) -> ChatResult<(i64, Vec<ChatMessage>)> {
    let room_id = db::create_room_if_not_exists(app_ctx, room_slug).await?;
    let history = db::get_recent_messages_by_room_id(app_ctx, room_id, None).await?;
    Ok((room_id, history))
}

pub async fn persist_message(
    app_ctx: &web::Data<AppCtx>,
    room_id: i64,
    sender_id: &str,
    sender_name: &str,
    body: &str,
) -> ChatResult<ChatMessage> {
    db::insert_message_by_room_id(app_ctx, room_id, sender_id, sender_name, body).await
}

pub async fn delete_message(
    app_ctx: &web::Data<AppCtx>,
    room_id: i64,
    message_id: i64,
    sender_id: &str,
) -> ChatResult<bool> {
    db::delete_message_by_id(app_ctx, room_id, message_id, sender_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix::Context;

    struct DummyActor;
    impl Actor for DummyActor {
        type Context = Context<Self>;
    }

    #[actix_web::test]
    async fn user_registry_tracks_per_user_limits_multi_room_and_routing() {
        let registry: UserConnectionRegistry<DummyActor> = UserConnectionRegistry::new();
        let a1 = DummyActor.start();
        let a2 = DummyActor.start();
        let a3 = DummyActor.start();
        let b1 = DummyActor.start();

        // Register 2 connections for Alice (max_per_user = 2, max_total = 3)
        assert_eq!(
            registry.try_register_connection("0xalice", a1.clone(), 2, 3),
            Ok(())
        );
        assert_eq!(
            registry.try_register_connection("0xalice", a2.clone(), 2, 3),
            Ok(())
        );
        // 3rd tab for Alice hits per-user limit even though global slots remain
        assert_eq!(
            registry.try_register_connection("0xalice", a3.clone(), 2, 3),
            Err(ConnectionLimitError::UserLimitExceeded)
        );
        // Bob can still connect in the remaining global slot
        assert_eq!(
            registry.try_register_connection("0xbob", b1.clone(), 2, 3),
            Ok(())
        );
        // 4th connection overall hits global limit
        let c1 = DummyActor.start();
        assert_eq!(
            registry.try_register_connection("0xcharlie", c1.clone(), 2, 3),
            Err(ConnectionLimitError::GlobalLimitExceeded)
        );

        // User-level presence & multi-tab helpers
        assert!(registry.is_user_online("0xalice"));
        assert!(!registry.is_user_online("0xcharlie"));
        assert_eq!(registry.user_connections("0xalice").len(), 2);
        assert_eq!(
            registry.other_user_connections("0xalice", &a1),
            vec![a2.clone()]
        );

        // Neither user receives room broadcasts until joining a room
        assert!(registry.connected_recipients(1).is_empty());

        // Single connection joins multiple rooms simultaneously
        registry.register_room_member(1, a1.clone());
        registry.register_room_member(2, a1.clone());
        assert_eq!(registry.connected_recipients(1).len(), 1);
        assert_eq!(registry.connected_recipients(2).len(), 1);

        // Leaving one room leaves the other room subscription intact
        registry.remove_room_member(1, &a1);
        assert!(registry.connected_recipients(1).is_empty());
        assert_eq!(registry.connected_recipients(2).len(), 1);

        // Removing a1 cleans up both user index and all remaining joined rooms
        registry.remove_connection("0xalice", [2], &a1);
        assert!(registry.connected_recipients(2).is_empty());
        assert_eq!(registry.user_connections("0xalice"), vec![a2.clone()]);

        // Removing a2 makes Alice offline
        registry.remove_connection("0xalice", [], &a2);
        assert!(!registry.is_user_online("0xalice"));
    }

    #[test]
    fn validate_room_slug_accepts_valid_and_rejects_invalid() {
        assert_eq!(validate_room_slug("general").unwrap(), "general");
        assert_eq!(validate_room_slug("  rust_dev-1  ").unwrap(), "rust_dev-1");
        assert!(validate_room_slug("").is_err());
        assert!(validate_room_slug("   ").is_err());
        assert!(validate_room_slug("bad/slug").is_err());
        assert!(validate_room_slug(&"a".repeat(MAX_ROOM_SLUG_LEN + 1)).is_err());
    }

    #[test]
    fn allowed_origin_matches_siwe_domain_and_rejects_untrusted_origins() {
        assert!(is_allowed_origin("https://erdmko.dev"));
        assert!(is_allowed_origin("https://erdmko.dev:443"));
        assert!(is_allowed_origin("https://chat.erdmko.dev"));
        assert!(is_allowed_origin("https://chat.erdmko.dev:443"));
        assert!(is_allowed_origin("http://chat.localhost:8080"));
        assert!(is_allowed_origin("https://localhost:8443"));
        assert!(is_allowed_origin("http://127.0.0.1:54321"));
        assert!(!is_allowed_origin("https://evil.example"));
        assert!(!is_allowed_origin("erdmko.dev"));
        assert!(!is_allowed_origin("ws://erdmko.dev"));
    }

    #[test]
    fn call_signaling_client_and_server_frames_round_trip() {
        use crate::generated::chat::{
            ClientCallAccept, ClientCallCancel, ClientCallDecline, ClientCallInitiate,
        };

        let target = "0x2222222222222222222222222222222222222222";
        let caller = "0x1111111111111111111111111111111111111111";

        let init_buf = ClientFrame {
            payload: Some(client_frame::Payload::CallInitiate(ClientCallInitiate {
                request_id: "c-init".to_string(),
                target_wallet: target.to_string(),
            })),
        }
        .encode_to_vec();
        match parse_client_event(&init_buf).unwrap() {
            ClientEvent::CallInitiate {
                request_id,
                target_wallet,
            } => {
                assert_eq!(request_id.as_deref(), Some("c-init"));
                assert_eq!(target_wallet, target);
            }
            _ => panic!("expected CallInitiate"),
        }

        let accept_buf = ClientFrame {
            payload: Some(client_frame::Payload::CallAccept(ClientCallAccept {
                request_id: "c-acc".to_string(),
                call_id: 42,
            })),
        }
        .encode_to_vec();
        match parse_client_event(&accept_buf).unwrap() {
            ClientEvent::CallAccept {
                request_id,
                call_id,
            } => {
                assert_eq!(request_id.as_deref(), Some("c-acc"));
                assert_eq!(call_id, 42);
            }
            _ => panic!("expected CallAccept"),
        }

        let decline_buf = ClientFrame {
            payload: Some(client_frame::Payload::CallDecline(ClientCallDecline {
                request_id: "c-dec".to_string(),
                call_id: 42,
            })),
        }
        .encode_to_vec();
        match parse_client_event(&decline_buf).unwrap() {
            ClientEvent::CallDecline {
                request_id,
                call_id,
            } => {
                assert_eq!(request_id.as_deref(), Some("c-dec"));
                assert_eq!(call_id, 42);
            }
            _ => panic!("expected CallDecline"),
        }

        let cancel_buf = ClientFrame {
            payload: Some(client_frame::Payload::CallCancel(ClientCallCancel {
                request_id: "c-can".to_string(),
                call_id: 42,
            })),
        }
        .encode_to_vec();
        match parse_client_event(&cancel_buf).unwrap() {
            ClientEvent::CallCancel {
                request_id,
                call_id,
            } => {
                assert_eq!(request_id.as_deref(), Some("c-can"));
                assert_eq!(call_id, 42);
            }
            _ => panic!("expected CallCancel"),
        }

        let ringing =
            ServerFrame::decode(call_ringing_payload(Some("c-init"), 42, target).as_slice())
                .unwrap();
        match ringing.payload.unwrap() {
            server_frame::Payload::CallRinging(r) => {
                assert_eq!(r.request_id, "c-init");
                assert_eq!(r.call_id, 42);
                assert_eq!(r.target_wallet, target);
            }
            _ => panic!("expected CallRinging"),
        }

        let incoming = ServerFrame::decode(call_incoming_payload(42, caller).as_slice()).unwrap();
        match incoming.payload.unwrap() {
            server_frame::Payload::CallIncoming(i) => {
                assert_eq!(i.call_id, 42);
                assert_eq!(i.caller_wallet, caller);
            }
            _ => panic!("expected CallIncoming"),
        }

        let accepted = ServerFrame::decode(
            call_accepted_payload(
                Some("c-acc"),
                42,
                "0123456789abcdef0123456789abcdef",
                caller,
            )
            .as_slice(),
        )
        .unwrap();
        match accepted.payload.unwrap() {
            server_frame::Payload::CallAccepted(a) => {
                assert_eq!(a.request_id, "c-acc");
                assert_eq!(a.call_id, 42);
                assert_eq!(a.room_slug, "0123456789abcdef0123456789abcdef");
                assert_eq!(a.peer_wallet, caller);
            }
            _ => panic!("expected CallAccepted"),
        }

        let reasons = [
            CallEndReason::Unspecified,
            CallEndReason::Declined,
            CallEndReason::Canceled,
            CallEndReason::Timeout,
            CallEndReason::Busy,
            CallEndReason::Offline,
            CallEndReason::HandledElsewhere,
            CallEndReason::NotRegistered,
        ];
        for reason in reasons {
            let ended =
                ServerFrame::decode(call_ended_payload(Some("c-end"), 42, reason).as_slice())
                    .unwrap();
            match ended.payload.unwrap() {
                server_frame::Payload::CallEnded(e) => {
                    assert_eq!(e.request_id, "c-end");
                    assert_eq!(e.call_id, 42);
                    assert_eq!(e.reason(), reason);
                    assert_eq!(e.message, call_end_reason_message(reason));
                    if reason == CallEndReason::HandledElsewhere {
                        assert!(e.message.is_empty());
                    } else {
                        assert!(!e.message.is_empty());
                    }
                }
                _ => panic!("expected CallEnded"),
            }
        }
    }
}
