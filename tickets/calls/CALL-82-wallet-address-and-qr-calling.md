---
title: "Wallet Address Copy UX and QR-Code Direct Calling"
ticket: "CALL-82"
status: "planned"
draft: false
weight: 82
---

# CALL-82 Wallet Address Copy UX and QR-Code Direct Calling

**Priority: P1. Removes manual `0x...` address typing for mobile and desktop 1-on-1 calling.**

## Depends on

- [CALL-60](CALL-60-browser-call-client-and-ui.md)
- [CALL-80](CALL-80-e2e-direct-call-verification.md)

## Goal

Make sharing and dialing Ethereum wallet addresses effortless on `/chat`: one-click copy of your own address, a shareable `ethereum:0x...` QR code, and camera/image QR scanning to initiate a call in one tap.

## Scope

### 1. Own wallet copy & QR display on `/chat`
- Add a one-click **Copy address** button next to the connected wallet address on `/chat` using `ctx.navigator.clipboard.writeText(...)` with transient copied feedback (server-authored label via Tera `data-*` attributes).
- Add a **Show QR** toggle/modal rendering a crisp SVG/Canvas QR code encoding `ethereum:<wallet_address>` (already accepted by `normalizeCallTarget` in `assets/js/chat/calls/state.ts`) with minimal bundle footprint compatible with Closure Compiler `ADVANCED`.

### 2. QR-code scanning to initiate calls
- Add a **Scan QR** action in the direct call panel:
  - Prefer native `BarcodeDetector({ formats: ['qr_code'] })` with camera stream (`getUserMedia({ video: { facingMode: 'environment' } })`) where supported, cleanly stopping video tracks on scan success, cancel, or unmount.
  - Provide a fallback image-file picker (`<input type="file" accept="image/*" capture="environment">`) or lightweight pure-TS decoder when `BarcodeDetector` is unavailable, gracefully surfacing a server-authored error if no valid `0x...` / `ethereum:0x...` QR is detected.
- Upon decoding a valid Ethereum address, populate the target input (or initiate the call with confirmation) via `normalizeCallTarget`.

### 3. Deep-link friendly `?call=0x...` prefill (optional nice-to-have)
- If a paid user lands on `/chat?call=0x...`, validate via `normalizeCallTarget` and prefill the direct call input (strip query param via `history.replaceState`, never auto-dial without user click).

## Implementation Areas

- `assets/js/chat/calls/` (QR encoder/scanner helpers + template controls)
- `assets/js/chat/chat-ui/onboarding.ts`
- `assets/css/style.css`
- `server/templates/_call_i18n_attrs.html`
- `assets/js/chat/calls/calls.test.ts` and `tests/e2e/suites/direct-calls.test.ts`

## Tests and Acceptance

- [ ] Connected paid user on `/chat` can copy their own `0x...` address in one click with visual confirmation.
- [ ] Opening the QR view renders a scannable `ethereum:0x...` QR code for the connected wallet without inflating `chat-bundle.js` excessively.
- [ ] Scanning a valid `ethereum:0x...` QR code extracts the normalized wallet address and cleanly stops the camera stream on completion or dismissal.
- [ ] Invalid QR payloads surface an actionable error without breaking the call form.
- [ ] Unit tests, Closure `ADVANCED` build, `bazel test //...`, and E2E tests pass.
