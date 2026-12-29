import {
    bindArg,
    bindArgs,
    noop,
    on,
    pipe,
    SIGNAL_GET,
    taskChain,
    taskFork,
    trigger,
    Task,
} from '../../utils';
import {
    CLIENT_FRAME_VOICE_JOIN,
    CLIENT_FRAME_VOICE_LEAVE,
    CLIENT_FRAME_VOICE_OFFER,
    CLIENT_FRAME_VOICE_ICE,
    SERVER_FRAME_PAYLOAD_VARIANT,
    SERVER_FRAME_PAYLOAD_VALUE,
    SERVER_FRAME_VOICE_STATE,
    SERVER_FRAME_VOICE_ANSWER,
    SERVER_FRAME_VOICE_ICE,
    SERVER_FRAME_VOICE_ERROR,
    SERVER_VOICE_STATE_PARTICIPANTS,
    SERVER_VOICE_STATE_ROOM_ID,
    SERVER_VOICE_ANSWER_REQUEST_ID,
    SERVER_VOICE_ANSWER_SDP,
    SERVER_VOICE_ICE_CANDIDATE,
    SERVER_VOICE_ICE_SDP_MID,
    SERVER_VOICE_ICE_SDP_MLINE_IDX,
    SERVER_VOICE_ERROR_REQUEST_ID,
    SERVER_VOICE_ERROR_CODE,
    SERVER_VOICE_ERROR_ROOM_ID,
} from '@month/gen/chat';
import type { ServerFramePayload } from '@month/gen/chat';
import {
    TELEMETRY_KIND_WEBRTC,
    TELEMETRY_OP_VOICE_ANSWER,
    TELEMETRY_OP_VOICE_GUM,
    TELEMETRY_OP_VOICE_ICE,
    TELEMETRY_OP_VOICE_OFFER,
    TELEMETRY_SEVERITY_ERROR,
    TELEMETRY_SEVERITY_WARN,
} from '@month/gen/telemetry';
import type { ChatSocket } from '../protocol/incoming';
import {
    CHAT_SOCKET_OUTGOING,
    CHAT_SOCKET_INCOMING,
} from '../protocol/incoming';
import { CHAT_REF_VOICE_REMOTE_AUDIO } from '../chat-ui/template';
import type { ChatUiRefs } from '../chat-ui/template';
import { CHAT_UI_STATE_ROOM_ID } from '../chat-ui/state';
import type { ChatUiState } from '../chat-ui/state';
import {
    CHAT_UI_EVENT_TYPE,
    CHAT_UI_INIT,
    CHAT_UI_INIT_REFS,
    CHAT_UI_INIT_STATE,
    CHAT_UI_JOINED,
    CHAT_UI_JOINED_SENDER_ID,
    CHAT_UI_ERROR,
    CHAT_UI_TELEMETRY,
    CHAT_UI_VOICE_JOIN,
    CHAT_UI_VOICE_MUTE,
    CHAT_UI_VOICE_LEAVE,
    CHAT_UI_VOICE_ENABLE_AUDIO,
} from '../chat-ui/events';
import type { ChatUiObs, ChatUiEvent } from '../chat-ui/events';
import {
    createVoicePeerConnection,
    createVoiceOfferTask,
    applyVoiceAnswerTask,
    addVoiceIceCandidateTask,
    getVoiceUserMediaTask,
    isAutoplayNotAllowedError,
    playVoiceRemoteAudioTask,
    resumeVoiceRemoteAudioTask,
    closeVoicePeerConnection,
    setVoiceMuted,
    voicePeerConnection,
    voicePeerEvents,
    VOICE_PEER_ICE_CANDIDATE,
    VOICE_PEER_REMOTE_TRACK,
    VOICE_PEER_ICE_STATE,
    VOICE_PEER_EVENT_TYPE,
    VOICE_PEER_ICE_CANDIDATE_VALUE,
    VOICE_PEER_REMOTE_TRACK_STREAM,
    VOICE_PEER_ICE_STATE_VALUE,
} from './peer';
import type { VoicePeer, VoicePeerEvent } from './peer';
import {
    setAudioBlocked,
    setInCall,
    setStatus,
    setMuteLabel,
    renderParticipants,
    resetVoiceCallUi,
    resetVoiceUi,
} from './ui';

// Note: `navigator` is already part of the standard `Window` interface in
// this project's (trimmed) lib.dom typings, but `RTCPeerConnection` isn't —
// same pattern other modules use for e.g. `FileReader`/`Blob`/`WebSocket`.
declare global {
    interface Window {
        RTCPeerConnection: typeof RTCPeerConnection;
        Date: typeof Date;
    }
}

// ── initVoice ─────────────────────────────────────────────────────────────────
//
// Wires the voice bar (join/mute/leave buttons, status, participant list) to
// the existing chat WebSocket. Uses the same `ChatSocket` as chat/attachments
// — no separate connection.

export const formatVoiceErrorMessage = (code: string): string => {
    if (code === 'VOICE_ALREADY_JOINED') {
        return 'Already in a voice call in another tab or room.';
    }
    if (code === 'VOICE_ROOM_FULL') {
        return 'Voice room is full.';
    }
    if (code === 'VOICE_SERVER_FULL') {
        return 'Voice server is at capacity. Try again later.';
    }
    if (code === 'NOT_IN_ROOM') {
        return 'Join the room before joining voice.';
    }
    return `Voice error: ${code}`;
};

export const initVoice =
    (ctx: Window, socket: ChatSocket, chatUiObs: ChatUiObs): Task<void> =>
    (resolve) => {
        const outgoing = socket[CHAT_SOCKET_OUTGOING];
        const incoming = socket[CHAT_SOCKET_INCOMING];

        let refs: ChatUiRefs | null = null;
        let uiState: ChatUiState | null = null;
        let localStream: MediaStream | null = null;
        let peer: VoicePeer | null = null;
        let activeVoiceRoomId = 0;
        let isMuted = false;

        const showError = (message: string) => {
            chatUiObs(bindArg([CHAT_UI_ERROR, message] as const, trigger));
        };

        const reportVoiceFailure = (
            sev: number,
            op: number,
            err: unknown,
            message: string,
            code = ''
        ) => {
            chatUiObs(
                bindArg(
                    [
                        CHAT_UI_TELEMETRY,
                        [sev, TELEMETRY_KIND_WEBRTC, op, err, code],
                    ] as const,
                    trigger
                )
            );
            showError(message);
        };

        // ── Leave / cleanup ───────────────────────────────────────────────────

        const leaveVoice = (
            sendLeave: boolean,
            clearParticipants: boolean = true
        ) => {
            if (sendLeave && (peer || localStream)) {
                const roomId =
                    activeVoiceRoomId ||
                    (uiState
                        ? uiState[CHAT_UI_STATE_ROOM_ID][SIGNAL_GET]()
                        : 0);
                outgoing(
                    bindArg(
                        [
                            CLIENT_FRAME_VOICE_LEAVE,
                            [`voice-leave-${ctx.Date.now()}`, roomId],
                        ] as const,
                        trigger
                    )
                );
            }
            closeVoicePeerConnection(
                peer ? voicePeerConnection(peer) : null,
                localStream
            );
            if (refs && refs[CHAT_REF_VOICE_REMOTE_AUDIO]) {
                refs[CHAT_REF_VOICE_REMOTE_AUDIO].srcObject = null;
            }
            peer = null;
            localStream = null;
            activeVoiceRoomId = 0;
            isMuted = false;
            if (uiState) {
                if (clearParticipants) resetVoiceUi(uiState);
                else resetVoiceCallUi(uiState);
            }
        };

        const handleAudioPlaySuccess = (
            activePeer: VoicePeer,
            targetState: ChatUiState
        ): void => {
            if (peer !== activePeer) return;
            setAudioBlocked(targetState, false);
        };

        const handleAudioPlayError = (
            activePeer: VoicePeer,
            targetState: ChatUiState,
            err: unknown
        ): void => {
            if (peer !== activePeer) return;
            if (isAutoplayNotAllowedError(err)) {
                setAudioBlocked(targetState, true);
            }
        };

        const enableRemoteAudio = (): void => {
            if (!refs || !uiState || !peer) return;
            const activePeer = peer;
            const targetState = uiState;
            pipe(
                resumeVoiceRemoteAudioTask(refs[CHAT_REF_VOICE_REMOTE_AUDIO]),
                taskFork(
                    bindArgs([activePeer, targetState], handleAudioPlaySuccess),
                    bindArgs([activePeer, targetState], handleAudioPlayError)
                )
            );
        };

        // ── Peer event handling (ICE candidates, remote track, ICE state) ─────

        const handlePeerEvent = (event: VoicePeerEvent) => {
            if (event[VOICE_PEER_EVENT_TYPE] === VOICE_PEER_ICE_CANDIDATE) {
                const candidate = event[VOICE_PEER_ICE_CANDIDATE_VALUE];
                outgoing(
                    bindArg(
                        [
                            CLIENT_FRAME_VOICE_ICE,
                            [
                                `voice-ice-${ctx.Date.now()}`,
                                candidate.candidate,
                                candidate.sdpMid ?? '',
                                candidate.sdpMLineIndex ?? 0,
                            ],
                        ] as const,
                        trigger
                    )
                );
                return;
            }
            if (event[VOICE_PEER_EVENT_TYPE] === VOICE_PEER_REMOTE_TRACK) {
                if (!refs || !uiState || !peer) return;
                const activePeer = peer;
                const targetState = uiState;
                pipe(
                    playVoiceRemoteAudioTask(
                        refs[CHAT_REF_VOICE_REMOTE_AUDIO],
                        event[VOICE_PEER_REMOTE_TRACK_STREAM]
                    ),
                    taskFork(
                        bindArgs(
                            [activePeer, targetState],
                            handleAudioPlaySuccess
                        ),
                        bindArgs(
                            [activePeer, targetState],
                            handleAudioPlayError
                        )
                    )
                );
                return;
            }
            if (event[VOICE_PEER_EVENT_TYPE] === VOICE_PEER_ICE_STATE) {
                if (!uiState) return;
                const state = event[VOICE_PEER_ICE_STATE_VALUE];
                if (state === 'connected' || state === 'completed') {
                    setStatus(uiState, 'Connected');
                } else if (state === 'failed') {
                    setStatus(uiState, 'Connection failed');
                    reportVoiceFailure(
                        TELEMETRY_SEVERITY_WARN,
                        TELEMETRY_OP_VOICE_ICE,
                        'Voice connection failed.',
                        'Voice connection failed. Please try rejoining.',
                        'ICE_FAILED'
                    );
                    leaveVoice(true);
                } else if (state === 'disconnected') {
                    setStatus(uiState, 'Reconnecting...');
                }
            }
        };

        // ── Join ──────────────────────────────────────────────────────────────

        const joinVoice = (): void => {
            if (!uiState || peer || localStream) return; // already in a call
            setStatus(uiState, 'Requesting microphone...');
            pipe(
                getVoiceUserMediaTask(ctx),
                taskChain(
                    (stream: MediaStream): Task<string> =>
                        (resolveOffer, rejectOffer) => {
                            if (!uiState) {
                                rejectOffer(new Error('voice UI not ready'));
                                return;
                            }
                            localStream = stream;
                            const roomId =
                                uiState[CHAT_UI_STATE_ROOM_ID][SIGNAL_GET]();
                            activeVoiceRoomId = roomId;
                            setInCall(uiState, true);
                            setStatus(uiState, 'Connecting...');
                            outgoing(
                                bindArg(
                                    [
                                        CLIENT_FRAME_VOICE_JOIN,
                                        [
                                            `voice-join-${ctx.Date.now()}`,
                                            roomId,
                                        ],
                                    ] as const,
                                    trigger
                                )
                            );
                            peer = createVoicePeerConnection(ctx, stream);
                            voicePeerEvents(peer)(bindArg(handlePeerEvent, on));
                            createVoiceOfferTask(voicePeerConnection(peer))(
                                resolveOffer,
                                rejectOffer
                            );
                        }
                ),
                taskChain((sdp: string): Task<void> => (resolveSend) => {
                    if (!peer) {
                        resolveSend();
                        return;
                    }
                    outgoing(
                        bindArg(
                            [
                                CLIENT_FRAME_VOICE_OFFER,
                                [`voice-offer-${ctx.Date.now()}`, sdp],
                            ] as const,
                            trigger
                        )
                    );
                    resolveSend();
                }),
                taskFork(noop, (e) => {
                    if (
                        e instanceof Error &&
                        e.message === 'voice UI not ready'
                    ) {
                        return;
                    }
                    // Distinguish "mic denied" (getUserMedia rejected before
                    // any peer connection exists) from later offer/negotiation
                    // failures, matching the ticket's two distinct error paths.
                    if (!peer) {
                        if (uiState) setStatus(uiState, '');
                        reportVoiceFailure(
                            TELEMETRY_SEVERITY_WARN,
                            TELEMETRY_OP_VOICE_GUM,
                            e,
                            `Microphone access denied: ${String(e)}`
                        );
                        return;
                    }
                    reportVoiceFailure(
                        TELEMETRY_SEVERITY_ERROR,
                        TELEMETRY_OP_VOICE_OFFER,
                        e,
                        `Failed to create voice offer: ${String(e)}`
                    );
                    leaveVoice(true);
                })
            );
        };

        // ── Mute ──────────────────────────────────────────────────────────────

        const toggleMute = () => {
            if (!uiState || !localStream) return;
            isMuted = !isMuted;
            setVoiceMuted(localStream, isMuted);
            setMuteLabel(uiState, isMuted);
        };

        // ── Incoming WS events ────────────────────────────────────────────────

        on((event: ServerFramePayload) => {
            const variant = event[SERVER_FRAME_PAYLOAD_VARIANT];

            if (variant === SERVER_FRAME_VOICE_STATE) {
                if (!uiState) return;
                const value = event[SERVER_FRAME_PAYLOAD_VALUE];
                const currentRoomId =
                    uiState[CHAT_UI_STATE_ROOM_ID][SIGNAL_GET]();
                if (
                    value[SERVER_VOICE_STATE_ROOM_ID] &&
                    value[SERVER_VOICE_STATE_ROOM_ID] !== currentRoomId
                ) {
                    return;
                }
                renderParticipants(
                    uiState,
                    value[SERVER_VOICE_STATE_PARTICIPANTS]
                );
                return;
            }

            if (variant === SERVER_FRAME_VOICE_ANSWER) {
                if (!peer) return;
                const sdp =
                    event[SERVER_FRAME_PAYLOAD_VALUE][SERVER_VOICE_ANSWER_SDP];
                pipe(
                    applyVoiceAnswerTask(voicePeerConnection(peer), sdp),
                    taskFork(noop, (e) => {
                        reportVoiceFailure(
                            TELEMETRY_SEVERITY_ERROR,
                            TELEMETRY_OP_VOICE_ANSWER,
                            e,
                            `Failed to apply voice answer: ${String(e)}`
                        );
                        leaveVoice(true);
                    })
                );
                void event[SERVER_FRAME_PAYLOAD_VALUE][
                    SERVER_VOICE_ANSWER_REQUEST_ID
                ];
                return;
            }

            if (variant === SERVER_FRAME_VOICE_ICE) {
                if (!peer) return;
                const value = event[SERVER_FRAME_PAYLOAD_VALUE];
                pipe(
                    addVoiceIceCandidateTask(
                        voicePeerConnection(peer),
                        value[SERVER_VOICE_ICE_CANDIDATE],
                        value[SERVER_VOICE_ICE_SDP_MID],
                        value[SERVER_VOICE_ICE_SDP_MLINE_IDX]
                    ),
                    taskFork(noop, (e) => {
                        reportVoiceFailure(
                            TELEMETRY_SEVERITY_WARN,
                            TELEMETRY_OP_VOICE_ICE,
                            e,
                            `Failed to add voice ICE candidate: ${String(e)}`
                        );
                    })
                );
                return;
            }

            if (variant === SERVER_FRAME_VOICE_ERROR) {
                const value = event[SERVER_FRAME_PAYLOAD_VALUE];
                const code = value[SERVER_VOICE_ERROR_CODE];
                const errRoomId = value[SERVER_VOICE_ERROR_ROOM_ID];
                if (
                    uiState &&
                    errRoomId &&
                    errRoomId !== uiState[CHAT_UI_STATE_ROOM_ID][SIGNAL_GET]()
                ) {
                    return;
                }
                void value[SERVER_VOICE_ERROR_REQUEST_ID];
                // Ignore trailing VOICE_NOT_JOINED responses from an offer/ICE
                // already aborted by an earlier voice error (e.g. VOICE_ALREADY_JOINED).
                if (code === 'VOICE_NOT_JOINED' && !peer && !localStream) {
                    return;
                }
                showError(formatVoiceErrorMessage(code));
                // Tear down local call state without clearing the room's
                // participant list (other tabs/users remain in voice).
                leaveVoice(false, false);
                return;
            }
        }, incoming);

        // ── chatUiObs: INIT (wire buttons) + JOINED (disconnect cleanup) ──────

        chatUiObs(
            bindArg((event: ChatUiEvent) => {
                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_INIT) {
                    refs = event[CHAT_UI_INIT_REFS];
                    uiState = event[CHAT_UI_INIT_STATE];
                    resetVoiceUi(uiState);

                    resolve();
                    return;
                }

                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_VOICE_JOIN) {
                    joinVoice();
                    return;
                }
                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_VOICE_MUTE) {
                    toggleMute();
                    return;
                }
                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_VOICE_LEAVE) {
                    leaveVoice(true);
                    return;
                }
                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_VOICE_ENABLE_AUDIO) {
                    enableRemoteAudio();
                    return;
                }

                if (event[CHAT_UI_EVENT_TYPE] === CHAT_UI_JOINED) {
                    const senderId = event[CHAT_UI_JOINED_SENDER_ID];
                    if (senderId !== null) {
                        if (!peer && !localStream && uiState) {
                            resetVoiceUi(uiState);
                        }
                        return;
                    }
                    // senderId === null: either the initial pre-join state, or
                    // the chat socket just closed.
                    leaveVoice(false);
                }
            }, on)
        );
    };
