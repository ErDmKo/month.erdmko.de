import {
    bindArg,
    noop,
    observer,
    on,
    pipe,
    SIGNAL_GET,
    SIGNAL_SET,
    Task,
    taskFork,
    trigger,
} from '../../utils';
import {
    CLIENT_FRAME_PING,
    SERVER_FRAME_JOINED,
    SERVER_FRAME_ERROR,
    SERVER_FRAME_PAYLOAD_VARIANT,
    SERVER_FRAME_PAYLOAD_VALUE,
    SERVER_JOINED_SENDER_ID,
    SERVER_JOINED_ROOM_SLUG,
    SERVER_JOINED_ROOM_ID,
    SERVER_ERROR_REQUEST_ID,
    SERVER_ERROR_CODE,
    SERVER_ERROR_MESSAGE,
} from '@month/gen/chat';
import {
    CHAT_SOCKET_OUTGOING,
    CHAT_SOCKET_INCOMING,
    parseBinaryFrame,
} from '../protocol/incoming';
import type { ChatSocket } from '../protocol/incoming';
import {
    serializeCommand,
    validateOutgoingCommand,
} from '../protocol/outgoing';
import { fetchSessionTask, SESSION_STATUS_HAS_ACTIVE_ACCESS } from '../auth';
import type { SessionStatus } from '../auth';
import {
    applySessionStatusToState,
    getNicknameValidationError,
    MAX_NICKNAME_LEN,
    tryAutoJoin,
} from './join-form-handler';
import { GLOBAL_NICKNAME_KEY, navigateToUrl } from './onboarding';
import type { ServerFramePayload, ClientFramePayload } from '@month/gen/chat';
import {
    TELEMETRY_KIND_WS,
    TELEMETRY_OP_WS_CONNECT,
    TELEMETRY_OP_WS_DECODE,
    TELEMETRY_SEVERITY_ERROR,
    TELEMETRY_SEVERITY_WARN,
} from '@month/gen/telemetry';
import { mountChatUi } from './template';
import {
    CHAT_UI_STATE_HAS_ACTIVE_ACCESS,
    CHAT_UI_STATE_IS_JOINED,
    CHAT_UI_STATE_JOIN_IN_FLIGHT,
    CHAT_UI_STATE_IS_ONLINE,
    CHAT_UI_STATE_NICKNAME,
    CHAT_UI_STATE_ROOM_ID,
    CHAT_UI_STATE_ROOM_SLUG,
    CHAT_UI_STATE_STATUS,
    CHAT_UI_STATE_ERROR,
    createChatUiState,
} from './state';

export {
    CHAT_UI_INIT,
    CHAT_UI_ERROR,
    CHAT_UI_JOINED,
    CHAT_UI_FILE_SELECTED,
    CHAT_UI_AUTH_VERIFIED,
    CHAT_UI_TELEMETRY,
    CHAT_UI_EVENT_TYPE,
    CHAT_UI_INIT_REFS,
    CHAT_UI_INIT_STATE,
    CHAT_UI_ERROR_MESSAGE,
    CHAT_UI_JOINED_SENDER_ID,
    CHAT_UI_FILE_SELECTED_FILE,
    CHAT_UI_AUTH_VERIFIED_WALLET,
    CHAT_UI_TELEMETRY_INPUT,
} from './events';
export type { ChatUiEvent, ChatUiObs } from './events';

export {
    CHAT_UI_STATE_ACCESS_UNTIL,
    CHAT_UI_STATE_AUTH_IN_FLIGHT,
    CHAT_UI_STATE_HAS_ACTIVE_ACCESS,
    CHAT_UI_STATE_IS_JOINED,
    CHAT_UI_STATE_JOIN_IN_FLIGHT,
    CHAT_UI_STATE_IS_ONLINE,
    CHAT_UI_STATE_WALLET_ADDRESS,
} from './state';
export type { ChatUiState } from './state';

import {
    CHAT_UI_INIT,
    CHAT_UI_ERROR,
    CHAT_UI_JOINED,
    CHAT_UI_AUTH_VERIFIED,
    CHAT_UI_TELEMETRY,
    CHAT_UI_EVENT_TYPE,
    CHAT_UI_ERROR_MESSAGE,
} from './events';
import type { ChatUiEvent, ChatUiObs } from './events';

export const WS_PING_INTERVAL_MS = 5000;

// ── initChatUi ────────────────────────────────────────────────────────────────

export const initChatUi =
    (ctx: Window, root: Element, socket: ChatSocket): Task<ChatUiObs> =>
    (resolve) => {
        const htmlRoot = root as HTMLDivElement;
        const roomId = htmlRoot.dataset['roomId'] || 'general';
        const nicknameKey = `chat-nickname-${roomId}`;
        const chatUiObs = observer<ChatUiEvent>();

        const outgoing = socket[CHAT_SOCKET_OUTGOING];
        const incoming = socket[CHAT_SOCKET_INCOMING];

        const savedNickname =
            ctx.localStorage.getItem(nicknameKey) ||
            ctx.localStorage.getItem(GLOBAL_NICKNAME_KEY);
        const state = createChatUiState(
            savedNickname && savedNickname.length <= MAX_NICKNAME_LEN
                ? savedNickname
                : '',
            '',
            false,
            0,
            '',
            roomId
        );
        const refs = mountChatUi(
            ctx,
            htmlRoot,
            nicknameKey,
            outgoing,
            chatUiObs,
            state
        );
        const setStatus = state[CHAT_UI_STATE_STATUS][SIGNAL_SET];
        const setError = state[CHAT_UI_STATE_ERROR][SIGNAL_SET];
        const initialNick = state[CHAT_UI_STATE_NICKNAME][SIGNAL_GET]().trim();
        if (initialNick) {
            setError(getNicknameValidationError(initialNick));
        }

        const isPrivateRoute =
            ctx.location.pathname.startsWith('/chat/private/');
        const authRedirectUrl = isPrivateRoute
            ? '/chat'
            : `/chat?room=${encodeURIComponent(roomId)}`;

        // ── Restore existing HTTP wallet session if present ───────────────────

        pipe(
            fetchSessionTask(ctx),
            taskFork((status: SessionStatus | null) => {
                if (status && status[SESSION_STATUS_HAS_ACTIVE_ACCESS]) {
                    applySessionStatusToState(ctx, nicknameKey, status, state);
                    tryAutoJoin(ctx, outgoing, state);
                    return;
                }
                navigateToUrl(ctx, authRedirectUrl);
            }, noop)
        );

        // ── WebSocket setup ───────────────────────────────────────────────────

        const wsProtocol = ctx.location.protocol === 'https:' ? 'wss:' : 'ws:';
        const wsUrl = `${wsProtocol}//${ctx.location.host}/ws/chat`;
        let ws: WebSocket;
        let pingTimer: number | undefined;

        const clearPingTimer = (): void => {
            if (
                pingTimer !== undefined &&
                typeof ctx.clearInterval === 'function'
            ) {
                ctx.clearInterval(pingTimer);
                pingTimer = undefined;
            }
        };

        const connectWs = (): void => {
            clearPingTimer();
            if (ws) {
                ws.onopen = null;
                ws.onclose = null;
                ws.onerror = null;
                ws.onmessage = null;
                if (typeof ws.close === 'function') {
                    ws.close();
                }
            }
            ws = new ctx.WebSocket(wsUrl);

            // wire ws.onmessage → incoming (all frames are binary)
            ws.onmessage = (msg) => {
                msg.data.arrayBuffer().then((buf: ArrayBuffer) => {
                    const bytes = new ctx.Uint8Array(buf);
                    const wsEvent = parseBinaryFrame(ctx, bytes);
                    if (wsEvent) {
                        trigger(wsEvent, incoming);
                    } else if (bytes.length > 0) {
                        chatUiObs(
                            bindArg(
                                [
                                    CHAT_UI_TELEMETRY,
                                    [
                                        TELEMETRY_SEVERITY_ERROR,
                                        TELEMETRY_KIND_WS,
                                        TELEMETRY_OP_WS_DECODE,
                                        `Malformed ServerFrame (${bytes.length}B)`,
                                        'MALFORMED_FRAME',
                                    ],
                                ] as const,
                                trigger
                            )
                        );
                    }
                });
            };

            // ── WS lifecycle ──────────────────────────────────────────────────

            ws.onopen = () => {
                setStatus('online');
                const currentNick =
                    state[CHAT_UI_STATE_NICKNAME][SIGNAL_GET]().trim();
                setError(
                    currentNick ? getNicknameValidationError(currentNick) : ''
                );
                state[CHAT_UI_STATE_IS_ONLINE][SIGNAL_SET](true);
                state[CHAT_UI_STATE_IS_JOINED][SIGNAL_SET](false);
                state[CHAT_UI_STATE_JOIN_IN_FLIGHT][SIGNAL_SET](false);
                if (typeof ctx.setInterval === 'function') {
                    pingTimer = ctx.setInterval(() => {
                        outgoing(
                            bindArg([CLIENT_FRAME_PING, ['']] as const, trigger)
                        );
                    }, WS_PING_INTERVAL_MS);
                }
                chatUiObs(bindArg([CHAT_UI_JOINED, null] as const, trigger));
                tryAutoJoin(ctx, outgoing, state);
            };

            ws.onclose = () => {
                clearPingTimer();
                setStatus('offline');
                state[CHAT_UI_STATE_IS_ONLINE][SIGNAL_SET](false);
                state[CHAT_UI_STATE_IS_JOINED][SIGNAL_SET](false);
                state[CHAT_UI_STATE_JOIN_IN_FLIGHT][SIGNAL_SET](false);
                state[CHAT_UI_STATE_ROOM_ID][SIGNAL_SET](0);
                chatUiObs(bindArg([CHAT_UI_JOINED, null] as const, trigger));
            };

            ws.onerror = () => {
                chatUiObs(
                    bindArg(
                        [
                            CHAT_UI_TELEMETRY,
                            [
                                TELEMETRY_SEVERITY_WARN,
                                TELEMETRY_KIND_WS,
                                TELEMETRY_OP_WS_CONNECT,
                                'Connection error.',
                                'WS_ERROR',
                            ],
                        ] as const,
                        trigger
                    )
                );
                setError('Connection error.');
            };
        };

        connectWs();

        // wire outgoing observer → ws.send
        outgoing(
            bindArg((command: ClientFramePayload) => {
                if (ws.readyState !== ws.OPEN) {
                    setError('Socket is not connected.');
                    return;
                }
                const validationError = validateOutgoingCommand(command);
                if (validationError) {
                    setError(validationError);
                    return;
                }
                const frame = serializeCommand(ctx, command);
                if (!frame) {
                    setError('Unsupported event type.');
                    return;
                }
                ws.send(frame);
            }, on)
        );

        // ── WS event reactions (chat-ui owns: joined, global error) ───────────

        on((event: ServerFramePayload) => {
            if (event[SERVER_FRAME_PAYLOAD_VARIANT] === SERVER_FRAME_ERROR) {
                const errVal = event[SERVER_FRAME_PAYLOAD_VALUE];
                const errCode = errVal[SERVER_ERROR_CODE];
                if (
                    errCode === 'UNAUTHORIZED' ||
                    errCode === 'PAYMENT_REQUIRED'
                ) {
                    clearPingTimer();
                    state[CHAT_UI_STATE_IS_JOINED][SIGNAL_SET](false);
                    state[CHAT_UI_STATE_JOIN_IN_FLIGHT][SIGNAL_SET](false);
                    state[CHAT_UI_STATE_HAS_ACTIVE_ACCESS][SIGNAL_SET](false);
                    setError(
                        errVal[SERVER_ERROR_MESSAGE] || 'Access required.'
                    );
                    navigateToUrl(ctx, authRedirectUrl);
                    return;
                }
                if (!errVal[SERVER_ERROR_REQUEST_ID]) {
                    state[CHAT_UI_STATE_JOIN_IN_FLIGHT][SIGNAL_SET](false);
                    setError(errVal[SERVER_ERROR_MESSAGE] || 'Unknown error');
                    return;
                }
            }
            if (event[SERVER_FRAME_PAYLOAD_VARIANT] === SERVER_FRAME_JOINED) {
                const joined = event[SERVER_FRAME_PAYLOAD_VALUE];
                const currentRoom =
                    state[CHAT_UI_STATE_ROOM_SLUG][SIGNAL_GET]();
                if (
                    joined[SERVER_JOINED_ROOM_SLUG] &&
                    joined[SERVER_JOINED_ROOM_SLUG] !== currentRoom
                ) {
                    return;
                }
                state[CHAT_UI_STATE_ROOM_ID][SIGNAL_SET](
                    joined[SERVER_JOINED_ROOM_ID]
                );
                state[CHAT_UI_STATE_IS_JOINED][SIGNAL_SET](true);
                state[CHAT_UI_STATE_JOIN_IN_FLIGHT][SIGNAL_SET](false);
                setError('');
                chatUiObs(
                    bindArg(
                        [
                            CHAT_UI_JOINED,
                            joined[SERVER_JOINED_SENDER_ID],
                        ] as const,
                        trigger
                    )
                );
            }
        }, incoming);

        // ── External error & auth verified channels ───────────────────────────

        chatUiObs(
            bindArg((event: ChatUiEvent) => {
                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_ERROR) {
                    setError(event[CHAT_UI_ERROR_MESSAGE]);
                } else if (
                    event[CHAT_UI_EVENT_TYPE] === CHAT_UI_AUTH_VERIFIED
                ) {
                    connectWs();
                }
            }, on)
        );

        // resolve first so downstream can subscribe, then fire INIT
        resolve(chatUiObs);
        chatUiObs(bindArg([CHAT_UI_INIT, refs, state] as const, trigger));
    };
