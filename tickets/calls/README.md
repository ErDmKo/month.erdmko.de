# Direct 1-on-1 Calls & User-Scoped WebSocket Tickets

Enable authenticated users to call each other directly by Ethereum wallet address (`0x...`, WhatsApp-style wallet discovery / QR-ready) and automatically open a private 1-on-1 room (`/chat/private/{slug}`) with voice enabled.

The foundation shifts both **live WebSocket connections** and **persisted room/message/attachment storage** from a global room-centric model to a **per-user (`wallet_address`)** model: a single authenticated WebSocket (`GET /ws/chat`) connects without requiring a room, tracks per-user connection limits and presence, and multiplexes user-level signaling (calls) with dynamic room membership (`ClientJoin` / `ClientLeaveRoom`).

## Ticket Overview

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [CALL-10](CALL-10-user-scoped-ws-and-registry.md) | P0 | Flexible room-less user-scoped WebSocket (`GET /ws/chat`) & `UserConnectionRegistry` | Completed |
| [CALL-20](CALL-20-per-user-storage-quotas-and-room-model.md) | P0 | Per-user storage quotas, eviction & open/closed (`public`/`private`) room schema | Completed |
| [CALL-30](CALL-30-direct-rooms-and-acl.md) | P0 | Ownerless private 1-on-1 room creation & closed-room ACL enforcement | Completed |
| [CALL-40](CALL-40-call-signaling-protobuf-contract.md) | P1 | Call signaling Protobuf contract (`contracts/chat/chat.proto`) & codegen | Completed |
| [CALL-50](CALL-50-server-call-state-machine.md) | P1 | Server call state machine (`CallRegistry`): ring, accept, decline, cancel, timeout, glare & multi-tab sync | Completed |
| [CALL-60](CALL-60-browser-call-client-and-ui.md) | P1 | Persistent `/ws/chat` on `/chat` + outgoing & incoming call UI overlay | Completed |
| [CALL-70](CALL-70-seamless-room-entry-and-auto-voice.md) | P1 | Seamless 1-on-1 room entry, auto-join voice & browser autoplay fallback | Completed |
| [CALL-80](CALL-80-e2e-direct-call-verification.md) | P2 | Two-browser E2E tests for 1-on-1 calls, room-less WS & direct-room ACL | Completed |
| [CALL-90](CALL-90-multi-room-multiplexed-voice.md) | P2 | Multi-room multiplexed GStreamer voice engine (1 stream per user) & per-room mute | Planned |

## Execution Order

1. `CALL-10` — Flexible User-Scoped WebSocket (`GET /ws/chat`) & `UserConnectionRegistry`
2. `CALL-20` — Per-User Storage Quotas, Eviction & Room Ownership Schema
3. `CALL-30` — Private 1-on-1 Direct Room Creation & ACL Enforcement
4. `CALL-40` — Call Signaling Protobuf Contract
5. `CALL-50` — Server Call State Machine (`CallRegistry`)
6. `CALL-60` — Persistent Client WS on `/chat` & Outgoing/Incoming Call UI
7. `CALL-70` — Seamless Room Entry & Auto-Join Voice
8. `CALL-80` — E2E Two-Browser 1-on-1 Call & ACL Verification
9. `CALL-90` — Multi-Room Multiplexed GStreamer Voice Engine & Per-Room Mute *(post-MVP)*

## Dependency Map

- `CALL-10` → none (builds on completed `AUTH-60..90`)
- `CALL-20` → `CALL-10`
- `CALL-30` → `CALL-20`
- `CALL-40` → `CALL-10`
- `CALL-50` → `CALL-10`, `CALL-30`, `CALL-40`
- `CALL-60` → `CALL-10`, `CALL-40`, `CALL-50`
- `CALL-70` → `CALL-30`, `CALL-60`
- `CALL-80` → `CALL-70`
- `CALL-90` → `CALL-10`, `CALL-70`

## Key Design Decisions

1. **Single flexible WebSocket (`GET /ws/chat`) with hybrid `room_slug → int64 room_id` routing**
   - Authentication (`AUTH-61..64`) already resolves the caller's verified `wallet_address` and paid access on upgrade. Requiring a room in the WS URL was a pre-auth artifact.
   - `ClientJoin` accepts human-readable `room_slug` (no numeric ID enumeration), `ServerJoined` returns the immutable SQLite `int64 room_id`, and all post-join room frames, in-memory registries (`UserConnectionRegistry`, `VOICE_REGISTRY`, `VOICE_GST`), and SQL message/attachment queries operate directly on `int64 room_id` (zero `JOIN rooms`, compact varint wire encoding, future-proof against slug renames).
2. **Per-user scaling for both live connections and persisted storage**
   - Live sockets are indexed by `wallet_address` (`UserConnectionRegistry`) with a per-user connection cap (multiple tabs per user, bounded so one user cannot exhaust global slots).
   - Persisted `rooms`, `messages`, and `attachments` are evicted against per-user quotas rather than global cross-user FIFO caps, preventing one active user from evicting another user's 1-on-1 rooms or history.
3. **Minimal open (`public`) vs closed (`private`) room model**
   - `rooms` adds only `visibility` (`'public' | 'private'`), paired with a minimal 2-column `room_members(room_id, wallet_address)` table.
   - Auto-created 1-on-1 call rooms are simply closed rooms with 2 members in `room_members` and no admins/roles — zero `direct` special type or `direct_rooms` table.
4. **Binary Protobuf over the existing `ClientFrame` / `ServerFrame` envelope**
   - Call signaling extends `contracts/chat/chat.proto` directly with numeric enum end reasons so Closure Compiler `ADVANCED` folds constants cleanly without string tables.

## Deferred / Separate Epics

- **Wallet Address UX & QR-Code Calling (separate ticket):** one-click copy of own `0x...` address on `/chat`, rendering a shareable `ethereum:0x...` QR code for one's own wallet, and camera/image QR-code scanning to initiate calls without typing addresses.
- **WebSocket Auto-Reconnect on `/chat` (separate ticket):** bounded exponential-backoff reconnect for long-lived room-less `/ws/chat` sessions (stopping immediately on `UNAUTHORIZED` / `PAYMENT_REQUIRED`).
- **Server-Provided Ringtone Audio (separate ticket):** audible ringtone/ringback delivered via server-hosted audio (static audio asset or server-managed audio flow) with browser autoplay handling.
- **Generated Multi-Language i18n Contract (separate epic):** Bazel-generated server↔client i18n keys/readers (following the `gen/styles.ts` and `gen/chat.ts` pattern) so Tera templates and frontend modules share a compile-time-verified dictionary across languages.
- **Address Book, Contacts, Trusted Peers (separate future epic):** wallet-indexed contact book supporting two distinct display layers — a user's self-chosen profile nickname and a personal per-user alias assigned by each contact — **trusted contacts** (who are exempt from the default 1-hour post-decline call ban), optional permanent blocklist (`blocked_wallets`), and "contacts-only" / Do Not Disturb call policies.
- **Wallet Invite Flow (separate future epic):** when `ClientCallInitiate` returns `CALL_END_REASON_NOT_REGISTERED`, present an actionable invite link / share sheet to onboard that wallet into the app.
- **Room Roles & Moderation (separate future epic):** dynamic room admins/moderators in a dedicated table (e.g. `room_admins` / `room_roles`), user-created managed private rooms, invite/kick/ban workflows, and role transitions. Auto-created 1-on-1 rooms remain immutable (no admins).
- **Usage Analytics & Audit Events (telemetry pipeline):** room creation, membership join/leave, and activity timestamps belong in structured telemetry/log streams rather than extra operational columns in SQLite.
- **Multi-Room Multiplexed Voice (`CALL-90`):** unified per-peer GStreamer audio graph with independent per-room mute over a single WebRTC stream.
