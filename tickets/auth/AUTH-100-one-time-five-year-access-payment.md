---
title: "Switch Paid Access to Backend-Configured One-Time 5-Year Access Pass"
ticket: "AUTH-100"
status: "completed"
draft: false
weight: 100
---

# AUTH-100 Switch Paid Access to Backend-Configured One-Time 5-Year Access Pass

**Priority: P1. Eliminates frontend/backend payment-config duplication and simplifies pricing into a near-lifetime one-time payment (`0.001 ETH` → `5 years`), configurable solely on the backend.**

## Depends on

- [AUTH-80](AUTH-80-payment-network-consistency.md)
- [AUTH-90](AUTH-90-atomic-payment-activation.md)
- [DEPLOY-10](../deployment/DEPLOY-10-accurate-chat-product-copy.md)

## Goal

1. Make the **backend `PaymentConfig`** (configured via environment variables `ACCESS_DURATION_SECS`, `MIN_PAYMENT_WEI`, `ETH_CHAIN_ID`, `PAYMENT_RECIPIENT_ADDRESS`) the **sole source of truth** for payment terms and their human-readable labels — removing all duplicated payment constants and duration/chain/ETH formatters from frontend TypeScript and Tera template fallbacks.
2. Change the default paid chat access duration from **30 days** (`2_592_000` seconds) to **5 years** (`5 * 365 * 86_400 = 157_680_000` seconds) so a single on-chain ETH transfer unlocks long-term access across all rooms and direct 1-on-1 calls without recurring renewals.

## Scope

### 1. Backend Single Source of Truth & Year Formatting (`server/src/auth/`, `contracts/chat/chat.proto`)

- Update `DEFAULT_ACCESS_DURATION_SECS` in `server/src/auth/mod.rs` to `5 * 365 * 24 * 60 * 60` (`157_680_000` seconds = 5 years), remaining overridable via `ACCESS_DURATION_SECS`.
- Extend `PaymentConfig::access_duration_display` in `server/src/auth/payment.rs` to format exact year multiples (`365 * 86_400 = 31_536_000` → `"1 year"` / `"{years} years"`) before days, hours, minutes, and seconds.
- Extend `AuthPaymentConfig` in `contracts/chat/chat.proto` with server-formatted display strings:
  - `string chain_name = 5;`
  - `string min_payment_display = 6;`
  - `string access_duration_display = 7;`
- Populate all 7 fields in `PaymentConfig::to_proto()` so every `/auth/session`, `/auth/nonce`, `/auth/verify`, and `/auth/claim-payment` Protobuf payload delivers authoritative raw + display config from the backend.
- Keep `SESSION_TTL_SECS` (7-day login cookie TTL) decoupled from paid `access_until` — users re-sign a free off-chain SIWE prompt when a browser session expires while retaining their 5-year paid access.

### 2. SSR Bootstrap & Removal of All Frontend Duplication (`server/templates/`, `assets/js/chat/`)

- Remove hardcoded `| default(value=...)` payment fallbacks from `server/templates/chat_landing.html` and emit server-rendered `data-payment-*` attributes on `.js-chat-onboarding`.
- Delete `assets/js/chat/auth/constants.ts` and remove client-side `formatAccessDuration`, `formatChainName`, and `formatWeiAsEth` from `assets/js/chat/auth/wallet.ts`.
- Make `getActivePaymentConfig(ctx)` return `PaymentConfig | null` (no hardcoded `DEFAULT_PAYMENT_CONFIG`), bootstrap synchronously via `readPaymentConfigFromDom(ctx, htmlRoot)` on `/chat` mount, refresh via `applyPaymentConfig(ctx, protoCfg)`, and fail closed (`requirePaymentConfig`) if server config has not been loaded.

### 3. Deployment Config, Docs & Existing Paid Wallets

- Update `ansible/inventory.yaml` (`access_duration_secs: 157680000`), `docker-compose.yaml` (`ACCESS_DURATION_SECS: "${ACCESS_DURATION_SECS:-157680000}"`), `README.md`, and `docs/chat-positioning.md` (`30 дней` → `5 лет`).
- Optional rollout step for early production wallets that paid under the 30-day window: run an idempotent SQL update extending `wallet_profiles.access_until` to `MAX(access_until, claimed_at + 157680000)` based on `claimed_payments`.

## Implementation Areas

- `contracts/chat/chat.proto` (+ regenerated `assets/js/gen/chat.ts`)
- `server/src/auth/mod.rs`, `server/src/auth/payment.rs`
- `server/templates/chat_landing.html`, `server/src/pages/chat/tests/mod.rs`
- `assets/js/chat/auth/constants.ts` *(deleted)*, `api.ts`, `wallet.ts`, `index.ts`, `auth.test.ts`
- `assets/js/chat/chat-ui/onboarding.ts`, `chat-ui.test.ts`, `assets/js/chat/telemetry.ts`, `assets/js/chat/calls/calls.test.ts`
- `ansible/inventory.yaml`, `docker-compose.yaml`, `README.md`, `docs/chat-positioning.md`
- `tests/e2e/suites/wallet-onboarding.test.ts`

## Tests and Acceptance

- [x] `assets/js/chat/auth/constants.ts` and client-side payment/duration/chain formatters are removed; frontend has zero hardcoded payment defaults.
- [x] `PaymentConfig::access_duration_display()` formats `157_680_000` as `"5 years"`, `31_536_000` as `"1 year"`, and preserves `"30 days"`, `"7 days"`, `"1 day"`, `"2 hours"`, `"1 minute"`, and seconds formatting.
- [x] `AuthPaymentConfig` Protobuf and SSR `data-payment-*` attributes deliver all raw and formatted payment terms from backend `PaymentConfig`.
- [x] Default server config, Docker Compose, and Ansible inventory use `157_680_000` (`5 years`) while still honoring custom `ACCESS_DURATION_SECS` overrides (including the 7-day Sepolia E2E override).
- [x] `/chat` HTML, JSON-LD, onboarding JS banner, `README.md`, and `docs/chat-positioning.md` display `5 years` with zero stale `"30 days"` claims.
- [x] `bazel test //...` and Puppeteer E2E suites pass.
