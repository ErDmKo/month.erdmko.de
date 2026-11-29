---
title: "Flexible Room-Less User-Scoped WebSocket and Per-User Connection Registry"
ticket: "CALL-10"
status: "completed"
draft: false
weight: 10
---

# CALL-10 Flexible Room-Less User-Scoped WebSocket and Per-User Connection Registry

**Priority: P0. Core architectural foundation for direct 1-on-1 calls and per-user scaling.**

## Depends on

- [AUTH-60](../auth/AUTH-60-authorized-room-broadcasts.md) (completed)

## Goal

Decouple the chat WebSocket from a fixed URL `room_slug` so authenticated, paid users connect once to `GET /ws/chat` as a **user session**, scale connection tracking and limits **per user (`wallet_address`)**, and dynamically join or leave **multiple rooms in parallel** (`1 WebSocket ↔ N rooms`) using a hybrid **slug-on-join → internal numeric `int64 room_id` post-join** protocol.

## Problem & Architectural Motivation

Today, WebSocket connections are bound to a single room for their entire lifetime:

- Endpoint `GET /ws/chat/{room_id}` (`server/src/pages/chat/mod.rs`) hard-wires a single `room_id: String` into `ChatWs` (`server/src/pages/chat/chat_actor.rs`) at upgrade time.
- `RoomRegistry<ChatWs>` (`server/src/chat/service.rs`) tracks a flat `open_connections: Vec<Addr<A>>` against a single global `MAX_OPEN_CONNECTIONS = 100` cap and maps `rooms: HashMap<String, Vec<Addr<A>>>`. It has no `wallet_address` index, no per-user connection limit, and no way to check if a user is online or push a frame to a user across tabs.
- `ClientJoin` still accepts a legacy `nickname` field even though nicknames are now owned and persisted in `wallet_profiles.nickname` during auth/payment onboarding.
- Because a room is required to open a WebSocket, users browsing `/chat` have no live connection at all and cannot receive incoming calls or user-level events.

### Hybrid Room Identifier Design (`room_slug` on Join → `int64 room_id` Everywhere After)

- **URLs & `ClientJoin` use `room_slug` (`string`):** Human-readable URLs (`/chat/general`) stay intact, and clients cannot enumerate or guess numeric IDs to join rooms.
- **`ServerJoined` returns both `room_slug` and the immutable internal `int64 room_id`** (`rooms.id` in SQLite).
- **All post-join frames & in-memory registries use `int64 room_id`:**
  - Eliminates repeated `JOIN rooms` / `SELECT id FROM rooms WHERE slug = ?1` SQL lookups on every message, delete, upload, and download.
  - Keeps in-memory Rust maps (`UserConnectionRegistry.rooms`, `ChatWs.joined_rooms`, `VOICE_REGISTRY`, `VOICE_GST`) allocation-free (`i64` is `Copy`) and compact on the wire (1–2 byte Protobuf varint).
  - Makes future room slug renames safe without breaking live WebSocket subscriptions or active voice pipelines.

## Scope

### 1. Protobuf protocol update (`contracts/chat/chat.proto`)
- `ClientJoin`: remove legacy `nickname` and replace field `2` with `string room_slug = 2;`. Server resolves the user's nickname exclusively from `wallet_profiles.nickname`.
- `ServerJoined`: add `string room_slug = 4;` and `int64 room_id = 5;`.
- Add `ClientLeaveRoom { string request_id = 1; int64 room_id = 2; }` (field `13`) and `ServerLeftRoom { string request_id = 1; int64 room_id = 2; }` (field `15`).
- Tag all post-join room-scoped frames with `int64 room_id`:
  - Client → Server: `ClientMessage`, `ClientDelete`, `ClientUploadStart`, `ClientDownloadRequest`, `ClientVoiceJoin`, `ClientVoiceLeave`.
  - Server → Client: `ChatItem` (`int64 room_id = 2`), `ServerHistory`, `ServerDeleted`, `ServerUploadDone`, `ServerVoiceState`, `ServerVoiceError`.
- Keep `UploadChunk` / `ClientUploadEnd` keyed by `upload_id` (with `PendingUpload.room_id: i64` server-side) and keep `ClientVoiceOffer` / `ClientVoiceIce` / `ServerVoiceAnswer` / `ServerVoiceIce` connection-level (single active voice room per socket until `CALL-90`).
- Regenerate Rust (`prost`) and TypeScript (`@month/gen/chat`) bindings.

### 2. Per-user connection registry (`server/src/chat/service.rs`)
Evolve `RoomRegistry<A>` into `UserConnectionRegistry<A>` with two explicit indices:
- **User index:** `users: HashMap<String, Vec<Addr<A>>>` keyed by normalized `wallet_address` (`MAX_CONNECTIONS_PER_USER = 8`, global `MAX_OPEN_CONNECTIONS = 100`).
- **Room index:** `rooms: HashMap<i64, Vec<Addr<A>>>` keyed by `room_id: i64`.
- User-level routing helpers: `is_user_online`, `user_connections`, `other_user_connections`, `active_room_ids`.

### 3. Room-less WebSocket endpoint, multi-room `ChatWs` & safe single-voice-per-wallet
- Replace `GET /ws/chat/{room_id}` with `GET /ws/chat` in `server/src/pages/chat/mod.rs`.
- `ChatWs` holds `joined_rooms: HashSet<i64>` and monotonic `join_seq` / `left_room_seq` guards so concurrent `Join` and `LeaveRoom` calls never race via `JoinRoomReady`.
- Direct `room_id: i64` SQL queries in `server/src/chat/db.rs` (`insert_message_by_room_id`, `delete_message_by_id`, `get_recent_messages_by_room_id`) and `server/src/attachments/db.rs` (`is_message_owned_by_sender_in_room`, `get_attachment_data`).
- Enforce single active voice session per wallet (`VOICE_ALREADY_JOINED`), make GStreamer `RoomPipeline::add_participant` fallible (`Result`, preventing `VOICE_GST` mutex poisoning), and roll back `VoiceOfferFailed` cleanly.

### 4. Browser client update (`assets/js/chat/`)
- Open `${wsProtocol}//${ctx.location.host}/ws/chat` and send `ClientJoin { request_id, room_slug }`.
- Store `CHAT_UI_STATE_ROOM_SLUG` (from DOM) and `CHAT_UI_STATE_ROOM_ID` (populated from `ServerJoined`, reset to `0` on disconnect) in `ChatUiState`.
- Send/filter all post-join room frames by `room_id: number`, and surface `VOICE_ALREADY_JOINED` cleanly without wiping room voice participants.

## Implementation Areas

- `contracts/chat/chat.proto` (+ generated Rust/TS files via `npm run gen` / Bazel)
- `server/src/pages/chat/{mod.rs,chat_actor.rs,dispatch.rs}`
- `server/src/chat/{db.rs,service.rs,messaging_actor.rs,attachments_actor.rs}`
- `server/src/attachments/{db.rs,service.rs}`
- `server/src/voice/{mod.rs,service.rs,voice_actor.rs,gst/mod.rs}`
- `server/src/pages/chat/tests/`
- `assets/js/chat/` (`chat-ui/`, `messages/`, `attachments/`, `voice/`, `protocol/`, tests)
- `tests/e2e/pages/chat-onboarding.page.ts`

## Tests and Acceptance

- [x] Authenticated, paid client can connect to `GET /ws/chat` with no rooms joined, exchange `ClientPing` heartbeats, and remain connected.
- [x] Unjoined client (or client sending a `room_id` it has not joined) attempting `ClientMessage`, `ClientDelete`, upload/download, or voice join receives `NOT_IN_ROOM` without broadcasting.
- [x] `ClientJoin { room_slug }` resolves nickname from `wallet_profiles`, sends `ServerJoined { room_slug, room_id }` + `ServerHistory { room_id }`, and enables room actions.
- [x] A single WebSocket can join two rooms simultaneously (`room-a` and `room-b`), exchange isolated messages in each by `room_id`, and leave `room-a` via `ClientLeaveRoom { room_id }` while continuing to receive broadcasts in `room-b`.
- [x] Leaving a room cancels only that room's pending uploads and stops voice only if voice was active in that room.
- [x] `UserConnectionRegistry` tracks multiple tabs per wallet, enforces `MAX_CONNECTIONS_PER_USER`, and cleans up all subscribed rooms on disconnect or session revocation.
- [x] Duplicate voice join from a second tab of the same wallet returns `VOICE_ALREADY_JOINED` cleanly without panicking or poisoning GStreamer state.
- [x] Existing chat, attachments, voice, auth revocation, and E2E suites pass under `bazel test //...` and `npm run e2e`.

## Result

**Status: DONE**

### Implemented modules
- `contracts/chat/chat.proto` — hybrid protocol: `ClientJoin` takes `room_slug` (field `2`, replacing legacy `nickname`), `ServerJoined` returns both `room_slug` and `int64 room_id`, and all post-join room-scoped frames (`LeaveRoom`, `Message`, `Delete`, `UploadStart`, `DownloadRequest`, `History`, `ChatItem`, `Deleted`, `UploadDone`, `VoiceJoin`, `VoiceLeave`, `VoiceState`, `VoiceError`) carry `int64 room_id`.
- `server/src/chat/{db.rs,service.rs}` & `server/src/attachments/{db.rs,service.rs}` — direct `room_id: i64` SQLite queries (no `JOIN rooms` on messages/attachments), `UserConnectionRegistry` (`users` + `rooms: HashMap<i64, Vec<Addr>>`, `MAX_CONNECTIONS_PER_USER = 8`, `MAX_OPEN_CONNECTIONS = 100`), and per-room `PendingUpload` cancellation by `room_id`.
- `server/src/pages/chat/{mod.rs,chat_actor.rs,dispatch.rs}` & `server/src/chat/{messaging_actor.rs,attachments_actor.rs}` — room-less `GET /ws/chat`, `joined_rooms: HashSet<i64>`, `join_seq`/`left_room_seq` race protection via `JoinRoomReady`, and clean `ctx.stop()` on `CONNECTION_LIMIT_EXCEEDED`.
- `server/src/voice/{mod.rs,service.rs,voice_actor.rs,gst/mod.rs}` — `i64`-keyed `VOICE_REGISTRY` and `VOICE_GST`, single active voice session per wallet (`VOICE_ALREADY_JOINED`), fallible `RoomPipeline::add_participant` (`Result`), and `VoiceOfferFailed` rollback.
- `assets/js/chat/` & `tests/e2e/pages/chat-onboarding.page.ts` — `CHAT_UI_STATE_ROOM_SLUG` + `CHAT_UI_STATE_ROOM_ID`, `/ws/chat` connection, `room_id` routing/filtering, and user-friendly `VOICE_ALREADY_JOINED` handling.
- Verified with `bazel test //...` (16/16 targets) and `npm run e2e` (5/5 suites, 21/21 tests).
