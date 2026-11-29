---
title: "Server Call State Machine and CallRegistry"
ticket: "CALL-50"
status: "planned"
draft: false
weight: 50
---

# CALL-50 Server Call State Machine and CallRegistry

**Priority: P1. Core server-side call orchestration over `UserConnectionRegistry`.**

## Depends on

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md)
- [CALL-30](CALL-30-direct-rooms-and-acl.md)
- [CALL-40](CALL-40-call-signaling-protobuf-contract.md)

## Goal

Implement an in-memory `CallRegistry` and `ChatWs` call handlers that coordinate ringing, accept/decline/cancel, timeouts, simultaneous call glare, busy detection, multi-tab synchronization, and automatic 1-on-1 room creation.

## Scope

### 1. `CallRegistry` (`server/src/calls/` or `server/src/chat/calls.rs`)
Maintain process-wide active ringing calls (`LazyLock<CallRegistry>`):
- Record shape:
  - `call_id: String` (random URL-safe ID)
  - `caller_wallet: String`, `caller_nickname: String`
  - `callee_wallet: String`, `callee_nickname: String`
  - `caller_addr: Addr<ChatWs>` (originating tab for `request_id` responses)
  - `created_at: Instant`
- Enforce at most one active outgoing/incoming ringing call per wallet at a time.
- Add lightweight per-user anti-spam rate limiting on `ClientCallInitiate` (e.g. max 1 initiate per 5s toward the same target, or sliding window per caller).

### 2. Target resolution & `on_call_initiate`
- Verify active session + paid access (`verify_active_token`) and ensure caller has a registered nickname.
- Resolve `target_nickname` via `wallet_profiles` (case-normalized lowercase ASCII):
  - Unknown nickname or target without active paid access → `ServerError { code: "USER_NOT_FOUND" }` (or `CALL_END_REASON_OFFLINE` to avoid leaking subscription status).
  - Self-call (`target_wallet == self.sender_id`) → `ServerError { code: "VALIDATION_ERROR" }`.
- **Glare handling:** if there is already a `Ringing` call from `target_wallet` → `self.sender_id`, immediately accept it and transition both users to `ServerCallAccepted` with their shared direct room.
- **Presence & busy checks:**
  - If `!CHAT_ROOMS.is_user_online(&target_wallet)` → reply `ServerCallEnded { call_id: "", reason: OFFLINE }`.
  - If `crate::voice::is_user_in_voice(&target_wallet)` or target already has an active ringing call → reply `ServerCallEnded { call_id: "", reason: BUSY }`.
  - If caller already has an active ringing call or is already in voice → reject with `ServerError { code: "CALL_ALREADY_ACTIVE" }`.
- Otherwise register `Ringing` call:
  - Send `ServerCallRinging` to caller's tab(s).
  - Fan out `ServerCallIncoming` to all connected tabs of `target_wallet` via `UserConnectionRegistry`.
  - Spawn a timeout timer (`CALL_RING_TIMEOUT = 35s`): if still ringing when it fires, remove the call and send `ServerCallEnded { reason: TIMEOUT }` to both caller and callee tabs.

### 3. `on_call_accept`, `on_call_decline`, `on_call_cancel` & disconnect cleanup
- **`on_call_accept(request_id, call_id)`:**
  - Verify `self.sender_id == call.callee_wallet` and atomically remove the `Ringing` entry (prevents double-accept races across tabs).
  - On `CallAccept`, call `get_or_create_private_pair_room(&conn, &call.caller_wallet, &call.callee_wallet, now_unix)` (`CALL-30`) and send `ServerCallAccepted { call_id, room_slug, peer_wallet, peer_nickname }` to the accepting callee tab and to the caller's tab(s).
  - Send `ServerCallEnded { call_id, reason: HANDLED_ELSEWHERE }` to all *other* tabs of `callee_wallet` so they dismiss the incoming-call overlay.
- **`on_call_decline(request_id, call_id)`:**
  - Verify `self.sender_id == call.callee_wallet`, remove the `Ringing` entry.
  - Send `ServerCallEnded { call_id, reason: DECLINED }` to caller and `HANDLED_ELSEWHERE` to callee's other tabs.
- **`on_call_cancel(request_id, call_id)`:**
  - Verify `self.sender_id == call.caller_wallet`, remove the `Ringing` entry.
  - Send `ServerCallEnded { call_id, reason: CANCELED }` to callee's tabs and caller's other tabs.
- **Disconnect hook (`ChatWs::stopped`):**
  - If the caller closes their last open WS connection while a call is `Ringing`, automatically cancel the call and notify the callee with `CANCELED`.
  - If the callee closes their last open WS connection while a call is `Ringing`, end the call and notify the caller with `OFFLINE`.

## Implementation Areas

- `server/src/chat/calls.rs` (or `server/src/calls/`)
- `server/src/auth/db.rs` (helper `get_wallet_profile_by_nickname`)
- `server/src/pages/chat/chat_actor.rs` (`stopped()` hook)
- `server/src/pages/chat/dispatch.rs` (wire 4 call arms)
- `server/src/pages/chat/tests/calls.rs` (new)

## Tests and Acceptance

- [ ] Happy path: Alice initiates call to online Bob → Alice gets `ServerCallRinging`, Bob gets `ServerCallIncoming` → Bob accepts → both receive `ServerCallAccepted` with the same `dm-*` slug.
- [ ] Decline, cancel, timeout, offline, and busy (`is_user_in_voice` or already ringing) each produce the expected `CallEndReason` and clean up `CallRegistry`.
- [ ] Glare: Alice and Bob call each other concurrently → automatically matched into a single `ServerCallAccepted` with one `dm-*` room.
- [ ] Multi-tab callee: incoming call reaches both Bob tabs; accepting on Tab 1 sends `HANDLED_ELSEWHERE` to Tab 2.
- [ ] Caller closing their last WS while ringing cancels the call and notifies the callee.
- [ ] Only the intended caller/callee can cancel/accept/decline a `call_id` (3rd wallet is rejected).
- [ ] `bazel test //...` passes.
