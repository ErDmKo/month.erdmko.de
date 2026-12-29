---
title: "Server-Provided Ringtone and Ringback Audio"
ticket: "CALL-83"
status: "planned"
draft: false
weight: 83
---

# CALL-83 Server-Provided Ringtone and Ringback Audio

**Priority: P1. Ensures incoming and outgoing calls are audibly noticeable even when `/chat` is open in a background tab.**

## Depends on

- [CALL-60](CALL-60-browser-call-client-and-ui.md)
- [CALL-70](CALL-70-seamless-room-entry-and-auto-voice.md)

## Goal

Deliver subtle, lightweight ringtone (incoming) and ringback (outgoing) audio hosted by the server, loop playback during `CALL_PHASE_RINGING_IN` / `CALL_PHASE_RINGING_OUT`, stop immediately on every terminal transition, and handle browser Autoplay Policy gracefully.

## Scope

### 1. Server-hosted static audio assets
- Add small compressed audio files (e.g. Opus/OGG or MP3/WAV under `assets/audio/`) packaged through Bazel runfiles and served via `/static/audio/...` (no client-side WebAudio oscillator hacks; sound design stays server-controlled and cacheable).
- Expose asset URLs via Tera data attributes in `server/templates/_call_i18n_attrs.html` (versioned with `?v={{ asset_version }}`).

### 2. Reactive ring playback controller (`assets/js/chat/calls/`)
- Subscribe to `CALL_CTX_SESSION`:
  - `CALL_PHASE_RINGING_OUT` → loop ringback tone.
  - `CALL_PHASE_RINGING_IN` → loop incoming ringtone.
  - Any other phase (`IDLE`, `INITIATING`, `ACTING`, `ACCEPTED`) or WS disconnect → immediately pause and reset `currentTime = 0`.
- Catch `NotAllowedError` cleanly (reusing `isAutoplayNotAllowedError`) so blocked autoplay never throws unhandled rejections or blocks the call overlay; optionally show a muted-ringtone hint or unlock audio on first user interaction.

### 3. Multi-tab audio discipline
- When Tab 1 accepts or declines and sibling Tab 2 receives `CALL_END_REASON_HANDLED_ELSEWHERE`, Tab 2 immediately stops its ringtone without lingering playback.

## Implementation Areas

- `assets/audio/` and `assets/BUILD.bazel` / `server/BUILD.bazel`
- `server/templates/_call_i18n_attrs.html`
- `assets/js/chat/calls/` (ringtone controller + tests)
- `tests/e2e/suites/direct-calls.test.ts`

## Tests and Acceptance

- [ ] Outgoing ringing plays the server-hosted ringback asset in a loop and stops immediately on cancel, end, accept, or disconnect.
- [ ] Incoming ringing plays the server-hosted ringtone asset and stops immediately on accept, decline, cancel, timeout, or `HANDLED_ELSEWHERE`.
- [ ] Autoplay `NotAllowedError` is handled cleanly with zero console errors or unhandled promise rejections.
- [ ] Unit tests, `bazel test //...`, and E2E tests pass.
