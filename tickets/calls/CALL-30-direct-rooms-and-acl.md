---
title: "Private 1-on-1 Room Creation and Closed-Room ACL Enforcement"
ticket: "CALL-30"
status: "planned"
draft: false
weight: 30
---

# CALL-30 Private 1-on-1 Room Creation and Closed-Room ACL Enforcement

**Priority: P0. Privacy and access control for closed (`private`) rooms.**

## Depends on

- [CALL-20](CALL-20-per-user-storage-quotas-and-room-model.md)

## Goal

Provide atomic server-side lookup/creation of closed (`private`) 1-on-1 rooms (two members in `room_members`, no admin roles) and enforce strict `room_members` ACL across HTTP page loads and WebSocket `ClientJoin` so non-members cannot enter any closed room.

## Scope

### 1. Private 1-on-1 room lookup & creation (`server/src/chat/db.rs`)
- Implement `get_or_create_private_pair_room(conn, wallet_1, wallet_2) -> ChatResult<String>`:
  - Normalize both wallet addresses and reject `wallet_1 == wallet_2`.
  - Inside a single SQLite transaction:
    - Query for an existing closed room (`r.visibility = 'private'`) whose exact member set in `room_members` is `{wallet_1, wallet_2}` (`COUNT(*) = 2` with both wallets present). *(When the future Room Roles & Moderation epic adds a separate `room_admins` table, this query will simply exclude rooms that have admins so managed private rooms stay distinct from immutable 1-on-1 rooms.)*
    - If found, return its `slug`.
    - Otherwise generate a cryptographically random URL-safe slug (e.g. `p-<16 hex chars>`), insert into `rooms (slug, visibility)` with `'private'`, and insert both wallets into `room_members`.
- Add helper `check_room_access(conn, room_slug, wallet_address) -> ChatResult<RoomAccess>`:
  - If the room does not exist yet or `visibility == 'public'`: return `RoomAccess::Public`.
  - If `visibility == 'private'` and `wallet_address` is in `room_members`:
    - Return `RoomAccess::PrivateMember { peer_nickname }` (resolving the other member's nickname from `wallet_profiles` when member count is 2).
  - If `visibility == 'private'` and `wallet_address` is **not** in `room_members`:
    - Return `RoomAccess::Forbidden`.

### 2. HTTP & WebSocket ACL enforcement
- **`GET /chat/{room_id}` (`server/src/pages/chat/mod.rs`):**
  - After verifying active paid session, run `check_room_access(&conn, &room, &wallet)`.
  - If `Forbidden`, return `403 Forbidden` (do not render the room page or leak room metadata).
  - If `PrivateMember`, pass `is_private_room = true` and optional `peer_nickname` into the Tera template context (`chat.html`) so 1-on-1 rooms render a human-friendly title.
- **`ChatWs::on_join` (`server/src/chat/messaging_actor.rs`):**
  - Before creating/joining the room or returning `ServerHistory`, run `check_room_access(&conn, &room_slug, &self.sender_id)`.
  - If `Forbidden`, send `ServerError { code: "FORBIDDEN", message: "You do not have access to this room." }` and do **not** register the socket in `rooms[room_slug]` or `self.joined_rooms`.

### 3. Voice busy helper
- Reuse `crate::voice::is_user_in_voice(wallet)` (added in `CALL-10`) for `CALL-50` busy detection.
- No hardcoded 2-person voice cap is needed: closed 1-on-1 rooms enforce membership at room-join ACL.

## Implementation Areas

- `server/src/chat/db.rs`
- `server/src/chat/service.rs`
- `server/src/chat/messaging_actor.rs`
- `server/src/pages/chat/mod.rs`
- `server/templates/chat.html`

## Tests and Acceptance

- [ ] `get_or_create_private_pair_room(alice, bob)` and `get_or_create_private_pair_room(bob, alice)` return the exact same `private` room slug idempotently with both wallets in `room_members`.
- [ ] Self-room creation `(alice, alice)` is rejected.
- [ ] Alice and Bob can load `GET /chat/{slug}` and complete `ClientJoin`; Charlie (another active paid wallet) receives `403 Forbidden` on HTTP and `FORBIDDEN` on `ClientJoin`.
- [ ] `bazel test //...` passes.
