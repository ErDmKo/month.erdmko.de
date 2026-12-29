---
title: "Server Call State Machine and CallRegistry"
ticket: "CALL-50"
status: "completed"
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

Implement a strictly bounded in-memory `CallRegistry`, persistent SQLite post-decline call bans (`call_decline_bans`), and `ChatWs` call handlers that coordinate wallet-first ringing, accept/decline/cancel, timeouts, simultaneous call glare, busy detection, multi-tab synchronization, and automatic 1-on-1 private room creation.

## Scope

### 1. Persistent 1-hour post-decline ban (`server/src/chat/db.rs`)
Persist post-decline cooldowns in SQLite so they survive restarts and do not grow RAM:
```sql
CREATE TABLE IF NOT EXISTS call_decline_bans (
    caller_wallet TEXT NOT NULL,
    callee_wallet TEXT NOT NULL,
    expires_at    INTEGER NOT NULL,
    PRIMARY KEY (caller_wallet, callee_wallet)
);
CREATE INDEX IF NOT EXISTS idx_call_decline_bans_expires_at
    ON call_decline_bans(expires_at);
```
- **Flat 1-hour ban (no progressive backoff):** whenever `callee_wallet` declines a call from `caller_wallet` (`ClientCallDecline`), upsert `(caller_wallet, callee_wallet, now_unix + 3600)` and lazily prune expired rows (`DELETE FROM call_decline_bans WHERE expires_at <= now_unix`).
- **Reverse-call auto-clear:** if `callee_wallet` later initiates a call back to `caller_wallet`, delete `(caller_wallet, callee_wallet)` from `call_decline_bans`.
- **Silent enforcement:** while active, any new `ClientCallInitiate` from `caller_wallet` to `callee_wallet` is rejected with `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_DECLINED }` **before** online/busy checks (so the callee is never disturbed and their online presence is not leaked).

### 2. Bounded in-memory `CallRegistry<T>` (`server/src/chat/calls.rs`)
Maintain process-wide active ringing calls (`LazyLock<CallRegistry<Addr<ChatWs>>>`) with strict RAM ceilings (`< 250 KB` worst-case):
- Monotonic `next_call_id: u32` (wrapping non-zero, skipping active IDs).
- Record shape (`ActiveCall<T>`):
  - `call_id: u32`
  - `caller_wallet: String`
  - `callee_wallet: String`
  - `caller_origin: T` (`Addr<ChatWs>` — the single active tab that initiated the call)
  - `created_at: Instant`
- Enforce at most one active outgoing/incoming ringing call per wallet at a time (`wallet_call: HashMap<String, u32>`).
- **Hard memory ceilings & overflow handling (checked *before* inserting):**
  - `MAX_ACTIVE_RINGING_CALLS = 64`: lazily purge stale calls older than `ring_timeout`; check glare **before** capacity (since glare removes an entry); if still at capacity, do not insert, log `warn!`, and reject with `ServerError { code: "CALL_CAPACITY_EXCEEDED" }`.
  - `MAX_RATE_LIMIT_ENTRIES = 1024` for the per-caller burst sliding window (`5` `ClientCallInitiate` attempts per `60s`): lazily prune expired windows; if a new wallet arrives and the table is still full, **fail closed** (do not insert, do not evict existing records), log `warn!`, and reject with `ServerError { code: "RATE_LIMITED" }`.

### 3. Target validation & `on_call_initiate` (`server/src/chat/calls_actor.rs`)
- Verify active session + paid access (`verify_active_token`).
- Normalize `target_wallet` via `normalize_wallet_address`:
  - Malformed address or self-call (`target_wallet == self.sender_id`) → `ServerError { code: "VALIDATION_ERROR" }`.
- Check per-caller burst rate limit (`5` per `60s`, bounded table) → `ServerError { code: "RATE_LIMITED" }`.
- Check target registration / active paid access via `wallet_profiles`:
  - If target wallet has no active paid access → reply `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_NOT_REGISTERED }` (hook for future Wallet Invite epic).
- **Clear reverse decline ban:** if `self.sender_id` previously declined `target_wallet`, calling `target_wallet` back clears `(target_wallet, self.sender_id)` in `call_decline_bans`.
- **Post-decline ban check:** if `(self.sender_id, target_wallet)` has an active 1-hour ban in `call_decline_bans` → immediately reply `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_DECLINED }` without ringing `target_wallet` or leaking online/busy state.
- **Caller voice check:** if `crate::voice::is_user_in_voice(&self.sender_id)` → reject with `ServerError { code: "CALL_ALREADY_ACTIVE" }`.
- **Glare handling:** if there is already a `Ringing` call from `target_wallet` → `self.sender_id`, atomically consume it, call `get_or_create_private_pair_room`, send `ServerCallAccepted` to the initiating tab and `existing.caller_origin`, and dismiss any other tabs of `self.sender_id` with `CALL_END_REASON_HANDLED_ELSEWHERE`.
- **Presence, busy & capacity checks:**
  - Caller already in a ringing call → `ServerError { code: "CALL_ALREADY_ACTIVE" }`.
  - `!CHAT_ROOMS.is_user_online(&target_wallet)` → `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_OFFLINE }`.
  - `crate::voice::is_user_in_voice(&target_wallet)` or target already has an active ringing call → `ServerCallEnded { request_id, call_id: 0, reason: CALL_END_REASON_BUSY }`.
  - `calls.len() >= MAX_ACTIVE_RINGING_CALLS` → `ServerError { code: "CALL_CAPACITY_EXCEEDED" }`.
- Otherwise register `Ringing` call:
  - Send `ServerCallRinging { request_id, call_id, target_wallet }` **only** to `caller_origin` (the active calling tab).
  - Fan out `ServerCallIncoming { call_id, caller_wallet }` to all connected tabs of `target_wallet` via `UserConnectionRegistry`.
  - Spawn a timeout timer (`CALL_RING_TIMEOUT = 35s`): if still ringing when it fires, remove the call and send `ServerCallEnded { call_id, reason: CALL_END_REASON_TIMEOUT }` to `caller_origin` and all callee tabs.

### 4. `on_call_accept`, `on_call_decline`, `on_call_cancel` & active-tab disconnect cleanup
- **`on_call_accept(request_id, call_id)`:**
  - Verify `self.sender_id == call.callee_wallet` (`FORBIDDEN` for other wallets, `CALL_NOT_FOUND` if missing) and atomically remove the `Ringing` entry (prevents double-accept races across tabs).
  - Call `get_or_create_private_pair_room(&mut conn, &call.caller_wallet, &call.callee_wallet)` (`CALL-30`).
    - If room creation fails, abort the call cleanly and notify both `caller_origin` and callee tabs.
  - Send `ServerCallAccepted { request_id, call_id, room_slug, peer_wallet }` to the accepting callee tab and to `call.caller_origin`.
  - Send `ServerCallEnded { call_id, reason: CALL_END_REASON_HANDLED_ELSEWHERE }` to all *other* tabs of `callee_wallet` so they dismiss the incoming-call overlay.
- **`on_call_decline(request_id, call_id)`:**
  - Verify `self.sender_id == call.callee_wallet`, atomically remove the `Ringing` entry, and record the 1-hour ban for `(call.caller_wallet, call.callee_wallet)` in SQLite `call_decline_bans`.
  - Send `ServerCallEnded { call_id, reason: CALL_END_REASON_DECLINED }` to `call.caller_origin` and to the declining callee tab, and `CALL_END_REASON_HANDLED_ELSEWHERE` to callee's other tabs.
- **`on_call_cancel(request_id, call_id)`:**
  - Verify `self.sender_id == call.caller_wallet`, atomically remove the `Ringing` entry.
  - Send `ServerCallEnded { call_id, reason: CALL_END_REASON_CANCELED }` to the canceling caller tab (and `caller_origin` if different) and to all callee tabs.
- **Active-tab disconnect hook (`ChatWs::stopped`, `close_for_revoked_access`, heartbeat timeout):**
  - **Caller side (originating tab owns the call):** if the disconnecting `Addr<ChatWs>` is `call.caller_origin`, **immediately cancel the entire call** even if the caller has other open tabs, and notify all callee tabs with `CALL_END_REASON_CANCELED`. Closing a non-originating caller tab leaves the call untouched.
  - **Callee side:** if the callee closes their **last** open WS connection (`!CHAT_ROOMS.is_user_online(&self.sender_id)`) while a call is `Ringing`, end the call and notify `call.caller_origin` with `CALL_END_REASON_OFFLINE`.

## Implementation Areas

- `server/src/chat/db.rs` (`call_decline_bans` schema + helpers)
- `server/src/chat/calls.rs` (`CallRegistry<T>` + unit tests)
- `server/src/chat/calls_actor.rs` (`ChatWs` call handlers + timer + disconnect hook)
- `server/src/chat/mod.rs`
- `server/src/pages/chat/chat_actor.rs` (disconnect hooks)
- `server/src/pages/chat/dispatch.rs` (wire 4 call arms)
- `server/src/pages/chat/tests/calls.rs` (new)

## Tests and Acceptance

- [x] Happy path: Alice initiates call to online Bob (`target_wallet`) → Alice's calling tab gets `ServerCallRinging`, Bob gets `ServerCallIncoming` → Bob accepts → both receive `ServerCallAccepted` with the same private room `slug` (and both can join it while a 3rd wallet gets `FORBIDDEN`).
- [x] Unregistered/unpaid target wallet returns `CALL_END_REASON_NOT_REGISTERED`; decline, cancel, timeout, offline, and busy (`is_user_in_voice` or already ringing) each produce the expected `CallEndReason` and clean up `CallRegistry`.
- [x] Persistent 1-hour post-decline ban (`call_decline_bans`): after Bob declines Alice, Alice's repeated call is silently rejected with `CALL_END_REASON_DECLINED` without ringing Bob; if Bob calls Alice back, the ban is cleared (and SQLite expiry/pruning is unit-tested).
- [x] Bounded memory ceilings: `MAX_ACTIVE_RINGING_CALLS` rejects overflow with `CALL_CAPACITY_EXCEEDED` (while glare still succeeds), and per-caller burst limit / `MAX_RATE_LIMIT_ENTRIES` fail closed with `RATE_LIMITED`.
- [x] Glare: Alice and Bob call each other concurrently → automatically matched into a single `ServerCallAccepted` with one private room.
- [x] Multi-tab callee: incoming call reaches both Bob tabs; accepting on Tab 1 sends `CALL_END_REASON_HANDLED_ELSEWHERE` to Tab 2; duplicate accept on Tab 2 gets `CALL_NOT_FOUND`.
- [x] Active-tab disconnect: closing Alice's originating calling tab immediately cancels the call and notifies Bob even when Alice has a second tab open; closing Alice's second (non-calling) tab keeps the call alive; closing Bob's last WS notifies Alice with `OFFLINE`.
- [x] Only the intended caller/callee can cancel/accept/decline a `call_id` (3rd wallet gets `FORBIDDEN`).
- [x] `bazel test //...` passes.

## Result

**Status: DONE**

### Implemented modules
- `server/src/chat/db.rs` — added idempotent `call_decline_bans(caller_wallet, callee_wallet, expires_at)` schema + `idx_call_decline_bans_expires_at`, plus `record_call_decline_ban`, `has_active_call_decline_ban`, `clear_call_decline_ban`, and unit tests.
- `server/src/chat/calls.rs` — generic bounded `CallRegistry<T>` (`MAX_ACTIVE_RINGING_CALLS = 64`, `MAX_INITIATES_PER_WINDOW = 5` / `60s`, fail-closed `MAX_RATE_LIMIT_ENTRIES = 1024`), monotonic non-zero `u32` ID allocation, glare matching before capacity checks, role checks, active-origin disconnect semantics, and unit tests.
- `server/src/chat/calls_actor.rs`, `server/src/pages/chat/dispatch.rs`, `server/src/pages/chat/chat_actor.rs` — wired all 4 call signaling frames, 35s ring timeout timer, private room creation via `get_or_create_private_pair_room`, multi-tab fan-out / `HANDLED_ELSEWHERE`, and disconnect cleanup in `stopped()`, `close_for_revoked_access()`, and heartbeat timeout.
- `server/src/pages/chat/tests/calls.rs` & `helpers.rs` — 8 WebSocket integration tests covering happy path + ACL, `NOT_REGISTERED`/`OFFLINE`/`BUSY`/`CALL_ALREADY_ACTIVE`, persistent 1-hour decline ban + reverse-call clear, timeout, glare, multi-tab accept, active-tab disconnect, authorization, validation, and burst rate limiting.
