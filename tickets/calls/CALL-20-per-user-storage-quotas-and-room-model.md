---
title: "Per-User Storage Quotas, Eviction and Minimal Open/Closed Room Schema"
ticket: "CALL-20"
status: "completed"
draft: false
weight: 20
---

# CALL-20 Per-User Storage Quotas, Eviction and Minimal Open/Closed Room Schema

**Priority: P0. Data-layer scaling foundation for per-user quotas and public/private rooms.**

## Depends on

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md) (completed)

## Goal

Replace global cross-user storage eviction for messages and attachments with **per-user (`sender_id`) quotas and eviction**, protect featured and live rooms from eviction, and add the minimal SQLite schema needed for **open (`public`) vs closed (`private`)** rooms (`rooms.visibility` and `room_members`).

## Problem & Architectural Motivation

- `enforce_messages_storage_limit` (`server/src/chat/db.rs`, 100 MB global) and `enforce_attachments_storage_limit` (`server/src/attachments/db.rs`, 1 GB global) evict the oldest rows across **all** users — one active user can wipe out other paying users' messages and files.
- `enforce_rooms_storage_limit` (`server/src/chat/db.rs`, 1 MB global) can evict featured lobbies or live/newly-created rooms that have zero messages yet.
- The `rooms` table currently has no open/closed distinction and no membership relation.

### Minimal Schema Principles (YAGNI)

- Keep `rooms.id` as the internal surrogate integer FK referenced by `messages` and `room_members`.
- Add **only** what is required for open/closed rooms and per-user storage scaling:
  - No `direct` room type and no `direct_rooms` table.
  - No `owner_wallet` or `role` columns here (dynamic room admins/roles belong to a dedicated future **Room Roles & Moderation** epic with its own table).
  - No operational audit/analytics timestamps (`joined_at`, `last_activity_at`) in SQLite (event analytics belong to structured telemetry/logs).

## Scope

### 1. Non-destructive schema migrations (`server/src/chat/db.rs`, `server/src/attachments/db.rs`)
Add idempotent SQLite migrations (`ensure_column` via `PRAGMA table_info(...)` for existing `main.db` databases, plus `CREATE TABLE IF NOT EXISTS` for fresh DBs):
- Extend `rooms` with 1 column:
  ```sql
  ALTER TABLE rooms ADD COLUMN visibility TEXT NOT NULL DEFAULT 'public';
  -- values: 'public' | 'private'
  ```
- Create minimal 2-column `room_members`:
  ```sql
  CREATE TABLE IF NOT EXISTS room_members (
      room_id        INTEGER NOT NULL,
      wallet_address TEXT    NOT NULL,
      PRIMARY KEY (room_id, wallet_address),
      FOREIGN KEY (room_id) REFERENCES rooms(id) ON DELETE CASCADE
  );
  CREATE INDEX IF NOT EXISTS idx_room_members_wallet
      ON room_members(wallet_address);
  ```
- Add per-user index on `messages`:
  ```sql
  CREATE INDEX IF NOT EXISTS idx_messages_sender_id
      ON messages(sender_id, id);
  ```
- Extend `attachments` with `sender_id` + index (backfilled from `messages.sender_id` on migration):
  ```sql
  ALTER TABLE attachments ADD COLUMN sender_id TEXT NOT NULL DEFAULT '';
  CREATE INDEX IF NOT EXISTS idx_attachments_sender_id
      ON attachments(sender_id, id);
  ```
- Update `server/src/pages/chat/tests/helpers.rs::prepare_chat_schema` to call `crate::chat::db::init_chat_schema(&conn)` instead of duplicating DDL.

### 2. Per-user quotas & protected room eviction
Define per-user constants alongside existing global disk safety caps:
- `MAX_MESSAGES_BYTES_PER_USER = 5 * 1024 * 1024` (5 MB per wallet)
- `MAX_ATTACHMENTS_BYTES_PER_USER = 50 * 1024 * 1024` (50 MB per wallet)
- Retain existing global limits (`MAX_MESSAGES_STORAGE_BYTES = 100 MB`, `MAX_ATTACHMENTS_STORAGE_BYTES = 1 GB`, `MAX_ROOMS_STORAGE_BYTES = 1 MB`) as disk safety fuses.

Update eviction logic:
- **Messages:** `enforce_user_messages_storage_limit(conn, sender_id, max_bytes)` evicts only the oldest rows for `sender_id`, followed by the global safety ceiling.
- **Attachments:** pass `sender_id` into `insert_attachment` / `persist_upload`; `enforce_user_attachments_storage_limit(conn, sender_id, max_bytes)` evicts only the oldest rows for `sender_id`, followed by the global safety ceiling.
- **Rooms:** update `enforce_rooms_storage_limit(conn, max_bytes, protected_slugs, protected_room_ids)` so it:
  - **never** evicts featured public rooms (`PUBLIC_CHAT_ROOMS` slugs), currently active rooms (connected WS rooms via `CHAT_ROOMS.active_room_ids()` + active voice rooms via `crate::voice::active_voice_room_ids()`), or the newly created room itself;
  - evicts empty / least-recently-messaged rooms first (`ORDER BY COALESCE(MAX(m.id), 0) ASC, r.id ASC`).

## Implementation Areas

- `server/src/chat/db.rs`
- `server/src/chat/service.rs` (`MAX_MESSAGES_BYTES_PER_USER`, `UserConnectionRegistry::active_room_ids`)
- `server/src/voice/mod.rs` (`active_voice_room_ids`)
- `server/src/attachments/db.rs`, `service.rs`, `mod.rs` (`MAX_ATTACHMENTS_BYTES_PER_USER`, `sender_id`)
- `server/src/chat/attachments_actor.rs`
- `server/src/pages/chat/tests/helpers.rs`

## Tests and Acceptance

- [x] Fresh DB initialization and migration on a legacy SQLite database (without `rooms.visibility`, `room_members`, or `attachments.sender_id`) both succeed idempotently with foreign keys enabled, backfilling `attachments.sender_id` from `messages`.
- [x] User A exceeding `MAX_MESSAGES_BYTES_PER_USER` only evicts User A's oldest messages; User B's messages remain untouched.
- [x] User A exceeding `MAX_ATTACHMENTS_BYTES_PER_USER` only evicts User A's oldest attachments; User B's attachments remain untouched.
- [x] Room eviction skips featured public rooms and active rooms (`protected_slugs`, `protected_room_ids`) and evicts empty/oldest-messaged inactive rooms first.
- [x] `room_members` cascades cleanly when its backing room is deleted.
- [x] All existing DB/WS tests and `bazel test //...` pass.

## Result

**Status: DONE**

### Implemented modules
- `server/src/chat/db.rs` — added `table_has_column` (`PRAGMA table_info`), idempotent migrations for `rooms.visibility` (`'public'` default), `room_members(room_id, wallet_address)` with `ON DELETE CASCADE` and `idx_room_members_wallet`, and `idx_messages_sender_id(sender_id, id)`; implemented `enforce_user_messages_storage_limit` (5 MB/user + 100 MB global ceiling) and protected `enforce_rooms_storage_limit` (skipping `PUBLIC_CHAT_ROOMS`, `CHAT_ROOMS.active_room_ids()`, `voice::active_voice_room_ids()`, and newly created `room_id`, evicting empty/least-recently-messaged rooms first).
- `server/src/chat/service.rs` & `server/src/voice/mod.rs` — added `MAX_MESSAGES_BYTES_PER_USER` and wired `active_room_ids()` / `active_voice_room_ids()`.
- `server/src/attachments/{mod.rs,db.rs,service.rs}` & `server/src/chat/attachments_actor.rs` — added `MAX_ATTACHMENTS_BYTES_PER_USER` (50 MB/user), idempotent `attachments.sender_id` migration + `idx_attachments_sender_id` + backfill from `messages.sender_id`, `enforce_user_attachments_storage_limit`, and wired `sender_id` through `persist_upload` and `insert_attachment`.
- `server/src/pages/chat/tests/{helpers.rs,attachments.rs}` — replaced duplicated DDL in `prepare_chat_schema` with `chat_db::init_chat_schema(&conn)` and verified persisted `attachments.sender_id` in upload tests.
