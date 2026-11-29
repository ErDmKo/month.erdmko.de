---
title: "Two-Browser E2E Verification for Direct 1-on-1 Calls and ACL"
ticket: "CALL-80"
status: "planned"
draft: false
weight: 80
---

# CALL-80 Two-Browser E2E Verification for Direct 1-on-1 Calls and ACL

**Priority: P2. End-to-end verification across real browser contexts.**

## Depends on

- [CALL-70](CALL-70-seamless-room-entry-and-auto-voice.md)

## Goal

Add Puppeteer E2E tests (using the Page Object pattern enforced by `tests/e2e/suites/page-object-enforcement.test.ts`) verifying the complete multi-user 1-on-1 call flow, room-less `/ws/chat` connectivity on `/chat`, auto-created private room ACL, and cancellation/decline/multi-tab edge cases.

## Scope

### 1. Page Object updates (`tests/e2e/pages/`)
- Extend `ChatOnboardingPage` (`chat-onboarding.page.ts`) and `ChatRoomPage` (`chat-room.page.ts`) — or add a shared `CallOverlayPage` mixin/helper — with typed methods for:
  - Initiating a call by target nickname
  - Waiting for outgoing ringing banner and clicking Cancel
  - Waiting for incoming call overlay and clicking Accept / Decline
  - Reading voice status / Enable Audio fallback state

### 2. E2E test suite (`tests/e2e/suites/direct-calls.test.ts`)
Using isolated authenticated + paid browser contexts (Alice, Bob, Charlie) with existing mock-RPC wallet helpers (`tests/e2e/helpers/wallet.ts`):
- **Room-less call & auto-room creation:**
  - Alice and Bob both stay on `/chat` (neither joined a room).
  - Alice calls `bob` → Bob sees incoming call overlay from `alice` → Bob clicks Accept.
  - Both Alice and Bob land in the exact same private 1-on-1 room, exchange a chat message, and initiate voice join cleanly.
- **Closed room ACL enforcement:**
  - Charlie (3rd authenticated paid wallet) attempts to navigate to Alice & Bob's private room URL → server responds with `403 Forbidden`.
- **Decline & cancel flows:**
  - Alice calls Bob → Bob clicks Decline → Alice sees declined notice and stays on `/chat`.
  - Alice calls Bob → Alice clicks Cancel → Bob's incoming overlay disappears.
- **Multi-tab dismissal:**
  - Bob opens two tabs on `/chat`; Alice calls Bob → incoming overlay appears in both tabs → Bob accepts on Tab 1 → Tab 2 dismisses its incoming overlay cleanly.

## Implementation Areas

- `tests/e2e/pages/chat-onboarding.page.ts`
- `tests/e2e/pages/chat-room.page.ts`
- `tests/e2e/pages/index.ts`
- `tests/e2e/suites/direct-calls.test.ts` (new)

## Tests and Acceptance

- [ ] `tests/e2e/suites/page-object-enforcement.test.ts` passes (no raw selectors in test files).
- [ ] All scenarios in `direct-calls.test.ts` pass reliably under `npm run e2e` / Bazel E2E runner.
- [ ] Full `bazel test //...` passes.
