---
title: "Remove Legacy Unauthenticated Echo WebSocket (/ws)"
ticket: "DEPLOY-50"
status: "completed"
draft: false
weight: 50
---

# DEPLOY-50 Remove Legacy Unauthenticated Echo WebSocket (`/ws`)

**Priority: P1. Attack surface reduction and log hygiene (operations).**

## Goal

Remove the unused, unauthenticated echo WebSocket endpoint `GET /ws` (`AppWs` / `ws_page_handler`) and its legacy unused client module so no open echo socket or raw stdout debug prints remain in production.

## Evidence

Production log audit on 2026-11-29 (`my_app` running commit `1b3910a`, 14.7 days uptime):

- `server/src/pages/some_js_pages.rs` defines `#[get("/ws")]` (`ws_page_handler`), which starts an unauthenticated echo actor (`AppWs`) and calls `println!("{:?}", resp);`.
- An external scanner (`User-Agent: rawgrab`) successfully upgraded `GET /ws` to `HTTP/1.1 101 Switching Protocols` twice directly over port `8080` (2026-11-17 and 2026-11-21), dumping raw multi-line `Ok(HttpResponse { ... })` debug text into container logs.
- The only reference to `/ws` in the frontend is `assets/js/tennis/server.ts` (`useServer`), which is dead code with zero callers (`assets/js/tennis/index.ts` uses `useNative` instead).

## Scope

- Remove `AppWs`, its `Actor` and `StreamHandler` implementations, `ws_page_handler` (`#[get("/ws")]`), and now-unused `actix` / `actix_web_actors::ws` imports from `server/src/pages/some_js_pages.rs`.
- Remove `.service(pages::ws_page_handler)` from `server/src/main.rs`.
- Remove dead unused file `assets/js/tennis/server.ts` (`useServer`).
- Do **not** alter the authenticated chat WebSocket (`/ws/chat` / `chat_ws_page_handler`) or the `/tetris` and `/tennis` page routes.

## Implementation Areas

- `server/src/pages/some_js_pages.rs`
- `server/src/main.rs`
- `assets/js/tennis/server.ts` (delete)

## Tests and Acceptance

- [x] `ws_page_handler`, `AppWs`, and `println!("{:?}", resp)` are removed from `server/src/`.
- [x] `assets/js/tennis/server.ts` is removed and `//assets/js:tennis-bundle` builds cleanly.
- [x] `GET /ws` (both standard HTTP and WebSocket upgrade requests) returns `404 Not Found`.
- [x] `bazel test //...` and `bazel build //server:server` pass.
- [x] E2E `tennis` and `chat` suites pass (`cd tests/e2e && npm test -- --runInBand`).
