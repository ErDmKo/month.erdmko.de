---
title: "WebSocket Auto-Reconnect for Room-Less /chat and Room Sessions"
ticket: "CALL-81"
status: "planned"
draft: false
weight: 81
---

# CALL-81 WebSocket Auto-Reconnect for Room-Less `/chat` and Room Sessions

**Priority: P1. Keeps long-lived `/chat` and room tabs reachable across laptop sleep, Wi-Fi/LTE handoffs, and brief server restarts.**

## Depends on

- [CALL-60](CALL-60-browser-call-client-and-ui.md)
- [CALL-80](CALL-80-e2e-direct-call-verification.md)

## Goal

Add bounded exponential-backoff WebSocket reconnection inside `createChatConnection` (`assets/js/chat/protocol/connection.ts`) so authenticated users stay reachable for incoming calls on `/chat` and recover seamlessly inside rooms without manually reloading the page.

## Scope

### 1. Bounded reconnect state machine (`assets/js/chat/protocol/connection.ts`)
- Extend `ChatLink` discriminated union with a `RECONNECTING` state holding attempt count and pending `timerId` (no separate boolean flags).
- On unexpected `onclose` (not triggered by explicit `disconnectChat` or terminal auth rejection):
  - Schedule reconnect with capped exponential backoff + small jitter (e.g. `1s → 2s → 4s → 8s → 16s → 30s` max).
  - Emit a typed `CHAT_CONN_RECONNECTING` event on `ChatConnEvent` so UI surfaces reconnecting status instead of a fatal "reload the page" error.
- Reset attempt counter to `0` on `CHAT_CONN_OPEN`.
- Listen to `ctx.addEventListener('online', ...)` and `document` `visibilitychange` (when tab becomes visible) to trigger an immediate reconnect attempt when currently waiting on backoff.

### 2. Terminal auth & explicit disconnect guards
- Stop reconnecting immediately on explicit `disconnectChat(ctx, connection)` or when `SERVER_FRAME_ERROR` carries `UNAUTHORIZED` or `PAYMENT_REQUIRED` (session revoked/expired).
- Never open `/ws/chat` for unauthenticated or unpaid visitors on `/chat`.

### 3. Room re-join & call state recovery
- On `/chat`: once `CHAT_CONN_OPEN` fires after reconnect, clear the offline call error notice and return `CallSession` cleanly to `CALL_PHASE_IDLE`.
- On `/chat/{room}` and `/chat/private/{room}`: `CHAT_CONN_OPEN` already triggers `tryAutoJoin`, which re-sends `ClientJoin` and refreshes room history; verify no duplicate messages or dangling voice peers occur across reconnects.

## Implementation Areas

- `assets/js/chat/protocol/connection.ts`
- `assets/js/chat/chat-ui/onboarding.ts`
- `assets/js/chat/chat-ui/init.ts`
- `server/templates/_call_i18n_attrs.html` (reconnecting status copy)
- `assets/js/chat/calls/calls.test.ts` and `assets/js/chat/chat-ui/chat-ui.test.ts`
- `tests/e2e/suites/direct-calls.test.ts`

## Tests and Acceptance

- [ ] Unexpected WS close on `/chat` triggers bounded exponential-backoff reconnect and restores incoming call reachability without page reload.
- [ ] Receiving `UNAUTHORIZED` or `PAYMENT_REQUIRED` halts reconnect immediately with zero retry loop.
- [ ] Returning `online` or foregrounding a sleeping tab triggers immediate reconnect when in backoff.
- [ ] Room sessions re-join cleanly after server restart without duplicating message list entries.
- [ ] Unit tests, `bazel test //...`, and E2E tests pass.
