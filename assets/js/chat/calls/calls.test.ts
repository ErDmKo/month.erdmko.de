import { test } from 'node:test';
import * as assert from 'node:assert/strict';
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
import type { ObserverState } from '@month/utils';
import {
    CALL_END_REASON_BUSY,
    CALL_END_REASON_CANCELED,
    CALL_END_REASON_HANDLED_ELSEWHERE,
    CLIENT_CALL_ACCEPT_CALL_ID,
    CLIENT_CALL_CANCEL_CALL_ID,
    CLIENT_CALL_DECLINE_CALL_ID,
    CLIENT_CALL_INITIATE_REQUEST_ID,
    CLIENT_CALL_INITIATE_TARGET_WALLET,
    CLIENT_FRAME_CALL_ACCEPT,
    CLIENT_FRAME_CALL_CANCEL,
    CLIENT_FRAME_CALL_DECLINE,
    CLIENT_FRAME_CALL_INITIATE,
    CLIENT_FRAME_JOIN,
    CLIENT_FRAME_PAYLOAD_VALUE,
    CLIENT_FRAME_PAYLOAD_VARIANT,
    CLIENT_FRAME_PING,
    CLIENT_FRAME_VOICE_LEAVE,
    decodeClientFrame,
    encodeAuthSession,
    encodeServerFrame,
    SERVER_FRAME_CALL_ACCEPTED,
    SERVER_FRAME_CALL_ENDED,
    SERVER_FRAME_CALL_INCOMING,
    SERVER_FRAME_CALL_RINGING,
    SERVER_FRAME_ERROR,
    SERVER_FRAME_JOINED,
} from '@month/gen/chat';
import type { ClientFramePayload, ServerFramePayload } from '@month/gen/chat';
import { createTestWindow } from '../../test-window';
import type { ChatSocket } from '../protocol/incoming';
import {
    CHAT_CONN_CLOSE,
    CHAT_CONN_ERROR,
    CHAT_CONN_EVENT_TYPE,
    CHAT_CONN_EVENTS,
    CHAT_CONN_OPEN,
    CHAT_CONN_SEND_ERROR,
    connectChat,
    createChatConnection,
    disconnectChat,
    isChatConnected,
} from '../protocol/connection';
import type { ChatConnEvent } from '../protocol/connection';
import { initChatOnboarding } from '../chat-ui/onboarding';
import { initChatRoom } from '../index';
import { chatMessageTemplate } from '../messages/template';
import {
    acceptCall,
    CALL_ACCEPTED_CALL_ID,
    CALL_ACCEPTED_PEER_WALLET,
    CALL_ACCEPTED_ROOM_SLUG,
    CALL_CTX_EVENTS,
    CALL_CTX_SESSION,
    CALL_ERROR_MESSAGE,
    CALL_EVENT_ACCEPTED,
    CALL_EVENT_ERROR,
    CALL_EVENT_TYPE,
    CALL_IDLE_ERROR,
    CALL_IDLE_NOTICE,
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
    cancelCall,
    declineCall,
    formatPeerTemplate,
    formatShortWallet,
    initCalls,
    initiateCall,
    normalizeCallTarget,
    readCallCopy,
    resetCallSession,
} from './index';
import type { CallCopy, CallEvent } from './index';

const ALICE_WALLET = '0x1111111111111111111111111111111111111111';
const BOB_WALLET = '0x2222222222222222222222222222222222222222';

const TEST_CALL_COPY: CallCopy = [
    'Direct call (0x…)',
    '0x... wallet address',
    'Call',
    'Cancel',
    'Accept',
    'Decline',
    'Calling {peer}…',
    '{peer} is calling…',
    'Connection is offline. Reload the page to reconnect.',
];

const applyTestCallCopyDataset = (el: HTMLElement): void => {
    el.dataset['callLabel'] = TEST_CALL_COPY[0];
    el.dataset['callPlaceholder'] = TEST_CALL_COPY[1];
    el.dataset['callBtn'] = TEST_CALL_COPY[2];
    el.dataset['callCancel'] = TEST_CALL_COPY[3];
    el.dataset['callAccept'] = TEST_CALL_COPY[4];
    el.dataset['callDecline'] = TEST_CALL_COPY[5];
    el.dataset['callCalling'] = TEST_CALL_COPY[6];
    el.dataset['callIncoming'] = TEST_CALL_COPY[7];
    el.dataset['callOffline'] = TEST_CALL_COPY[8];
};

const makeMockWsHarness = () => {
    const instances: FakeWs[] = [];

    class FakeWs {
        static OPEN = 1;
        OPEN = 1;
        readyState = 0;
        url: string;
        sent: Uint8Array[] = [];
        onopen: (() => void) | null = null;
        onclose: (() => void) | null = null;
        onerror: (() => void) | null = null;
        onmessage: ((msg: { data: Blob }) => void) | null = null;

        constructor(url: string) {
            this.url = url;
            instances.push(this);
        }

        send(data: ArrayBuffer | Uint8Array): void {
            this.sent.push(
                data instanceof Uint8Array ? data : new Uint8Array(data)
            );
        }

        close(): void {
            this.readyState = 3;
        }

        emitOpen(): void {
            this.readyState = 1;
            this.onopen?.();
        }

        emitError(): void {
            this.onerror?.();
        }

        emitClose(): void {
            this.readyState = 3;
            this.onclose?.();
        }

        async emitServerFrame(
            ctx: Window,
            payload: ServerFramePayload
        ): Promise<void> {
            const bytes = encodeServerFrame(ctx, payload);
            this.onmessage?.({
                data: new Blob([bytes.slice().buffer]),
            });
            await new Promise((r) => setTimeout(r, 0));
        }
    }

    return { FakeWs, instances };
};

test('normalizeCallTarget, formatShortWallet, formatPeerTemplate, and readCallCopy', () => {
    assert.equal(normalizeCallTarget(BOB_WALLET), BOB_WALLET);
    assert.equal(
        normalizeCallTarget(`  ${BOB_WALLET.toUpperCase()}  `),
        BOB_WALLET
    );
    assert.equal(normalizeCallTarget(`ethereum:${BOB_WALLET}`), BOB_WALLET);
    assert.equal(
        normalizeCallTarget(`ETHEREUM:${BOB_WALLET.toUpperCase()}@1?value=0`),
        BOB_WALLET
    );
    assert.equal(normalizeCallTarget('0x1234'), null);
    assert.equal(normalizeCallTarget('not-a-wallet'), null);
    assert.equal(formatShortWallet(BOB_WALLET), '0x2222…2222');
    assert.equal(
        formatPeerTemplate('Calling {peer}…', BOB_WALLET),
        'Calling 0x2222…2222…'
    );

    const ctx = createTestWindow();
    const el = ctx.document.createElement('div');
    applyTestCallCopyDataset(el);
    assert.deepEqual(readCallCopy(el), TEST_CALL_COPY);
});

test('createChatConnection emits lifecycle events via ObserverInstance without callbacks', () => {
    const { FakeWs, instances } = makeMockWsHarness();
    const ctx = createTestWindow({
        url: 'https://erdmko.dev/chat',
        overrides: {
            WebSocket: FakeWs,
            setInterval: () => 1,
            clearInterval: () => {},
        },
    });
    const incoming: ObserverState<ServerFramePayload> = [];
    const outgoing = observer<ClientFramePayload>();
    const socket: ChatSocket = [outgoing, incoming];
    const conn = createChatConnection(ctx, socket);

    const seen: ChatConnEvent[] = [];
    conn[CHAT_CONN_EVENTS](bindArg((e: ChatConnEvent) => seen.push(e), on));

    // Sending while disconnected emits CHAT_CONN_SEND_ERROR.
    outgoing(bindArg([CLIENT_FRAME_PING, ['']] as const, trigger));
    assert.equal(seen[0][CHAT_CONN_EVENT_TYPE], CHAT_CONN_SEND_ERROR);

    connectChat(ctx, conn);
    assert.equal(isChatConnected(conn), false);
    instances[0].emitOpen();
    assert.equal(isChatConnected(conn), true);
    assert.equal(seen[1][CHAT_CONN_EVENT_TYPE], CHAT_CONN_OPEN);

    instances[0].emitError();
    assert.equal(seen[2][CHAT_CONN_EVENT_TYPE], CHAT_CONN_ERROR);

    disconnectChat(ctx, conn);
    assert.equal(isChatConnected(conn), false);
    assert.equal(seen[3][CHAT_CONN_EVENT_TYPE], CHAT_CONN_CLOSE);
});

test('initChatOnboarding opens room-less /ws/chat with heartbeat for paid user and supports call + cancel', async () => {
    const { FakeWs, instances } = makeMockWsHarness();
    const intervals: Array<() => void> = [];
    const ctx = createTestWindow({
        url: 'https://erdmko.dev/chat',
        overrides: {
            WebSocket: FakeWs,
            setInterval: (cb: () => void) => {
                intervals.push(cb);
                return intervals.length;
            },
            clearInterval: () => {},
            fetch: async (input: string) => {
                if (input === '/auth/session') {
                    const bytes = encodeAuthSession(
                        ctx,
                        ALICE_WALLET,
                        'alice',
                        1_900_000_000,
                        true,
                        [
                            1,
                            ALICE_WALLET,
                            '0x38d7ea4c68000',
                            157_680_000,
                            'Ethereum Mainnet',
                            '0.001 ETH',
                            '5 years',
                        ]
                    );
                    return {
                        ok: true,
                        status: 200,
                        arrayBuffer: async () => bytes.slice().buffer,
                    };
                }
                return {
                    ok: true,
                    status: 204,
                    arrayBuffer: async () => new ArrayBuffer(0),
                };
            },
        },
    });

    const root = ctx.document.createElement('div');
    applyTestCallCopyDataset(root);
    ctx.document.body.appendChild(root);
    initChatOnboarding(ctx, root);

    await new Promise((r) => setTimeout(r, 10));

    assert.equal(instances.length, 1);
    assert.equal(instances[0].url, 'wss://erdmko.dev/ws/chat');

    instances[0].emitOpen();

    // Room-less mode must NOT send ClientJoin on open.
    const sentAfterOpen = instances[0].sent.map((b) =>
        decodeClientFrame(ctx, b)
    );
    assert.equal(
        sentAfterOpen.some(
            (f) => f?.[CLIENT_FRAME_PAYLOAD_VARIANT] === CLIENT_FRAME_JOIN
        ),
        false
    );

    // Heartbeat interval emits CLIENT_FRAME_PING.
    assert.equal(intervals.length, 1);
    intervals[0]();
    const pingFrame = decodeClientFrame(
        ctx,
        instances[0].sent[instances[0].sent.length - 1]
    );
    assert.equal(pingFrame?.[CLIENT_FRAME_PAYLOAD_VARIANT], CLIENT_FRAME_PING);

    // Submit Bob's wallet (with ethereum: URI prefix) in the direct call form.
    const input = root.querySelector(
        '[data-call-target-input]'
    ) as HTMLInputElement;
    const callBtn = root.querySelector(
        '[data-call-initiate-btn]'
    ) as HTMLButtonElement;
    assert.ok(input);
    assert.ok(callBtn);
    assert.equal(callBtn.disabled, true);

    input.value = `ethereum:${BOB_WALLET.toUpperCase()}`;
    input.dispatchEvent(new ctx.Event('input'));
    assert.equal(callBtn.disabled, false);

    input.form!.dispatchEvent(
        new ctx.Event('submit', { bubbles: true, cancelable: true })
    );

    const initFrame = decodeClientFrame(
        ctx,
        instances[0].sent[instances[0].sent.length - 1]
    );
    assert.equal(
        initFrame?.[CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_INITIATE
    );
    const initVal = initFrame![CLIENT_FRAME_PAYLOAD_VALUE] as readonly [
        string,
        string,
    ];
    assert.equal(initVal[CLIENT_CALL_INITIATE_TARGET_WALLET], BOB_WALLET);
    const initReqId = initVal[CLIENT_CALL_INITIATE_REQUEST_ID];
    assert.match(initReqId, /^\d+$/);

    // Server responds with ServerCallRinging -> outgoing overlay becomes visible.
    await instances[0].emitServerFrame(ctx, [
        SERVER_FRAME_CALL_RINGING,
        [initReqId, 42, BOB_WALLET],
    ]);

    const overlay = root.querySelector('[data-call-overlay]') as HTMLDivElement;
    assert.equal(overlay.hidden, false);
    assert.match(overlay.textContent || '', /Calling 0x2222…2222…/);

    // Click Cancel -> sends ClientCallCancel(42).
    const cancelBtn = root.querySelector(
        '[data-call-cancel-btn]'
    ) as HTMLButtonElement;
    cancelBtn.click();

    const cancelFrame = decodeClientFrame(
        ctx,
        instances[0].sent[instances[0].sent.length - 1]
    );
    assert.equal(
        cancelFrame?.[CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_CANCEL
    );
    assert.equal(
        (cancelFrame![CLIENT_FRAME_PAYLOAD_VALUE] as readonly [string, number])[
            CLIENT_CALL_CANCEL_CALL_ID
        ],
        42
    );

    // Server confirms cancel with server-provided message -> rendered verbatim.
    await instances[0].emitServerFrame(ctx, [
        SERVER_FRAME_CALL_ENDED,
        ['', 42, CALL_END_REASON_CANCELED, 'Call canceled.'],
    ]);
    assert.equal(overlay.hidden, true);
    const notice = root.querySelector('[data-call-notice]') as HTMLElement;
    assert.equal(notice.textContent, 'Call canceled.');
});

test('initChatOnboarding does NOT open /ws/chat for unauthenticated or unpaid visitor', async () => {
    const { FakeWs, instances } = makeMockWsHarness();
    const ctx = createTestWindow({
        url: 'https://erdmko.dev/chat',
        overrides: {
            WebSocket: FakeWs,
            fetch: async (input: string) => {
                if (input === '/auth/session') {
                    const bytes = encodeAuthSession(
                        ctx,
                        ALICE_WALLET,
                        'alice',
                        0,
                        false,
                        [
                            1,
                            ALICE_WALLET,
                            '0x38d7ea4c68000',
                            157_680_000,
                            'Ethereum Mainnet',
                            '0.001 ETH',
                            '5 years',
                        ]
                    );
                    return {
                        ok: true,
                        status: 200,
                        arrayBuffer: async () => bytes.slice().buffer,
                    };
                }
                return {
                    ok: true,
                    status: 204,
                    arrayBuffer: async () => new ArrayBuffer(0),
                };
            },
        },
    });

    const root = ctx.document.createElement('div');
    applyTestCallCopyDataset(root);
    ctx.document.body.appendChild(root);
    initChatOnboarding(ctx, root);

    await new Promise((r) => setTimeout(r, 10));

    assert.equal(instances.length, 0);
    const callPanel = root.querySelector('section') as HTMLElement;
    assert.equal(callPanel.hidden, true);
});

test('initCalls enforces discriminated CallSession, emits CALL_EVENT_ACCEPTED stream, and renders server messages', () => {
    const ctx = createTestWindow({ url: 'https://erdmko.dev/chat/general' });
    const host = ctx.document.createElement('div');
    ctx.document.body.appendChild(host);

    const incoming: ObserverState<ServerFramePayload> = [];
    const outgoing = observer<ClientFramePayload>();
    const sent: ClientFramePayload[] = [];
    outgoing(bindArg((cmd: ClientFramePayload) => sent.push(cmd), on));
    const socket: ChatSocket = [outgoing, incoming];
    const isOnline = createStore(true);

    const callCtx = initCalls(ctx, socket, host, isOnline, TEST_CALL_COPY);
    const sessionSig = callCtx[CALL_CTX_SESSION];
    const callEvents: CallEvent[] = [];
    callCtx[CALL_CTX_EVENTS](bindArg((e: CallEvent) => callEvents.push(e), on));

    const overlay = host.querySelector('[data-call-overlay]') as HTMLDivElement;
    assert.equal(overlay.getAttribute('role'), 'alertdialog');
    assert.equal(overlay.hidden, true);

    // 1. Incoming call -> discriminated RINGING_IN tuple with callId & peerWallet.
    trigger([SERVER_FRAME_CALL_INCOMING, [77, ALICE_WALLET]], incoming);
    const sIn = sessionSig[SIGNAL_GET]();
    assert.equal(sIn[CALL_SESSION_PHASE], CALL_PHASE_RINGING_IN);
    assert.equal(sIn[CALL_SESSION_ID], 77);
    assert.equal(sIn[CALL_SESSION_PEER], ALICE_WALLET);
    assert.equal(overlay.hidden, false);
    assert.match(overlay.textContent || '', /0x1111…1111 is calling…/);

    // Click Decline -> transitions to ACTING (blocks double-click) and sends ClientCallDecline(77).
    (
        host.querySelector('[data-call-decline-btn]') as HTMLButtonElement
    ).click();
    assert.equal(
        sessionSig[SIGNAL_GET]()[CALL_SESSION_PHASE],
        CALL_PHASE_ACTING
    );
    const sentBeforeSecondClick = sent.length;
    declineCall(callCtx);
    assert.equal(sent.length, sentBeforeSecondClick);
    const declineCmd = sent[sent.length - 1];
    assert.equal(
        declineCmd[CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_DECLINE
    );
    assert.equal(
        (declineCmd[CLIENT_FRAME_PAYLOAD_VALUE] as readonly [string, number])[
            CLIENT_CALL_DECLINE_CALL_ID
        ],
        77
    );

    // HANDLED_ELSEWHERE clears silently back to CALL_SESSION_IDLE.
    trigger(
        [
            SERVER_FRAME_CALL_ENDED,
            ['', 77, CALL_END_REASON_HANDLED_ELSEWHERE, ''],
        ],
        incoming
    );
    assert.deepEqual(sessionSig[SIGNAL_GET](), CALL_SESSION_IDLE);
    assert.equal(overlay.hidden, true);

    // 2. Second incoming call -> Accept -> ServerCallAccepted emits on CALL_CTX_EVENTS.
    trigger([SERVER_FRAME_CALL_INCOMING, [88, ALICE_WALLET]], incoming);
    (host.querySelector('[data-call-accept-btn]') as HTMLButtonElement).click();
    const acceptCmd = sent[sent.length - 1];
    assert.equal(
        acceptCmd[CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_ACCEPT
    );
    assert.equal(
        (acceptCmd[CLIENT_FRAME_PAYLOAD_VALUE] as readonly [string, number])[
            CLIENT_CALL_ACCEPT_CALL_ID
        ],
        88
    );

    trigger(
        [
            SERVER_FRAME_CALL_ACCEPTED,
            ['', 88, '0123456789abcdef0123456789abcdef', ALICE_WALLET],
        ],
        incoming
    );
    const sAcc = sessionSig[SIGNAL_GET]();
    assert.equal(sAcc[CALL_SESSION_PHASE], CALL_PHASE_ACCEPTED);
    assert.equal(
        sAcc[CALL_SESSION_ROOM_SLUG],
        '0123456789abcdef0123456789abcdef'
    );
    assert.equal(callEvents.length, 1);
    assert.equal(callEvents[0][CALL_EVENT_TYPE], CALL_EVENT_ACCEPTED);
    assert.equal(
        callEvents[0][CALL_ACCEPTED_ROOM_SLUG],
        '0123456789abcdef0123456789abcdef'
    );
    assert.equal(callEvents[0][CALL_ACCEPTED_PEER_WALLET], ALICE_WALLET);
    assert.equal(callEvents[0][CALL_ACCEPTED_CALL_ID], 88);

    // 3. Server-localized ServerCallEnded.message passes straight into IDLE notice.
    sessionSig[SIGNAL_SET](CALL_SESSION_IDLE);
    initiateCall(BOB_WALLET, callCtx);
    assert.equal(
        sessionSig[SIGNAL_GET]()[CALL_SESSION_PHASE],
        CALL_PHASE_INITIATING
    );
    const busyReqId = (
        sent[sent.length - 1][CLIENT_FRAME_PAYLOAD_VALUE] as readonly [
            string,
            string,
        ]
    )[CLIENT_CALL_INITIATE_REQUEST_ID];
    trigger(
        [
            SERVER_FRAME_CALL_ENDED,
            [busyReqId, 0, CALL_END_REASON_BUSY, 'Абонент занят.'],
        ],
        incoming
    );
    const sBusy = sessionSig[SIGNAL_GET]();
    assert.equal(sBusy[CALL_SESSION_PHASE], CALL_PHASE_IDLE);
    assert.equal(sBusy[CALL_IDLE_NOTICE], 'Абонент занят.');

    // 4. Correlated SERVER_FRAME_ERROR transitions to IDLE error.
    initiateCall(BOB_WALLET, callCtx);
    const errReqId = (
        sent[sent.length - 1][CLIENT_FRAME_PAYLOAD_VALUE] as readonly [
            string,
            string,
        ]
    )[CLIENT_CALL_INITIATE_REQUEST_ID];
    trigger(
        [
            SERVER_FRAME_ERROR,
            [errReqId, 'RATE_LIMITED', 'Too many call attempts.'],
        ],
        incoming
    );
    const sErr = sessionSig[SIGNAL_GET]();
    assert.equal(sErr[CALL_SESSION_PHASE], CALL_PHASE_IDLE);
    assert.equal(sErr[CALL_IDLE_ERROR], 'Too many call attempts.');

    // 5. Clicking Call while offline surfaces server-rendered offline error & emits CALL_EVENT_ERROR.
    isOnline[SIGNAL_SET](false);
    const sentBeforeOffline = sent.length;
    initiateCall(BOB_WALLET, callCtx);
    assert.equal(sent.length, sentBeforeOffline);
    const sOffline = sessionSig[SIGNAL_GET]();
    assert.equal(sOffline[CALL_SESSION_PHASE], CALL_PHASE_IDLE);
    assert.equal(sOffline[CALL_IDLE_ERROR], TEST_CALL_COPY[8]);
    const lastEvt = callEvents[callEvents.length - 1];
    assert.equal(lastEvt[CALL_EVENT_TYPE], CALL_EVENT_ERROR);
    assert.equal(lastEvt[CALL_ERROR_MESSAGE], TEST_CALL_COPY[8]);
    isOnline[SIGNAL_SET](true);

    // 6. Disconnect reset returns atomically to CALL_SESSION_IDLE.
    trigger([SERVER_FRAME_CALL_RINGING, ['', 99, BOB_WALLET]], incoming);
    assert.equal(
        sessionSig[SIGNAL_GET]()[CALL_SESSION_PHASE],
        CALL_PHASE_RINGING_OUT
    );
    resetCallSession(callCtx);
    assert.deepEqual(sessionSig[SIGNAL_GET](), CALL_SESSION_IDLE);

    // No-op guards in idle.
    cancelCall(callCtx);
    acceptCall(callCtx);
    declineCall(callCtx);
});

test('chatMessageTemplate renders quick Call button only on messages from other wallets using server label', () => {
    const ctx = createTestWindow({ url: 'https://erdmko.dev/chat/general' });
    const list = ctx.document.createElement('ul');

    domCreator(
        ctx,
        list,
        chatMessageTemplate(
            1,
            'bob',
            'hello',
            [],
            '12:00',
            false,
            BOB_WALLET,
            'Позвонить'
        )
    );
    domCreator(
        ctx,
        list,
        chatMessageTemplate(
            2,
            'alice',
            'own msg',
            [],
            '12:01',
            true,
            ALICE_WALLET,
            'Позвонить'
        )
    );
    domCreator(
        ctx,
        list,
        chatMessageTemplate(
            3,
            'anon',
            'legacy',
            [],
            '12:02',
            false,
            'anon-123',
            'Позвонить'
        )
    );

    const callButtons = list.querySelectorAll('[data-call-wallet]');
    assert.equal(callButtons.length, 1);
    assert.equal(callButtons[0].getAttribute('data-call-wallet'), BOB_WALLET);
    assert.equal(callButtons[0].textContent, 'Позвонить');
});

test('initChatRoom leaves active voice and navigates to private room on ServerCallAccepted', async () => {
    const { FakeWs, instances } = makeMockWsHarness();
    let pcCreated = false;
    let pcClosed = false;

    class FakePeerConnection {
        iceConnectionState = 'new';
        constructor() {
            pcCreated = true;
        }
        addTrack() {}
        addEventListener() {}
        createOffer() {
            return Promise.resolve({ type: 'offer', sdp: 'v=0\r\n' });
        }
        setLocalDescription() {
            return Promise.resolve();
        }
        close() {
            pcClosed = true;
        }
    }

    const fakeTrack = { enabled: true, stop: () => {} };
    const fakeStream = {
        getAudioTracks: () => [fakeTrack],
        getTracks: () => [fakeTrack],
    } as unknown as MediaStream;

    const navigated: string[] = [];
    const ctx = createTestWindow({
        url: 'https://erdmko.dev/chat/general',
        overrides: {
            WebSocket: FakeWs,
            RTCPeerConnection: FakePeerConnection,
            setInterval: () => 1,
            clearInterval: () => {},
        },
    });
    (ctx.navigator as unknown as Record<string, unknown>)['mediaDevices'] = {
        getUserMedia: () => Promise.resolve(fakeStream),
    };
    const authBytes = encodeAuthSession(
        ctx,
        ALICE_WALLET,
        'alice',
        1_795_592_000,
        true,
        [
            1,
            ALICE_WALLET,
            '0x38d7ea4c68000',
            157_680_000,
            'Ethereum Mainnet',
            '0.001 ETH',
            '5 years',
        ]
    );
    (ctx as unknown as Record<string, unknown>)['fetch'] = async () => ({
        ok: true,
        status: 200,
        arrayBuffer: async () => authBytes.slice().buffer,
    });
    ctx.location.assign = (url: string) => {
        navigated.push(url);
    };

    const root = ctx.document.createElement('div');
    root.dataset['roomId'] = 'general';
    root.dataset['voiceEnableAudio'] = 'Enable Audio';
    initChatRoom(ctx, root);
    await new Promise((r) => setTimeout(r, 15));

    assert.equal(instances.length, 1);
    instances[0].emitOpen();
    await instances[0].emitServerFrame(ctx, [
        SERVER_FRAME_JOINED,
        ['join-1', ALICE_WALLET, 'alice', 'general', 7],
    ]);

    // Join voice in #general
    const joinVoiceBtn = Array.from(root.querySelectorAll('button')).find(
        (b) => b.textContent === 'Join voice'
    ) as HTMLButtonElement;
    joinVoiceBtn.click();
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(pcCreated, true);
    assert.equal(pcClosed, false);

    // ServerCallAccepted arrives -> closes voice peer, sends VoiceLeave, navigates
    await instances[0].emitServerFrame(ctx, [
        SERVER_FRAME_CALL_ACCEPTED,
        ['', 55, 'cafebabe', BOB_WALLET],
    ]);

    assert.equal(pcClosed, true);
    const decoded = instances[0].sent
        .map((bytes) => decodeClientFrame(ctx, bytes))
        .filter((f): f is ClientFramePayload => f !== null);
    assert.equal(
        decoded.some(
            (f) => f[CLIENT_FRAME_PAYLOAD_VARIANT] === CLIENT_FRAME_VOICE_LEAVE
        ),
        true
    );
    assert.deepEqual(navigated, ['/chat/private/cafebabe?autovoice=1']);
});
