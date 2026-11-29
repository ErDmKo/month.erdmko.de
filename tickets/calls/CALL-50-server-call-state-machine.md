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

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md) (completed)
- [CALL-30](CALL-30-direct-rooms-and-acl.md) (completed)
- [CALL-40](CALL-40-call-signaling-protobuf-contract.md) (completed)

## Goal

Implement an in-memory `CallRegistry` and `ChatWs` call handlers that coordinate wallet-first ringing, accept/decline/cancel, timeouts, simultaneous call glare, busy detection, multi-tab synchronization, and automatic 1-on-1 private room creation.

## Scope

### 1. `CallRegistry` (`server/src/chat/calls.rs` or `server/src/calls/`)
Maintain process-wide active ringing calls (`LazyLock<CallRegistry>`):
- Monotonic `next_call_id: u32` (wrapping non-zero, skipping active IDs).
- Record shape:
  - `call_id: u32`
  - `caller_wallet: String`
  - `callee_wallet: String`
  - `caller_addr: Addr<ChatWs>` (originating tab for `request_id` responses)
  - `created_at: Instant`
- Enforce at most one active outgoing/incoming ringing call per wallet at a time.
- Add lightweight per-user anti-spam rate limiting on `ClientCallInitiate` (e.g. max 1 initiate per 5s toward the same target, or sliding window per caller).

### 2. Target validation & `on_call_initiate`
- Verify active session + paid access (`verify_active_token`).
- Normalize `target_wallet` via `normalize_wallet_address`:
  - Malformed address or self-call (`target_wallet == self.sender_id`) → `ServerError { code: "VALIDATION_ERROR" }`.
- Check target registration / active paid access via `wallet_profiles`:
  - If target wallet has no active paid access → reply `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_NOT_REGISTERED }` (hook for future Wallet Invite epic).
- **Glare handling:** if there is already a `Ringing` call from `target_wallet` → `self.sender_id`, immediately accept it and transition both users to `ServerCallAccepted` with their shared private room (`get_or_create_private_pair_room`).
- **Presence & busy checks:**
  - If `!CHAT_ROOMS.is_user_online(&target_wallet)` → reply `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_OFFLINE }`.
  - If `crate::voice::is_user_in_voice(&target_wallet)` or target already has an active ringing call → reply `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_BUSY }`.
  - If caller already has an active ringing call or is already in voice → reject with `ServerError { code: "CALL_ALREADY_ACTIVE" }`.
- Otherwise register `Ringing` call:
  - Send `ServerCallRinging { request_id, call_id, target_wallet }` to caller's tab(s).
  - Fan out `ServerCallIncoming { call_id, caller_wallet }` to all connected tabs of `target_wallet` via `UserConnectionRegistry`.
  - Spawn a timeout timer (`CALL_RING_TIMEOUT = 35s`): if still ringing when it fires, remove the call and send `ServerCallEnded { call_id, reason: CALL_END_REASON_TIMEOUT }` to both caller and callee tabs.

### 3. `on_call_accept`, `on_call_decline`, `on_call_cancel` & disconnect cleanup
- **`on_call_accept(request_id, call_id)`:**
  - Verify `self.sender_id == call.callee_wallet` and atomically remove the `Ringing` entry (prevents double-accept races across tabs).
  - Call `get_or_create_private_pair_room(&mut conn, &call.caller_wallet, &call.callee_wallet)` (`CALL-30`) and send `ServerCallAccepted { request_id, call_id, room_slug, peer_wallet }` to the accepting callee tab and to the caller's tab(s).
  - Send `ServerCallEnded { call_id, reason: CALL_END_REASON_HANDLED_ELSEWHERE }` to all *other* tabs of `callee_wallet` so they dismiss the incoming-call overlay.
- **`on_call_decline(request_id, call_id)`:**
  - Verify `self.sender_id == call.callee_wallet`, remove the `Ringing` entry.
  - Send `ServerCallEnded { call_id, reason: CALL_END_REASON_DECLINED }` to caller and `CALL_END_REASON_HANDLED_ELSEWHERE` to callee's other tabs.
- **`on_call_cancel(request_id, call_id)`:**
  - Verify `self.sender_id == call.caller_wallet`, remove the `Ringing` entry.
  - Send `ServerCallEnded { call_id, reason: CALL_END_REASON_CANCELED }` to callee's tabs and caller's other tabs.
- **Disconnect hook (`ChatWs::stopped`):**
  - If the caller closes their last open WS connection while a call is `Ringing`, automatically cancel the call and notify the callee with `CALL_END_REASON_CANCELED`.
  - If the callee closes their last open WS connection while a call is `Ringing`, end the call and notify the caller with `CALL_END_REASON_OFFLINE`.

## Implementation Areas

- `server/src/chat/calls.rs` (or `server/src/calls/`)
- `server/src/pages/chat/chat_actor.rs` (`stopped()` hook)
- `server/src/pages/chat/dispatch.rs` (wire 4 call arms)
- `server/src/pages/chat/tests/calls.rs` (new)

## Tests and Acceptance

- [ ] Happy path: Alice initiates call to online Bob (`target_wallet`) → Alice gets `ServerCallRinging`, Bob gets `ServerCallIncoming` → Bob accepts → both receive `ServerCallAccepted` with the same private room `slug`.
- [ ] Unregistered/unpaid target wallet returns `CALL_END_REASON_NOT_REGISTERED`; decline, cancel, timeout, offline, and busy (`is_user_in_voice` or already ringing) each produce the expected `CallEndReason` and clean up `CallRegistry`.
- [ ] Glare: Alice and Bob call each other concurrently → automatically matched into a single `ServerCallAccepted` with one private room.
- [ ] Multi-tab callee: incoming call reaches both Bob tabs; accepting on Tab 1 sends `CALL_END_REASON_HANDLED_ELSEWHERE` to Tab 2.
- [ ] Caller closing their last WS while ringing cancels the call and notifies the callee.
- [ ] Only the intended caller/callee can cancel/accept/decline a `call_id` (3rd wallet is rejected).
- [ ] `bazel test //...` passes.
