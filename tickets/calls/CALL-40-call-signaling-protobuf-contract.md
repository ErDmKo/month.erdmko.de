---
title: "Call Signaling Protobuf Contract and Codegen"
ticket: "CALL-40"
status: "planned"
draft: false
weight: 40
---

# CALL-40 Call Signaling Protobuf Contract and Codegen

**Priority: P1. Wire contract freeze for 1-on-1 call signaling over `/ws/chat`.**

## Depends on

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md)

## Goal

Extend `contracts/chat/chat.proto` with binary Protobuf messages and numeric enums for 1-on-1 call signaling over the existing `/ws/chat` WebSocket, and regenerate both Rust and TypeScript bindings cleanly with zero string enum tables in the browser bundle.

## Scope

### 1. Protobuf schema (`contracts/chat/chat.proto`)
Extend `ClientFrame` (fields `14–17`) and `ServerFrame` (fields `16–19`) so call signaling shares the existing WebSocket binary envelope:

```protobuf
enum CallEndReason {
  CALL_END_REASON_UNSPECIFIED       = 0;
  CALL_END_REASON_DECLINED          = 1;
  CALL_END_REASON_CANCELED          = 2;
  CALL_END_REASON_TIMEOUT           = 3;
  CALL_END_REASON_BUSY              = 4;
  CALL_END_REASON_OFFLINE           = 5;
  CALL_END_REASON_HANDLED_ELSEWHERE = 6;
}

// ── Call signaling (Client → Server) ─────────────────────────────────────────

message ClientCallInitiate {
  string request_id      = 1;
  string target_nickname = 2;
}

message ClientCallAccept {
  string request_id = 1;
  string call_id    = 2;
}

message ClientCallDecline {
  string request_id = 1;
  string call_id    = 2;
}

message ClientCallCancel {
  string request_id = 1;
  string call_id    = 2;
}

// ── Call signaling (Server → Client) ─────────────────────────────────────────

message ServerCallRinging {
  string request_id      = 1;
  string call_id         = 2;
  string target_wallet   = 3;
  string target_nickname = 4;
}

message ServerCallIncoming {
  string call_id         = 1;
  string caller_wallet   = 2;
  string caller_nickname = 3;
}

message ServerCallAccepted {
  string request_id    = 1;
  string call_id       = 2;
  string room_slug     = 3;
  string peer_wallet   = 4;
  string peer_nickname = 5;
}

message ServerCallEnded {
  string        request_id = 1;
  string        call_id    = 2;
  CallEndReason reason     = 3;
}
```

### 2. Rust & TypeScript codegen + parsing helpers
- Run `npm run gen` / Bazel codegen so `server/src/generated/chat.rs`, `server/src/generated/chat.descriptor.json`, and `assets/js/gen/chat.ts` are updated.
- Confirm `CallEndReason` emits numeric `as const` constants in `assets/js/gen/chat.ts` (matching the `TELEM-10` enum pattern so Closure Compiler `ADVANCED` folds them to integer literals).
- Add `ClientEvent` variants and `ServerFrame` payload builders in `server/src/chat/service.rs`.
- Add client outgoing validation/serialization support in `assets/js/chat/protocol/outgoing.ts` and incoming frame decoding in `assets/js/chat/protocol/incoming.ts`.

## Implementation Areas

- `contracts/chat/chat.proto`
- `assets/js/gen/chat.ts` (generated)
- `server/src/generated/chat.rs`, `chat.descriptor.json` (generated)
- `server/src/chat/service.rs`
- `server/src/pages/chat/dispatch.rs` (stub arms until `CALL-50`)
- `assets/js/chat/protocol/outgoing.ts`, `incoming.ts`, `assets/js/chat/protocol.test.ts`

## Tests and Acceptance

- [ ] `bazel build //contracts/chat:chat_rs //assets/js:chat_ts` and `npm run gen` succeed with zero field-number conflicts.
- [ ] `assets/js/gen/chat.ts` exports numeric `CALL_END_REASON_*` constants with no reverse string lookup tables.
- [ ] Roundtrip tests in Rust and TypeScript verify encode/decode of all 8 new call frames and `CallEndReason` enum values.
- [ ] `bazel test //...` passes.
