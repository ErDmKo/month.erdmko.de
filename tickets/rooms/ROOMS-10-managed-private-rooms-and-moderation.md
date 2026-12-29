---
title: "Managed Private Group Rooms, Roles and Moderation"
ticket: "ROOMS-10"
status: "planned"
draft: false
weight: 10
---

# ROOMS-10 Managed Private Group Rooms, Roles and Moderation

**Priority: P3. Post-MVP private group rooms beyond ownerless 1-on-1 direct call rooms.**

## Depends on

- [CALL-30](../calls/CALL-30-direct-rooms-and-acl.md)
- [CALL-80](../calls/CALL-80-e2e-direct-call-verification.md)

## Goal

Allow paid users to create managed private group rooms (`/chat/private/{slug}`) with dynamic admin/moderator roles and member invite/kick/ban workflows, while keeping auto-created 1-on-1 direct call rooms immutable and ownerless.

## Scope

### 1. Schema & invariants (`server/src/chat/db.rs`)
- Keep `room_members(room_id, wallet_address)` minimal and add a separate `room_roles(room_id, wallet_address, role)` table (e.g. `admin`, `moderator`) only for managed private rooms.
- Enforce that auto-created 1-on-1 call rooms never gain admin/kick mutations (always exactly the 2 pair members).
- Bound private room creation per wallet against per-user quotas (`CALL-20`).

### 2. Membership & moderation operations
- Create managed private room (creator becomes initial `admin`).
- Invite member by `0x...` wallet address (inserts into `room_members`).
- Kick / remove member (deletes from `room_members`, immediately drops active WS room membership and voice peer via `UserConnectionRegistry`).
- Promote/demote moderator and transfer/leave admin role cleanly.

### 3. Room UI
- Member list and invite/remove controls visible to room admins inside managed `/chat/private/{slug}` rooms.

## Implementation Areas

- `server/src/chat/db.rs`, `messaging_actor.rs`, `pages/chat/`
- `contracts/chat/chat.proto`
- `assets/js/chat/`

## Tests and Acceptance

- [ ] Paid users can create a managed private room, invite other paid wallets, and revoke access with immediate live WS/voice eviction.
- [ ] Auto-created 1-on-1 call rooms remain immutable and reject role/kick operations.
- [ ] Non-members continue receiving the custom HTML `403 Forbidden` page.
- [ ] Rust DB/WS integration tests, TS unit tests, and E2E tests pass.
