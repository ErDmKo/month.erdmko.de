import {
    bindArg,
    bindArgs,
    pipe,
    taskCatch,
    taskChain,
    taskMap,
} from '@month/utils';
import type { ReadonlyTupleOf, Task } from '@month/utils';
import {
    AUTH_PAYMENT_CONFIG_ACCESS_DURATION_DISPLAY,
    AUTH_PAYMENT_CONFIG_ACCESS_DURATION_SECS,
    AUTH_PAYMENT_CONFIG_CHAIN_ID,
    AUTH_PAYMENT_CONFIG_CHAIN_NAME,
    AUTH_PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY,
    AUTH_PAYMENT_CONFIG_MIN_PAYMENT_WEI,
    AUTH_PAYMENT_CONFIG_RECIPIENT_ADDRESS,
    AUTH_SESSION_ACCESS_UNTIL,
    AUTH_SESSION_HAS_ACTIVE_ACCESS,
    AUTH_SESSION_NICKNAME,
    AUTH_SESSION_PAYMENT_CONFIG,
    AUTH_SESSION_WALLET_ADDRESS,
    CLAIM_PAYMENT_RESPONSE_ACTIVATED,
    CLAIM_PAYMENT_RESPONSE_PAYLOAD_VALUE,
    CLAIM_PAYMENT_RESPONSE_PAYLOAD_VARIANT,
    decodeAuthSession,
    decodeClaimPaymentResponse,
    decodeNonceResponse,
    decodePaymentClaimNotice,
    encodeClaimPaymentRequest,
    encodeNonceRequest,
    encodeSetNicknameRequest,
    encodeVerifySiweRequest,
    NONCE_RESPONSE_EXPIRES_AT,
    NONCE_RESPONSE_NONCE,
    NONCE_RESPONSE_PAYMENT_CONFIG,
    NONCE_RESPONSE_SIWE_MESSAGE,
    NONCE_RESPONSE_WALLET_ADDRESS,
    PAYMENT_CLAIM_NOTICE_MESSAGE,
} from '@month/gen/chat';
import type {
    AuthPaymentConfig,
    AuthSession,
    ClaimPaymentResponsePayload,
} from '@month/gen/chat';
import {
    TELEMETRY_KIND_AUTH_HTTP,
    TELEMETRY_OP_AUTH_CLAIM_PAYMENT,
    TELEMETRY_OP_AUTH_NICKNAME,
    TELEMETRY_OP_AUTH_NONCE,
    TELEMETRY_OP_AUTH_VERIFY,
    TELEMETRY_SEVERITY_ERROR,
} from '@month/gen/telemetry';
import { emitChatTelemetry } from '../telemetry';

export const PAYMENT_CONFIG_CHAIN_ID = 0 as const;
export const PAYMENT_CONFIG_RECIPIENT = 1 as const;
export const PAYMENT_CONFIG_MIN_WEI_HEX = 2 as const;
export const PAYMENT_CONFIG_DURATION_SECS = 3 as const;
export const PAYMENT_CONFIG_CHAIN_NAME = 4 as const;
export const PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY = 5 as const;
export const PAYMENT_CONFIG_DURATION_DISPLAY = 6 as const;

export type PaymentConfig = ReadonlyTupleOf<{
    [PAYMENT_CONFIG_CHAIN_ID]: number;
    [PAYMENT_CONFIG_RECIPIENT]: string;
    [PAYMENT_CONFIG_MIN_WEI_HEX]: string;
    [PAYMENT_CONFIG_DURATION_SECS]: number;
    [PAYMENT_CONFIG_CHAIN_NAME]: string;
    [PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY]: string;
    [PAYMENT_CONFIG_DURATION_DISPLAY]: string;
}>;

const configByWindow = new WeakMap<object, PaymentConfig>();

export const getActivePaymentConfig = (ctx?: Window): PaymentConfig | null =>
    (ctx ? configByWindow.get(ctx) : undefined) ?? null;

export const requirePaymentConfig = (ctx: Window): PaymentConfig => {
    const cfg = getActivePaymentConfig(ctx);
    if (!cfg) {
        throw new Error('Payment configuration is not loaded from server yet.');
    }
    return cfg;
};

export const NONCE_CHALLENGE_NONCE = 0 as const;
export const NONCE_CHALLENGE_WALLET = 1 as const;
export const NONCE_CHALLENGE_EXPIRES_AT = 2 as const;
export const NONCE_CHALLENGE_SIWE_MESSAGE = 3 as const;

export type NonceChallenge = ReadonlyTupleOf<{
    [NONCE_CHALLENGE_NONCE]: string;
    [NONCE_CHALLENGE_WALLET]: string;
    [NONCE_CHALLENGE_EXPIRES_AT]: number;
    [NONCE_CHALLENGE_SIWE_MESSAGE]: string;
}>;

export const SESSION_STATUS_WALLET = 0 as const;
export const SESSION_STATUS_NICKNAME = 1 as const;
export const SESSION_STATUS_ACCESS_UNTIL = 2 as const;
export const SESSION_STATUS_HAS_ACTIVE_ACCESS = 3 as const;

export type SessionStatus = ReadonlyTupleOf<{
    [SESSION_STATUS_WALLET]: string;
    [SESSION_STATUS_NICKNAME]: string | null;
    [SESSION_STATUS_ACCESS_UNTIL]: number;
    [SESSION_STATUS_HAS_ACTIVE_ACCESS]: boolean;
}>;

const PROTO_CONTENT_TYPE = 'application/x-protobuf';

const isCompletePaymentConfig = (
    chainId: number,
    recipient: string,
    minWeiHex: string,
    durationSecs: number
): boolean =>
    chainId > 0 &&
    recipient.length > 0 &&
    minWeiHex.length > 0 &&
    durationSecs > 0;

export const readPaymentConfigFromDom = (
    ctx: Window,
    root: HTMLElement
): PaymentConfig | null => {
    const ds = root.dataset;
    const chainId = Number.parseInt((ds['paymentChainId'] || '').trim(), 10);
    const recipient = (ds['paymentRecipient'] || '').trim().toLowerCase();
    const minWeiHex = (ds['paymentMinWeiHex'] || '').trim().toLowerCase();
    const durationSecs = Number.parseInt(
        (ds['paymentDurationSecs'] || '').trim(),
        10
    );
    const chainName = (ds['paymentChainName'] || '').trim();
    const amountDisplay = (ds['paymentAmountDisplay'] || '').trim();
    const durationDisplay = (ds['paymentDurationDisplay'] || '').trim();
    if (
        !Number.isFinite(chainId) ||
        !Number.isFinite(durationSecs) ||
        !isCompletePaymentConfig(chainId, recipient, minWeiHex, durationSecs)
    ) {
        return null;
    }
    const next: PaymentConfig = [
        chainId,
        recipient,
        minWeiHex,
        durationSecs,
        chainName,
        amountDisplay,
        durationDisplay,
    ];
    configByWindow.set(ctx, next);
    return next;
};

export const applyPaymentConfig = (
    ctx: Window,
    cfg: AuthPaymentConfig | null | undefined
): PaymentConfig | null => {
    const prev = getActivePaymentConfig(ctx);
    if (!cfg) return prev;
    const chainId =
        cfg[AUTH_PAYMENT_CONFIG_CHAIN_ID] ||
        (prev ? prev[PAYMENT_CONFIG_CHAIN_ID] : 0);
    const recipient = (
        cfg[AUTH_PAYMENT_CONFIG_RECIPIENT_ADDRESS] ||
        (prev ? prev[PAYMENT_CONFIG_RECIPIENT] : '')
    )
        .trim()
        .toLowerCase();
    const minWeiHex = (
        cfg[AUTH_PAYMENT_CONFIG_MIN_PAYMENT_WEI] ||
        (prev ? prev[PAYMENT_CONFIG_MIN_WEI_HEX] : '')
    )
        .trim()
        .toLowerCase();
    const durationSecs =
        cfg[AUTH_PAYMENT_CONFIG_ACCESS_DURATION_SECS] ||
        (prev ? prev[PAYMENT_CONFIG_DURATION_SECS] : 0);
    if (!isCompletePaymentConfig(chainId, recipient, minWeiHex, durationSecs)) {
        return prev;
    }
    const chainName = (
        cfg[AUTH_PAYMENT_CONFIG_CHAIN_NAME] ||
        (prev ? prev[PAYMENT_CONFIG_CHAIN_NAME] : '')
    ).trim();
    const minPaymentDisplay = (
        cfg[AUTH_PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY] ||
        (prev ? prev[PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY] : '')
    ).trim();
    const durationDisplay = (
        cfg[AUTH_PAYMENT_CONFIG_ACCESS_DURATION_DISPLAY] ||
        (prev ? prev[PAYMENT_CONFIG_DURATION_DISPLAY] : '')
    ).trim();
    const next: PaymentConfig = [
        chainId,
        recipient,
        minWeiHex,
        durationSecs,
        chainName,
        minPaymentDisplay,
        durationDisplay,
    ];
    configByWindow.set(ctx, next);
    return next;
};

const RES_OBJ = 0 as const;
const RES_BUF = 1 as const;

type ResponseBuffer = ReadonlyTupleOf<{
    [RES_OBJ]: Response;
    [RES_BUF]: ArrayBuffer;
}>;

const rawFetchTask =
    (ctx: Window, url: string, init: RequestInit): Task<Response> =>
    (resolve, reject) => {
        ctx.fetch(url, init).then(resolve, reject);
    };

const readResponseBufferTask =
    (res: Response): Task<ResponseBuffer> =>
    (resolve, reject) => {
        res.arrayBuffer().then(
            (buf: ArrayBuffer) => resolve([res, buf] as const),
            reject
        );
    };

const unwrapProtoBytes = (ctx: Window, pair: ResponseBuffer): Uint8Array => {
    const res = pair[RES_OBJ];
    const bytes = new ctx.Uint8Array(pair[RES_BUF]);
    if (!res.ok) {
        const notice = decodePaymentClaimNotice(ctx, bytes);
        const msg = notice ? notice[PAYMENT_CLAIM_NOTICE_MESSAGE].trim() : '';
        throw new Error(msg || `Request failed with status ${res.status}`);
    }
    return bytes;
};

const fetchProtoTask = (
    ctx: Window,
    url: string,
    init: RequestInit
): Task<Uint8Array> =>
    pipe(
        rawFetchTask(ctx, url, init),
        taskChain(readResponseBufferTask),
        taskMap(bindArg(ctx, unwrapProtoBytes))
    );

const rethrowAuthError = (ctx: Window, op: number, err: unknown): never => {
    emitChatTelemetry(ctx, [
        TELEMETRY_SEVERITY_ERROR,
        TELEMETRY_KIND_AUTH_HTTP,
        op,
        err,
    ]);
    throw err;
};

const postAuthProtoTask = <T>(
    ctx: Window,
    op: number,
    url: string,
    bodyBytes: Uint8Array,
    parseFn: (ctx: Window, bytes: Uint8Array) => T
): Task<T> =>
    pipe(
        fetchProtoTask(ctx, url, {
            ['method']: 'POST',
            ['headers']: { ['Content-Type']: PROTO_CONTENT_TYPE },
            ['credentials']: 'same-origin',
            ['body']: bodyBytes as unknown as BodyInit,
        }),
        taskMap((bytes: Uint8Array) => parseFn(ctx, bytes)),
        taskCatch(bindArgs([ctx, op], rethrowAuthError))
    );

export const authSessionToStatus = (
    ctx: Window,
    session: AuthSession
): SessionStatus | null => {
    applyPaymentConfig(ctx, session[AUTH_SESSION_PAYMENT_CONFIG]);
    const wallet = session[AUTH_SESSION_WALLET_ADDRESS].trim();
    if (!wallet) return null;
    const nick = session[AUTH_SESSION_NICKNAME].trim();
    return [
        wallet,
        nick || null,
        session[AUTH_SESSION_ACCESS_UNTIL],
        session[AUTH_SESSION_HAS_ACTIVE_ACCESS],
    ];
};

const parseNonceProto = (ctx: Window, bytes: Uint8Array): NonceChallenge => {
    const decoded = decodeNonceResponse(ctx, bytes);
    const nonce = decoded ? decoded[NONCE_RESPONSE_NONCE].trim() : '';
    const wallet = decoded ? decoded[NONCE_RESPONSE_WALLET_ADDRESS].trim() : '';
    const expiresAt = decoded ? decoded[NONCE_RESPONSE_EXPIRES_AT] : 0;
    const siweMessage = decoded
        ? decoded[NONCE_RESPONSE_SIWE_MESSAGE].trim()
        : '';
    if (!decoded || !nonce || !wallet || !expiresAt || !siweMessage) {
        throw new Error('Invalid nonce challenge response.');
    }
    applyPaymentConfig(ctx, decoded[NONCE_RESPONSE_PAYMENT_CONFIG]);
    return [nonce, wallet, expiresAt, siweMessage];
};

const parseRequiredSessionProto = (
    ctx: Window,
    bytes: Uint8Array
): SessionStatus => {
    const decoded = decodeAuthSession(ctx, bytes);
    const status = decoded ? authSessionToStatus(ctx, decoded) : null;
    if (!status) {
        throw new Error('Invalid session status response.');
    }
    return status;
};

const parseOptionalSessionProto = (
    ctx: Window,
    bytes: Uint8Array
): SessionStatus | null => {
    const decoded = decodeAuthSession(ctx, bytes);
    return decoded ? authSessionToStatus(ctx, decoded) : null;
};

export const fetchNonceTask = (
    ctx: Window,
    walletAddress: string
): Task<NonceChallenge> =>
    postAuthProtoTask(
        ctx,
        TELEMETRY_OP_AUTH_NONCE,
        '/auth/nonce',
        encodeNonceRequest(ctx, walletAddress),
        parseNonceProto
    );

export const verifySiweTask = (
    ctx: Window,
    message: string,
    signature: string
): Task<SessionStatus> =>
    postAuthProtoTask(
        ctx,
        TELEMETRY_OP_AUTH_VERIFY,
        '/auth/verify',
        encodeVerifySiweRequest(ctx, message, signature),
        parseRequiredSessionProto
    );

export const claimPaymentOutcomeMessage = (
    outcome: ClaimPaymentResponsePayload
): string => {
    if (
        outcome[CLAIM_PAYMENT_RESPONSE_PAYLOAD_VARIANT] ===
        CLAIM_PAYMENT_RESPONSE_ACTIVATED
    ) {
        return '';
    }
    return (
        outcome[CLAIM_PAYMENT_RESPONSE_PAYLOAD_VALUE][
            PAYMENT_CLAIM_NOTICE_MESSAGE
        ] || 'Payment claim failed.'
    );
};

const parseClaimPaymentProto = (
    ctx: Window,
    bytes: Uint8Array
): ClaimPaymentResponsePayload => {
    const decoded = decodeClaimPaymentResponse(ctx, bytes);
    if (!decoded) {
        throw new Error('Invalid payment claim response.');
    }
    return decoded;
};

export const claimPaymentProtoTask = (
    ctx: Window,
    txHash: string,
    nickname: string
): Task<ClaimPaymentResponsePayload> =>
    postAuthProtoTask(
        ctx,
        TELEMETRY_OP_AUTH_CLAIM_PAYMENT,
        '/auth/claim-payment',
        encodeClaimPaymentRequest(ctx, txHash.trim(), nickname.trim()),
        parseClaimPaymentProto
    );

const requireActivatedOutcome = (
    ctx: Window,
    outcome: ClaimPaymentResponsePayload
): SessionStatus => {
    if (
        outcome[CLAIM_PAYMENT_RESPONSE_PAYLOAD_VARIANT] ===
        CLAIM_PAYMENT_RESPONSE_ACTIVATED
    ) {
        const status = authSessionToStatus(
            ctx,
            outcome[CLAIM_PAYMENT_RESPONSE_PAYLOAD_VALUE]
        );
        if (status) return status;
    }
    throw new Error(claimPaymentOutcomeMessage(outcome));
};

export const claimPaymentTask = (
    ctx: Window,
    txHash: string,
    nickname: string
): Task<SessionStatus> =>
    pipe(
        claimPaymentProtoTask(ctx, txHash, nickname),
        taskMap(bindArg(ctx, requireActivatedOutcome))
    );

export const updateNicknameTask = (
    ctx: Window,
    nickname: string
): Task<SessionStatus> =>
    postAuthProtoTask(
        ctx,
        TELEMETRY_OP_AUTH_NICKNAME,
        '/auth/nickname',
        encodeSetNicknameRequest(ctx, nickname.trim()),
        parseRequiredSessionProto
    );

const returnNull = (): null => null;

export const fetchSessionTask = (ctx: Window): Task<SessionStatus | null> =>
    pipe(
        fetchProtoTask(ctx, '/auth/session', {
            ['method']: 'GET',
            ['credentials']: 'same-origin',
        }),
        taskMap(bindArg(ctx, parseOptionalSessionProto)),
        taskCatch(returnNull)
    );
