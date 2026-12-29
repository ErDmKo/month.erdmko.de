# Localization (i18n) Tickets

| Ticket | Priority | Goal | Status |
| --- | --- | --- | --- |
| [I18N-05](I18N-05-generated-i18n-contract.md) | P2 | Bazel-generated Server↔Client i18n contract (`gen/i18n.ts` + Rust/Tera keys) | Planned |
| [I18N-10](I18N-10-chat-localization.md) | P2 | Support English & Russian localization for `/chat` landing, wallet onboarding, and chat rooms | Planned |

## Execution Order

1. `I18N-05` — Generated Server↔Client i18n contract (replaces manual `data-call-*` / `data-voice-*` attributes and hardcoded client copy)
2. `I18N-10` — Full English & Russian localization, SEO/OG/JSON-LD metadata, and `EN / RU` switcher

Preserves all [DEPLOY-10](../deployment/DEPLOY-10-accurate-chat-product-copy.md) product-accuracy and SEO invariants across every supported locale.
