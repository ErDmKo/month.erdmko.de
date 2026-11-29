---
title: "Private 1-on-1 Room Creation and Closed-Room ACL Enforcement"
ticket: "CALL-30"
status: "completed"
draft: false
weight: 30
---

# CALL-30 Private 1-on-1 Room Creation and Closed-Room ACL Enforcement

**Priority: P0. Privacy and access control for closed (`private`) rooms.**

## Depends on

- [CALL-20](CALL-20-per-user-storage-quotas-and-room-model.md) (completed)

## Goal

Provide atomic server-side lookup/creation of closed (`private`) 1-on-1 rooms (two members in `room_members`, no admin roles, clean random slugs without any prefix), expose private rooms under a dedicated `/chat/private/{room_id}` HTTP route namespace with a custom `403 Forbidden` HTML page, and enforce strict `room_members` ACL across HTTP page loads and WebSocket `ClientJoin` so non-members cannot enter any closed room.

## Scope

### 1. Private 1-on-1 room lookup & creation (`server/src/chat/db.rs`)
- Implement `get_or_create_private_pair_room(conn, wallet_1, wallet_2) -> ChatResult<PrivateRoom>`:
  - Normalize both wallet addresses and reject `wallet_1 == wallet_2`.
  - Inside a single `BEGIN IMMEDIATE` SQLite transaction:
    - Query for an existing closed room (`r.visibility = 'private'`) whose exact member set in `room_members` is `{wallet_1, wallet_2}` (`COUNT(*) = 2` with both wallets present). *(When the future Room Roles & Moderation epic adds a separate `room_admins` table, this query will simply exclude rooms that have admins so managed private rooms stay distinct from immutable 1-on-1 rooms.)*
    - If found, return `PrivateRoom { id, slug }`.
    - Otherwise generate a cryptographically random 32-hex-char (128-bit) URL-safe slug (no prefix), insert into `rooms (slug, visibility)` with `'private'`, insert both wallets into `room_members`, enforce protected room storage limits, and return `PrivateRoom { id, slug }`.
- Add helper `check_room_access(conn, room_slug, wallet_address) -> ChatResult<RoomAccess>`:
  - If the room does not exist yet or `visibility == 'public'`: return `RoomAccess::Public`.
  - If `visibility == 'private'` and `wallet_address` is in `room_members`:
    - Return `RoomAccess::PrivateMember { room_id, peer_nickname }` (resolving the other member's nickname from `wallet_profiles` when member count is 2).
  - If `visibility == 'private'` and `wallet_address` is **not** in `room_members`:
    - Return `RoomAccess::Forbidden`.

### 2. Separate HTTP route namespace & custom `403` page (`server/src/pages/`)
- Add `render_with_status` in `server/src/pages/utils.rs` and custom styled `server/templates/chat_forbidden.html` (extending `inner.html`, `noindex, nofollow`, clear explanation and button back to `/chat`).
- **`GET /chat/{room_id}` (`server/src/pages/chat/mod.rs`) — public rooms only:**
  - Unauthenticated / unpaid → `303 SeeOther` → `/chat?room={slug}` (existing behavior).
  - Authenticated & paid → run `check_room_access(&conn, &room, &wallet)`:
    - `Public` → render `chat.html` (`is_private_room = false`).
    - `PrivateMember` or `Forbidden` → render `chat_forbidden.html` with HTTP `403 Forbidden` (private rooms are not served on the public route).
- **`GET /chat/private/{room_id}` (`server/src/pages/chat/mod.rs`, registered in `server/src/main.rs`) — private rooms only:**
  - Unauthenticated / unpaid → `303 SeeOther` → `/chat`.
  - Authenticated & paid → run `check_room_access(&conn, &room, &wallet)`:
    - **Only** `PrivateMember { peer_nickname, .. }` → render `chat.html` with `is_private_room = true` and `peer_nickname` (rendering `Direct chat with <peer_nickname>` instead of the raw slug).
    - `Forbidden` or `Public` (non-existent or public slug) → render `chat_forbidden.html` with HTTP `403 Forbidden` (never auto-creates rooms and never leaks room existence).
- **`assets/js/chat/chat-ui/init.ts`:**
  - When a session is missing/revoked on `/chat/private/...`, redirect to `/chat` instead of `/chat?room={slug}`.

### 3. WebSocket ACL enforcement (`server/src/chat/messaging_actor.rs`)
- In `ChatWs::on_join`:
  - Before creating/joining the room or returning `ServerHistory`, run `check_room_access(&conn, &room_slug, &self.sender_id)`.
  - If `Forbidden`, send `ServerError { code: "FORBIDDEN", message: "You do not have access to this room." }` and do **not** register the socket in `CHAT_ROOMS` or `self.joined_rooms`.

### 4. Voice busy helper
- Reuse `crate::voice::is_user_in_voice(wallet)` (added in `CALL-10`) for `CALL-50` busy detection.
- No hardcoded 2-person voice cap is needed: closed 1-on-1 rooms enforce membership at room-join ACL.

## Implementation Areas

- `server/src/chat/db.rs`
- `server/src/chat/messaging_actor.rs`
- `server/src/pages/utils.rs`
- `server/src/pages/chat/mod.rs`
- `server/src/main.rs`
- `server/templates/chat.html`
- `server/templates/chat_forbidden.html` (new)
- `assets/css/style.css`
- `assets/js/chat/chat-ui/init.ts`

## Tests and Acceptance

- [x] `get_or_create_private_pair_room(alice, bob)` and `get_or_create_private_pair_room(bob, alice)` return the exact same `private` room (`id` and prefix-free random hex `slug`) idempotently with both wallets in `room_members`.
- [x] Self-room creation `(alice, alice)` is rejected.
- [x] Alice and Bob can load `GET /chat/private/{slug}` (200 OK with peer nickname in header) and complete `ClientJoin`; Charlie (another active paid wallet) receives custom HTML `403 Forbidden` on `GET /chat/private/{slug}` (and on `GET /chat/{slug}`) and `FORBIDDEN` on `ClientJoin`.
- [x] Non-existent or public slugs on `GET /chat/private/{slug}` return custom HTML `403 Forbidden` without creating a room; anonymous requests to `GET /chat/private/{slug}` redirect `303 → /chat`.
- [x] `bazel test //...` and `npm run e2e` pass.

## Result

**Status: DONE**

### Implemented modules
- `server/src/chat/db.rs` — added `PrivateRoom`, `RoomAccess`, `ROOM_VISIBILITY_PUBLIC` / `ROOM_VISIBILITY_PRIVATE`, atomic `BEGIN IMMEDIATE` `get_or_create_private_pair_room` (prefix-free 32-hex-char 128-bit random slugs, order-independent lookup, self-room rejection, protected room eviction), and `check_room_access` (resolving 1-on-1 `peer_nickname` from `wallet_profiles`).
- `server/src/pages/utils.rs`, `server/templates/chat_forbidden.html`, `server/templates/chat.html`, `assets/css/style.css` — added `render_with_status`, custom styled `403 Forbidden` HTML page (`chat_forbidden.html`), `a.chat__button` styling, and private-room heading (`Direct chat with <peer_nickname>`).
- `server/src/pages/chat/mod.rs` & `server/src/main.rs` — separated HTTP namespaces: `GET /chat/private/{room_id}` (private members only; anonymous redirects `303 → /chat`; non-members, unknown slugs, and public slugs return `403 Forbidden` without creating rooms) and `GET /chat/{room_id}` (public rooms only; private slugs return `403 Forbidden`).
- `server/src/chat/messaging_actor.rs` — enforced `check_room_access` in `ChatWs::on_join` (rejecting non-members with `FORBIDDEN` before joining or returning `ServerHistory`).
- `assets/js/chat/chat-ui/init.ts` — redirects revoked/expired sessions on `/chat/private/...` cleanly to `/chat` without leaking the private slug in query parameters.
