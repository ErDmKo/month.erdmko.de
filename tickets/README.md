# Project Tickets

## Paid Chat Deployment Readiness

The 2026-11-06 review of commit `89bf688` found the open work below.
All 15 Bazel test targets passed, but that did not establish browser purchase-flow readiness.
Production was healthy on `0119811` at the time of the review.

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [AUTH-60](auth/AUTH-60-authorized-room-broadcasts.md) | P0 | Prevent unauthenticated WebSocket clients from receiving room broadcasts | Completed |
| [AUTH-70](auth/AUTH-70-pending-payment-recovery.md) | P0 | Recover pending payments without requesting another transfer | Completed |
| [AUTH-80](auth/AUTH-80-payment-network-consistency.md) | P1 | Align wallet network and payment configuration with the server | Completed |
| [AUTH-90](auth/AUTH-90-atomic-payment-activation.md) | P1 | Atomically record payment, nickname, and access | Completed |
| [DEPLOY-10](deployment/DEPLOY-10-accurate-chat-product-copy.md) | P1 | Correct pricing, authentication, encryption, and indexing claims | Completed |
| [DEPLOY-20](deployment/DEPLOY-20-wallet-flow-release-verification.md) | P1 | Verify the browser wallet flow and Linux release image | Completed |
| [DEPLOY-30](deployment/DEPLOY-30-client-error-logging.md) | P2 | Forward frontend runtime and wallet errors to server logs ([TELEM-10..40](telemetry/README.md)) | Completed |
| [DEPLOY-40](deployment/DEPLOY-40-bind-http-port-to-loopback.md) | P1 | Bind application HTTP port `8080` to loopback only (`127.0.0.1`) | Planned |
| [DEPLOY-50](deployment/DEPLOY-50-remove-unauthenticated-ws-echo.md) | P1 | Remove legacy unauthenticated echo WebSocket (`GET /ws`) and dead client module | Planned |

See the [deployment backlog](deployment/README.md) for dependencies and release acceptance.

## Performance

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [PERF-10](performance/PERF-10-static-asset-compression.md) | P2 | Build and serve precompressed Brotli/gzip static assets | Planned |

The [compression design](../assets/compression.md) is the detailed specification for PERF-10.
Compression is independent of the paid-chat deployment blockers.

## Localization

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [I18N-10](i18n/I18N-10-chat-localization.md) | P2 | Support English & Russian localization for `/chat` landing, onboarding, and rooms | Planned |

See the [localization backlog](i18n/README.md) for scope and SEO/metadata acceptance.

## Direct 1-on-1 Calls & User-Scoped WebSocket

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
| [CALL-90](calls/CALL-90-multi-room-multiplexed-voice.md) | P2 | Multi-room multiplexed GStreamer voice engine (1 stream per user) & per-room mute | Planned |

See the [direct calls backlog](calls/README.md) for execution order, dependencies, and key design decisions.

## Existing Backlogs

- [Chat MVP](chat-mvp/README.md)
- [Wallet authentication and paid access](auth/README.md)
- [Attachments](assets/README.md)
- [Voice](video/README.md)
- [Direct 1-on-1 calls](calls/README.md)
- [End-to-end encryption](e2ee/README.md)
- [Client error telemetry](telemetry/README.md)
