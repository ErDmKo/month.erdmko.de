---
title: "Wallet Invite Flow for Unregistered Call Targets"
ticket: "CALL-84"
status: "planned"
draft: false
weight: 84
---

# CALL-84 Wallet Invite Flow for Unregistered Call Targets

**Priority: P2. Converts failed calls to unregistered wallets into a direct onboarding invitation.**

## Depends on

- [CALL-60](CALL-60-browser-call-client-and-ui.md)
- [CALL-82](CALL-82-wallet-address-and-qr-calling.md) *(optional synergy for sharing own address/QR)*

## Goal

When `ClientCallInitiate` ends with `CALL_END_REASON_NOT_REGISTERED`, present an actionable invite link and one-click copy/share controls on `/chat` so the caller can invite that wallet owner to join and call back.

## Scope

- Distinguish `CALL_END_REASON_NOT_REGISTERED` in `CallSession` (or dedicated idle sub-state carrying the unregistered target wallet) so the UI can show an inline **Copy invite link** button alongside the server-authored notice (`Wallet not registered yet.`).
- Generate a shareable invite URL pointing to `/chat?call=<caller_wallet>` (or `/chat` with caller context) so once the invited person signs in and unlocks access, they can immediately call back.
- Keep all UI text server-authored via Tera / `I18N-05` contract and comply with `DEPLOY-10` copy accuracy (no misleading "free call" claims).

## Implementation Areas

- `assets/js/chat/calls/state.ts`, `index.ts`, `template.ts`
- `server/templates/_call_i18n_attrs.html`
- `assets/js/chat/calls/calls.test.ts`

## Tests and Acceptance

- [ ] Calling an unregistered `0x...` wallet shows the server notice plus an actionable **Copy invite link** button.
- [ ] Copying the invite link writes the shareable `/chat` URL to clipboard with confirmation feedback.
- [ ] Starting a new call or editing the target address clears the invite prompt cleanly.
- [ ] Unit tests and `bazel test //...` pass.
