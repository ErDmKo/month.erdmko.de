import type { ObserverInstance, ReadonlyTupleOf } from '../../utils';
import type { TelemetryInput } from '@month/telemetry';
import type { ChatUiRefs } from './template';
import type { ChatUiState } from './state';

// ── ChatUiEvent discriminants ─────────────────────────────────────────────────

export const CHAT_UI_INIT = 0 as const;
export const CHAT_UI_ERROR = 1 as const;
export const CHAT_UI_JOINED = 2 as const;
export const CHAT_UI_FILE_SELECTED = 3 as const;
export const CHAT_UI_VOICE_JOIN = 4 as const;
export const CHAT_UI_VOICE_MUTE = 5 as const;
export const CHAT_UI_VOICE_LEAVE = 6 as const;
export const CHAT_UI_AUTH_VERIFIED = 7 as const;
export const CHAT_UI_TELEMETRY = 8 as const;
export const CHAT_UI_CALL_INITIATE = 9 as const;
export const CHAT_UI_VOICE_ENABLE_AUDIO = 10 as const;

// ── Field indices ─────────────────────────────────────────────────────────────

export const CHAT_UI_EVENT_TYPE = 0 as const;

// CHAT_UI_INIT: [type, refs, state]
export const CHAT_UI_INIT_REFS = 1 as const;
export const CHAT_UI_INIT_STATE = 2 as const;

// CHAT_UI_ERROR: [type, message]
export const CHAT_UI_ERROR_MESSAGE = 1 as const;

// CHAT_UI_JOINED: [type, senderId]
export const CHAT_UI_JOINED_SENDER_ID = 1 as const;

// CHAT_UI_FILE_SELECTED: [type, file]
export const CHAT_UI_FILE_SELECTED_FILE = 1 as const;

// CHAT_UI_AUTH_VERIFIED: [type, walletAddress]
export const CHAT_UI_AUTH_VERIFIED_WALLET = 1 as const;

// CHAT_UI_TELEMETRY: [type, telemetryInput]
export const CHAT_UI_TELEMETRY_INPUT = 1 as const;

// CHAT_UI_CALL_INITIATE: [type, targetWallet]
export const CHAT_UI_CALL_TARGET_WALLET = 1 as const;

// ── ChatUiEvent tuple type ────────────────────────────────────────────────────

export type ChatUiEvent =
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_INIT;
          [CHAT_UI_INIT_REFS]: ChatUiRefs;
          [CHAT_UI_INIT_STATE]: ChatUiState;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]:
              | typeof CHAT_UI_VOICE_JOIN
              | typeof CHAT_UI_VOICE_MUTE
              | typeof CHAT_UI_VOICE_LEAVE
              | typeof CHAT_UI_VOICE_ENABLE_AUDIO;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_ERROR;
          [CHAT_UI_ERROR_MESSAGE]: string;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_JOINED;
          [CHAT_UI_JOINED_SENDER_ID]: string | null;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_FILE_SELECTED;
          [CHAT_UI_FILE_SELECTED_FILE]: File;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_AUTH_VERIFIED;
          [CHAT_UI_AUTH_VERIFIED_WALLET]: string;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_TELEMETRY;
          [CHAT_UI_TELEMETRY_INPUT]: TelemetryInput;
      }>
    | ReadonlyTupleOf<{
          [CHAT_UI_EVENT_TYPE]: typeof CHAT_UI_CALL_INITIATE;
          [CHAT_UI_CALL_TARGET_WALLET]: string;
      }>;

export type ChatUiObs = ObserverInstance<ChatUiEvent>;
