---
title: "Seamless 1-on-1 Room Entry, Auto-Join Voice and Autoplay Fallback"
ticket: "CALL-70"
status: "planned"
draft: false
weight: 70
---

# CALL-70 Seamless 1-on-1 Room Entry, Auto-Join Voice and Autoplay Fallback

**Priority: P1. Smooth transition from accepted call into live 1-on-1 voice audio.**

## Depends on

- [CALL-30](CALL-30-direct-rooms-and-acl.md)
- [CALL-60](CALL-60-browser-call-client-and-ui.md)

## Goal

When `ServerCallAccepted { room_slug, peer_nickname }` arrives, automatically transition both users into the private 1-on-1 room, start WebRTC voice, handle browser autoplay restrictions gracefully, and display a clear 1-on-1 room header.

## Scope

### 1. Room transition on `ServerCallAccepted`
Support clean entry from both pages:
- **From `/chat` (landing page):** navigate to `/chat/private/${encodeURIComponent(roomSlug)}?autovoice=1`.
- **From `/chat/{other_room}` or `/chat/private/{other_room}` (already mounted room page):**
  - Because `CALL-10` supports switching rooms on the same `/ws/chat` socket, either:
    - switch rooms in-place (`ClientJoin { room_slug }` + reset message/attachment/voice UI state + `ctx.history.pushState(null, '', '/chat/private/' + encodeURIComponent(roomSlug))`) while keeping the WebSocket and click user gesture alive, **or**
    - navigate to `/chat/private/${encodeURIComponent(roomSlug)}?autovoice=1` as a simpler unified path if in-place reset proves noisy.
  - Prefer in-place switching if the room state reset is clean, with `?autovoice=1` always supported for `/chat` → `/chat/private/{room}` navigation.

### 2. Auto-join voice (`assets/js/chat/voice/index.ts`, `assets/js/chat/chat-ui/init.ts`)
- Detect `?autovoice=1` on room initialization and strip the query parameter via `ctx.history.replaceState` so refreshing the page does not unexpectedly re-join voice later.
- Immediately after `CHAT_UI_JOINED` (non-null `senderId`) fires for the accepted room, trigger `CHAT_UI_VOICE_JOIN` once.
- **Browser Autoplay Policy fallback (`assets/js/chat/voice/peer.ts`, `ui.ts`):**
  - Because full-page navigation (`?autovoice=1`) loses the user click gesture, `remoteAudio.play()` can reject with `NotAllowedError`.
  - Catch `NotAllowedError` in `playVoiceRemoteAudioTask` and surface a reactive **"Enable Audio"** button in the voice bar that calls `remoteAudio.play()` on click and hides itself once playback starts.

### 3. Private 1-on-1 room presentation (`server/templates/chat.html`, `assets/js/chat/chat-ui/template.ts`)
- When `is_private_room` and `peer_nickname` are set (by `CALL-30` on `GET /chat/private/{room_id}`), render the heading as `Direct chat with <peer_nickname>` (instead of the random room slug) while keeping `data-room-id="{{ room_id }}"` for WebSocket `ClientJoin`.
- Keep `noindex, nofollow` and all existing room features (text messages, chunked attachments, mute/leave voice) working identically inside the closed 1-on-1 room.

## Implementation Areas

- `assets/js/chat/calls/index.ts`
- `assets/js/chat/chat-ui/init.ts`, `template.ts`, `events.ts`
- `assets/js/chat/voice/index.ts`, `peer.ts`, `ui.ts`
- `server/templates/chat.html`

## Tests and Acceptance

- [ ] Accepting a call from `/chat` navigates to `/chat/private/<slug>`, strips `?autovoice=1`, joins the room, and starts voice negotiation automatically.
- [ ] Accepting a call from another room switches cleanly into the private room without leaving a dangling voice peer in the previous room.
- [ ] If `audio.play()` rejects with `NotAllowedError`, the "Enable Audio" fallback button appears and resumes playback on click without dropping the WebRTC peer connection.
- [ ] Private 1-on-1 room pages display the peer's nickname in the header rather than the raw random slug.
- [ ] Unit tests and `bazel test //...` pass.
