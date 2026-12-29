---
title: "Address Book, Personal Aliases, Trusted Peers and Call Blocklist"
ticket: "CONTACTS-10"
status: "planned"
draft: false
weight: 10
---

# CONTACTS-10 Address Book, Personal Aliases, Trusted Peers and Call Blocklist

**Priority: P3. Post-MVP contact management and personalized call privacy controls.**

## Depends on

- [CALL-50](../calls/CALL-50-server-call-state-machine.md)
- [CALL-80](../calls/CALL-80-e2e-direct-call-verification.md)

## Goal

Give each authenticated wallet a private address book with custom contact aliases, quick one-click calling, trusted peers exempt from the default 1-hour post-decline ban, a permanent blocklist, and "contacts-only" / Do Not Disturb call policies.

## Scope

### 1. Data model (`server/src/chat/db.rs`)
- `user_contacts(owner_wallet, contact_wallet, alias, is_trusted, created_at)` with `PRIMARY KEY (owner_wallet, contact_wallet)` and bounded per-user contact quota.
- `blocked_wallets(owner_wallet, blocked_wallet, created_at)` with `PRIMARY KEY (owner_wallet, blocked_wallet)`.
- Per-wallet call policy column (`allow_all` | `contacts_only` | `dnd`).

### 2. Two distinct display layers
- Preserve the peer's self-chosen profile nickname (`wallet_profiles.nickname`), while allowing the owner to display a personal `alias` in their contact list, incoming call banner, and private 1-on-1 room header.

### 3. Call state machine integration (`server/src/chat/calls_actor.rs`)
- Reject calls from `blocked_wallets` or disallowed by `contacts_only` / `dnd` without ringing the callee (returning `DECLINED` or `BUSY` without leaking policy details).
- Exempt contacts marked `is_trusted = 1` from the default 1-hour `call_decline_bans` cooldown (e.g. accidental decline from a friend/teammate).

### 4. Browser UI & API
- Manage contacts (add/edit alias, toggle trusted, block/unblock, one-click Call) from `/chat` and from a peer's private room header.

## Implementation Areas

- `server/src/chat/db.rs`, `calls_actor.rs`
- `contracts/chat/chat.proto` (or authenticated Protobuf HTTP endpoints)
- `assets/js/chat/calls/` and `assets/js/chat/chat-ui/onboarding.ts`

## Tests and Acceptance

- [ ] Users can save wallet contacts with personal aliases and initiate calls in one click from `/chat`.
- [ ] Declining a call from a `trusted` contact does not impose the 1-hour decline ban.
- [ ] Blocked wallets and callers violating `contacts_only` / `dnd` never ring the callee.
- [ ] Unit, Rust integration, and E2E tests pass.
