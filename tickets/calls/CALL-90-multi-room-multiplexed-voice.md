---
title: "Multi-Room Multiplexed GStreamer Voice Engine and Per-Room Mute"
ticket: "CALL-90"
status: "planned"
draft: false
weight: 90
---

# CALL-90 Multi-Room Multiplexed GStreamer Voice Engine and Per-Room Mute

**Priority: P2. Post-MVP voice scalability enhancement.**

## Depends on

- [CALL-10](CALL-10-user-scoped-ws-and-registry.md)
- [CALL-70](CALL-70-seamless-room-entry-and-auto-voice.md)

## Goal

Scale voice across multiple concurrent rooms over a **single** client WebRTC `RTCPeerConnection` (one inbound Opus stream, one server-mixed outbound Opus stream), allowing a user to listen to and speak into multiple rooms simultaneously with independent per-room mute controls.

## Architectural Design

Currently, `server/src/voice/gst/` creates one `gstreamer::Pipeline` per room (`VOICE_GST: HashMap<room_slug, RoomPipeline>`), which restricts each WebSocket connection to one active voice room at a time.

With a unified per-peer audio graph:
- Each connected voice user owns **one** `ParticipantPipeline` (`appsrc → depay → opusdec → audioconvert → audioresample → tee` for inbound mic, and `audiomixer → opusenc → rtpopuspay → appsink` for outbound mixed ears) fed by their single `RTCPeerConnection`.
- Room voice membership becomes a routing table `rooms: HashMap<room_slug, HashMap<peer_id, VoiceMemberState { speak_muted }>>`.
- A GStreamer `MixLink(source.tee → queue → dest.mixer)` exists iff there is at least one room `r` where `source` is speaking (`!speak_muted`) and `dest` is a voice member of `r` (`source != dest`).
- Joining voice in a 2nd room (`ClientVoiceJoin { room_slug }`) requires **no new WebRTC Offer/Answer/ICE** — the server updates `MixLink` connections in place and broadcasts `ServerVoiceState`.
- Leaving voice in one room (`ClientVoiceLeave { room_slug }`) removes only that room's routing; the `RTCPeerConnection` and `ParticipantPipeline` are torn down only when the user leaves their **last** voice room (or disconnects).

## Scope

### 1. Protobuf extension (`contracts/chat/chat.proto`)
- Add `ClientVoiceMute { string request_id = 1; string room_slug = 2; bool muted = 3; }` to `ClientFrame`.
- Add `bool muted = 3;` to `VoiceParticipant` so `ServerVoiceState` reflects per-room mute state for all participants.

### 2. Unified GStreamer `VoiceGraph` (`server/src/voice/gst/`, `server/src/voice/mod.rs`)
- Replace per-room `HashMap<room_slug, RoomPipeline>` with a shared per-peer `VoiceGraph` managing `ParticipantPipeline` nodes and room-driven `MixLink` edges.
- Recompute/toggle links cleanly when a peer joins a room, leaves a room, or toggles per-room `muted` (handling the case where two peers share multiple rooms and `source` is muted in room A but unmuted in room B).
- Preserve all deadlock-avoidance invariants from `VOICE-95` (never hold the graph lock across blocking `pull_rtp`, `push_rtp`, or GStreamer state transitions).

### 3. `ChatWs` voice actor & browser client
- Track `voice_rooms: HashMap<String, bool>` (room_slug → muted) on `VoiceSessionState` instead of a single `room_slug`.
- On `ClientVoiceJoin`: reuse existing `PeerHandle` if already negotiated; only expect `ClientVoiceOffer` when transitioning from `0 → 1` voice rooms.
- On `ClientVoiceMute`: update per-room mute flag, refresh `VoiceGraph` routing, and broadcast updated `ServerVoiceState { room_slug }` to that room.
- Client UI: per-room mute button sends `ClientVoiceMute { room_slug, muted }` (keeping local mic track active whenever at least one room is unmuted; muting local track only when muted in all joined voice rooms).

## Implementation Areas

- `contracts/chat/chat.proto` (+ codegen)
- `server/src/voice/gst/{mod.rs,participant.rs,mixer.rs}`
- `server/src/voice/{mod.rs,service.rs,voice_actor.rs}`
- `server/src/pages/chat/dispatch.rs`
- `assets/js/chat/voice/`

## Tests and Acceptance

- [ ] A user can join voice in `room-a` and `room-b` over one WebRTC `RTCPeerConnection` and receive mixed audio from peers in both rooms.
- [ ] Sending `ClientVoiceMute { room_slug: "room-a", muted: true }` stops forwarding the user's audio to `room-a`-only peers while `room-b` peers continue hearing the user.
- [ ] Leaving voice in `room-a` keeps the WebRTC connection and `room-b` audio uninterrupted; leaving `room-b` tears down the peer connection and GStreamer node cleanly.
- [ ] `bazel test //...` passes with zero GStreamer teardown deadlocks or leaked pads.
