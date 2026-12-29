---
title: "Call Signaling Protobuf Contract and Codegen"
ticket: "CALL-40"
status: "completed"
draft: false
weight: 40
---

# CALL-40 Call Signaling Protobuf Contract and Codegen

**Priority: P1. Wire contract for wallet-first 1-on-1 call signaling.**

## Depends on

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md) (completed)

## Goal

Extend `contracts/chat/chat.proto` with minimal, wallet-first, binary Protobuf frames for 1-on-1 call initiation, ringing, acceptance, decline, cancellation, and termination inside the existing `ClientFrame` / `ServerFrame` WebSocket envelopes, regenerate Rust (`prost`) and TypeScript (`@month/gen/chat`) bindings, and verify round-trip serialization + client validation.

### Design Principle: Wallet-First, Zero Nickname Coupling
- Every user's universal out-of-band identity is their Ethereum wallet address (`0x...`, shareable via QR codes, ENS, links, or future contacts).
- Call signaling frames carry **only** `wallet_address` (`target_wallet`, `caller_wallet`, `peer_wallet`) and compact numeric `uint32 call_id` — zero nickname fields. Dual-layer nicknames (a user's own profile nickname + per-user contact aliases in an Address Book) belong to a separate future epic and layer cleanly on top of `wallet_address`.

## Scope

### 1. Protobuf schema additions (`contracts/chat/chat.proto`)
- Add numeric enum `CallEndReason` (folds to integer constants under Closure Compiler `ADVANCED`):
  ```protobuf
  enum CallEndReason {
    CALL_END_REASON_UNSPECIFIED       = 0;
    CALL_END_REASON_DECLINED          = 1;
    CALL_END_REASON_CANCELED          = 2;
    CALL_END_REASON_TIMEOUT           = 3;
    CALL_END_REASON_BUSY              = 4;
    CALL_END_REASON_OFFLINE           = 5;
    CALL_END_REASON_HANDLED_ELSEWHERE = 6;
    CALL_END_REASON_NOT_REGISTERED    = 7;
  }
  ```
- Extend `ClientFrame.payload` (`oneof`, fields `14..17`):
  - `ClientCallInitiate { string request_id = 1; string target_wallet = 2; }`
  - `ClientCallAccept { string request_id = 1; uint32 call_id = 2; }`
  - `ClientCallDecline { string request_id = 1; uint32 call_id = 2; }`
  - `ClientCallCancel { string request_id = 1; uint32 call_id = 2; }`
- Extend `ServerFrame.payload` (`oneof`, fields `16..19`):
  - `ServerCallRinging { string request_id = 1; uint32 call_id = 2; string target_wallet = 3; }`
  - `ServerCallIncoming { uint32 call_id = 1; string caller_wallet = 2; }`
  - `ServerCallAccepted { string request_id = 1; uint32 call_id = 2; string room_slug = 3; string peer_wallet = 4; }`
  - `ServerCallEnded { string request_id = 1; uint32 call_id = 2; CallEndReason reason = 3; string message = 4; }`

### 2. Frame-by-Frame Protocol Reference

#### Typical happy-path sequence (Alice calls Bob)
```text
Alice (caller)                       Server (CallRegistry)                     Bob (callee, all open tabs)
     |                                        |                                           |
     |--- ClientCallInitiate(target=Bob) ---->|                                           |
     |                                        |-- check paid, online, not busy            |
     |                                        |-- allocate uint32 call_id = 42            |
     |<-- ServerCallRinging(id=42, Bob) ------|                                           |
     |                                        |--- ServerCallIncoming(id=42, Alice) ----->| (Tab 1 & Tab 2)
     |                                        |                                           |
     |                                        |<-- ClientCallAccept(id=42) ---------------| (Tab 1)
     |                                        |-- get_or_create_private_pair_room(A, B)   |
     |<-- ServerCallAccepted(42, slug, Bob) --|--- ServerCallAccepted(42, slug, Alice) -->| (Tab 1)
     |                                        |--- ServerCallEnded(42, HANDLED_ELSEWHERE)>| (Tab 2 dismisses)
```

#### Client → Server frames (`ClientFrame` fields `14..17`)

| Message | Fields | Who sends it & why |
| --- | --- | --- |
| **`ClientCallInitiate`** | `request_id`, `target_wallet` | **Caller → Server.** Starts an outgoing 1-on-1 call to Ethereum address `target_wallet` (`0x...`, e.g. pasted, scanned from QR code, or clicked in a room). Server validates the address, checks target registration/online/busy state, handles simultaneous glare, allocates `call_id`, and starts the 35s ring timer. |
| **`ClientCallAccept`** | `request_id`, `call_id` | **Callee → Server.** Sent when the recipient clicks **Accept** on an incoming call banner. Server verifies `self.sender_id == callee_wallet`, atomically consumes the ringing call (preventing double-accept across tabs), creates/fetches the private 1-on-1 room (`CALL-30`), sends `ServerCallAccepted` to both sides, and dismisses the callee's other tabs with `HANDLED_ELSEWHERE`. |
| **`ClientCallDecline`** | `request_id`, `call_id` | **Callee → Server.** Sent when the recipient clicks **Decline**. Server removes the ringing call, notifies the caller with `ServerCallEnded(DECLINED)`, and dismisses the callee's other tabs with `HANDLED_ELSEWHERE`. |
| **`ClientCallCancel`** | `request_id`, `call_id` | **Caller → Server.** Sent when the caller clicks **Cancel** while the phone is still ringing (before the callee accepts). Server removes the ringing call and notifies all of the callee's tabs (and caller's other tabs) with `ServerCallEnded(CANCELED)`. *(Also triggered automatically if the caller closes their last WebSocket while ringing.)* |

#### Server → Client frames (`ServerFrame` fields `16..19`)

| Message | Fields | Who receives it & why |
| --- | --- | --- |
| **`ServerCallRinging`** | `request_id`, `call_id`, `target_wallet` | **Server → Caller.** Acknowledgement that `ClientCallInitiate` succeeded: the target is registered, online, and not busy, the server has allocated `call_id`, and the callee's browser is currently ringing. The caller's UI switches to the **outgoing** `"Calling 0x…"` state and stores `call_id` so the caller can cancel it with `ClientCallCancel`. |
| **`ServerCallIncoming`** | `call_id`, `caller_wallet` | **Server → Callee (all open tabs).** Unsolicited push notification (no `request_id`) telling the recipient that `caller_wallet` is calling them right now. The callee's UI shows the **incoming** `"0x… is calling… [Accept] [Decline]"` overlay and stores `call_id` for `ClientCallAccept` / `ClientCallDecline`. |
| **`ServerCallAccepted`** | `request_id`, `call_id`, `room_slug`, `peer_wallet` | **Server → Both Caller and accepting Callee tab.** Signals that the call was answered (or matched via simultaneous glare) and delivers the shared private room's `room_slug` so both browsers enter `/chat/private/{room_slug}` and auto-join WebRTC voice (`CALL-70`). |
| **`ServerCallEnded`** | `request_id`, `call_id`, `reason`, `message` | **Server → Caller and/or Callee.** Terminal signal ending a ringing attempt or reporting why `ClientCallInitiate` could not ring (`call_id = 0` when no call was created, e.g. `OFFLINE`, `BUSY`, `NOT_REGISTERED`). Carries both the numeric `reason` enum for client state branching and the server-authored `message` text (empty for `HANDLED_ELSEWHERE`) so clients do not hardcode human copy. |

> **`ServerCallRinging` vs `ServerCallIncoming` — why two distinct frames?**
> They represent the **two opposite sides** of the exact same ringing state, with completely different UI, actions, and correlation semantics:
> - **`ServerCallRinging` goes only to the caller (Alice):** it carries `request_id` (matching her `ClientCallInitiate`) and `target_wallet` (Bob). Her UI shows **outgoing** ringing (`"Calling Bob… [Cancel]"`). The only action she can take is `ClientCallCancel(call_id)`.
> - **`ServerCallIncoming` goes only to the callee (Bob, fanned out to all his tabs):** it has **no** `request_id` (Bob didn't send a request) and carries `caller_wallet` (Alice). His UI shows an **incoming** call alert (`"Alice is calling… [Accept] [Decline]"`). The actions he can take are `ClientCallAccept(call_id)` or `ClientCallDecline(call_id)`.

#### `CallEndReason` enum values

| Value | Code | Meaning & UX behavior |
| --- | --- | --- |
| `0` | `CALL_END_REASON_UNSPECIFIED` | Default/unknown proto3 zero value (never sent intentionally). |
| `1` | `CALL_END_REASON_DECLINED` | Callee explicitly clicked **Decline** → caller sees `"Call declined"`. |
| `2` | `CALL_END_REASON_CANCELED` | Caller clicked **Cancel** or closed their last WS while ringing → callee's incoming overlay clears (`"Missed call"` / `"Call canceled"`). |
| `3` | `CALL_END_REASON_TIMEOUT` | Callee did not answer within 35 seconds → both sides clear UI (`"No answer"`). |
| `4` | `CALL_END_REASON_BUSY` | Callee is already in an active voice session (`is_user_in_voice`) or another ringing call → caller sees `"User is busy"`. |
| `5` | `CALL_END_REASON_OFFLINE` | Target wallet has active paid access, but has no open `/ws/chat` connection (or closed their last tab while ringing) → caller sees `"User is offline"`. |
| `6` | `CALL_END_REASON_HANDLED_ELSEWHERE` | Another tab of the same wallet accepted or declined the call → sibling tabs silently dismiss the overlay without showing an error. |
| `7` | `CALL_END_REASON_NOT_REGISTERED` | Target wallet has no active account on the app yet → caller sees `"Wallet not registered yet"` (future hook for the **Wallet Invite** epic). |

### 3. Codegen, Rust parsing/builders & client validation
- Run `npm run gen` / Bazel codegen so `assets/js/gen/chat.ts` and `//contracts/chat:chat_rs` reflect the new frames and `CallEndReason` constants.
- Extend `ClientEvent`, `parse_client_event`, and server payload builders (`call_ringing_payload`, `call_incoming_payload`, `call_accepted_payload`, `call_ended_payload`) in `server/src/chat/service.rs`.
- Wire exhaustive arms in `server/src/pages/chat/dispatch.rs` (returning `CALLS_NOT_ENABLED` until `CALL-50` implements `CallRegistry`).
- Extend `validateOutgoingCommand` in `assets/js/chat/protocol/outgoing.ts` for `target_wallet` (`0x` + 40 hex chars) and positive integer `call_id`.

## Implementation Areas

- `contracts/chat/chat.proto`
- `server/src/chat/service.rs`
- `server/src/pages/chat/dispatch.rs`
- `assets/js/chat/protocol/outgoing.ts`
- `assets/js/chat/protocol.test.ts`

## Tests and Acceptance

- [x] `npm run gen` and `bazel build //contracts/chat:chat_rs //assets/js:chat_ts` succeed cleanly.
- [x] Rust unit test in `server/src/chat/service.rs` verifies `parse_client_event` and payload encoding/decoding for all 8 call frames and every `CallEndReason` variant.
- [x] TypeScript unit test in `assets/js/chat/protocol.test.ts` verifies encode/decode round-trip for all 8 call frames, all 8 `CallEndReason` values, and outgoing validation for `target_wallet` and `call_id`.
- [x] Closure Compiler `ADVANCED` bundle builds cleanly and `bazel test //...` passes.

## Result

**Status: DONE**

### Implemented modules
- `contracts/chat/chat.proto` — added `CallEndReason` (`0..7`, including `CALL_END_REASON_NOT_REGISTERED` for future invite flow), `ClientCallInitiate`/`Accept`/`Decline`/`Cancel` (`ClientFrame` fields `14..17`), and `ServerCallRinging`/`Incoming`/`Accepted`/`Ended` (`ServerFrame` fields `16..19`) using wallet-first identity (`target_wallet`, `caller_wallet`, `peer_wallet`) and compact `uint32 call_id`.
- `server/src/chat/service.rs` & `server/src/pages/chat/dispatch.rs` — parsed all 4 client call frames into `ClientEvent`, added server payload builders, wired placeholder dispatch (`CALLS_NOT_ENABLED` until `CALL-50`), and added full Rust round-trip unit tests.
- `assets/js/chat/protocol/outgoing.ts` & `assets/js/chat/protocol.test.ts` — added outgoing validation for Ethereum `target_wallet` and positive integer `call_id`, plus full TypeScript encode/decode round-trip tests.
