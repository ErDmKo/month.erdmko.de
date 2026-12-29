import { bindArg, isFunction, observer, on, trigger } from '@month/utils';
import type { ObserverInstance, ReadonlyTupleOf, TupleOf } from '@month/utils';
import { CLIENT_FRAME_PING } from '@month/gen/chat';
import type { ClientFramePayload } from '@month/gen/chat';
import {
    CHAT_SOCKET_INCOMING,
    CHAT_SOCKET_OUTGOING,
    parseBinaryFrame,
} from './incoming';
import type { ChatSocket } from './incoming';
import { serializeCommand, validateOutgoingCommand } from './outgoing';

export const WS_PING_INTERVAL_MS = 5000;

let protocolRequestSeq = 0;

/**
 * Monotonic per-page request ID for correlating wire frames with responses.
 * Uses a single counter (no wall-clock timestamps needed).
 */
export const nextProtocolRequestId = (): string => {
    protocolRequestSeq += 1;
    return String(protocolRequestSeq);
};

// ── ChatConnEvent discriminated tuple ─────────────────────────────────────────

export const CHAT_CONN_OPEN = 0 as const;
export const CHAT_CONN_CLOSE = 1 as const;
export const CHAT_CONN_ERROR = 2 as const;
export const CHAT_CONN_DECODE_ERROR = 3 as const;
export const CHAT_CONN_SEND_ERROR = 4 as const;

export const CHAT_CONN_EVENT_TYPE = 0 as const;
export const CHAT_CONN_DECODE_BYTES = 1 as const;
export const CHAT_CONN_SEND_ERROR_MESSAGE = 1 as const;

export type ChatConnEvent =
    | ReadonlyTupleOf<{
          [CHAT_CONN_EVENT_TYPE]:
              | typeof CHAT_CONN_OPEN
              | typeof CHAT_CONN_CLOSE
              | typeof CHAT_CONN_ERROR;
      }>
    | ReadonlyTupleOf<{
          [CHAT_CONN_EVENT_TYPE]: typeof CHAT_CONN_DECODE_ERROR;
          [CHAT_CONN_DECODE_BYTES]: number;
      }>
    | ReadonlyTupleOf<{
          [CHAT_CONN_EVENT_TYPE]: typeof CHAT_CONN_SEND_ERROR;
          [CHAT_CONN_SEND_ERROR_MESSAGE]: string;
      }>;

export type ChatConnObs = ObserverInstance<ChatConnEvent>;

// ── ChatLink discriminated union (no impossible ws/timer states) ──────────────

const CHAT_LINK_CLOSED = 0 as const;
const CHAT_LINK_CONNECTING = 1 as const;
const CHAT_LINK_OPEN = 2 as const;

const CHAT_LINK_STATE = 0 as const;
const CHAT_LINK_WS = 1 as const;
const CHAT_LINK_PING_TIMER = 2 as const;

type ChatLink =
    | ReadonlyTupleOf<{
          [CHAT_LINK_STATE]: typeof CHAT_LINK_CLOSED;
      }>
    | ReadonlyTupleOf<{
          [CHAT_LINK_STATE]: typeof CHAT_LINK_CONNECTING;
          [CHAT_LINK_WS]: WebSocket;
      }>
    | ReadonlyTupleOf<{
          [CHAT_LINK_STATE]: typeof CHAT_LINK_OPEN;
          [CHAT_LINK_WS]: WebSocket;
          [CHAT_LINK_PING_TIMER]: number;
      }>;

const LINK_CLOSED: ChatLink = [CHAT_LINK_CLOSED];

// ── ChatConnection state tuple ────────────────────────────────────────────────

export const CHAT_CONN_EVENTS = 0 as const;
const CHAT_CONN_SOCKET = 1 as const;
const CHAT_CONN_URL = 2 as const;
const CHAT_CONN_LINK = 3 as const;

export type ChatConnection = TupleOf<{
    [CHAT_CONN_EVENTS]: ChatConnObs;
    [CHAT_CONN_SOCKET]: ChatSocket;
    [CHAT_CONN_URL]: string;
    [CHAT_CONN_LINK]: ChatLink;
}>;

export const buildChatWsUrl = (ctx: Window): string => {
    const wsProtocol = ctx.location.protocol === 'https:' ? 'wss:' : 'ws:';
    return `${wsProtocol}//${ctx.location.host}/ws/chat`;
};

const clearHandlersAndClose = (ws: WebSocket): void => {
    ws.onopen = null;
    ws.onclose = null;
    ws.onerror = null;
    ws.onmessage = null;
    ws.close();
};

const detachLink = (ctx: Window, conn: ChatConnection): boolean => {
    const link = conn[CHAT_CONN_LINK];
    if (link[CHAT_LINK_STATE] === CHAT_LINK_CLOSED) return false;
    if (link[CHAT_LINK_STATE] === CHAT_LINK_OPEN) {
        ctx.clearInterval(link[CHAT_LINK_PING_TIMER]);
    }
    clearHandlersAndClose(link[CHAT_LINK_WS]);
    conn[CHAT_CONN_LINK] = LINK_CLOSED;
    return true;
};

export const isChatConnected = (conn: ChatConnection): boolean => {
    const link = conn[CHAT_CONN_LINK];
    return (
        link[CHAT_LINK_STATE] === CHAT_LINK_OPEN &&
        link[CHAT_LINK_WS].readyState === link[CHAT_LINK_WS].OPEN
    );
};

export const connectChat = (ctx: Window, conn: ChatConnection): void => {
    detachLink(ctx, conn);
    if (!isFunction(ctx.WebSocket)) return;

    const events = conn[CHAT_CONN_EVENTS];
    const outgoing = conn[CHAT_CONN_SOCKET][CHAT_SOCKET_OUTGOING];
    const incoming = conn[CHAT_CONN_SOCKET][CHAT_SOCKET_INCOMING];
    const nextWs = new ctx.WebSocket(conn[CHAT_CONN_URL]);
    conn[CHAT_CONN_LINK] = [CHAT_LINK_CONNECTING, nextWs];

    nextWs.onmessage = (msg) => {
        msg.data.arrayBuffer().then((buf: ArrayBuffer) => {
            const bytes = new ctx.Uint8Array(buf);
            const wsEvent = parseBinaryFrame(ctx, bytes);
            if (wsEvent) {
                trigger(wsEvent, incoming);
            } else if (bytes.length > 0) {
                events(
                    bindArg(
                        [CHAT_CONN_DECODE_ERROR, bytes.length] as const,
                        trigger
                    )
                );
            }
        });
    };

    nextWs.onopen = () => {
        const pingTimer = ctx.setInterval(() => {
            outgoing(bindArg([CLIENT_FRAME_PING, ['']] as const, trigger));
        }, WS_PING_INTERVAL_MS);
        conn[CHAT_CONN_LINK] = [CHAT_LINK_OPEN, nextWs, pingTimer];
        events(bindArg([CHAT_CONN_OPEN] as const, trigger));
    };

    nextWs.onclose = () => {
        const current = conn[CHAT_CONN_LINK];
        if (
            current[CHAT_LINK_STATE] !== CHAT_LINK_CLOSED &&
            current[CHAT_LINK_WS] === nextWs
        ) {
            if (current[CHAT_LINK_STATE] === CHAT_LINK_OPEN) {
                ctx.clearInterval(current[CHAT_LINK_PING_TIMER]);
            }
            conn[CHAT_CONN_LINK] = LINK_CLOSED;
        }
        events(bindArg([CHAT_CONN_CLOSE] as const, trigger));
    };

    nextWs.onerror = () => {
        events(bindArg([CHAT_CONN_ERROR] as const, trigger));
    };
};

export const disconnectChat = (ctx: Window, conn: ChatConnection): void => {
    if (detachLink(ctx, conn)) {
        conn[CHAT_CONN_EVENTS](bindArg([CHAT_CONN_CLOSE] as const, trigger));
    }
};

export const createChatConnection = (
    ctx: Window,
    socket: ChatSocket
): ChatConnection => {
    const events = observer<ChatConnEvent>();
    const conn: ChatConnection = [
        events,
        socket,
        buildChatWsUrl(ctx),
        LINK_CLOSED,
    ];

    socket[CHAT_SOCKET_OUTGOING](
        bindArg((command: ClientFramePayload) => {
            const link = conn[CHAT_CONN_LINK];
            if (
                link[CHAT_LINK_STATE] === CHAT_LINK_CLOSED ||
                link[CHAT_LINK_WS].readyState !== link[CHAT_LINK_WS].OPEN
            ) {
                events(
                    bindArg(
                        [
                            CHAT_CONN_SEND_ERROR,
                            'Socket is not connected.',
                        ] as const,
                        trigger
                    )
                );
                return;
            }
            const validationError = validateOutgoingCommand(command);
            if (validationError) {
                events(
                    bindArg(
                        [CHAT_CONN_SEND_ERROR, validationError] as const,
                        trigger
                    )
                );
                return;
            }
            const frame = serializeCommand(ctx, command);
            if (!frame) {
                events(
                    bindArg(
                        [
                            CHAT_CONN_SEND_ERROR,
                            'Unsupported event type.',
                        ] as const,
                        trigger
                    )
                );
                return;
            }
            link[CHAT_LINK_WS].send(frame);
        }, on)
    );

    return conn;
};
