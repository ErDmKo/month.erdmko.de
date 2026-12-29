import {
    bindArg,
    noop,
    observer,
    on,
    once,
    pipe,
    SIGNAL_OBS,
    taskChain,
    taskFork,
    trigger,
} from '@month/utils';
import type { ObserverState } from '@month/utils';
import type { ChatSocket } from './protocol/incoming';
import type { ServerFramePayload, ClientFramePayload } from '@month/gen/chat';
import {
    TELEMETRY_KIND_UNCAUGHT_ERROR,
    TELEMETRY_OP_CHAT_INIT,
    TELEMETRY_SEVERITY_ERROR,
} from '@month/gen/telemetry';
import {
    initChatUi,
    CHAT_UI_ERROR,
    CHAT_UI_EVENT_TYPE,
    CHAT_UI_INIT,
    CHAT_UI_INIT_STATE,
    CHAT_UI_STATE_IS_ONLINE,
    CHAT_UI_TELEMETRY,
} from './chat-ui/init';
import {
    CHAT_UI_CALL_INITIATE,
    CHAT_UI_CALL_TARGET_WALLET,
} from './chat-ui/events';
import type { ChatUiEvent, ChatUiObs } from './chat-ui/events';
import { initChatOnboarding } from './chat-ui/onboarding';
import { initMessages } from './messages/init';
import type { MsgsObs } from './messages/handler';
import { initAttachments } from './attachments/init';
import { initVoice } from './voice/index';
import {
    CALL_CTX_EVENTS,
    CALL_ERROR_MESSAGE,
    CALL_EVENT_ERROR,
    CALL_EVENT_TYPE,
    initCalls,
    initiateCall,
    readCallCopy,
    resetCallSession,
} from './calls';
import type { CallContext, CallEvent } from './calls';
import {
    emitChatTelemetry,
    initChatTelemetry,
    wireChatUiTelemetry,
    wireIncomingTelemetry,
} from './telemetry';

declare global {
    interface Window {
        WebSocket: typeof WebSocket;
        JSON: typeof JSON;
        FileReader: typeof FileReader;
        Uint8Array: typeof Uint8Array;
        Date: typeof Date;
    }
}

const reportFeatureInitError = (chatUiObs: ChatUiObs, err: unknown): void => {
    chatUiObs(
        bindArg(
            [
                CHAT_UI_TELEMETRY,
                [
                    TELEMETRY_SEVERITY_ERROR,
                    TELEMETRY_KIND_UNCAUGHT_ERROR,
                    TELEMETRY_OP_CHAT_INIT,
                    err,
                ],
            ] as const,
            trigger
        )
    );
    chatUiObs(bindArg([CHAT_UI_ERROR, String(err)] as const, trigger));
};

const reportRootInitError = (ctx: Window, err: unknown): void => {
    emitChatTelemetry(ctx, [
        TELEMETRY_SEVERITY_ERROR,
        TELEMETRY_KIND_UNCAUGHT_ERROR,
        TELEMETRY_OP_CHAT_INIT,
        err,
    ]);
};

const initTemplate = (ctx: Window, root: Element) => {
    const incoming: ObserverState<ServerFramePayload> = [];
    const outgoing = observer<ClientFramePayload>();
    const socket: ChatSocket = [outgoing, incoming];
    wireIncomingTelemetry(ctx, incoming);

    pipe(
        initChatUi(ctx, root, socket),
        taskFork(
            (chatUiObs: ChatUiObs) => {
                wireChatUiTelemetry(ctx, chatUiObs);
                const callCopy = readCallCopy(root as HTMLElement);
                let calls: CallContext | null = null;
                chatUiObs(
                    bindArg((event: ChatUiEvent) => {
                        if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_INIT) {
                            const onlineSig =
                                event[CHAT_UI_INIT_STATE][
                                    CHAT_UI_STATE_IS_ONLINE
                                ];
                            const mounted = initCalls(
                                ctx,
                                socket,
                                root,
                                onlineSig,
                                callCopy
                            );
                            calls = mounted;
                            mounted[CALL_CTX_EVENTS](
                                bindArg((callEvent: CallEvent) => {
                                    if (
                                        callEvent[CALL_EVENT_TYPE] ===
                                        CALL_EVENT_ERROR
                                    ) {
                                        chatUiObs(
                                            bindArg(
                                                [
                                                    CHAT_UI_ERROR,
                                                    callEvent[
                                                        CALL_ERROR_MESSAGE
                                                    ],
                                                ] as const,
                                                trigger
                                            )
                                        );
                                    }
                                }, on)
                            );
                            onlineSig[SIGNAL_OBS](
                                bindArg((online: boolean) => {
                                    if (!online) {
                                        resetCallSession(mounted);
                                    }
                                }, on)
                            );
                        } else if (
                            event[CHAT_UI_EVENT_TYPE] ===
                                CHAT_UI_CALL_INITIATE &&
                            calls
                        ) {
                            initiateCall(
                                event[CHAT_UI_CALL_TARGET_WALLET],
                                calls
                            );
                        }
                    }, on)
                );
                pipe(
                    initMessages(ctx, socket, chatUiObs),
                    taskChain((msgsObs: MsgsObs) =>
                        initAttachments(ctx, socket, chatUiObs, msgsObs)
                    ),
                    taskFork(noop, bindArg(chatUiObs, reportFeatureInitError))
                );
                pipe(
                    initVoice(ctx, socket, chatUiObs),
                    taskFork(noop, bindArg(chatUiObs, reportFeatureInitError))
                );
            },
            bindArg(ctx, reportRootInitError)
        )
    );
};

export const initChatEffect = once((ctx: Window): void => {
    initChatTelemetry(ctx);
    const onboardingTags = ctx.document.querySelectorAll('.js-chat-onboarding');
    ctx.Array.from(onboardingTags).forEach((el) => initChatOnboarding(ctx, el));
    const tags = ctx.document.querySelectorAll('.js-chat');
    ctx.Array.from(tags).forEach((el) => initTemplate(ctx, el));
});
