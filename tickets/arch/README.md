# Frontend Architecture & Refactoring Tickets

Targeted structural refactors for `@month/utils` and `@month/chat` to keep state tuples small, transport concerns decoupled from feature state machines, and Closure Compiler `ADVANCED` bundles lean as new features land.

## Ticket Overview

| Ticket | Priority | Work | Status |
| --- | --- | --- | --- |
| [ARCH-10](ARCH-10-resettable-store-and-split-chat-ui-state.md) | P2 | Add `SIGNAL_RESET` / `createResettableStore` and split 20-slot `ChatUiState` into focused domain tuples | Planned |
| [ARCH-20](ARCH-20-transport-level-request-id-correlation.md) | P2 | Lift `request_id` generation and response/error correlation into `assets/js/chat/protocol/` | Planned |

## Execution Order

1. `ARCH-10` — Resettable store helper & `ChatUiState` domain split
2. `ARCH-20` — Transport-level `request_id` correlation
