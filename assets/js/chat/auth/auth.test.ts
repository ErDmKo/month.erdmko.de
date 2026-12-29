import { test } from 'node:test';
import * as assert from 'node:assert/strict';
import {
    pipe,
    observer,
    on,
    bindArg,
    SIGNAL_GET,
    SIGNAL_SET,
    taskFork,
} from '../../utils';
import type { Task } from '../../utils';
import {
    CLAIM_PAYMENT_REQUEST_NICKNAME,
    CLAIM_PAYMENT_REQUEST_TX_HASH,
    CLAIM_PAYMENT_RESPONSE_ACTIVATED,
    CLAIM_PAYMENT_RESPONSE_INVALID_TRANSACTION,
    CLAIM_PAYMENT_RESPONSE_NICKNAME_TAKEN,
    CLAIM_PAYMENT_RESPONSE_PENDING,
    CLAIM_PAYMENT_RESPONSE_REVERTED,
    CLIENT_FRAME_JOIN,
    CLIENT_FRAME_PAYLOAD_VALUE,
    CLIENT_FRAME_PAYLOAD_VARIANT,
    CLIENT_JOIN_ROOM_SLUG,
    decodeClaimPaymentRequest,
    decodeNonceRequest,
    decodeVerifySiweRequest,
    encodeAuthSession,
    encodeClaimPaymentResponse,
    encodeNonceResponse,
    encodePaymentClaimNotice,
    NONCE_REQUEST_WALLET_ADDRESS,
    VERIFY_SIWE_REQUEST_MESSAGE,
    VERIFY_SIWE_REQUEST_SIGNATURE,
} from '@month/gen/chat';
import type {
    AuthPaymentConfig,
    ClaimPaymentResponsePayload,
    ClientFramePayload,
} from '@month/gen/chat';
import { createTestWindow } from '../../test-window';
import { CHAT_UI_AUTH_VERIFIED, CHAT_UI_EVENT_TYPE } from '../chat-ui/events';
import type { ChatUiEvent } from '../chat-ui/events';
import {
    formatAuthError,
    handleConnectWallet,
    handleJoinSubmit,
    handlePayAndUnlock,
} from '../chat-ui/join-form-handler';
import {
    CHAT_UI_STATE_HAS_ACTIVE_ACCESS,
    CHAT_UI_STATE_IS_ONLINE,
    CHAT_UI_STATE_NICKNAME,
    createChatUiState,
    CHAT_UI_STATE_WALLET_ADDRESS,
} from '../chat-ui/state';
import {
    applyPaymentConfig,
    claimPaymentTask,
    connectAndSignInTask,
    fetchNonceTask,
    fetchSessionTask,
    getActivePaymentConfig,
    loadPendingPaymentTx,
    NONCE_CHALLENGE_EXPIRES_AT,
    NONCE_CHALLENGE_NONCE,
    NONCE_CHALLENGE_SIWE_MESSAGE,
    NONCE_CHALLENGE_WALLET,
    normalizeTxHash,
    normalizeWalletAddress,
    payAndClaimTask,
    PAYMENT_CONFIG_CHAIN_ID,
    PAYMENT_CONFIG_CHAIN_NAME,
    PAYMENT_CONFIG_DURATION_DISPLAY,
    PAYMENT_CONFIG_DURATION_SECS,
    PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY,
    PAYMENT_CONFIG_MIN_WEI_HEX,
    PAYMENT_CONFIG_RECIPIENT,
    readPaymentConfigFromDom,
    requestAccountsTask,
    requirePaymentConfig,
    savePendingPaymentTx,
    sendPaymentTransactionTask,
    SESSION_STATUS_ACCESS_UNTIL,
    SESSION_STATUS_HAS_ACTIVE_ACCESS,
    SESSION_STATUS_NICKNAME,
    SESSION_STATUS_WALLET,
    signSiweMessageTask,
    verifySiweTask,
} from './index';
import { detectProviderFlags } from '../telemetry';
import type { EthereumRequestArgs } from './wallet';

const SAMPLE_WALLET_MIXED = '0x7E5F4552091A69125d5DfCb7b8C2659029395Bdf';
const SAMPLE_WALLET_LOWER = '0x7e5f4552091a69125d5dfcb7b8c2659029395bdf';
const SAMPLE_RECIPIENT = '0xeff121f128e0e64c0e64ae8eb6eb042a0e5aa81c';
const SAMPLE_MIN_WEI_HEX = '0x38d7ea4c68000';
const SAMPLE_FIVE_YEARS_SECS = 5 * 365 * 24 * 60 * 60;
const SAMPLE_NONCE = 'a1b2c3d4e5f60123456789abcdef0123';
const SAMPLE_SIG = `0x${'11'.repeat(64)}1b`;
const SAMPLE_TX_HASH = `0x${'ab'.repeat(32)}`;

const protoCtx = createTestWindow();

const SAMPLE_PROTO_PAYMENT_CFG: AuthPaymentConfig = [
    1,
    SAMPLE_RECIPIENT,
    SAMPLE_MIN_WEI_HEX,
    SAMPLE_FIVE_YEARS_SECS,
    'Ethereum Mainnet',
    '0.001 ETH',
    '5 years',
];

const bytesToResponse = (encoded: Uint8Array, status = 200): Response =>
    ({
        ok: status >= 200 && status < 300,
        status,
        arrayBuffer: async () =>
            encoded.buffer.slice(
                encoded.byteOffset,
                encoded.byteOffset + encoded.byteLength
            ),
    }) as Response;

const makeProtoResponse = (payload: ClaimPaymentResponsePayload): Response =>
    bytesToResponse(encodeClaimPaymentResponse(protoCtx, payload));

const makeSessionProtoResponse = (
    walletAddress: string,
    nickname: string,
    accessUntil: number,
    hasActiveAccess: boolean,
    cfg: AuthPaymentConfig = SAMPLE_PROTO_PAYMENT_CFG
): Response =>
    bytesToResponse(
        encodeAuthSession(
            protoCtx,
            walletAddress,
            nickname,
            accessUntil,
            hasActiveAccess,
            cfg
        )
    );

const makeNonceProtoResponse = (
    nonce: string,
    walletAddress: string,
    expiresAt: number,
    cfg: AuthPaymentConfig = SAMPLE_PROTO_PAYMENT_CFG,
    siweMessage?: string
): Response => {
    const chainId = cfg[0] || 1;
    const msg =
        siweMessage ??
        `erdmko.dev wants you to sign in with your Ethereum account:\n${walletAddress}\n\nSign in to month.erdmko.de chat.\n\nURI: https://erdmko.dev/chat/general\nVersion: 1\nChain ID: ${chainId}\nNonce: ${nonce}\nIssued At: 2026-10-28T12:00:00.000Z`;
    return bytesToResponse(
        encodeNonceResponse(protoCtx, nonce, walletAddress, expiresAt, cfg, msg)
    );
};

const runTask = <T>(task: Task<T>): Promise<T> =>
    new Promise((resolve, reject) => {
        pipe(task, taskFork(resolve, reject));
    });

test('wallet helpers validate addresses/tx hashes and require backend-provided payment config', () => {
    assert.equal(
        normalizeWalletAddress(`  ${SAMPLE_WALLET_MIXED} `),
        SAMPLE_WALLET_LOWER
    );
    assert.throws(
        () => normalizeWalletAddress('0x1234'),
        /Invalid Ethereum wallet/
    );

    assert.equal(normalizeTxHash(`  0x${'AB'.repeat(32)} `), SAMPLE_TX_HASH);
    assert.throws(
        () => normalizeTxHash('0x1234'),
        /Invalid Ethereum transaction/
    );

    const freshCtx = createTestWindow();
    assert.equal(getActivePaymentConfig(freshCtx), null);
    assert.throws(
        () => requirePaymentConfig(freshCtx),
        /Payment configuration is not loaded from server yet/
    );

    const root = freshCtx.document.createElement('div');
    root.dataset['paymentChainId'] = '11155111';
    root.dataset['paymentChainName'] = 'Sepolia Testnet';
    root.dataset['paymentRecipient'] = SAMPLE_RECIPIENT;
    root.dataset['paymentMinWeiHex'] = SAMPLE_MIN_WEI_HEX;
    root.dataset['paymentAmountDisplay'] = '0.001 ETH';
    root.dataset['paymentDurationSecs'] = String(SAMPLE_FIVE_YEARS_SECS);
    root.dataset['paymentDurationDisplay'] = '5 years';
    const loaded = readPaymentConfigFromDom(freshCtx, root);
    assert.ok(loaded);
    assert.equal(loaded[PAYMENT_CONFIG_CHAIN_ID], 11155111);
    assert.equal(loaded[PAYMENT_CONFIG_CHAIN_NAME], 'Sepolia Testnet');
    assert.equal(loaded[PAYMENT_CONFIG_RECIPIENT], SAMPLE_RECIPIENT);
    assert.equal(loaded[PAYMENT_CONFIG_MIN_WEI_HEX], SAMPLE_MIN_WEI_HEX);
    assert.equal(loaded[PAYMENT_CONFIG_MIN_PAYMENT_DISPLAY], '0.001 ETH');
    assert.equal(loaded[PAYMENT_CONFIG_DURATION_SECS], SAMPLE_FIVE_YEARS_SECS);
    assert.equal(loaded[PAYMENT_CONFIG_DURATION_DISPLAY], '5 years');

    assert.equal(detectProviderFlags(createTestWindow()), 0);
    assert.equal(
        detectProviderFlags(
            createTestWindow({
                overrides: { ethereum: { isMetaMask: true, isRabby: true } },
            })
        ),
        1 | 2 | 16
    );
});

test('requestAccountsTask, signSiweMessageTask, and sendPaymentTransactionTask call window.ethereum', async () => {
    const calls: EthereumRequestArgs[] = [];
    const ctx = createTestWindow({
        overrides: {
            ['ethereum']: {
                ['request']: async (args: EthereumRequestArgs) => {
                    calls.push(args);
                    if (args['method'] === 'eth_requestAccounts') {
                        return [SAMPLE_WALLET_MIXED];
                    }
                    if (args['method'] === 'eth_chainId') {
                        return '0x1';
                    }
                    if (args['method'] === 'personal_sign') {
                        return SAMPLE_SIG;
                    }
                    if (args['method'] === 'eth_sendTransaction') {
                        return SAMPLE_TX_HASH.toUpperCase().replace('0X', '0x');
                    }
                    throw new Error(`Unexpected method: ${args['method']}`);
                },
            },
        },
    });

    const account = await runTask<string>(requestAccountsTask(ctx));
    assert.equal(account, SAMPLE_WALLET_LOWER);
    assert.equal(calls[0]?.['method'], 'eth_requestAccounts');

    const sig = await runTask<string>(
        signSiweMessageTask(ctx, SAMPLE_WALLET_MIXED, 'hello siwe')
    );
    assert.equal(sig, SAMPLE_SIG);
    assert.deepEqual(calls[1], {
        ['method']: 'personal_sign',
        ['params']: ['hello siwe', SAMPLE_WALLET_LOWER],
    });

    const txHash = await runTask<string>(
        sendPaymentTransactionTask(
            ctx,
            SAMPLE_WALLET_MIXED,
            SAMPLE_RECIPIENT,
            SAMPLE_MIN_WEI_HEX,
            1,
            'Ethereum Mainnet'
        )
    );
    assert.equal(txHash, SAMPLE_TX_HASH);
    assert.equal(calls[2]?.['method'], 'eth_chainId');
    assert.deepEqual(calls[3], {
        ['method']: 'eth_sendTransaction',
        ['params']: [
            {
                ['from']: SAMPLE_WALLET_LOWER,
                ['to']: SAMPLE_RECIPIENT,
                ['value']: SAMPLE_MIN_WEI_HEX,
            },
        ],
    });
});

test('connectAndSignInTask and payAndClaimTask execute full binary protobuf connect -> sign -> payment -> claim pipeline', async () => {
    const ethCalls: EthereumRequestArgs[] = [];
    const fetchCalls: { url: string; method: string; body?: any }[] = [];
    // Verify >32-bit Unix timestamp varint round-trips cleanly (year 2110 = 4_420_000_000)
    const largeAccessUntil = 4_420_000_000;

    const ctx = createTestWindow({
        url: 'https://erdmko.dev/chat/general',
        overrides: {
            ['ethereum']: {
                ['request']: async (args: EthereumRequestArgs) => {
                    ethCalls.push(args);
                    if (args['method'] === 'eth_requestAccounts') {
                        return [SAMPLE_WALLET_MIXED];
                    }
                    if (args['method'] === 'eth_chainId') {
                        return '0x1';
                    }
                    if (args['method'] === 'personal_sign') {
                        return SAMPLE_SIG;
                    }
                    if (args['method'] === 'eth_sendTransaction') {
                        return SAMPLE_TX_HASH;
                    }
                    throw new Error(`Unexpected method: ${args['method']}`);
                },
            },
            fetch: async (url: string, init?: RequestInit) => {
                if (url === '/auth/claim-payment') {
                    const decodedReq = decodeClaimPaymentRequest(
                        protoCtx,
                        init?.body as Uint8Array
                    )!;
                    fetchCalls.push({
                        url,
                        method: init?.method || 'POST',
                        body: {
                            txHash: decodedReq[CLAIM_PAYMENT_REQUEST_TX_HASH],
                            nickname:
                                decodedReq[CLAIM_PAYMENT_REQUEST_NICKNAME],
                        },
                    });
                    return makeProtoResponse([
                        CLAIM_PAYMENT_RESPONSE_ACTIVATED,
                        [
                            SAMPLE_WALLET_LOWER,
                            decodedReq[CLAIM_PAYMENT_REQUEST_NICKNAME],
                            largeAccessUntil,
                            true,
                            SAMPLE_PROTO_PAYMENT_CFG,
                        ],
                    ]);
                }

                if (url === '/auth/nonce') {
                    const decodedReq = decodeNonceRequest(
                        protoCtx,
                        init?.body as Uint8Array
                    )!;
                    fetchCalls.push({
                        url,
                        method: init?.method || 'POST',
                        body: {
                            walletAddress:
                                decodedReq[NONCE_REQUEST_WALLET_ADDRESS],
                        },
                    });
                    return makeNonceProtoResponse(
                        SAMPLE_NONCE,
                        SAMPLE_WALLET_LOWER,
                        1_793_000_300
                    );
                }

                if (url === '/auth/verify') {
                    const decodedReq = decodeVerifySiweRequest(
                        protoCtx,
                        init?.body as Uint8Array
                    )!;
                    fetchCalls.push({
                        url,
                        method: init?.method || 'POST',
                        body: {
                            message: decodedReq[VERIFY_SIWE_REQUEST_MESSAGE],
                            signature:
                                decodedReq[VERIFY_SIWE_REQUEST_SIGNATURE],
                        },
                    });
                    return makeSessionProtoResponse(
                        SAMPLE_WALLET_LOWER,
                        '',
                        0,
                        false
                    );
                }

                if (url === '/auth/session') {
                    fetchCalls.push({
                        url,
                        method: init?.method || 'GET',
                    });
                    return makeSessionProtoResponse(
                        SAMPLE_WALLET_LOWER,
                        'alice_eth',
                        largeAccessUntil,
                        true
                    );
                }

                throw new Error(`Unexpected URL: ${url}`);
            },
        },
    });

    // 1. Connect + SIWE verify (unpaid profile)
    const connectedStatus = await runTask(connectAndSignInTask(ctx));
    assert.equal(connectedStatus[SESSION_STATUS_WALLET], SAMPLE_WALLET_LOWER);
    assert.equal(connectedStatus[SESSION_STATUS_NICKNAME], null);
    assert.equal(connectedStatus[SESSION_STATUS_HAS_ACTIVE_ACCESS], false);

    assert.equal(ethCalls[0]?.['method'], 'eth_requestAccounts');
    assert.equal(ethCalls[1]?.['method'], 'eth_chainId');
    assert.equal(ethCalls[2]?.['method'], 'personal_sign');
    assert.equal(fetchCalls[0]?.url, '/auth/nonce');
    assert.equal(fetchCalls[1]?.url, '/auth/verify');
    assert.equal(fetchCalls[1]?.body.signature, SAMPLE_SIG);

    // 2. Send ETH payment + claim txHash + register nickname
    const paidStatus = await runTask(
        payAndClaimTask(ctx, SAMPLE_WALLET_LOWER, 'alice_eth')
    );
    assert.equal(paidStatus[SESSION_STATUS_WALLET], SAMPLE_WALLET_LOWER);
    assert.equal(paidStatus[SESSION_STATUS_NICKNAME], 'alice_eth');
    assert.equal(paidStatus[SESSION_STATUS_ACCESS_UNTIL], largeAccessUntil);
    assert.equal(paidStatus[SESSION_STATUS_HAS_ACTIVE_ACCESS], true);

    assert.equal(ethCalls[3]?.['method'], 'eth_chainId');
    assert.equal(ethCalls[4]?.['method'], 'eth_sendTransaction');
    assert.equal(fetchCalls[2]?.url, '/auth/claim-payment');
    assert.deepEqual(fetchCalls[2]?.body, {
        txHash: SAMPLE_TX_HASH,
        nickname: 'alice_eth',
    });

    // 3. Session check returns active profile
    const session = await runTask(fetchSessionTask(ctx));
    assert.ok(session);
    assert.equal(session[SESSION_STATUS_NICKNAME], 'alice_eth');
    assert.equal(session[SESSION_STATUS_ACCESS_UNTIL], largeAccessUntil);
    assert.equal(session[SESSION_STATUS_HAS_ACTIVE_ACCESS], true);
});

test('tasks surface provider and protobuf HTTP error messages cleanly', async () => {
    const noWalletCtx = createTestWindow();
    await assert.rejects(
        () => runTask(requestAccountsTask(noWalletCtx)),
        /No Ethereum wallet detected/
    );

    const errorFetchCtx = createTestWindow({
        overrides: {
            fetch: async () =>
                makeProtoResponse([
                    CLAIM_PAYMENT_RESPONSE_NICKNAME_TAKEN,
                    ['Nickname is already registered to another wallet.'],
                ]),
        },
    });

    await assert.rejects(
        () => runTask(claimPaymentTask(errorFetchCtx, SAMPLE_TX_HASH, 'alice')),
        /Nickname is already registered to another wallet/
    );

    const httpErrorCtx = createTestWindow({
        overrides: {
            fetch: async () =>
                bytesToResponse(
                    encodePaymentClaimNotice(protoCtx, 'SIWE nonce expired.'),
                    401
                ),
        },
    });

    await assert.rejects(
        () => runTask(verifySiweTask(httpErrorCtx, 'msg', SAMPLE_SIG)),
        /SIWE nonce expired\./
    );

    const nonceChallenge = await runTask(
        fetchNonceTask(
            createTestWindow({
                overrides: {
                    fetch: async () =>
                        makeNonceProtoResponse(
                            SAMPLE_NONCE,
                            SAMPLE_WALLET_LOWER,
                            12345
                        ),
                },
            }),
            SAMPLE_WALLET_LOWER
        )
    );
    assert.equal(nonceChallenge[NONCE_CHALLENGE_NONCE], SAMPLE_NONCE);
    assert.equal(nonceChallenge[NONCE_CHALLENGE_WALLET], SAMPLE_WALLET_LOWER);
    assert.equal(nonceChallenge[NONCE_CHALLENGE_EXPIRES_AT], 12345);
    assert.ok(
        nonceChallenge[NONCE_CHALLENGE_SIWE_MESSAGE].includes(
            `Nonce: ${SAMPLE_NONCE}`
        )
    );

    const verified = await runTask(
        verifySiweTask(
            createTestWindow({
                overrides: {
                    fetch: async () =>
                        makeSessionProtoResponse(
                            SAMPLE_WALLET_LOWER,
                            'bob',
                            999,
                            true
                        ),
                },
            }),
            'msg',
            SAMPLE_SIG
        )
    );
    assert.equal(verified[SESSION_STATUS_NICKNAME], 'bob');

    // EIP-1193 plain-object RPC rejection is formatted into a readable message
    const rpcErrCtx = createTestWindow();
    assert.equal(
        formatAuthError(rpcErrCtx, {
            code: 4001,
            message: 'User rejected the request.',
        }),
        'User rejected the request.'
    );
    assert.equal(
        formatAuthError(rpcErrCtx, { code: -32603 }),
        '{"code":-32603}'
    );
});

test('UI handlers drive connect -> sign -> payment -> claim -> join end-to-end', async () => {
    const ctx = createTestWindow({
        url: 'https://erdmko.dev/chat/general',
        overrides: {
            ['ethereum']: {
                ['request']: async (args: EthereumRequestArgs) => {
                    if (args['method'] === 'eth_requestAccounts') {
                        return [SAMPLE_WALLET_MIXED];
                    }
                    if (args['method'] === 'eth_chainId') {
                        return '0x1';
                    }
                    if (args['method'] === 'personal_sign') {
                        return SAMPLE_SIG;
                    }
                    if (args['method'] === 'eth_sendTransaction') {
                        return SAMPLE_TX_HASH;
                    }
                    throw new Error(`Unexpected method: ${args['method']}`);
                },
            },
            fetch: async (url: string, init?: RequestInit) => {
                if (url === '/auth/claim-payment') {
                    const decodedReq = decodeClaimPaymentRequest(
                        protoCtx,
                        init?.body as Uint8Array
                    )!;
                    return makeProtoResponse([
                        CLAIM_PAYMENT_RESPONSE_ACTIVATED,
                        [
                            SAMPLE_WALLET_LOWER,
                            decodedReq[CLAIM_PAYMENT_REQUEST_NICKNAME],
                            1_795_592_000,
                            true,
                            SAMPLE_PROTO_PAYMENT_CFG,
                        ],
                    ]);
                }
                if (url === '/auth/nonce') {
                    return makeNonceProtoResponse(
                        SAMPLE_NONCE,
                        SAMPLE_WALLET_LOWER,
                        1_793_000_300
                    );
                }
                if (url === '/auth/verify') {
                    return makeSessionProtoResponse(
                        SAMPLE_WALLET_LOWER,
                        '',
                        0,
                        false
                    );
                }
                throw new Error(`Unexpected URL: ${url}`);
            },
        },
    });

    const state = createChatUiState('');
    state[CHAT_UI_STATE_IS_ONLINE][SIGNAL_SET](true);
    const chatUiObs = observer<ChatUiEvent>();
    const outgoing = observer<ClientFramePayload>();
    const uiEvents: ChatUiEvent[] = [];
    const sentFrames: ClientFramePayload[] = [];
    chatUiObs(bindArg((ev: ChatUiEvent) => uiEvents.push(ev), on));
    outgoing(
        bindArg((frame: ClientFramePayload) => sentFrames.push(frame), on)
    );

    // Step 1: Connect Wallet + SIWE
    handleConnectWallet(ctx, 'chat-nickname-general', chatUiObs, state);
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(
        state[CHAT_UI_STATE_WALLET_ADDRESS][SIGNAL_GET](),
        SAMPLE_WALLET_LOWER
    );
    assert.equal(state[CHAT_UI_STATE_HAS_ACTIVE_ACCESS][SIGNAL_GET](), false);
    assert.equal(uiEvents.at(-1)?.[CHAT_UI_EVENT_TYPE], CHAT_UI_AUTH_VERIFIED);

    // Step 2: Enter nickname and Pay & Unlock Chat
    state[CHAT_UI_STATE_NICKNAME][SIGNAL_SET]('alice_eth');
    handlePayAndUnlock(ctx, 'chat-nickname-general', state);
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(state[CHAT_UI_STATE_HAS_ACTIVE_ACCESS][SIGNAL_GET](), true);
    assert.equal(
        ctx.localStorage.getItem('chat-nickname-general'),
        'alice_eth'
    );

    // Step 3: Submit Join Room form
    handleJoinSubmit(
        ctx,
        outgoing,
        state,
        new ctx.Event('submit', { cancelable: true })
    );
    assert.equal(sentFrames.length, 1);
    assert.equal(
        sentFrames[0]?.[CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_JOIN
    );
    assert.equal(
        sentFrames[0]?.[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_JOIN_ROOM_SLUG],
        'general'
    );
});

test('payAndClaimTask persists txHash before claiming, polls Pending, reuses txHash on NicknameTaken/retry, and clears on Reverted/InvalidTransaction', async () => {
    let sendTxCount = 0;
    let claimResponses: ClaimPaymentResponsePayload[] = [];
    const claimedNicknames: string[] = [];

    const ctx = createTestWindow({
        overrides: {
            setTimeout: (fn: () => void) => {
                fn();
                return 0;
            },
            ['ethereum']: {
                ['request']: async (args: EthereumRequestArgs) => {
                    if (args['method'] === 'eth_chainId') {
                        return '0x1';
                    }
                    if (args['method'] === 'eth_sendTransaction') {
                        sendTxCount += 1;
                        return SAMPLE_TX_HASH;
                    }
                    throw new Error(`Unexpected method: ${args['method']}`);
                },
            },
            fetch: async (url: string, init?: RequestInit) => {
                if (url === '/auth/claim-payment') {
                    assert.equal(
                        loadPendingPaymentTx(ctx, SAMPLE_WALLET_LOWER),
                        SAMPLE_TX_HASH
                    );
                    const req = decodeClaimPaymentRequest(
                        protoCtx,
                        init?.body as Uint8Array
                    )!;
                    claimedNicknames.push(req[CLAIM_PAYMENT_REQUEST_NICKNAME]);
                    const next = claimResponses.shift();
                    if (!next) {
                        throw new Error('No mock claim response queued');
                    }
                    return makeProtoResponse(next);
                }
                throw new Error(`Unexpected URL: ${url}`);
            },
        },
    });
    applyPaymentConfig(ctx, SAMPLE_PROTO_PAYMENT_CFG);

    // 1. First attempt: Pending -> Pending -> NicknameTaken (sendTxCount === 1, txHash remains saved!)
    claimResponses = [
        [CLAIM_PAYMENT_RESPONSE_PENDING, ['Still in mempool']],
        [CLAIM_PAYMENT_RESPONSE_PENDING, ['Waiting for block']],
        [
            CLAIM_PAYMENT_RESPONSE_NICKNAME_TAKEN,
            ['Nickname is already registered to another wallet.'],
        ],
    ];
    await assert.rejects(
        () => runTask(payAndClaimTask(ctx, SAMPLE_WALLET_LOWER, 'taken_nick')),
        /Nickname is already registered to another wallet/
    );
    assert.equal(sendTxCount, 1);
    assert.equal(
        loadPendingPaymentTx(ctx, SAMPLE_WALLET_LOWER),
        SAMPLE_TX_HASH
    );
    assert.deepEqual(claimedNicknames, [
        'taken_nick',
        'taken_nick',
        'taken_nick',
    ]);

    // 2. User changes nickname to 'alice_free' and retries -> reuses saved SAMPLE_TX_HASH without calling eth_sendTransaction!
    claimResponses = [
        [CLAIM_PAYMENT_RESPONSE_PENDING, ['Almost mined']],
        [
            CLAIM_PAYMENT_RESPONSE_ACTIVATED,
            [
                SAMPLE_WALLET_LOWER,
                'alice_free',
                1_795_592_000,
                true,
                SAMPLE_PROTO_PAYMENT_CFG,
            ],
        ],
    ];
    const activated = await runTask(
        payAndClaimTask(ctx, SAMPLE_WALLET_LOWER, 'alice_free')
    );
    assert.equal(sendTxCount, 1, 'must NOT call eth_sendTransaction again');
    assert.equal(activated[SESSION_STATUS_NICKNAME], 'alice_free');
    assert.equal(activated[SESSION_STATUS_HAS_ACTIVE_ACCESS], true);
    assert.equal(
        loadPendingPaymentTx(ctx, SAMPLE_WALLET_LOWER),
        '',
        'pending txHash must be cleared on Activated'
    );

    // 3. Terminal Reverted failure clears the stored txHash so a fresh payment can be sent later
    claimResponses = [
        [
            CLAIM_PAYMENT_RESPONSE_REVERTED,
            ['Payment transaction failed or reverted onchain.'],
        ],
    ];
    await assert.rejects(
        () => runTask(payAndClaimTask(ctx, SAMPLE_WALLET_LOWER, 'alice_free')),
        /reverted onchain/
    );
    assert.equal(sendTxCount, 2);
    assert.equal(
        loadPendingPaymentTx(ctx, SAMPLE_WALLET_LOWER),
        '',
        'pending txHash must be cleared on Reverted'
    );

    // 4. Terminal InvalidTransaction failure also clears the stored txHash
    savePendingPaymentTx(ctx, SAMPLE_WALLET_LOWER, SAMPLE_TX_HASH);
    claimResponses = [
        [
            CLAIM_PAYMENT_RESPONSE_INVALID_TRANSACTION,
            ['Transaction value is below the minimum required payment.'],
        ],
    ];
    await assert.rejects(
        () => runTask(payAndClaimTask(ctx, SAMPLE_WALLET_LOWER, 'alice_free')),
        /below the minimum/
    );
    assert.equal(sendTxCount, 2);
    assert.equal(loadPendingPaymentTx(ctx, SAMPLE_WALLET_LOWER), '');
});

test('payAndClaimTask recovers via fetchSessionTask when /auth/claim-payment HTTP response is lost after server commit', async () => {
    let sendTxCount = 0;
    const ctx = createTestWindow({
        overrides: {
            ['ethereum']: {
                ['request']: async () => {
                    sendTxCount += 1;
                    return SAMPLE_TX_HASH;
                },
            },
            fetch: async (url: string) => {
                if (url === '/telemetry') {
                    return bytesToResponse(new Uint8Array(0), 204);
                }
                if (url === '/auth/claim-payment') {
                    throw new Error('Network connection lost');
                }
                if (url === '/auth/session') {
                    return makeSessionProtoResponse(
                        SAMPLE_WALLET_LOWER,
                        'alice_recovered',
                        1_795_592_000,
                        true
                    );
                }
                throw new Error(`Unexpected URL: ${url}`);
            },
        },
    });
    applyPaymentConfig(ctx, SAMPLE_PROTO_PAYMENT_CFG);
    savePendingPaymentTx(ctx, SAMPLE_WALLET_LOWER, SAMPLE_TX_HASH);

    const status = await runTask(
        payAndClaimTask(ctx, SAMPLE_WALLET_LOWER, 'alice_recovered')
    );
    assert.equal(sendTxCount, 0, 'reused saved txHash without new transfer');
    assert.equal(status[SESSION_STATUS_NICKNAME], 'alice_recovered');
    assert.equal(status[SESSION_STATUS_HAS_ACTIVE_ACCESS], true);
    assert.equal(loadPendingPaymentTx(ctx, SAMPLE_WALLET_LOWER), '');
});

test('wrong-chain wallet requests wallet_switchEthereumChain and sends no transfer if switch is rejected', async () => {
    let currentChainHex = '0x2105'; // Base (8453) instead of Mainnet (1)
    let allowSwitch = false;
    let sendTxCount = 0;
    const ethMethods: string[] = [];

    const ctx = createTestWindow({
        overrides: {
            ['ethereum']: {
                ['request']: async (args: EthereumRequestArgs) => {
                    ethMethods.push(args['method']);
                    if (args['method'] === 'eth_chainId') {
                        return currentChainHex;
                    }
                    if (args['method'] === 'wallet_switchEthereumChain') {
                        if (!allowSwitch) {
                            throw {
                                code: 4001,
                                message: 'User rejected chain switch.',
                            };
                        }
                        currentChainHex = '0x1';
                        return null;
                    }
                    if (args['method'] === 'eth_sendTransaction') {
                        sendTxCount += 1;
                        return SAMPLE_TX_HASH;
                    }
                    throw new Error(`Unexpected method: ${args['method']}`);
                },
            },
        },
    });

    // 1. Rejected chain switch stops before eth_sendTransaction with actionable message
    await assert.rejects(
        () =>
            runTask(
                sendPaymentTransactionTask(
                    ctx,
                    SAMPLE_WALLET_LOWER,
                    SAMPLE_RECIPIENT,
                    SAMPLE_MIN_WEI_HEX,
                    1,
                    'Ethereum Mainnet'
                )
            ),
        /Switch your wallet network to Ethereum Mainnet \(chain ID 1\) to continue\./
    );
    assert.equal(
        sendTxCount,
        0,
        'must not call eth_sendTransaction on wrong chain'
    );
    assert.deepEqual(ethMethods, ['eth_chainId', 'wallet_switchEthereumChain']);

    // 2. Approved chain switch switches to 0x1, re-verifies eth_chainId, and sends payment
    allowSwitch = true;
    ethMethods.length = 0;
    const txHash = await runTask(
        sendPaymentTransactionTask(
            ctx,
            SAMPLE_WALLET_LOWER,
            SAMPLE_RECIPIENT,
            SAMPLE_MIN_WEI_HEX,
            1,
            'Ethereum Mainnet'
        )
    );
    assert.equal(txHash, SAMPLE_TX_HASH);
    assert.equal(sendTxCount, 1);
    assert.deepEqual(ethMethods, [
        'eth_chainId',
        'wallet_switchEthereumChain',
        'eth_chainId',
        'eth_sendTransaction',
    ]);
});
