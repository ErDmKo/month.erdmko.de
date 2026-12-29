---
title: "Serve Chat as a Standalone Sub-Product Subdomain (chat.erdmko.dev)"
ticket: "DEPLOY-60"
status: "planned"
draft: false
weight: 60
---

# DEPLOY-60 Serve Chat as a Standalone Sub-Product Subdomain (`chat.erdmko.dev`)

**Priority: P1. Product separation, cleaner brand/URLs, and reusable subdomain architecture for sub-products.**

## Depends on

- [DEPLOY-40](DEPLOY-40-bind-http-port-to-loopback.md) *(aligns Nginx upstream to `127.0.0.1:8080` while editing VPS Nginx configs)*
- [CALL-80](../calls/CALL-80-e2e-direct-call-verification.md)

## Goal

Move Chat from a path under the personal homepage (`https://erdmko.dev/chat`, `/chat/{room}`, `/chat/private/{slug}`) to a dedicated sub-product subdomain (`https://chat.erdmko.dev/`, `/{room}`, `/private/{slug}`) using a clean, reusable **host-based sub-product routing** pattern inside the existing Actix-Web binary behind Nginx.

Future sub-products (`<product>.erdmko.dev`) should be able to reuse the exact same host-routing, TLS/Nginx, and host-aware SEO primitives without spinning up extra containers, SQLite files, or UDP port ranges — while remaining cleanly decoupled if ever extracted into a separate service later.

## Architectural Approach

### Single binary, host-scoped sub-apps (Recommended)

Keep a single `my_app` Docker container (one SQLite pool, one `UserConnectionRegistry` / `CallRegistry`, one GStreamer RTP port range `50000–50100/udp`) and separate the apex homepage (`erdmko.dev`) from sub-products (`chat.erdmko.dev`) by `Host` header in both Nginx and Actix-Web:

- **Apex host (`erdmko.dev`):** personal homepage, blog, games, developer tools, plus permanent `301` redirects from legacy `/chat*` paths to `https://chat.erdmko.dev/*`.
- **Chat sub-product host (`chat.erdmko.dev`):** chat landing/onboarding at `/`, public rooms, private 1-on-1 rooms, `/ws/chat`, `/auth/*`, `/api/telemetry`, `/static/*`, and its own `robots.txt` and `sitemap.xml`. Personal homepage routes (`/tetris`, `/tennis`, `/month`, `/base64`, `/random`, `/slugify`) are **not** mounted on `chat.erdmko.dev` and return `404`.

## Scope

### 1. DNS, TLS & Nginx Virtual Host (Operations)

- Add DNS `A` (and `AAAA` if used) record for `chat.erdmko.dev` pointing to the VPS (`188.68.223.217`).
- Issue a Let's Encrypt / Certbot TLS certificate for `chat.erdmko.dev` (prefer a dedicated cert per subdomain or wildcard cert over coupling sub-products into the apex cert).
- Add a dedicated Nginx site config (`/etc/nginx/sites-enabled/chat.erdmko.dev`):
  - Redirect HTTP (`:80`) → HTTPS (`:443`).
  - Proxy `location ^~ /ws/` to `http://127.0.0.1:8080` with `proxy_http_version 1.1`, `Upgrade $http_upgrade`, `Connection "upgrade"`, `Host $host`, `X-Real-IP`, `X-Forwarded-For`, `X-Forwarded-Proto $scheme`, `proxy_buffering off`, and `proxy_read_timeout 600s`.
  - Proxy `location /` to `http://127.0.0.1:8080` preserving `Host $host` and `X-Forwarded-Proto $scheme`.
- Add `CHAT_DOMAIN` configuration across `server/BUILD.bazel` (default `"chat.erdmko.dev"`), `ansible/inventory.yaml`, `ansible/push.yaml`, and `docker-compose.yaml`.

### 2. Actix-Web Host-Based Sub-Product Router & URL Schema (`server/src/main.rs`, `server/src/pages/`)

- Introduce a reusable host-matching helper / `actix_web::guard::Host`-style guard (`is_chat_host(req)`) matching `CHAT_DOMAIN` (plus `CHAT_DOMAIN:443`) and local dev `chat.localhost` / `chat.localhost:<port>`.
- Mount the Chat sub-product scope on the chat host:
  - `GET /` → Chat landing / onboarding / direct-call panel
  - `GET /private/{room_id}` → Private 1-on-1 direct room
  - `GET /{room_id}` → Public room *(evaluate and lock down the exact collision policy during implementation: either register fixed system routes `/static`, `/ws/chat`, `/auth/*`, `/api/telemetry`, `/robots.txt`, `/sitemap.xml`, `/favicon.ico`, `/site.webmanifest`, `/browserconfig.xml`, `/version` first and reject reserved slugs in `sanitize_room_slug`, **or** mount public rooms under `/r/{room_id}` for zero root-namespace collision)*
  - `GET /ws/chat`, `/auth/*`, `/api/telemetry`, `/static/*`, `/version`, `/robots.txt`, `/sitemap.xml`, root icon/manifest routes.
- On the apex host (`erdmko.dev`):
  - Redirect legacy paths with `301 Moved Permanently`:
    - `/chat` → `https://chat.erdmko.dev/` (preserving `?room=...` and other query params)
    - `/chat/private/{room_id}` → `https://chat.erdmko.dev/private/{room_id}` (preserving `?autovoice=1`)
    - `/chat/{room_id}` → `https://chat.erdmko.dev/{room_id}`
  - Update the `"Open chat"` link on the main page (`server/src/pages/main_page.rs`) to point to the configured chat origin (`https://chat.erdmko.dev/`).

### 3. SIWE Authentication, Session Cookies & Origin Allowlist

- **SIWE (`server/src/auth/siwe.rs`, `server/src/pages/auth.rs`):**
  - Extend `is_allowed_siwe_domain` to allow `CHAT_DOMAIN` (default `chat.erdmko.dev`, `chat.erdmko.dev:443`) and `chat.localhost[:port]` for local dev/E2E.
  - Update `resolve_siwe_domain_and_uri` fallback so SIWE URIs generated on `chat.erdmko.dev` default to `https://chat.erdmko.dev/` instead of `/chat`.
- **Host-only session cookies (`server/src/pages/auth.rs`):**
  - Keep `month_session` **host-only** (no `Domain=.erdmko.dev` attribute) so chat session cookies are isolated strictly to `chat.erdmko.dev` and never sent to apex pages or future sub-products.
  - Note cutover UX: previously signed-in users on `erdmko.dev` will sign one free off-chain SIWE prompt on `chat.erdmko.dev`; paid access in SQLite is keyed by `wallet_address`, so zero paid access is lost.
- **Origin enforcement (`server/src/chat/service.rs`, `server/src/telemetry/http.rs`):**
  - Verify `is_allowed_origin` accepts `https://chat.erdmko.dev` (and `http(s)://chat.localhost:<port>` in local/E2E runs) for both `/ws/chat` and `/api/telemetry`.

### 4. Host-Aware Templates, Branding & Frontend Paths

- **Host-aware URLs (`server/src/pages/utils.rs`):**
  - Replace global `site_url()` usage inside `render_with_status` with a request/host-aware base URL (`site_url_for_req(&req)`) so `site_url`, `canonical_url`, `og:url`, `og:image`, and `twitter:image` emit `https://chat.erdmko.dev/...` on the chat subdomain and `https://erdmko.dev/...` on the apex domain.
- **Sub-product layout & metadata (`server/templates/`):**
  - Introduce a dedicated chat base/layout (or decouple from `inner.html`) so chat pages no longer render `<a href="/">To home page</a>` linking back to personal tools, and set independent sub-product `og:site_name` / branding (optionally keeping a subtle footer attribution link to `https://erdmko.dev/`).
  - Update `chat_landing.html`, `chat.html`, and `chat_forbidden.html`:
    - Links to chat home use `/` instead of `/chat`, room links use `/{slug}` (or chosen room prefix).
    - JSON-LD `WebApplication.url` points to `https://chat.erdmko.dev/`.
    - Update FAQ / onboarding copy (`chat.erdmko.dev/my-team` instead of `/chat/my-team`, `chat.erdmko.dev/?room=my-team` instead of `/chat?room=my-team`).
- **Frontend TypeScript (`assets/js/chat/`):**
  - Update hardcoded `/chat`, `/chat/{room}`, and `/chat/private/{slug}` navigations and pathname checks in `assets/js/chat/chat-ui/onboarding.ts`, `assets/js/chat/chat-ui/init.ts`, and `assets/js/chat/index.ts` to use root-relative sub-product routes (`/`, `/{room}`, `/private/{slug}?autovoice=1`).

### 5. Per-Host SEO (`robots.txt`, `sitemap.xml`) & Docs

- Replace static `assets/robots.txt` serving with a lightweight host-aware handler so:
  - `https://erdmko.dev/robots.txt` advertises `Sitemap: https://erdmko.dev/sitemap.xml`
  - `https://chat.erdmko.dev/robots.txt` advertises `Sitemap: https://chat.erdmko.dev/sitemap.xml`
- Make `GET /sitemap.xml` host-aware:
  - Apex `erdmko.dev/sitemap.xml` omits `/chat` (now moved to the subdomain).
  - Chat `chat.erdmko.dev/sitemap.xml` lists only `https://chat.erdmko.dev/`.
- Update `docs/chat-positioning.md` and `README.md` with the new `https://chat.erdmko.dev` URLs and deployment verification steps.

### 6. Local Development & E2E Testing

- Use `chat.localhost:<port>` (RFC 6761 — resolves natively to `127.0.0.1` in Chromium and modern OSes with no `/etc/hosts` changes) for local development and Puppeteer E2E suites.
- Update `tests/e2e/pages/` (`ChatOnboardingPage`, `ChatRoomPage`, `BasePage`) and `tests/e2e/helpers/tls-proxy.ts` to target `chat.localhost:<port>` for chat flows while keeping `localhost:<port>` / `127.0.0.1:<port>` for homepage/game suites.
- Add Rust integration and E2E tests covering:
  - Subdomain landing (`/`), public rooms, private rooms (`/private/{slug}`), `/ws/chat`, SIWE domain verification, and `404` on homepage routes (`/tetris`, `/month`) when requested on `chat.erdmko.dev`.
  - Apex `301` redirects from `/chat`, `/chat?room=foo`, `/chat/general`, and `/chat/private/{slug}` to `https://chat.erdmko.dev/...`.
  - Separate `robots.txt` and `sitemap.xml` per host.

## Implementation Areas

- `server/BUILD.bazel`, `ansible/inventory.yaml`, `ansible/push.yaml`, `docker-compose.yaml`
- Production VPS DNS + Certbot + `/etc/nginx/sites-enabled/chat.erdmko.dev`
- `server/src/main.rs`, `server/src/pages/utils.rs`, `server/src/pages/main_page.rs`, `server/src/pages/chat/mod.rs`, `server/src/pages/auth.rs`
- `server/src/auth/siwe.rs`, `server/src/chat/service.rs`, `server/src/telemetry/http.rs`
- `server/templates/base.html`, `inner.html` (or new `chat_base.html`), `chat_landing.html`, `chat.html`, `chat_forbidden.html`
- `assets/js/chat/chat-ui/onboarding.ts`, `assets/js/chat/chat-ui/init.ts`, `assets/js/chat/index.ts`, and TS unit tests
- `tests/e2e/pages/`, `tests/e2e/helpers/tls-proxy.ts`, `tests/e2e/suites/`
- `docs/chat-positioning.md`, `README.md`

## Tests and Acceptance

- [ ] `https://chat.erdmko.dev/` serves the Chat landing, onboarding, direct-call panel, and WebRTC rooms with valid TLS, canonical `https://chat.erdmko.dev/`, and `wss://chat.erdmko.dev/ws/chat`.
- [ ] SIWE authentication signs against domain `chat.erdmko.dev`, sets a host-only `month_session` cookie scoped solely to `chat.erdmko.dev`, and preserves existing wallet paid access from SQLite.
- [ ] Legacy URLs on `https://erdmko.dev/chat`, `/chat?room=...`, `/chat/{room}`, and `/chat/private/{slug}` return `301 Moved Permanently` to the corresponding `https://chat.erdmko.dev/...` URL.
- [ ] Homepage tools/games (`/tetris`, `/tennis`, `/month`, `/base64`) return `404` on `chat.erdmko.dev` and continue working on `erdmko.dev`.
- [ ] `robots.txt` and `sitemap.xml` are host-specific: apex sitemap omits `/chat`; `chat.erdmko.dev/sitemap.xml` lists only `https://chat.erdmko.dev/`.
- [ ] The host-routing helper and Nginx/env config establish a clean pattern reusable for future `<product>.erdmko.dev` sub-products.
- [ ] `bazel test //...` and full Puppeteer E2E (`cd tests/e2e && npm test -- --runInBand`) pass, and live smoke checks pass on both `https://erdmko.dev` and `https://chat.erdmko.dev`.
