import {
    bindArg,
    cleanHtml,
    observer,
    on,
    SIGNAL_GET,
    trigger,
    Task,
} from '../../utils';
import {
    SERVER_FRAME_HISTORY,
    SERVER_FRAME_MESSAGE,
    SERVER_FRAME_DELETED,
    SERVER_FRAME_ERROR,
    SERVER_FRAME_PAYLOAD_VARIANT,
    SERVER_FRAME_PAYLOAD_VALUE,
    SERVER_HISTORY_ITEMS,
    SERVER_HISTORY_ROOM_ID,
    SERVER_MESSAGE_ITEM,
    CHAT_ITEM_ROOM_ID,
    SERVER_DELETED_MESSAGE_ID,
    SERVER_DELETED_ROOM_ID,
    SERVER_ERROR_REQUEST_ID,
    SERVER_ERROR_MESSAGE,
    CLIENT_FRAME_DELETE,
} from '@month/gen/chat';
import {
    CHAT_SOCKET_OUTGOING,
    CHAT_SOCKET_INCOMING,
} from '../protocol/incoming';
import type { ChatSocket } from '../protocol/incoming';
import type { ServerFramePayload } from '@month/gen/chat';
import { renderMessage, makeWaitForMessageId, MSGS_INIT } from './handler';
import type { MsgsEvent, MsgsObs } from './handler';
import {
    CHAT_UI_CALL_INITIATE,
    CHAT_UI_EVENT_TYPE,
    CHAT_UI_INIT,
    CHAT_UI_INIT_REFS,
    CHAT_UI_INIT_STATE,
    CHAT_UI_JOINED,
    CHAT_UI_JOINED_SENDER_ID,
    CHAT_UI_ERROR,
} from '../chat-ui/events';
import type { ChatUiObs, ChatUiEvent } from '../chat-ui/events';
import { CHAT_UI_STATE_ROOM_ID } from '../chat-ui/state';
import { CHAT_REF_MESSAGES } from '../chat-ui/template';

export const initMessages =
    (ctx: Window, socket: ChatSocket, chatUiObs: ChatUiObs): Task<MsgsObs> =>
    (resolve) => {
        const msgsObs = observer<MsgsEvent>();
        const outgoing = socket[CHAT_SOCKET_OUTGOING];
        const incoming = socket[CHAT_SOCKET_INCOMING];
        const waitForMessageId = makeWaitForMessageId(incoming);
        let selfSenderId: string | null = null;

        on((wsEvent: ServerFramePayload) => {
            if (
                wsEvent[SERVER_FRAME_PAYLOAD_VARIANT] === SERVER_FRAME_ERROR &&
                wsEvent[SERVER_FRAME_PAYLOAD_VALUE][SERVER_ERROR_REQUEST_ID]
            ) {
                chatUiObs(
                    bindArg(
                        [
                            CHAT_UI_ERROR,
                            wsEvent[SERVER_FRAME_PAYLOAD_VALUE][
                                SERVER_ERROR_MESSAGE
                            ] || 'Unknown error',
                        ] as const,
                        trigger
                    )
                );
            }
        }, incoming);

        chatUiObs(
            bindArg((event: ChatUiEvent) => {
                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_JOINED) {
                    selfSenderId = event[CHAT_UI_JOINED_SENDER_ID];
                    return;
                }

                if (event[CHAT_UI_EVENT_TYPE] !== CHAT_UI_INIT) return;

                const refs = event[CHAT_UI_INIT_REFS];
                const state = event[CHAT_UI_INIT_STATE];
                const callHost = refs[CHAT_REF_MESSAGES].closest(
                    '[data-call-btn]'
                ) as HTMLElement | null;
                const callBtnLabel = callHost
                    ? callHost.dataset['callBtn'] || ''
                    : '';

                on((wsEvent: ServerFramePayload) => {
                    const currentRoomId =
                        state[CHAT_UI_STATE_ROOM_ID][SIGNAL_GET]();
                    if (
                        wsEvent[SERVER_FRAME_PAYLOAD_VARIANT] ===
                        SERVER_FRAME_HISTORY
                    ) {
                        const history = wsEvent[SERVER_FRAME_PAYLOAD_VALUE];
                        if (
                            history[SERVER_HISTORY_ROOM_ID] &&
                            history[SERVER_HISTORY_ROOM_ID] !== currentRoomId
                        ) {
                            return;
                        }
                        cleanHtml(refs[CHAT_REF_MESSAGES]);
                        history[SERVER_HISTORY_ITEMS].forEach((item) => {
                            renderMessage(
                                ctx,
                                socket,
                                refs[CHAT_REF_MESSAGES],
                                item,
                                selfSenderId,
                                currentRoomId,
                                callBtnLabel
                            );
                        });
                        return;
                    }
                    if (
                        wsEvent[SERVER_FRAME_PAYLOAD_VARIANT] ===
                        SERVER_FRAME_MESSAGE
                    ) {
                        const item =
                            wsEvent[SERVER_FRAME_PAYLOAD_VALUE][
                                SERVER_MESSAGE_ITEM
                            ];
                        if (
                            item &&
                            (!item[CHAT_ITEM_ROOM_ID] ||
                                item[CHAT_ITEM_ROOM_ID] === currentRoomId)
                        ) {
                            renderMessage(
                                ctx,
                                socket,
                                refs[CHAT_REF_MESSAGES],
                                item,
                                selfSenderId,
                                currentRoomId,
                                callBtnLabel
                            );
                        }
                        return;
                    }
                    if (
                        wsEvent[SERVER_FRAME_PAYLOAD_VARIANT] ===
                        SERVER_FRAME_DELETED
                    ) {
                        const deleted = wsEvent[SERVER_FRAME_PAYLOAD_VALUE];
                        if (
                            deleted[SERVER_DELETED_ROOM_ID] &&
                            deleted[SERVER_DELETED_ROOM_ID] !== currentRoomId
                        ) {
                            return;
                        }
                        const target = refs[CHAT_REF_MESSAGES].querySelector(
                            `[data-message-id="${deleted[SERVER_DELETED_MESSAGE_ID]}"]`
                        );
                        if (target) target.remove();
                    }
                }, incoming);

                refs[CHAT_REF_MESSAGES].addEventListener(
                    'click',
                    (e: Event) => {
                        const target = e.target as HTMLElement | null;
                        if (!target) return;
                        const callButton = target.closest(
                            '[data-call-wallet]'
                        ) as HTMLElement | null;
                        if (callButton) {
                            const callWallet =
                                callButton.getAttribute('data-call-wallet') ||
                                '';
                            if (callWallet) {
                                chatUiObs(
                                    bindArg(
                                        [
                                            CHAT_UI_CALL_INITIATE,
                                            callWallet,
                                        ] as const,
                                        trigger
                                    )
                                );
                            }
                            return;
                        }
                        const button = target.closest(
                            '[data-delete-id]'
                        ) as HTMLElement | null;
                        if (!button) return;
                        const rawId = button.getAttribute('data-delete-id');
                        const messageId = rawId ? Number(rawId) : NaN;
                        if (!Number.isInteger(messageId) || messageId <= 0)
                            return;
                        const roomId =
                            state[CHAT_UI_STATE_ROOM_ID][SIGNAL_GET]();
                        outgoing(
                            bindArg(
                                [
                                    CLIENT_FRAME_DELETE,
                                    [
                                        `delete-${ctx.Date.now()}`,
                                        messageId,
                                        roomId,
                                    ],
                                ] as const,
                                trigger
                            )
                        );
                    }
                );

                resolve(msgsObs);
                msgsObs(
                    bindArg(
                        [MSGS_INIT, { socket, waitForMessageId }] as const,
                        trigger
                    )
                );
            }, on)
        );
    };
