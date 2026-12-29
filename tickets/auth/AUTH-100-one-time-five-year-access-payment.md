---
title: "Switch Paid Access from 30 Days to One-Time 5-Year Access Pass"
ticket: "AUTH-100"
status: "planned"
draft: false
weight: 100
---

# AUTH-100 Switch Paid Access from 30 Days to One-Time 5-Year Access Pass

**Priority: P1. Simplifies the pricing model into a near-lifetime one-time payment (`0.001 ETH` → `5 years`), removing monthly renewal friction.**

## Depends on

- [AUTH-80](AUTH-80-payment-network-consistency.md)
- [AUTH-90](AUTH-90-atomic-payment-activation.md)
- [DEPLOY-10](../deployment/DEPLOY-10-accurate-chat-product-copy.md)

## Goal

Change the default paid chat access duration from **30 days** (`2_592_000` seconds) to **5 years** (`5 * 365 * 86_400 = 157_680_000` seconds) so a single on-chain ETH transfer unlocks long-term access across all rooms and direct 1-on-1 calls without recurring renewals, while keeping `ACCESS_DURATION_SECS` configurable and accurately formatted across Rust, TypeScript, templates, and product copy.

## Scope

### 1. Human-readable year formatting (Rust & TypeScript)

Currently both formatters stop at days (`86_400`s), which would display `157_680_000` seconds as `"1825 days"` instead of `"5 years"`.

- Update `PaymentConfig::access_duration_display` in `server/src/auth/payment.rs`:
  - Check exact year multiples (`365 * 86_400 = 31_536_000`) first → `"1 year"` / `"{years} years"`, before falling through to days, hours, minutes, and seconds.
- Update `formatAccessDuration` in `assets/js/chat/auth/wallet.ts` with identical logic so server-rendered HTML and live Protobuf `/auth/session` client formatting stay 100% consistent.

### 2. Default duration & deployment configuration

- `server/src/auth/mod.rs`: update `DEFAULT_ACCESS_DURATION_SECS` from `30 * 24 * 60 * 60` to `5 * 365 * 24 * 60 * 60` (`157_680_000`).
- `assets/js/chat/auth/constants.ts`: update `DEFAULT_ACCESS_DURATION_SECS` to `5 * 365 * 24 * 60 * 60` (`157_680_000`).
- `ansible/inventory.yaml`: update `access_duration_secs: 157680000`.
- `docker-compose.yaml`: update default fallback `ACCESS_DURATION_SECS: "${ACCESS_DURATION_SECS:-157680000}"`.
- Keep `SESSION_TTL_SECS` (7-day login cookie TTL) decoupled from paid `access_until` — users simply re-sign a free off-chain SIWE prompt when a browser session expires while retaining their 5-year paid access.
- Verify `claim_payment_and_activate_access` in `server/src/auth/db.rs` uses saturating `i64` addition when computing `access_until` (`contracts/chat/chat.proto` already uses `int64` for both `access_duration_secs` and `access_until`).

### 3. Existing paid wallets (grandfathering)

- Decide and apply an idempotent policy for early wallets that already paid under the 30-day window (`claimed_payments` / `wallet_profiles`):
  - Recommended: extend existing paid wallets to `max(access_until, claimed_at + 157_680_000)` via a one-time idempotent migration or maintenance SQL step so early adopters receive the same 5-year access as new users.

### 4. Templates, SEO metadata & positioning copy

- Update Tera fallback defaults in `server/templates/chat_landing.html` from `default(value="30 days")` to `default(value="5 years")` (meta descriptions, JSON-LD `Offer.description`, hero, CTA pill, redirect banner, and payment instructions).
- Confirm onboarding UI clearly communicates a single one-time payment unlocking 5 years of access (and does not prompt already-active wallets to pay again).
- Update `README.md` (`ACCESS_DURATION_SECS` default) and `docs/chat-positioning.md` (`30 дней` → `5 лет`).

## Implementation Areas

- `server/src/auth/mod.rs`, `server/src/auth/payment.rs`, `server/src/auth/db.rs`
- `assets/js/chat/auth/constants.ts`, `assets/js/chat/auth/wallet.ts`, `assets/js/chat/auth/auth.test.ts`
- `assets/js/chat/chat-ui/chat-ui.test.ts`
- `server/templates/chat_landing.html`
- `ansible/inventory.yaml`, `docker-compose.yaml`
- `README.md`, `docs/chat-positioning.md`

## Tests and Acceptance

- [ ] `PaymentConfig::access_duration_display()` and `formatAccessDuration()` format `157_680_000` as `"5 years"`, `31_536_000` as `"1 year"`, and preserve `"30 days"`, `"7 days"`, `"1 day"`, `"2 hours"`, `"1 minute"`, and seconds formatting.
- [ ] Default server config, Docker Compose, and Ansible inventory use `157_680_000` (`5 years`) while still honoring custom `ACCESS_DURATION_SECS` overrides (including the 7-day E2E override in `tests/e2e/suites/wallet-onboarding.test.ts`).
- [ ] Claiming a valid ETH payment sets `wallet_profiles.access_until = now + 157_680_000` (5 years) without integer overflow or Protobuf truncation.
- [ ] `/chat` (or `chat.erdmko.dev` after `DEPLOY-60`) HTML, JSON-LD, onboarding UI, `README.md`, and `docs/chat-positioning.md` accurately display `5 years` with zero stale `"30 days"` claims.
- [ ] Existing paid wallets in production SQLite are grandfathered cleanly (if enabled during rollout).
- [ ] `bazel test //...` and Puppeteer E2E suites pass.
