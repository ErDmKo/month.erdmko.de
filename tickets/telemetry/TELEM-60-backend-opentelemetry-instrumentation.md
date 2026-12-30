---
title: "Backend OpenTelemetry Instrumentation (Rust / Actix-Web Spans, Metrics & Logs)"
ticket: "TELEM-60"
status: "planned"
draft: false
weight: 60
---

# TELEM-60 Backend OpenTelemetry Instrumentation (Rust / Actix-Web Spans, Metrics & Logs)

**Priority: P1. Standard OpenTelemetry traces, metrics, and logs for the Rust/Actix-Web server.**

## Depends on

- [`TELEM-50`](TELEM-50-otlp-compressed-spool-and-pull-pipeline.md) (**Blocker** — OTLP spool/delivery pipeline must be operational first)

## Goal

Instrument `server/` with standard OpenTelemetry (`traces`, `metrics`, and `logs`) so every visit, API request, WebSocket lifecycle event, direct call, voice session, and existing client error (`POST /telemetry`) is captured as correlated OTel signals exported through the `TELEM-50` pipeline.

## Scope

### 1. OpenTelemetry SDK & `tracing` Foundation (`server/src/telemetry/otel.rs`)

- Add standard Rust OTel crates to `server/Cargo.toml` (compatible with `actix-web` and Bazel `crate_universe`):
  - `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp` (`http-proto`)
  - `tracing`, `tracing-subscriber`, `tracing-opentelemetry`, `tracing-log`, `opentelemetry-appender-tracing`
  - `tracing-actix-web` (or `opentelemetry-instrumentation-actix-web`)
- Initialize `SdkTracerProvider`, `SdkMeterProvider`, and `SdkLoggerProvider` with standard OTel `Resource` attributes:
  - `service.name = "erdmko-server"`
  - `service.version = <git short_commit>`
  - `deployment.environment.name`
- Wire `tracing-log` so existing `log::{info, warn, error}!` macros automatically inherit active `trace_id` / `span_id` without rewriting all modules upfront.
- Ensure graceful shutdown flushes pending batches into the `TELEM-50` spool / OTLP endpoint on `SIGTERM`.

### 2. HTTP Request Spans & Visitor Analytics Attributes

- Register Actix-Web OTel tracing middleware in `server/src/main.rs` with W3C **`traceparent`** extraction (`TraceContextPropagator`) so browser spans (`TELEM-70`) and server spans share a single `trace_id`.
- Attach clean, low-cardinality semantic attributes to root HTTP spans and page-view metrics:
  - `server.address` (`chat.erdmko.dev` vs `erdmko.dev`)
  - `http.request.method`, `http.route` (template path `/public/{room_id}`, `/private/{room_id}` — never raw private room slugs in metric labels!), `http.response.status_code`
  - `http.request.header.referer_host` (normalized origin/host only, e.g. `x.com`, `google.com`, `direct` — stripped of query tokens)
  - `client.agent_class` (`browser_desktop`, `browser_mobile`, `search_bot`, `scanner_bot`) — cleanly separates real visitors from crawlers (`Googlebot`, `Bingbot`) and scanners (`rawgrab`, `opendir-scanner`)
  - `visitor.daily_id` on spans/logs only (not metric labels!): salted daily hash `SHA-256(client_ip + ua + YYYY-MM-DD + ephemeral_salt)` so daily unique visitors can be queried in ClickHouse/VictoriaLogs without ever storing raw IP addresses.
- Exclude `/version` healthcheck probes (`127.0.0.1` `Wget`) from trace/metric noise.

### 3. Domain Spans & Product Metrics

- Add structured spans for critical backend operations:
  - Auth: `auth.nonce`, `auth.verify_siwe`, `auth.claim_payment` (including child span `eth_rpc.verify_tx` with RPC latency & outcome).
  - Chat & Calls: `ws.upgrade`, `chat.room_join`, `call.initiate`, `call.accept`, `call.decline`, `call.end`.
  - Voice: `voice.join`, `voice.leave`, GStreamer pipeline attach/detach.
- Emit standard OTel metrics (`opentelemetry::global::meter("erdmko-chat")`):
  - `http.server.request.duration` (histogram)
  - `site.page_views` (counter by `host`, `route`, `agent_class`, `referer_host`)
  - `auth.siwe.verifications` (counter by `outcome`)
  - `auth.payments.claimed` (counter by `chain_id`, `outcome`)
  - `ws.connections.active` (up-down counter)
  - `calls.events` (counter by `event`: `initiated`, `accepted`, `declined`, `missed`, `not_registered`, `busy`)
  - `voice.participants.active` (up-down counter)

### 4. Bridge Existing `POST /telemetry` (`OtelTelemetrySink`)

- Implement `OtelTelemetrySink` in `server/src/telemetry/sink.rs` alongside `StdoutTelemetrySink` (composite fan-out sink):
  - Converts decoded `TelemetryRecord` entries into OTLP Log Records (preserving `severity_number`, `severity_text`, `event_name`, `kind`, `op`, `code`, `chain_id`, `providers`, `path`) and increments `browser.telemetry.events` counter.

## Implementation Areas

- `server/Cargo.toml`, `Cargo.lock` / Bazel crate lockfile
- `server/src/telemetry/{otel.rs,sink.rs,mod.rs}`
- `server/src/main.rs`
- `server/src/pages/{auth.rs,chat/mod.rs,chat/chat_actor.rs}`
- `server/src/chat/calls_actor.rs`, `server/src/voice/voice_actor.rs`

## Tests and Acceptance

- [ ] Unit/integration tests using an in-memory OTel `SpanExporter` & `MetricReader` verify HTTP spans, W3C `traceparent` parent linkage, `/version` noise suppression, `agent_class` classification (human vs Googlebot vs scanner), and `OtelTelemetrySink` fan-out.
- [ ] Private room slugs, `month_session` cookies, raw IP addresses, and auth secrets never appear in metric labels or unredacted span attributes.
- [ ] Full `bazel test //...` and Puppeteer E2E (`cd tests/e2e && npm test -- --runInBand`) pass with zero regressions.
- [ ] End-to-end check via `TELEM-50` local pull-replay confirms real production visits, bot crawls, SIWE logins, and calls show up as correlated traces, metrics, and logs in local ClickStack.
