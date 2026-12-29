import {
    bindArg,
    bindArgs,
    combineSignals,
    createStore,
    genAttr,
    genClass,
    genOn,
    genProp,
    genTagName,
    mapSignal,
    SIGNAL_GET,
    SIGNAL_SET,
} from '@month/utils';
import type { ReadonlySignal, Signal } from '@month/utils';
import {
    $chat__button,
    $chat__call_actions,
    $chat__call_banner_text,
    $chat__call_btn_accept,
    $chat__call_btn_decline,
    $chat__call_notice,
    $chat__call_overlay,
    $chat__call_panel,
    $chat__call_row,
    $chat__error,
    $chat__form,
    $chat__input,
    $chat__label,
} from '@month/gen/styles';
import {
    CALL_COPY_ACCEPT,
    CALL_COPY_BTN,
    CALL_COPY_CALLING,
    CALL_COPY_CANCEL,
    CALL_COPY_DECLINE,
    CALL_COPY_INCOMING,
    CALL_COPY_LABEL,
    CALL_COPY_PLACEHOLDER,
    CALL_IDLE_ERROR,
    CALL_IDLE_NOTICE,
    CALL_PHASE_IDLE,
    CALL_PHASE_RINGING_IN,
    CALL_PHASE_RINGING_OUT,
    CALL_SESSION_IDLE,
    CALL_SESSION_PEER,
    CALL_SESSION_PHASE,
    formatPeerTemplate,
    normalizeCallTarget,
} from './state';
import type { CallCopy, CallSession } from './state';
import {
    acceptCall,
    CALL_CTX_IS_ONLINE,
    CALL_CTX_SESSION,
    cancelCall,
    declineCall,
    initiateCall,
} from './index';
import type { CallContext } from './index';

const not = (value: boolean): boolean => !value;

const handleTargetInput = (
    targetSig: Signal<string>,
    callCtx: CallContext,
    event: Event
): void => {
    targetSig[SIGNAL_SET]((event.currentTarget as HTMLInputElement).value);
    const current = callCtx[CALL_CTX_SESSION][SIGNAL_GET]();
    if (
        current[CALL_SESSION_PHASE] === CALL_PHASE_IDLE &&
        current[CALL_IDLE_ERROR] !== ''
    ) {
        callCtx[CALL_CTX_SESSION][SIGNAL_SET](CALL_SESSION_IDLE);
    }
};

const handleCallFormSubmit = (
    targetSig: Signal<string>,
    callCtx: CallContext,
    event: Event
): void => {
    event.preventDefault();
    initiateCall(targetSig[SIGNAL_GET](), callCtx);
};

export const callFormTemplate = (
    callCtx: CallContext,
    hasActiveAccess: ReadonlySignal<boolean>,
    copy: CallCopy
) => {
    const targetSig = createStore('');
    const sessionSig = callCtx[CALL_CTX_SESSION];
    const panelHidden = mapSignal(not, hasActiveAccess);
    const noticeSig = mapSignal(
        (session: CallSession) =>
            session[CALL_SESSION_PHASE] === CALL_PHASE_IDLE
                ? session[CALL_IDLE_NOTICE]
                : '',
        sessionSig
    );
    const errorSig = mapSignal(
        (session: CallSession) =>
            session[CALL_SESSION_PHASE] === CALL_PHASE_IDLE
                ? session[CALL_IDLE_ERROR]
                : '',
        sessionSig
    );
    const callDisabled = mapSignal(
        ([session, rawTarget]) =>
            session[CALL_SESSION_PHASE] !== CALL_PHASE_IDLE ||
            normalizeCallTarget(rawTarget) === null,
        combineSignals(sessionSig, targetSig)
    );

    const onlineAttr = mapSignal(
        (online: boolean) => (online ? '1' : '0'),
        callCtx[CALL_CTX_IS_ONLINE]
    );

    return genTagName(
        'section',
        [
            genClass($chat__call_panel),
            genProp('hidden', panelHidden),
            genAttr('data-call-online', onlineAttr),
        ],
        [
            genTagName(
                'form',
                [
                    genClass($chat__form),
                    genOn(
                        'submit',
                        bindArgs([targetSig, callCtx], handleCallFormSubmit)
                    ),
                ],
                [
                    genTagName(
                        'label',
                        [genClass($chat__label)],
                        [
                            genTagName('span', [], [copy[CALL_COPY_LABEL]]),
                            genTagName(
                                'div',
                                [genClass($chat__call_row)],
                                [
                                    genTagName('input', [
                                        genClass($chat__input),
                                        genAttr('type', 'text'),
                                        genAttr('autocomplete', 'off'),
                                        genAttr('spellcheck', 'false'),
                                        genAttr('data-call-target-input', '1'),
                                        genAttr(
                                            'placeholder',
                                            copy[CALL_COPY_PLACEHOLDER]
                                        ),
                                        genProp('value', targetSig),
                                        genOn(
                                            'input',
                                            bindArgs(
                                                [targetSig, callCtx],
                                                handleTargetInput
                                            )
                                        ),
                                    ]),
                                    genTagName(
                                        'button',
                                        [
                                            genClass($chat__button),
                                            genAttr('type', 'submit'),
                                            genAttr(
                                                'data-call-initiate-btn',
                                                '1'
                                            ),
                                            genProp('disabled', callDisabled),
                                        ],
                                        [copy[CALL_COPY_BTN]]
                                    ),
                                ]
                            ),
                        ]
                    ),
                ]
            ),
            genTagName(
                'p',
                [
                    genClass($chat__call_notice),
                    genAttr('aria-live', 'polite'),
                    genAttr('data-call-notice', '1'),
                ],
                [noticeSig]
            ),
            genTagName(
                'p',
                [
                    genClass($chat__error),
                    genAttr('aria-live', 'polite'),
                    genAttr('data-call-error', '1'),
                ],
                [errorSig]
            ),
        ]
    );
};

export const callOverlayTemplate = (callCtx: CallContext, copy: CallCopy) => {
    const sessionSig = callCtx[CALL_CTX_SESSION];
    const overlayHidden = mapSignal(
        (session: CallSession) =>
            session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_OUT &&
            session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_IN,
        sessionSig
    );
    const outgoingHidden = mapSignal(
        (session: CallSession) =>
            session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_OUT,
        sessionSig
    );
    const incomingHidden = mapSignal(
        (session: CallSession) =>
            session[CALL_SESSION_PHASE] !== CALL_PHASE_RINGING_IN,
        sessionSig
    );
    const bannerText = mapSignal((session: CallSession) => {
        if (session[CALL_SESSION_PHASE] === CALL_PHASE_RINGING_OUT) {
            return formatPeerTemplate(
                copy[CALL_COPY_CALLING],
                session[CALL_SESSION_PEER]
            );
        }
        if (session[CALL_SESSION_PHASE] === CALL_PHASE_RINGING_IN) {
            return formatPeerTemplate(
                copy[CALL_COPY_INCOMING],
                session[CALL_SESSION_PEER]
            );
        }
        return '';
    }, sessionSig);

    return genTagName(
        'div',
        [
            genClass($chat__call_overlay),
            genAttr('role', 'alertdialog'),
            genAttr('aria-live', 'assertive'),
            genAttr('data-call-overlay', '1'),
            genProp('hidden', overlayHidden),
        ],
        [
            genTagName('p', [genClass($chat__call_banner_text)], [bannerText]),
            genTagName(
                'div',
                [
                    genClass($chat__call_actions),
                    genProp('hidden', outgoingHidden),
                ],
                [
                    genTagName(
                        'button',
                        [
                            genClass([$chat__button, $chat__call_btn_decline]),
                            genAttr('type', 'button'),
                            genAttr('data-call-cancel-btn', '1'),
                            genOn('click', bindArg(callCtx, cancelCall)),
                        ],
                        [copy[CALL_COPY_CANCEL]]
                    ),
                ]
            ),
            genTagName(
                'div',
                [
                    genClass($chat__call_actions),
                    genProp('hidden', incomingHidden),
                ],
                [
                    genTagName(
                        'button',
                        [
                            genClass([$chat__button, $chat__call_btn_accept]),
                            genAttr('type', 'button'),
                            genAttr('data-call-accept-btn', '1'),
                            genOn('click', bindArg(callCtx, acceptCall)),
                        ],
                        [copy[CALL_COPY_ACCEPT]]
                    ),
                    genTagName(
                        'button',
                        [
                            genClass([$chat__button, $chat__call_btn_decline]),
                            genAttr('type', 'button'),
                            genAttr('data-call-decline-btn', '1'),
                            genOn('click', bindArg(callCtx, declineCall)),
                        ],
                        [copy[CALL_COPY_DECLINE]]
                    ),
                ]
            ),
        ]
    );
};
