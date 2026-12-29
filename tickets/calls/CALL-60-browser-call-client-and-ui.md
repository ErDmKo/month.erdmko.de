---
title: "Persistent Client WebSocket on /chat and Outgoing/Incoming Call UI"
ticket: "CALL-60"
status: "completed"
draft: false
weight: 60
---

# CALL-60 Persistent Client WebSocket on /chat and Outgoing/Incoming Call UI

**Priority: P1. Browser call signaling client and UI controls.**

## Depends on

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md)
- [CALL-40](CALL-40-call-signaling-protobuf-contract.md)
- [CALL-50](CALL-50-server-call-state-machine.md)

## Goal

Connect authenticated, paid users to `GET /ws/chat` on **both** `/chat` (room-less mode) and `/chat/{room_id}` / `/chat/private/{room_id}`, and provide clean Direct DOM + Signal UI for initiating wallet-first calls (`0x...` address, QR-ready) and answering/declining incoming calls from anywhere in the chat app.

## Scope

### 1. Shared user WebSocket lifecycle (`assets/js/chat/`)
- Extract the WebSocket connect / binary Protobuf encode-decode / `CLIENT_FRAME_PING` heartbeat / session-expiry handling out of `assets/js/chat/chat-ui/init.ts` into a reusable socket controller (`assets/js/chat/protocol/connection.ts` or similar).
- Mount the socket in **both** entry points:
  - On `/chat` (`assets/js/chat/chat-ui/onboarding.ts`): once `fetchSessionTask` (or completed payment) confirms `has_active_access`, open `/ws/chat` **without** sending `ClientJoin` so the user is immediately online and reachable for calls.
  - On `/chat/{room_id}` & `/chat/private/{room_id}` (`assets/js/chat/chat-ui/init.ts`): open `/ws/chat` and send `ClientJoin { room_slug }` as before.

### 2. Call client state & controller (`assets/js/chat/calls/`)
Follow `assets/js/CODESTYLE.md` (explicit `ctx: Window`, named-index `TupleOf`, Direct DOM + Signals, zero external dependencies):
- Reactive call state (`idle` | `ringing_out` | `ringing_in` | `connecting`):
  - Active `callId: number`, `peerWallet: string`, status/error message.
- Outgoing actions:
  - `initiateCall(targetWallet)` → strips optional `ethereum:` URI prefix, validates `0x` + 40 hex chars, and triggers `CLIENT_FRAME_CALL_INITIATE`.
  - `cancelCall()` → triggers `CLIENT_FRAME_CALL_CANCEL`.
- Incoming actions:
  - `acceptCall()` → triggers `CLIENT_FRAME_CALL_ACCEPT`.
  - `declineCall()` → triggers `CLIENT_FRAME_CALL_DECLINE`.
- Incoming server frame reactions:
  - `SERVER_FRAME_CALL_RINGING` → update state to `ringing_out`.
  - `SERVER_FRAME_CALL_INCOMING` → update state to `ringing_in` (visual banner only in `CALL-60`; server-provided ringtone audio is deferred to a dedicated ticket).
  - `SERVER_FRAME_CALL_ENDED` → reset call state and show a concise status notice (`Wallet not registered yet`, `User is offline`, `User is busy`, `Call declined`, `No answer`, or silently clear on `HANDLED_ELSEWHERE`).
  - `SERVER_FRAME_CALL_ACCEPTED` → emit accepted event with `{ roomSlug, peerWallet }` for room entry (`CALL-70`).
- Non-goals (explicitly deferred to separate tickets):
  - WebSocket auto-reconnect on `/chat`.
  - Server-provided ringtone audio.
  - Copy-own-address button & QR-code display/scanning UX.

### 3. Outgoing & incoming UI (`assets/js/chat/calls/template.ts`, `assets/css/style.css`)
- **Outgoing call controls:**
  - On `/chat` (visible when `has_active_access`): compact "Call wallet address (`0x...`)" input + **Call** button.
  - Inside `/chat/{room_id}`: quick **Call** button on messages from other wallets (uses `sender_id` wallet address to trigger `initiateCall`).
  - While `ringing_out`: visible banner showing `Calling 0x1234…abcd…` and a **Cancel** button.
- **Incoming call overlay/banner:**
  - Fixed accessible banner (`role="alertdialog"`, `aria-live="assertive"`) rendered on `/chat`, `/chat/{room_id}`, and `/chat/private/{room_id}` whenever `ringing_in` is active:
    - Shows `0x1234…abcd is calling…` with **Accept** and **Decline** buttons.

## Implementation Areas

- `assets/js/chat/protocol/` (shared WS lifecycle helper)
- `assets/js/chat/calls/` (new: `state.ts`, `index.ts`, `template.ts`, `calls.test.ts`)
- `assets/js/chat/chat-ui/onboarding.ts`, `init.ts`
- `assets/js/chat/messages/template.ts` (quick Call action on other senders)
- `assets/css/style.css`

## Tests and Acceptance

- [x] Authorized paid user on `/chat` opens `/ws/chat` without sending `ClientJoin` and maintains heartbeat pings.
- [x] Unauthenticated / unpaid visitor on `/chat` does **not** open `/ws/chat`.
- [x] Submitting a wallet address in the Call form sends `ClientCallInitiate`, displays `Calling 0x…`, and lets the caller cancel (`ClientCallCancel`).
- [x] Receiving `ServerCallIncoming` renders the incoming-call banner on `/chat` and room pages; clicking Accept / Decline sends the corresponding frame.
- [x] Receiving `ServerCallEnded` clears the ringing/incoming UI and maps every `CallEndReason` cleanly (`HANDLED_ELSEWHERE` clears silently).
- [x] TypeScript unit tests and Closure Compiler `ADVANCED` bundle build (`bazel test //...`) pass cleanly.

## Result

**Status: DONE**

### Implemented modules
- `contracts/chat/chat.proto` & `server/src/chat/service.rs` — added `ServerCallEnded.message` (`field 4`) and `call_end_reason_message(reason)` so all call-end notices come directly from the server (empty string for `HANDLED_ELSEWHERE`).
- `server/templates/{_call_i18n_attrs.html,chat_landing.html,chat.html}` — server-rendered `data-call-*` attributes supplying all Call UI labels so `assets/js/chat/calls/` contains zero hardcoded human prose.
- `assets/js/chat/protocol/connection.ts` — extracted reusable `createChatConnection` + top-level `connectChat` / `disconnectChat` / `isChatConnected` returning a discriminated `ObserverInstance<ChatConnEvent>` event stream (no callbacks, `isFunction` type guard, 5s `CLIENT_FRAME_PING` heartbeat, no auto-reconnect).
- `assets/js/chat/calls/{state.ts,template.ts,index.ts,calls.test.ts}` — discriminated union `Signal<CallSession>` (`IDLE | RINGING_OUT | RINGING_IN | ACCEPTED`, making impossible states unrepresentable with atomic `CALL_SESSION_IDLE` reset), numeric request-kind IDs (`1..4`), `ObserverInstance<CallEvent>` (`CALL_EVENT_ACCEPTED`), top-level action functions, Direct DOM Call form & fixed `role="alertdialog"` overlay, and 6 unit tests.
- `assets/js/chat/chat-ui/{init.ts,onboarding.ts,events.ts}`, `assets/js/chat/messages/{template.ts,handler.ts,init.ts}`, `assets/js/chat/index.ts`, `assets/js/utils/observer.ts`, `assets/css/style.css` — mounted room-less `/ws/chat` on `/chat` for paid users only, wired server-driven Call form & overlay across `/chat` and room pages, added quick **Call** buttons (`data-call-wallet`) on messages from other wallets, and added a store-reset TODO in `utils/observer.ts`.
