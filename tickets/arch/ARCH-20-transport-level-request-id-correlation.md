---
title: "Transport-Level request_id Generation and Response Correlation"
ticket: "ARCH-20"
status: "planned"
draft: false
weight: 20
---

# ARCH-20 Transport-Level `request_id` Generation and Response Correlation

**Priority: P2. Eliminates boilerplate `request_id` tracking and ad-hoc `Date.now()` IDs across chat feature modules.**

## Depends on

- [CALL-60](../calls/CALL-60-browser-call-client-and-ui.md)
- [ARCH-10](ARCH-10-resettable-store-and-split-chat-ui-state.md) *(recommended before touching shared chat plumbing)*

## Goal

Lift `request_id` generation and request→response/error correlation into `assets/js/chat/protocol/` so feature modules (`messages`, `attachments`, `voice`, `calls`, `join-form-handler`) issue typed commands and observe correlated outcomes without managing raw `request_id` strings or `ctx.Date.now()` IDs.

## Scope

### 1. Request correlation layer (`assets/js/chat/protocol/`)
- Centralize monotonic `nextProtocolRequestId()` for every outgoing `ClientFrame` that carries a `request_id` (replacing remaining `voice-join-${ctx.Date.now()}`, `msg-${ctx.Date.now()}`, `join-${ctx.Date.now()}`, and attachment ID generators).
- Provide a lightweight `sendRequest(socket, command)` helper returning a `Task` or `ObserverInstance` (per `CODESTYLE.md` *Observer as Return Value*) that resolves/emits the matching server reply (`ServerJoined`, `ServerUploadReady`, `ServerCallRinging`, `ServerVoiceAnswer`, etc.) or matching `ServerError` / `ServerVoiceError` / `ServerCallEnded` carrying the same `request_id`, and aborts pending waiters cleanly on `CHAT_CONN_CLOSE`.
- Keep bounded pending-request cleanup (no unbounded `Map` growth on disconnects or dropped frames).

### 2. Migrate feature modules
- Simplify `assets/js/chat/calls/index.ts` (remove `CALL_INIT_REQ_ID`, `CALL_ACTING_REQ_ID`, and `matchesErrorRequestId`).
- Simplify `assets/js/chat/voice/index.ts` (remove `voice-*-${ctx.Date.now()}` IDs).
- Simplify `assets/js/chat/attachments/` and `assets/js/chat/chat-ui/` (`ClientJoin`, `ClientMessage`, `ClientDelete`).

## Implementation Areas

- `assets/js/chat/protocol/connection.ts`, `outgoing.ts`, `incoming.ts`
- `assets/js/chat/calls/index.ts`, `state.ts`
- `assets/js/chat/voice/index.ts`
- `assets/js/chat/attachments/handler.ts`, `init.ts`
- `assets/js/chat/chat-ui/join-form-handler.ts`, `message-form-handler.ts`
- `assets/js/chat/protocol.test.ts` and feature unit tests

## Tests and Acceptance

- [ ] No feature module constructs `Date.now()` request IDs or manually matches `SERVER_ERROR_REQUEST_ID`.
- [ ] Disconnecting the WebSocket cleanly rejects/terminates all in-flight correlated requests without leaking map entries.
- [ ] `bazel test //...` and all E2E suites pass.
