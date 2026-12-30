# Project Tickets

## Active Execution Queues

All open work across the repository is grouped into four sequential queues ordered by production risk, user impact, and technical dependencies.

### Queue 1 — Production Hardening, Subdomain Separation & Critical Call UX (P1)

| Order | Ticket | Priority | Work | Status |
| --- | --- | --- | --- | --- |
| 1 | [DEPLOY-40](deployment/DEPLOY-40-bind-http-port-to-loopback.md) | P1 | Bind application HTTP port `8080` to loopback only (`127.0.0.1`) | Completed |
| 2 | [DEPLOY-50](deployment/DEPLOY-50-remove-unauthenticated-ws-echo.md) | P1 | Remove legacy unauthenticated echo WebSocket (`GET /ws`) and dead client module | Completed |
| 3 | [DEPLOY-60](deployment/DEPLOY-60-chat-subdomain-routing.md) | P1 | Serve Chat as a standalone sub-product subdomain (`chat.erdmko.dev`) with reusable host routing | Completed |
| 4 | [AUTH-100](auth/AUTH-100-one-time-five-year-access-payment.md) | P1 | Backend-only payment config & one-time 5-year access pass | Completed |
| 5 | [CALL-81](calls/CALL-81-ws-auto-reconnect.md) | P1 | Bounded exponential-backoff WebSocket auto-reconnect on `/chat` and rooms | Planned |
| 6 | [CALL-82](calls/CALL-82-wallet-address-and-qr-calling.md) | P1 | Own `0x...` address copy UX, `ethereum:` QR display & QR-code call scanning | Planned |
| 7 | [CALL-83](calls/CALL-83-server-ringtone-audio.md) | P1 | Server-provided ringtone & ringback audio with autoplay handling | Planned |
| 8 | [TELEM-50](telemetry/TELEM-50-otlp-compressed-spool-and-pull-pipeline.md) | P1 | **Blocker for `TELEM-60`/`70`:** Compressed OTLP disk spool on VPS + local SSH pull & ClickStack replay | Planned |
| 9 | [TELEM-60](telemetry/TELEM-60-backend-opentelemetry-instrumentation.md) | P1 | Backend OpenTelemetry (Rust / Actix-Web spans, metrics, logs, `OtelTelemetrySink`) *(blocked by `TELEM-50`)* | Planned |
| 10 | [TELEM-70](telemetry/TELEM-70-frontend-opentelemetry-bridge.md) | P2 | Frontend OpenTelemetry bridge (W3C `traceparent`, page views, Web Vitals & funnel spans) *(blocked by `TELEM-50`, `TELEM-60`)* | Planned |

### Queue 2 — Frontend Architecture Refactors (P2)

| Order | Ticket | Priority | Work | Status |
| --- | --- | --- | --- | --- |
| 11 | [ARCH-10](arch/ARCH-10-resettable-store-and-split-chat-ui-state.md) | P2 | `SIGNAL_RESET` / resettable store helper & split `ChatUiState` into domain tuples | Planned |
| 12 | [ARCH-20](arch/ARCH-20-transport-level-request-id-correlation.md) | P2 | Lift `request_id` generation & response/error correlation to `assets/js/chat/protocol/` | Planned |

### Queue 3 — Localization & Performance (P2)

| Order | Ticket | Priority | Work | Status |
| --- | --- | --- | --- | --- |
| 13 | [I18N-05](i18n/I18N-05-generated-i18n-contract.md) | P2 | Bazel-generated Server↔Client i18n contract (`gen/i18n.ts` + Rust/Tera keys) | Planned |
| 14 | [I18N-10](i18n/I18N-10-chat-localization.md) | P2 | Support English & Russian localization for `/chat` landing, onboarding, and rooms | Planned |
| 15 | [PERF-10](performance/PERF-10-static-asset-compression.md) | P2 | Build and serve precompressed Brotli/gzip static assets | Planned |

### Queue 4 — Post-MVP Product Epics (P2 / P3)

| Order | Ticket | Priority | Work | Status |
| --- | --- | --- | --- | --- |
| 16 | [CALL-84](calls/CALL-84-wallet-invite-flow.md) | P2 | Actionable wallet invite link / share flow on `NOT_REGISTERED` call end | Planned |
| 17 | [CALL-90](calls/CALL-90-multi-room-multiplexed-voice.md) | P2 | Multi-room multiplexed GStreamer voice engine (1 stream per user) & per-room mute | Planned |
| 18 | [CONTACTS-10](contacts/CONTACTS-10-address-book-trusted-peers-and-blocklist.md) | P3 | Wallet address book, personal aliases, trusted peers, blocklist & DND policies | Planned |
| 19 | [ROOMS-10](rooms/ROOMS-10-managed-private-rooms-and-moderation.md) | P3 | User-created managed private group rooms, dynamic roles & moderation | Planned |
| 20 | [E2EE-00..50](e2ee/README.md) | P3 | End-to-end encryption for messages and attachments | Planned |

---

## Completed Release Tracks

### Paid Chat Deployment Readiness (`AUTH-60..90`, `DEPLOY-10..30`)

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [AUTH-60](auth/AUTH-60-authorized-room-broadcasts.md) | P0 | Prevent unauthenticated WebSocket clients from receiving room broadcasts | Completed |
| [AUTH-70](auth/AUTH-70-pending-payment-recovery.md) | P0 | Recover pending payments without requesting another transfer | Completed |
| [AUTH-80](auth/AUTH-80-payment-network-consistency.md) | P1 | Align wallet network and payment configuration with the server | Completed |
| [AUTH-90](auth/AUTH-90-atomic-payment-activation.md) | P1 | Atomically record payment, nickname, and access | Completed |
| [DEPLOY-10](deployment/DEPLOY-10-accurate-chat-product-copy.md) | P1 | Correct pricing, authentication, encryption, and indexing claims | Completed |
| [DEPLOY-20](deployment/DEPLOY-20-wallet-flow-release-verification.md) | P1 | Verify the browser wallet flow and Linux release image | Completed |
| [DEPLOY-30](deployment/DEPLOY-30-client-error-logging.md) | P2 | Forward frontend runtime and wallet errors to server logs ([TELEM-10..40](telemetry/README.md)) | Completed |

### Direct 1-on-1 Calls MVP (`CALL-10..80`)

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [CALL-10](calls/CALL-10-user-scoped-ws-and-registry.md) | P0 | Flexible room-less user-scoped WebSocket (`GET /ws/chat`) & `UserConnectionRegistry` | Completed |
| [CALL-20](calls/CALL-20-per-user-storage-quotas-and-room-model.md) | P0 | Per-user storage quotas, eviction & open/closed (`public`/`private`) room schema | Completed |
| [CALL-30](calls/CALL-30-direct-rooms-and-acl.md) | P0 | Ownerless private 1-on-1 room creation & closed-room ACL enforcement | Completed |
| [CALL-40](calls/CALL-40-call-signaling-protobuf-contract.md) | P1 | Call signaling Protobuf contract (`contracts/chat/chat.proto`) & codegen | Completed |
| [CALL-50](calls/CALL-50-server-call-state-machine.md) | P1 | Server call state machine (`CallRegistry`) | Completed |
| [CALL-60](calls/CALL-60-browser-call-client-and-ui.md) | P1 | Persistent `/ws/chat` on `/chat` + outgoing & incoming call UI | Completed |
| [CALL-70](calls/CALL-70-seamless-room-entry-and-auto-voice.md) | P1 | Seamless 1-on-1 room entry, auto-join voice & autoplay fallback | Completed |
| [CALL-80](calls/CALL-80-e2e-direct-call-verification.md) | P2 | Two-browser E2E tests for 1-on-1 calls, room-less WS & direct-room ACL | Completed |

---

## Backlog Directories

- [Deployment & operations hardening](deployment/README.md)
- [Direct 1-on-1 calls](calls/README.md)
- [Frontend architecture & refactors](arch/README.md)
- [Localization (i18n)](i18n/README.md)
- [Performance & compression](performance/README.md)
- [Address book & call privacy](contacts/README.md)
- [Managed private rooms & moderation](rooms/README.md)
- [End-to-end encryption](e2ee/README.md)
- [Chat MVP](chat-mvp/README.md)
- [Wallet authentication and paid access](auth/README.md)
- [Attachments](assets/README.md)
- [Voice](video/README.md)
- [Telemetry & OpenTelemetry](telemetry/README.md)
