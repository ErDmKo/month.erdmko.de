---
title: "Bazel-Generated Server↔Client i18n Contract"
ticket: "I18N-05"
status: "planned"
draft: false
weight: 5
---

# I18N-05 Bazel-Generated Server↔Client i18n Contract

**Priority: P2. Compile-time-synchronized server and client UI copy with zero hardcoded browser prose.**

## Depends on

- [CALL-60](../calls/CALL-60-browser-call-client-and-ui.md)

## Goal

Follow the same Bazel codegen architecture used for `gen/styles.ts` (CSS modules) and `gen/chat.ts` (Protobuf) to generate Rust/Tera translation keys and TypeScript key/reader tuples from a single locale schema. This removes manual `data-call-*` / `data-voice-*` attribute plumbing and ensures every UI string is compile-time verified across all supported locales.

## Scope

### 1. Single source of truth schema (`contracts/i18n/` or `assets/i18n/`)
- Define typed locale dictionaries (starting with `en`, ready for `ru` in [I18N-10](I18N-10-chat-localization.md)) with compile-time validation that every locale provides every key and matching placeholder tokens (e.g. `{peer}`, `{room}`).

### 2. Bazel codegen (`script/gen.ts` + Bazel genrule)
- **Rust output:** typed enum/lookup table + Tera context helper rendering localized strings and emitting a compact serialized/attribute payload for the active locale only (never shipping all languages to the browser).
- **TypeScript output (`assets/js/gen/i18n.ts`):** numeric tuple index constants (`I18N_CALL_LABEL = 0 as const`, etc.) + typed reader function compatible with Closure Compiler `ADVANCED` dead-code elimination.

### 3. Migrate existing manual attributes & client strings
- Replace `server/templates/_call_i18n_attrs.html`, `readCallCopy` (`TODO(i18n)` in `assets/js/chat/calls/state.ts:68`), and `data-voice-enable-audio` with the generated contract.
- Prepare onboarding, room, attachment, and voice client labels to read from the generated catalog so `I18N-10` can localize both server HTML and client UI cleanly.

## Implementation Areas

- `contracts/i18n/` (new schema)
- `script/` + `assets/js/BUILD.bazel` + `server/BUILD.bazel`
- `server/src/i18n/` (new) and `server/templates/`
- `assets/js/chat/calls/state.ts`, `assets/js/chat/chat-ui/template.ts`

## Tests and Acceptance

- [ ] Adding or removing an i18n key updates both Rust and TypeScript at build time; missing translations fail the build/test.
- [ ] `TODO(i18n)` in `assets/js/chat/calls/state.ts` and manual `_call_i18n_attrs.html` wiring are replaced by the generated contract.
- [ ] Browser bundle only loads strings for the active page locale (no multi-language bloat in `chat-bundle.js`).
- [ ] `bazel test //...` and E2E suites pass.
