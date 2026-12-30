---
title: "OpenTelemetry Compressed OTLP Spool, Local Pull-Sync & ClickStack Analysis Pipeline"
ticket: "TELEM-50"
status: "planned"
draft: false
weight: 50
---

# TELEM-50 OpenTelemetry Compressed OTLP Spool, Local Pull-Sync & ClickStack Analysis Pipeline

**Priority: P1. Delivery & storage foundation — hard blocker for [`TELEM-60`](TELEM-60-backend-opentelemetry-instrumentation.md) (Backend OTel) and [`TELEM-70`](TELEM-70-frontend-opentelemetry-bridge.md) (Frontend OTel).**

## Blocks

- [`TELEM-60`](TELEM-60-backend-opentelemetry-instrumentation.md) — Backend OpenTelemetry Instrumentation
- [`TELEM-70`](TELEM-70-frontend-opentelemetry-bridge.md) — Frontend OpenTelemetry Bridge

## Problem & Measured Hardware Constraints

Empirical measurements from 2026-12-30 on the production VPS (`erdmko.dev`) and the local developer workstation:

- **Production VPS (`erdmko.dev`):** **`458 MiB` RAM** (`~134 MiB` available, `618 MiB` already in swap across `dockerd`, `nginx`, `my_app` at `17 MiB`, etc.), `1 vCPU`, **`9.1 GiB` free disk**.
  - Even bare `clickhouse-server` (without UI/MongoDB and with aggressive low-memory tuning + disabled system logs) uses **`~103 MiB` private cgroup RAM** plus a **`~600 MiB` executable binary (`VmRSS ~677 MiB`)** — larger than the VPS's entire physical RAM. Adding `otelcontribcol` adds another `~60–130 MiB`. Running ClickHouse on the production VPS is therefore not viable.
  - Disk storage, however, is cheap and abundant: **10,000 realistic OTel spans compress to `~350–400 KiB`** (`~35–40 MiB` per **1,000,000 spans**).
- **Local developer workstation (`32 GiB` RAM, Docker already installed):**
  - `clickhouse/clickstack-all-in-one` (`1.94 GB` image) boots in `~4s` and uses only `~500–690 MiB` idle RAM — completely effortless to spin up on demand locally whenever inspecting traffic, funnels, traces, or errors.

## Goal

Build and verify an end-to-end **store-and-forward OpenTelemetry (OTLP)** pipeline:
1. Production VPS writes standard compressed OTLP Protobuf archives directly to disk (`< 2 MiB` RAM, bounded disk cap).
2. Local developer workstation runs **ClickStack** (`ClickHouse` + `OTel Collector` + `HyperDX UI`) on demand and pulls + replays sealed archives over SSH with their original historical timestamps.

## Scope

### 1. Standard OTLP Compressed File Spool on Prod VPS (In-Process Rust, `< 2 MiB` RAM)

- Implement a lightweight OTLP spool exporter inside `server/src/telemetry/otel_spool.rs` wired into `opentelemetry_sdk` (`SpanExporter`, `LogExporter`, `PushMetricExporter`) — zero extra containers on the VPS:
  - **Wire format:** standard length-prefixed OTLP binary Protobuf frames (`4-byte big-endian length + Export{Trace,Metrics,Logs}ServiceRequest`, matching the official OTel Collector File Exporter proto format) compressed with **`zstd`** (or `gzip`, ~9–10× compression).
  - **Two-directory atomic handoff** on the persistent Docker volume (`/app/server/db/otel/`):
    - `active/{signal}-<YYYYMMDD-HHMMSS>.otlp.pb.zst.part` — currently open write stream (flushed straight to disk, not buffered unboundedly in RAM).
    - `ready/{signal}-<YYYYMMDD-HHMMSS>-<seq>.otlp.pb.zst` — sealed, immutable archives atomically renamed on:
      1. hourly rotation (`OTEL_SPOOL_ROTATE_SECS`, default `3600`),
      2. compressed size cap per file (`OTEL_SPOOL_FILE_MAX_BYTES`, default `4 MiB`),
      3. graceful server shutdown (`SIGTERM` / `SIGINT`).
  - **Bounded disk budget:** enforce `OTEL_SPOOL_MAX_BYTES` (default `128 MiB`, enough for ~3M+ spans) across `ready/` by evicting oldest sealed archives first so telemetry can never fill `/dev/sda1` even if not pulled for months.
- **Transport mode selection via env:**
  - `OTEL_SPOOL_DIR` set → write compressed OTLP archives locally to disk for pull-sync.
  - `OTEL_EXPORTER_OTLP_ENDPOINT` set → direct live OTLP/HTTP (`http-proto`) push (useful for local dev against local ClickStack or future hosted OTLP).
  - Neither set → no-op OTLP exporter (`StdoutTelemetrySink` continues working as today for tests).

### 2. Local Workstation ClickStack Setup (`ops/otel/`)

- Provide a self-contained Docker Compose setup in `ops/otel/docker-compose.yaml` (bound strictly to `127.0.0.1` ports `18080` UI / `14317` gRPC / `14318` OTLP HTTP) with persistent local volumes (`db`, `ch_data`, `ch_logs`) so stopping the container between review sessions preserves all historical telemetry.
- Address two real `clickhouse/clickstack-all-in-one` behaviors verified during local benchmarking:
  1. **TTL override:** default `otel_traces` and `otel_logs` tables use `TTL ... + toIntervalDay(30)` (`PARTITION BY toDate(Timestamp)`). Increase retention (e.g. `365d` or configurable) so backfilled telemetry older than 30 days is not silently dropped.
  2. **OpAMP dynamic receiver startup:** in `clickstack-all-in-one`, `opampsupervisor` starts `otelcontribcol` with `service.AllowNoPipelines` until the initial HyperDX UI user/API key is initialized in MongoDB (or a static receiver config is mounted). Document/automate the one-time init or mount a clean static OTLP receiver config so `127.0.0.1:14318` is reliably ready before replay.
- **Optional cold Parquet archival:** document a one-liner ClickHouse export of older partitions to `.parquet` (`FORMAT Parquet` with `ZSTD`) that can be queried offline anytime via `clickhouse-local` without even starting ClickStack.

### 3. Automated Local Pull & Replay Script (`script/telemetry-pull.ts`)

- Run locally on demand (`npm run telemetry:pull`) whenever ClickStack is started:
  1. Verifies local OTLP HTTP receiver (`http://127.0.0.1:14318`) is reachable before touching remote files.
  2. Lists and downloads sealed archives from `root@erdmko.dev:/var/lib/docker/volumes/edk/_data/otel/ready/` via SSH/`rsync` into a local staging folder (`~/.local/share/erdmko-otel/inbox/`, never touching `active/`).
  3. Decompresses each `.otlp.pb.zst` archive, reads each 4-byte length-prefixed OTLP Protobuf frame, and replays it to `POST http://127.0.0.1:14318/v1/{traces,metrics,logs}` (`Content-Type: application/x-protobuf`) with retry on transient errors.
  4. **Crash-safe cleanup:** only after every batch in a file returns `200 OK`, moves the local copy to `~/.local/share/erdmko-otel/processed/` and removes that exact filename from the VPS `ready/` directory.
  5. Prints a concise summary (files pulled, spans/metrics/logs replayed, compressed bytes transferred).

## Implementation Areas

- `server/src/telemetry/otel_spool.rs` (new)
- `server/src/telemetry/mod.rs`, `server/Cargo.toml`, `docker-compose.yaml`, `ansible/push.yaml`
- `ops/otel/docker-compose.yaml` + ClickStack config + `ops/otel/README.md`
- `script/telemetry-pull.ts` + `package.json` (`telemetry:pull`)

## Tests and Acceptance

- [ ] Unit tests verify OTLP spool compression, 4-byte length-prefixed framing round-trip, atomic `active/` → `ready/` rotation (size, interval, shutdown), and `OTEL_SPOOL_MAX_BYTES` oldest-first eviction.
- [ ] Running with neither `OTEL_SPOOL_DIR` nor `OTEL_EXPORTER_OTLP_ENDPOINT` adds zero background failures and keeps all existing `bazel test //...` and E2E suites passing.
- [ ] Synthetic end-to-end verification on the local workstation: generate a test span, metric, and log with timestamps from `10 days` ago into `ready/*.otlp.pb.zst`, run `npm run telemetry:pull` against local `ops/otel` ClickStack, and confirm all three signals appear in ClickHouse & HyperDX UI with their original historical timestamps and the remote file is removed only after `200 OK`.
- [ ] Live VPS memory check confirms `my_app` RSS increase stays `< 15 MiB` with `OTEL_SPOOL_DIR` enabled.
