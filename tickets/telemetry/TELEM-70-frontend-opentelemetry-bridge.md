---
title: "Frontend OpenTelemetry Bridge (W3C traceparent, Page Views, Web Vitals & Funnel Spans)"
ticket: "TELEM-70"
status: "planned"
draft: false
weight: 70
---

# TELEM-70 Frontend OpenTelemetry Bridge (W3C `traceparent`, Page Views, Web Vitals & Funnel Spans)

**Priority: P2. Lightweight Closure-compatible browser telemetry bridge producing standard OpenTelemetry spans & funnel metrics.**

## Depends on

- [`TELEM-50`](TELEM-50-otlp-compressed-spool-and-pull-pipeline.md) (**Blocker** — OTLP spool/delivery pipeline)
- [`TELEM-60`](TELEM-60-backend-opentelemetry-instrumentation.md) (**Blocker** — Backend OTel SDK, W3C `traceparent` middleware, and `OtelTelemetrySink`)

## Why Not `@opentelemetry/sdk-trace-web`?

- The official browser OTel SDK adds `~40–70 KiB` gzipped (3–4× larger than the entire `17 KiB` `chat-bundle.js`), conflicts with `Google Closure Compiler ADVANCED` (`assets/js/CODESTYLE.md`), and would require exposing a public OTLP collector endpoint vulnerable to spam.
- Instead, we extend our existing ultra-compact binary Protobuf `POST /telemetry` pipeline (`TELEM-10..40`) into a **thin W3C-compatible OTel bridge**: the browser sends tiny numeric Protobuf events + W3C `traceparent`, and the Rust server (`OtelTelemetrySink`) emits 100% standard OTLP Spans, Metrics, and Logs after `Origin`, rate-limit, and sanitization checks.

## Goal

Give full visibility into real visitor behavior on `chat.erdmko.dev` (and optionally `erdmko.dev`) — page loads, traffic sources (`Referer` / UTM), browser wallet presence, Web Vitals, and step-by-step onboarding/call conversion funnel — linked end-to-end with backend Rust spans via W3C `traceparent`, while keeping `chat-bundle.js` growth `< 1 KiB` Brotli and Lighthouse at `99–100%`.

## Scope

### 1. Protobuf Contract Extension (`contracts/telemetry/telemetry.proto`)

- Extend `TelemetryEvent` (preserving backward compatibility and server-only string decoding):
  - Optional `bytes trace_id` (16 bytes) and `bytes span_id` (8 bytes) for W3C Trace Context correlation.
  - Optional `uint32 duration_ms` (span duration for page loads, wallet RPCs, SIWE sign-in, payment confirmation, voice join).
  - Optional sanitized short metadata fields (`referrer_host`, `utm_source`, `utm_campaign`) — capped and scrubbed server-side.
  - New numeric `TelemetryKind` / `TelemetryOp` enum values:
    - `PAGE_VIEW` (initial landing/room load with Navigation Timing `TTFB`, `DOMContentLoaded`, viewport class, and `providers` bitmask including `NONE` when no EIP-1193 wallet is installed).
    - Onboarding funnel steps: `WALLET_CONNECT_CLICK`, `WALLET_CONNECTED`, `SIWE_SIGN_START`, `SIWE_VERIFIED`, `PAYMENT_SEND_START`, `PAYMENT_ACTIVATED`.
    - Engagement milestones: `ROOM_JOINED`, `CALL_INITIATED`, `CALL_ACCEPTED`, `VOICE_JOINED`.
- Regenerate `assets/js/gen/telemetry.ts` (`npm run gen`) and Rust prost types with zero client-side enum strings or decoders.

### 2. Lightweight W3C `traceparent` & Client Hooks (`assets/js/telemetry/` & `assets/js/chat/telemetry.ts`)

- Add a tiny helper in `assets/js/telemetry/` using `ctx.crypto.getRandomValues` to mint a 16-byte `trace_id` per page/flow and 8-byte `span_id` per operation, formatting W3C `traceparent: 00-<hex32>-<hex16>-01`.
- Attach `traceparent` header to `/auth/*` `fetch` calls (`assets/js/chat/auth/api.ts`) and include `(trace_id, span_id)` in emitted `TelemetryEvent` messages so browser actions and Rust Actix-Web spans appear in the **same distributed trace waterfall**.
- Report `PAGE_VIEW` once per load (via `pagehide` / post-load idle) with Navigation Timing (`TTFB`, `FCP` if available), `document.referrer` host, `utm_source`/`utm_campaign`, and `detectProviderFlags(ctx)`.
- Instrument onboarding (`assets/js/chat/chat-ui/onboarding.ts`), call initiation/accept (`assets/js/chat/calls/index.ts`), and voice join (`assets/js/chat/voice/index.ts`) with start/duration funnel spans.
- Strict privacy guarantees:
  - Never send wallet addresses, nicknames, message bodies, filenames, or private room slugs in telemetry payloads.
  - Zero third-party scripts, zero cookies, zero consent banners.

### 3. Server Decoding to OTLP Spans & Funnel Metrics (`server/src/telemetry/`)

- Extend `server/src/telemetry/sanitize.rs` and `OtelTelemetrySink` to:
  - Reconstruct true OTLP **Client Spans** (`SpanKind::Client`) using the browser's `trace_id`, `span_id`, `client_timestamp_ms`, and `duration_ms` (clamped against clock skew).
  - Emit OTLP funnel counters (`chat.funnel.step` by `step`, `wallet_present`, `providers`, `referrer_host`) and page-load latency histograms (`browser.page.ttfb_ms`).
  - Keep existing `POST /telemetry` security guards (`Origin`, `16 KiB` body cap, `16`-event batch cap, per-IP rate limit, secret scrubbing).

## Implementation Areas

- `contracts/telemetry/telemetry.proto`
- `assets/js/telemetry/{index.ts,trace.ts,telemetry.test.ts}`
- `assets/js/chat/{telemetry.ts,auth/api.ts,chat-ui/onboarding.ts,calls/index.ts,voice/index.ts}`
- `server/src/telemetry/{http.rs,sanitize.rs,sink.rs,tests.rs}`
- `tests/e2e/suites/telemetry.test.ts`

## Tests and Acceptance

- [ ] Unit tests verify W3C `traceparent` formatting, Protobuf round-trip of `trace_id`/`span_id`/`duration_ms`, and zero leaked enum/debug strings in Closure-compiled `chat-bundle.js`.
- [ ] `chat-bundle.js` Brotli size increase is `< 1 KiB` and Lighthouse remains `99–100%`.
- [ ] Server tests verify browser `trace_id` correlates with Actix-Web `POST /auth/nonce` / `POST /auth/verify` spans and that `OtelTelemetrySink` emits valid OTLP spans and funnel metrics while scrubbing sensitive URLs/secrets.
- [ ] Puppeteer E2E (`tests/e2e/suites/telemetry.test.ts`) verifies `PAGE_VIEW` + funnel events flush via `POST /telemetry` (`204`) without blocking UX or leaking wallet addresses/private slugs.
- [ ] Replaying a production pull via `TELEM-50` displays a unified browser→server trace waterfall and wallet onboarding conversion funnel in local ClickStack.
