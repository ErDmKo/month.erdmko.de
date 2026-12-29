---
title: "Bind Application HTTP Port 8080 to Loopback Only"
ticket: "DEPLOY-40"
status: "completed"
draft: false
weight: 40
---

# DEPLOY-40 Bind Application HTTP Port 8080 to Loopback Only

**Priority: P1. Production network hardening (operations).**

## Goal

Prevent direct external internet access to the Actix HTTP port (`8080`) so all HTTP and WebSocket traffic enters exclusively through the `nginx` reverse proxy on ports `80`/`443`, while keeping the public WebRTC UDP media port range (`50000–50100/udp`) reachable.

## Evidence

Production log audit on 2026-11-29 (`my_app` running commit `1b3910a`, 14.7 days uptime):

- `docker-compose.yaml` publishes `"8080:8080"`, which binds `0.0.0.0:8080` and `[::]:8080` directly via Docker iptables rules, bypassing UFW.
- **745 unique external IPs** reached Actix directly on port `8080` without going through `nginx` (~2,480 direct requests, including HTTP `CONNECT` proxy probes, LLM/exploit scanners, and direct upgrades to `/ws`).
- Direct external scans against plain HTTP port `8080` caused all **463 `ERROR actix_http::h1::dispatcher`** log entries (`invalid Header provided`, `invalid HTTP version specified`, `invalid uri character`).

## Scope

- Update `docker-compose.yaml` to bind the HTTP port to loopback only:
  - `"127.0.0.1:8080:8080"` (keep `"${VOICE_RTP_PORT_MIN}-${VOICE_RTP_PORT_MAX}:${VOICE_RTP_PORT_MIN}-${VOICE_RTP_PORT_MAX}/udp"` unchanged).
- Verify and align the `nginx` reverse proxy config on `erdmko.dev` (`/etc/nginx/sites-enabled/*`):
  - Currently `location ^~ /ws/` and `location ^~ /` proxy to `http://localhost:8080`.
  - Switch `proxy_pass` targets from `http://localhost:8080` to `http://127.0.0.1:8080` (so `nginx` does not attempt `[::1]:8080` and log upstream `Connection refused` fallbacks when Docker binds only IPv4 loopback).
- Update deployment documentation in `README.md` (Voice deployment requirements / `docker port my_app` verification) to reflect loopback-only TCP `8080` publishing.
- Keep `package.json` local dev/docker convenience scripts explicit about loopback binding (`127.0.0.1:8080:8080`) if appropriate.

## Implementation Areas

- `docker-compose.yaml`
- `README.md`
- `package.json` (optional local run script alignment)
- Production VPS `nginx` site config (`/etc/nginx/sites-enabled/*` on `erdmko.dev`)

## Tests and Acceptance

- [x] `docker-compose.yaml` binds TCP `8080` to `127.0.0.1:8080:8080` and preserves UDP `${VOICE_RTP_PORT_MIN}-${VOICE_RTP_PORT_MAX}` publishing.
- [x] `nginx` config on `erdmko.dev` proxies `/` and `/ws/` to `http://127.0.0.1:8080` and passes `nginx -t` + reload with zero upstream `Connection refused` warnings in `/var/log/nginx/error.log`.
- [x] After deploy, `docker port my_app` shows `8080/tcp -> 127.0.0.1:8080` and `ss -tlnp | grep 8080` shows no `0.0.0.0:8080` or `[::]:8080` listener.
- [x] Direct external requests to `http://188.68.223.217:8080/` fail to connect (refused/filtered), while `https://erdmko.dev/version`, `https://chat.erdmko.dev/`, and `wss://chat.erdmko.dev/ws/chat` continue to work normally.
- [x] Container health check (`GET http://127.0.0.1:8080/version` inside container) remains `healthy`.
- [x] Post-deploy container logs show only `172.18.0.1` (nginx) and `127.0.0.1` (healthcheck) as client peers, with no direct external scanner IPs or `actix_http::h1::dispatcher` parse-error bursts.
