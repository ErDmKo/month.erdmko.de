import {
    bindArg,
    createStore,
    domCreator,
    observer,
    on,
    SIGNAL_GET,
    SIGNAL_SET,
    trigger,
} from '@month/utils';
import type {
    ObserverInstance,
    ReadonlySignal,
    ReadonlyTupleOf,
    Signal,
} from '@month/utils';
import {
    CALL_END_REASON_HANDLED_ELSEWHERE,
    CLIENT_FRAME_CALL_ACCEPT,
    CLIENT_FRAME_CALL_CANCEL,
    CLIENT_FRAME_CALL_DECLINE,
    CLIENT_FRAME_CALL_INITIATE,
    SERVER_CALL_ACCEPTED_CALL_ID,
    SERVER_CALL_ACCEPTED_PEER_WALLET,
    SERVER_CALL_ACCEPTED_ROOM_SLUG,
    SERVER_CALL_ENDED_CALL_ID,
    SERVER_CALL_ENDED_MESSAGE,
    SERVER_CALL_ENDED_REASON,
    SERVER_CALL_ENDED_REQUEST_ID,
    SERVER_CALL_INCOMING_CALL_ID,
    SERVER_CALL_INCOMING_CALLER_WALLET,
    SERVER_CALL_RINGING_CALL_ID,
    SERVER_CALL_RINGING_TARGET_WALLET,
    SERVER_ERROR_MESSAGE,
    SERVER_ERROR_REQUEST_ID,
    SERVER_FRAME_CALL_ACCEPTED,
    SERVER_FRAME_CALL_ENDED,
    SERVER_FRAME_CALL_INCOMING,
    SERVER_FRAME_CALL_RINGING,
    SERVER_FRAME_ERROR,
    SERVER_FRAME_PAYLOAD_VALUE,
    SERVER_FRAME_PAYLOAD_VARIANT,
} from '@month/gen/chat';
import type { ClientFramePayload, ServerFramePayload } from '@month/gen/chat';
import {
    CHAT_SOCKET_INCOMING,
    CHAT_SOCKET_OUTGOING,
} from '../protocol/incoming';
import type { ChatSocket } from '../protocol/incoming';
import { nextProtocolRequestId } from '../protocol/connection';
import {
    CALL_ACTING_REQ_ID,
    CALL_COPY_OFFLINE,
    CALL_INIT_REQ_ID,
    CALL_PHASE_ACCEPTED,
    CALL_PHASE_ACTING,
    CALL_PHASE_IDLE,
    CALL_PHASE_INITIATING,
    CALL_PHASE_RINGING_IN,
    CALL_PHASE_RINGING_OUT,
    CALL_SESSION_ID,
    CALL_SESSION_IDLE,
    CALL_SESSION_PEER,
    CALL_SESSION_PHASE,
    normalizeCallTarget,
} from './state';
import type { CallCopy, CallSession } from './state';
import { callOverlayTemplate } from './template';

export {
    CALL_ACTING_REQ_ID,
    CALL_COPY_ACCEPT,
    CALL_COPY_BTN,
    CALL_COPY_CALLING,
    CALL_COPY_CANCEL,
    CALL_COPY_DECLINE,
    CALL_COPY_INCOMING,
    CALL_COPY_LABEL,
    CALL_COPY_OFFLINE,
    CALL_COPY_PLACEHOLDER,
    CALL_IDLE_ERROR,
    CALL_IDLE_NOTICE,
    CALL_INIT_REQ_ID,
    CALL_PHASE_ACCEPTED,
    CALL_PHASE_ACTING,
    CALL_PHASE_IDLE,
    CALL_PHASE_INITIATING,
    CALL_PHASE_RINGING_IN,
    CALL_PHASE_RINGING_OUT,
    CALL_SESSION_ID,
    CALL_SESSION_IDLE,
    CALL_SESSION_PEER,
    CALL_SESSION_PHASE,
    CALL_SESSION_ROOM_SLUG,
    formatPeerTemplate,
    formatShortWallet,
    normalizeCallTarget,
    readCallCopy,
} from './state';
export type { CallCopy, CallSession } from './state';
export { callFormTemplate, callOverlayTemplate } from './template';

// ── CallEvent discriminated tuple (Observer as Return Value) ──────────────────

export const CALL_EVENT_ACCEPTED = 0 as const;
export const CALL_EVENT_ERROR = 1 as const;

export const CALL_EVENT_TYPE = 0 as const;
export const CALL_ACCEPTED_ROOM_SLUG = 1 as const;
export const CALL_ACCEPTED_PEER_WALLET = 2 as const;
export const CALL_ACCEPTED_CALL_ID = 3 as const;
export const CALL_ERROR_MESSAGE = 1 as const;

export type CallEvent =
    | ReadonlyTupleOf<{
          [CALL_EVENT_TYPE]: typeof CALL_EVENT_ACCEPTED;
          [CALL_ACCEPTED_ROOM_SLUG]: string;
          [CALL_ACCEPTED_PEER_WALLET]: string;
          [CALL_ACCEPTED_CALL_ID]: number;
      }>
    | ReadonlyTupleOf<{
          [CALL_EVENT_TYPE]: typeof CALL_EVENT_ERROR;
          [CALL_ERROR_MESSAGE]: string;
      }>;

export type CallEventObs = ObserverInstance<CallEvent>;

// ── CallContext (immutable handles; all mutable state lives in CallSession) ──

export const CALL_CTX_SESSION = 0 as const;
export const CALL_CTX_EVENTS = 1 as const;
export const CALL_CTX_IS_ONLINE = 2 as const;
const CALL_CTX_OUTGOING = 3 as const;
const CALL_CTX_COPY = 4 as const;

export type CallContext = ReadonlyTupleOf<{
    [CALL_CTX_SESSION]: Signal<CallSession>;
    [CALL_CTX_EVENTS]: CallEventObs;
    [CALL_CTX_IS_ONLINE]: ReadonlySignal<boolean>;
    [CALL_CTX_OUTGOING]: ObserverInstance<ClientFramePayload>;
    [CALL_CTX_COPY]: CallCopy;
}>;

export const setCallIdleError = (
    message: string,
    callCtx: CallContext
): void => {
    callCtx[CALL_CTX_SESSION][SIGNAL_SET]([CALL_PHASE_IDLE, '', message]);
    if (message) {
        callCtx[CALL_CTX_EVENTS](
            bindArg([CALL_EVENT_ERROR, message] as const, trigger)
        );
    }
};

export const resetCallSession = (callCtx: CallContext): void => {
    const phase = callCtx[CALL_CTX_SESSION][SIGNAL_GET]()[CALL_SESSION_PHASE];
    if (phase !== CALL_PHASE_IDLE && phase !== CALL_PHASE_ACCEPTED) {
        callCtx[CALL_CTX_SESSION][SIGNAL_SET](CALL_SESSION_IDLE);
    }
};

export const initiateCall = (rawTarget: string, callCtx: CallContext): void => {
    if (!callCtx[CALL_CTX_IS_ONLINE][SIGNAL_GET]()) {
        setCallIdleError(callCtx[CALL_CTX_COPY][CALL_COPY_OFFLINE], callCtx);
        return;
    }
    if (
        callCtx[CALL_CTX_SESSION][SIGNAL_GET]()[CALL_SESSION_PHASE] !==
        CALL_PHASE_IDLE
    ) {
        return;
    }
    const normalized = normalizeCallTarget(rawTarget);
    if (!normalized) return;

    const requestId = nextProtocolRequestId();
    callCtx[CALL_CTX_SESSION][SIGNAL_SET]([
        CALL_PHASE_INITIATING,
        requestId,
        normalized,
    ]);
    callCtx[CALL_CTX_OUTGOING](
        bindArg(
            [CLIENT_FRAME_CALL_INITIATE, [requestId, normalized]] as const,
            trigger
        )
    );
};

export const cancelCall = (callCtx: CallContext): void => {
    const session = callCtx[CALL_CTX_SESSION][SIGNAL_GET]();
    if (session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_OUT) return;
    const callId = session[CALL_SESSION_ID];
    const requestId = nextProtocolRequestId();
    callCtx[CALL_CTX_SESSION][SIGNAL_SET]([
        CALL_PHASE_ACTING,
        callId,
        session[CALL_SESSION_PEER],
        requestId,
    ]);
    callCtx[CALL_CTX_OUTGOING](
        bindArg(
            [CLIENT_FRAME_CALL_CANCEL, [requestId, callId]] as const,
            trigger
        )
    );
};

export const acceptCall = (callCtx: CallContext): void => {
    const session = callCtx[CALL_CTX_SESSION][SIGNAL_GET]();
    if (session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_IN) return;
    const callId = session[CALL_SESSION_ID];
    const requestId = nextProtocolRequestId();
    callCtx[CALL_CTX_SESSION][SIGNAL_SET]([
        CALL_PHASE_ACTING,
        callId,
        session[CALL_SESSION_PEER],
        requestId,
    ]);
    callCtx[CALL_CTX_OUTGOING](
        bindArg(
            [CLIENT_FRAME_CALL_ACCEPT, [requestId, callId]] as const,
            trigger
        )
    );
};

export const declineCall = (callCtx: CallContext): void => {
    const session = callCtx[CALL_CTX_SESSION][SIGNAL_GET]();
    if (session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_IN) return;
    const callId = session[CALL_SESSION_ID];
    const requestId = nextProtocolRequestId();
    callCtx[CALL_CTX_SESSION][SIGNAL_SET]([
        CALL_PHASE_ACTING,
        callId,
        session[CALL_SESSION_PEER],
        requestId,
    ]);
    callCtx[CALL_CTX_OUTGOING](
        bindArg(
            [CLIENT_FRAME_CALL_DECLINE, [requestId, callId]] as const,
            trigger
        )
    );
};

const matchesEndedFrame = (
    current: CallSession,
    endedCallId: number,
    endedReqId: string
): boolean => {
    const phase = current[CALL_SESSION_PHASE];
    if (phase === CALL_PHASE_INITIATING) {
        return (
            endedCallId === 0 &&
            (!endedReqId || endedReqId === current[CALL_INIT_REQ_ID])
        );
    }
    if (
        phase === CALL_PHASE_RINGING_OUT ||
        phase === CALL_PHASE_RINGING_IN ||
        phase === CALL_PHASE_ACTING
    ) {
        return endedCallId > 0 && endedCallId === current[CALL_SESSION_ID];
    }
    return false;
};

const matchesErrorRequestId = (
    current: CallSession,
    errReqId: string
): boolean => {
    if (!errReqId) return false;
    if (current[CALL_SESSION_PHASE] === CALL_PHASE_INITIATING) {
        return current[CALL_INIT_REQ_ID] === errReqId;
    }
    if (current[CALL_SESSION_PHASE] === CALL_PHASE_ACTING) {
        return current[CALL_ACTING_REQ_ID] === errReqId;
    }
    return false;
};

const handleIncomingCallFrame = (
    callCtx: CallContext,
    event: ServerFramePayload
): void => {
    const variant = event[SERVER_FRAME_PAYLOAD_VARIANT];
    const sessionSig = callCtx[CALL_CTX_SESSION];

    if (variant === SERVER_FRAME_CALL_RINGING) {
        const payload = event[SERVER_FRAME_PAYLOAD_VALUE];
        sessionSig[SIGNAL_SET]([
            CALL_PHASE_RINGING_OUT,
            payload[SERVER_CALL_RINGING_CALL_ID],
            payload[SERVER_CALL_RINGING_TARGET_WALLET],
        ]);
        return;
    }

    if (variant === SERVER_FRAME_CALL_INCOMING) {
        const payload = event[SERVER_FRAME_PAYLOAD_VALUE];
        sessionSig[SIGNAL_SET]([
            CALL_PHASE_RINGING_IN,
            payload[SERVER_CALL_INCOMING_CALL_ID],
            payload[SERVER_CALL_INCOMING_CALLER_WALLET],
        ]);
        return;
    }

    if (variant === SERVER_FRAME_CALL_ENDED) {
        const payload = event[SERVER_FRAME_PAYLOAD_VALUE];
        const current = sessionSig[SIGNAL_GET]();
        if (
            !matchesEndedFrame(
                current,
                payload[SERVER_CALL_ENDED_CALL_ID],
                payload[SERVER_CALL_ENDED_REQUEST_ID]
            )
        ) {
            return;
        }
        const notice =
            payload[SERVER_CALL_ENDED_REASON] ===
            CALL_END_REASON_HANDLED_ELSEWHERE
                ? ''
                : payload[SERVER_CALL_ENDED_MESSAGE];
        sessionSig[SIGNAL_SET](
            notice ? [CALL_PHASE_IDLE, notice, ''] : CALL_SESSION_IDLE
        );
        return;
    }

    if (variant === SERVER_FRAME_CALL_ACCEPTED) {
        const payload = event[SERVER_FRAME_PAYLOAD_VALUE];
        const callId = payload[SERVER_CALL_ACCEPTED_CALL_ID];
        const roomSlug = payload[SERVER_CALL_ACCEPTED_ROOM_SLUG];
        const peerWallet = payload[SERVER_CALL_ACCEPTED_PEER_WALLET];
        sessionSig[SIGNAL_SET]([
            CALL_PHASE_ACCEPTED,
            callId,
            peerWallet,
            roomSlug,
        ]);
        callCtx[CALL_CTX_EVENTS](
            bindArg(
                [CALL_EVENT_ACCEPTED, roomSlug, peerWallet, callId] as const,
                trigger
            )
        );
        return;
    }

    if (variant === SERVER_FRAME_ERROR) {
        const payload = event[SERVER_FRAME_PAYLOAD_VALUE];
        if (
            matchesErrorRequestId(
                sessionSig[SIGNAL_GET](),
                payload[SERVER_ERROR_REQUEST_ID]
            )
        ) {
            setCallIdleError(payload[SERVER_ERROR_MESSAGE], callCtx);
        }
    }
};

export const initCalls = (
    ctx: Window,
    socket: ChatSocket,
    overlayHost: Element,
    isOnline: ReadonlySignal<boolean>,
    copy: CallCopy
): CallContext => {
    const callCtx: CallContext = [
        createStore<CallSession>(CALL_SESSION_IDLE),
        observer<CallEvent>(),
        isOnline,
        socket[CHAT_SOCKET_OUTGOING],
        copy,
    ];

    on(bindArg(callCtx, handleIncomingCallFrame), socket[CHAT_SOCKET_INCOMING]);

    domCreator(ctx, overlayHost, callOverlayTemplate(callCtx, copy));

    return callCtx;
};
