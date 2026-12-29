---
title: "Resettable Store Helper and Split ChatUiState into Domain Tuples"
ticket: "ARCH-10"
status: "planned"
draft: false
weight: 10
---

# ARCH-10 Resettable Store Helper and Split `ChatUiState` into Domain Tuples

**Priority: P2. Reduces coupling across onboarding, rooms, voice, and future multi-room switching.**

## Depends on

- [CALL-80](../calls/CALL-80-e2e-direct-call-verification.md)

## Goal

1. Add a lightweight reset capability (`createResettableStore` / `SIGNAL_RESET`) in `assets/js/utils/observer.ts` so state slices can reset to their initial defaults atomically without repeating default constants.
2. Split the 20-slot `ChatUiState` tuple (`assets/js/chat/chat-ui/state.ts`) into small, cohesive domain tuples (`AuthState`, `RoomState`, `VoiceState`) so each feature module only imports and receives the slice it owns.

## Scope

### 1. Resettable signal helper (`assets/js/utils/observer.ts`)
- Resolve the `TODO` at `assets/js/utils/observer.ts:175` by evaluating and introducing a minimal zero-overhead reset helper (either `createResettableStore(initial)` or a helper `resetStore(initial, sig)`) compatible with existing `Signal<T>` / `ReadonlySignal<T>` consumers and Closure Compiler `ADVANCED`.
- Add unit tests in `assets/js/utils/observer.test.ts`.

### 2. Split `ChatUiState` into focused domain tuples
- Break `assets/js/chat/chat-ui/state.ts` into:
  - **`AuthState`** (wallet address, nickname, `hasActiveAccess`, `accessUntil`, `authInFlight`, `pendingTxHash`, auth banner error) — used by `onboarding.ts` and `join-form-handler.ts`.
  - **`RoomState`** (`isOnline`, `isJoined`, `joinInFlight`, `status`, `error`, `roomSlug`, `roomId`, `message`, `uploadVisible`) — used by `chat-ui/init.ts`, `messages/`, `attachments/`.
  - **`VoiceState`** (`inCall`, `status`, `muted`, `audioBlocked`, `participants`) — owned by `assets/js/chat/voice/` and passed into the voice bar template.
- Keep all tuple definitions strictly derived with `TupleOf` / `ReadonlyTupleOf` and named top-level index constants per `assets/js/CODESTYLE.md`.
- Ensure `/chat` onboarding no longer allocates unused room, composer, upload, or voice signals.

## Implementation Areas

- `assets/js/utils/observer.ts`, `observer.test.ts`
- `assets/js/chat/chat-ui/state.ts`, `init.ts`, `template.ts`, `onboarding.ts`, `join-form-handler.ts`, `message-form-handler.ts`, `events.ts`
- `assets/js/chat/voice/ui.ts`, `index.ts`
- `assets/js/chat/chat-ui/chat-ui.test.ts`, `assets/js/chat/voice/voice.test.ts`

## Tests and Acceptance

- [ ] `onboarding.ts` only allocates `AuthState` (no unused room/voice/upload signals).
- [ ] `voice/` owns and mutates `VoiceState` directly without indexing unrelated `ChatUiState` slots.
- [ ] `chat-bundle.js` Brotli size stays equal or smaller under Closure Compiler `ADVANCED`.
- [ ] All Bazel unit tests (`bazel test //...`) and E2E suites pass with zero regressions.
