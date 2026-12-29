import type { ReadonlyTupleOf } from '@month/utils';

// ── CallSession discriminated union (no impossible states) ───────────────────

export const CALL_PHASE_IDLE = 0 as const;
export const CALL_PHASE_INITIATING = 1 as const;
export const CALL_PHASE_RINGING_OUT = 2 as const;
export const CALL_PHASE_RINGING_IN = 3 as const;
export const CALL_PHASE_ACTING = 4 as const;
export const CALL_PHASE_ACCEPTED = 5 as const;

export const CALL_SESSION_PHASE = 0 as const;

// IDLE: [phase, notice, error]
export const CALL_IDLE_NOTICE = 1 as const;
export const CALL_IDLE_ERROR = 2 as const;

// INITIATING: [phase, reqId, peerWallet]
export const CALL_INIT_REQ_ID = 1 as const;
export const CALL_SESSION_PEER = 2 as const;

// RINGING_OUT | RINGING_IN | ACTING | ACCEPTED: [phase, callId, peerWallet, ...]
export const CALL_SESSION_ID = 1 as const;

// ACTING: [phase, callId, peerWallet, reqId]
export const CALL_ACTING_REQ_ID = 3 as const;

// ACCEPTED: [phase, callId, peerWallet, roomSlug]
export const CALL_SESSION_ROOM_SLUG = 3 as const;

export type CallSession =
    | ReadonlyTupleOf<{
          [CALL_SESSION_PHASE]: typeof CALL_PHASE_IDLE;
          [CALL_IDLE_NOTICE]: string;
          [CALL_IDLE_ERROR]: string;
      }>
    | ReadonlyTupleOf<{
          [CALL_SESSION_PHASE]: typeof CALL_PHASE_INITIATING;
          [CALL_INIT_REQ_ID]: string;
          [CALL_SESSION_PEER]: string;
      }>
    | ReadonlyTupleOf<{
          [CALL_SESSION_PHASE]: typeof CALL_PHASE_RINGING_OUT;
          [CALL_SESSION_ID]: number;
          [CALL_SESSION_PEER]: string;
      }>
    | ReadonlyTupleOf<{
          [CALL_SESSION_PHASE]: typeof CALL_PHASE_RINGING_IN;
          [CALL_SESSION_ID]: number;
          [CALL_SESSION_PEER]: string;
      }>
    | ReadonlyTupleOf<{
          [CALL_SESSION_PHASE]: typeof CALL_PHASE_ACTING;
          [CALL_SESSION_ID]: number;
          [CALL_SESSION_PEER]: string;
          [CALL_ACTING_REQ_ID]: string;
      }>
    | ReadonlyTupleOf<{
          [CALL_SESSION_PHASE]: typeof CALL_PHASE_ACCEPTED;
          [CALL_SESSION_ID]: number;
          [CALL_SESSION_PEER]: string;
          [CALL_SESSION_ROOM_SLUG]: string;
      }>;

export const CALL_SESSION_IDLE: CallSession = [CALL_PHASE_IDLE, '', ''];

// ── Server-rendered call copy (read from Tera data-call-* attributes) ─────────
// TODO(i18n): Replace manual data-call-* attribute reading with a Bazel-generated
// server/client i18n key contract (similar to gen/styles.ts and gen/chat.ts).

export const CALL_COPY_LABEL = 0 as const;
export const CALL_COPY_PLACEHOLDER = 1 as const;
export const CALL_COPY_BTN = 2 as const;
export const CALL_COPY_CANCEL = 3 as const;
export const CALL_COPY_ACCEPT = 4 as const;
export const CALL_COPY_DECLINE = 5 as const;
export const CALL_COPY_CALLING = 6 as const;
export const CALL_COPY_INCOMING = 7 as const;
export const CALL_COPY_OFFLINE = 8 as const;

export type CallCopy = ReadonlyTupleOf<{
    [CALL_COPY_LABEL]: string;
    [CALL_COPY_PLACEHOLDER]: string;
    [CALL_COPY_BTN]: string;
    [CALL_COPY_CANCEL]: string;
    [CALL_COPY_ACCEPT]: string;
    [CALL_COPY_DECLINE]: string;
    [CALL_COPY_CALLING]: string;
    [CALL_COPY_INCOMING]: string;
    [CALL_COPY_OFFLINE]: string;
}>;

export const readCallCopy = (root: HTMLElement): CallCopy => [
    root.dataset['callLabel'] || '',
    root.dataset['callPlaceholder'] || '',
    root.dataset['callBtn'] || '',
    root.dataset['callCancel'] || '',
    root.dataset['callAccept'] || '',
    root.dataset['callDecline'] || '',
    root.dataset['callCalling'] || '',
    root.dataset['callIncoming'] || '',
    root.dataset['callOffline'] || '',
];

const ETH_WALLET_RE = /^0x[0-9a-f]{40}$/;

/**
 * Strips optional `ethereum:` URI prefix (and `@chainId` / `?query` suffix),
 * trims whitespace, lowercases, and validates an Ethereum `0x` + 40 hex address.
 */
export const normalizeCallTarget = (raw: string): string | null => {
    let cleaned = raw.trim();
    if (cleaned.toLowerCase().startsWith('ethereum:')) {
        cleaned = cleaned.slice('ethereum:'.length).trim();
    }
    const queryIdx = cleaned.indexOf('?');
    if (queryIdx !== -1) {
        cleaned = cleaned.slice(0, queryIdx);
    }
    const chainIdx = cleaned.indexOf('@');
    if (chainIdx !== -1) {
        cleaned = cleaned.slice(0, chainIdx);
    }
    const normalized = cleaned.trim().toLowerCase();
    return ETH_WALLET_RE.test(normalized) ? normalized : null;
};

export const formatShortWallet = (wallet: string): string => {
    const trimmed = wallet.trim();
    if (trimmed.length <= 14) return trimmed;
    return `${trimmed.slice(0, 6)}…${trimmed.slice(-4)}`;
};

export const formatPeerTemplate = (template: string, wallet: string): string =>
    template.replace('{peer}', formatShortWallet(wallet));
