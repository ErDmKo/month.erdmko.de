import {
    bindArg,
    bindArgs,
    cont,
    isArray,
    isFunction,
    isNumber,
    isString,
    objectStruct,
    pipe,
    taskCatch,
    taskChain,
    taskMap,
    trim,
    validate,
} from '@month/utils';
import type { Task } from '@month/utils';
import {
    TELEMETRY_KIND_WALLET_RPC,
    TELEMETRY_OP_ETH_CHAIN_ID,
    TELEMETRY_OP_ETH_REQUEST_ACCOUNTS,
    TELEMETRY_OP_ETH_SEND_TRANSACTION,
    TELEMETRY_OP_PERSONAL_SIGN,
    TELEMETRY_OP_WALLET_SWITCH_ETHEREUM_CHAIN,
    TELEMETRY_SEVERITY_ERROR,
    TELEMETRY_SEVERITY_WARN,
} from '@month/gen/telemetry';
import {
    EXTRACTED_CODE,
    EXTRACTED_MESSAGE,
    extractErrorInfo,
} from '@month/telemetry';
import { emitChatTelemetry } from '../telemetry';

const FIRST_ACCOUNT_INDEX = 0 as const;
const WIN_ETHEREUM = 0 as const;
const PROVIDER_REQUEST = 0 as const;
const WALLET_ADDRESS_RE = /^0x[0-9a-fA-F]{40}$/;
const TX_HASH_RE = /^0x[0-9a-fA-F]{64}$/;

export type EthereumRequestArgs = {
    readonly ['method']: string;
    readonly ['params']?: readonly unknown[];
};

export type EthereumProvider = {
    readonly ['request']: (args: EthereumRequestArgs) => Promise<unknown>;
    readonly ['on']?: (
        event: string,
        listener: (...args: unknown[]) => void
    ) => void;
};

declare global {
    interface Window {
        ['ethereum']?: EthereumProvider;
    }
}

const windowEthereumStruct = objectStruct([
    'ethereum',
    objectStruct(['request', isFunction<EthereumProvider['request']>]),
]);

export const parseChainId = (raw: unknown): number => {
    const num = isNumber(raw);
    if (num !== undefined && num > 0) return num;
    const str = validate(raw, isString, trim);
    if (!str) return 0;
    const parsed =
        str.startsWith('0x') || str.startsWith('0X')
            ? Number.parseInt(str.slice(2), 16)
            : Number.parseInt(str, 10);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
};

export const formatChainIdHex = (chainId: number): string =>
    `0x${chainId.toString(16)}`;

export const normalizeWalletAddress = (raw: string): string => {
    const trimmed = raw.trim();
    if (!WALLET_ADDRESS_RE.test(trimmed)) {
        throw new Error('Invalid Ethereum wallet address.');
    }
    return trimmed.toLowerCase();
};

export const normalizeTxHash = (raw: string): string => {
    const trimmed = raw.trim();
    if (!TX_HASH_RE.test(trimmed)) {
        throw new Error('Invalid Ethereum transaction hash.');
    }
    return trimmed.toLowerCase();
};

const rawEthereumRequestTask =
    (ctx: Window, method: string, params?: readonly unknown[]): Task<unknown> =>
    (resolve, reject) => {
        const eth = validate(ctx, windowEthereumStruct);
        if (!eth) {
            reject(
                new Error(
                    'No Ethereum wallet detected (window.ethereum is missing).'
                )
            );
            return;
        }
        const request = eth[WIN_ETHEREUM][PROVIDER_REQUEST];
        const args: EthereumRequestArgs =
            params === undefined
                ? { ['method']: method }
                : { ['method']: method, ['params']: params };
        request(args).then(resolve, reject);
    };

const rethrowWalletError = (ctx: Window, op: number, err: unknown): never => {
    const extracted = extractErrorInfo(ctx, err);
    const code = extracted[EXTRACTED_CODE];
    const sev =
        code === '4001' ? TELEMETRY_SEVERITY_WARN : TELEMETRY_SEVERITY_ERROR;
    emitChatTelemetry(ctx, [
        sev,
        TELEMETRY_KIND_WALLET_RPC,
        op,
        extracted[EXTRACTED_MESSAGE],
        code,
    ]);
    throw err;
};

const ethereumRequestTask = (
    ctx: Window,
    op: number,
    method: string,
    params?: readonly unknown[]
): Task<unknown> =>
    pipe(
        rawEthereumRequestTask(ctx, method, params),
        taskCatch(bindArgs([ctx, op], rethrowWalletError))
    );

const chainSwitchError = (targetChainId: number, chainName?: string): Error =>
    new Error(
        `Switch your wallet network to ${chainName || `Chain ${targetChainId}`} (chain ID ${targetChainId}) to continue.`
    );

const readChainIdTask = (ctx: Window): Task<number> =>
    pipe(
        ethereumRequestTask(ctx, TELEMETRY_OP_ETH_CHAIN_ID, 'eth_chainId'),
        taskMap(parseChainId)
    );

const assertTargetChain = (
    targetChainId: number,
    chainName: string | undefined,
    verifiedChainId: number
): number => {
    if (verifiedChainId !== 0 && verifiedChainId !== targetChainId) {
        throw chainSwitchError(targetChainId, chainName);
    }
    return targetChainId;
};

const rejectChainSwitch = (
    targetChainId: number,
    chainName: string | undefined
): never => {
    throw chainSwitchError(targetChainId, chainName);
};

const switchToTargetChainTask = (
    ctx: Window,
    targetChainId: number,
    chainName: string | undefined,
    currentChainId: number
): Task<number> =>
    currentChainId === targetChainId
        ? cont(targetChainId)
        : pipe(
              ethereumRequestTask(
                  ctx,
                  TELEMETRY_OP_WALLET_SWITCH_ETHEREUM_CHAIN,
                  'wallet_switchEthereumChain',
                  [{ ['chainId']: formatChainIdHex(targetChainId) }]
              ),
              taskChain(bindArg(ctx, readChainIdTask)),
              taskMap(bindArgs([targetChainId, chainName], assertTargetChain)),
              taskCatch(bindArgs([targetChainId, chainName], rejectChainSwitch))
          );

export const ensureWalletChainTask = (
    ctx: Window,
    targetChainId: number,
    chainName?: string
): Task<number> =>
    pipe(
        readChainIdTask(ctx),
        taskChain(
            bindArgs([ctx, targetChainId, chainName], switchToTargetChainTask)
        )
    );

const extractFirstAccount = (result: unknown): string => {
    const accounts = isArray(result);
    const first = accounts
        ? validate(accounts[FIRST_ACCOUNT_INDEX], isString, trim)
        : undefined;
    if (!first) {
        throw new Error('No wallet account returned by provider.');
    }
    return normalizeWalletAddress(first);
};

const extractSignature = (result: unknown): string => {
    const sig = validate(result, isString, trim);
    if (!sig) {
        throw new Error('Wallet did not return a valid signature.');
    }
    return sig;
};

const extractTxHash = (result: unknown): string => {
    const txHash = validate(result, isString, trim);
    if (!txHash) {
        throw new Error('Wallet did not return a transaction hash.');
    }
    return normalizeTxHash(txHash);
};

export const requestAccountsTask = (ctx: Window): Task<string> =>
    pipe(
        ethereumRequestTask(
            ctx,
            TELEMETRY_OP_ETH_REQUEST_ACCOUNTS,
            'eth_requestAccounts'
        ),
        taskMap(extractFirstAccount)
    );

export const signSiweMessageTask = (
    ctx: Window,
    walletAddress: string,
    message: string
): Task<string> =>
    pipe(
        ethereumRequestTask(ctx, TELEMETRY_OP_PERSONAL_SIGN, 'personal_sign', [
            message,
            normalizeWalletAddress(walletAddress),
        ]),
        taskMap(extractSignature)
    );

const requestSendTransactionTask = (
    ctx: Window,
    fromWallet: string,
    toWallet: string,
    valueHex: string
): Task<unknown> =>
    ethereumRequestTask(
        ctx,
        TELEMETRY_OP_ETH_SEND_TRANSACTION,
        'eth_sendTransaction',
        [
            {
                ['from']: normalizeWalletAddress(fromWallet),
                ['to']: normalizeWalletAddress(toWallet),
                ['value']: valueHex,
            },
        ]
    );

export const sendPaymentTransactionTask = (
    ctx: Window,
    fromWallet: string,
    toWallet: string,
    valueHex: string,
    targetChainId: number,
    chainName?: string
): Task<string> =>
    pipe(
        ensureWalletChainTask(ctx, targetChainId, chainName),
        taskChain(
            bindArgs(
                [ctx, fromWallet, toWallet, valueHex],
                requestSendTransactionTask
            )
        ),
        taskMap(extractTxHash)
    );
