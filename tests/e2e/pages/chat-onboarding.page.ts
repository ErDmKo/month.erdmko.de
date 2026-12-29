import type { Page } from 'puppeteer';
import { PAGE_TIMEOUT_MS } from '../helpers/constants';
import { installMockWallet } from '../helpers/wallet';
import type {
    InstalledMockWallet,
    WalletBehaviorOptions,
} from '../helpers/wallet';
import { BasePage } from './base.page';
import { CallOverlayPage } from './call-overlay.page';
import { ChatRoomPage } from './chat-room.page';

const ONBOARDING_ROOT = '.js-chat-onboarding';
const NICKNAME_INPUT = '.js-chat-onboarding form input[type="text"]';
const CALL_PANEL_ONLINE = '[data-call-online="1"]';
const CALL_TARGET_INPUT = '[data-call-target-input="1"]';
const CALL_INITIATE_BTN = '[data-call-initiate-btn="1"]';
const CALL_NOTICE = '[data-call-notice="1"]';
const CALL_ERROR = '[data-call-error="1"]';

export class ChatOnboardingPage extends BasePage {
    readonly calls: CallOverlayPage;

    constructor(page: Page, baseUrl: string) {
        super(page, baseUrl);
        this.calls = new CallOverlayPage(page);
    }

    async openLanding(roomQuery?: string): Promise<number> {
        const suffix = roomQuery
            ? `/chat?room=${encodeURIComponent(roomQuery)}`
            : '/chat';
        return this.gotoPath(suffix);
    }

    async openRoomExpectingRedirect(roomId: string): Promise<void> {
        await this.gotoPath(`/chat/${encodeURIComponent(roomId)}`);
    }

    async connectWallet(): Promise<void> {
        await this.clickButton('Connect Wallet');
    }

    async waitForConnectedWallet(walletAddress: string): Promise<void> {
        await this.waitForContainerText(ONBOARDING_ROOT, walletAddress);
    }

    async enterNickname(nickname: string): Promise<void> {
        await this.page.waitForFunction(
            (sel) => {
                const input = document.querySelector(
                    sel
                ) as HTMLInputElement | null;
                return Boolean(input && !input.closest('[hidden]'));
            },
            { timeout: PAGE_TIMEOUT_MS },
            NICKNAME_INPUT
        );
        await this.page.$eval(NICKNAME_INPUT, (el) => {
            (el as HTMLInputElement).value = '';
        });
        await this.page.type(NICKNAME_INPUT, nickname);
    }

    async payAndUnlock(): Promise<void> {
        await this.clickButton('Pay & Unlock Chat');
    }

    async waitForNotice(
        expectedSubstring: string,
        timeoutMs = PAGE_TIMEOUT_MS
    ): Promise<void> {
        await this.waitForContainerText(
            ONBOARDING_ROOT,
            expectedSubstring,
            timeoutMs
        );
    }

    async setNetworkOffline(offline: boolean): Promise<void> {
        await this.page.setOfflineMode(offline);
        await this.page.evaluate((isOffline) => {
            window.dispatchEvent(new Event(isOffline ? 'offline' : 'online'));
        }, offline);
    }

    async triggerUncaughtRuntimeError(message: string): Promise<void> {
        await this.page.evaluate((msg) => {
            const script = document.createElement('script');
            script.textContent = `throw new TypeError(${JSON.stringify(msg)});`;
            document.head.appendChild(script);
            script.remove();
        }, message);
    }

    async attemptAnonymousWebSocket(
        _roomId?: string
    ): Promise<{ opened: boolean; messages: number }> {
        return this.page.evaluate(async () => {
            return await new Promise<{ opened: boolean; messages: number }>(
                (resolve) => {
                    let opened = false;
                    let messages = 0;
                    const proto =
                        location.protocol === 'https:' ? 'wss:' : 'ws:';
                    const ws = new WebSocket(
                        `${proto}//${location.host}/ws/chat`
                    );
                    ws.onopen = () => {
                        opened = true;
                    };
                    ws.onmessage = () => {
                        messages += 1;
                    };
                    ws.onerror = () => resolve({ opened, messages });
                    ws.onclose = () => resolve({ opened, messages });
                }
            );
        });
    }

    /**
     * Install a deterministic EIP-1193 wallet fixture, navigate to `/chat/{roomId}`,
     * complete SIWE sign-in + on-chain ETH payment + `/auth/claim-payment`, and return
     * the ready `ChatRoomPage`.
     */
    async onboardAndEnterRoom(
        roomId: string,
        options: WalletBehaviorOptions & { nickname?: string } = {}
    ): Promise<{
        roomPage: ChatRoomPage;
        wallet: InstalledMockWallet;
        nickname: string;
    }> {
        const wallet = await installMockWallet(this.page, options);
        const resolvedNickname =
            options.nickname ??
            `user_${wallet.address.slice(2, 10).toLowerCase()}`;

        await this.openRoomExpectingRedirect(roomId);
        await this.connectWallet();
        await this.waitForConnectedWallet(wallet.address);
        await this.enterNickname(resolvedNickname);
        await this.payAndUnlock();

        const roomPage = new ChatRoomPage(this.page, this.baseUrl);
        await roomPage.waitUntilReady();
        return { roomPage, wallet, nickname: resolvedNickname };
    }

    /**
     * Install a deterministic EIP-1193 wallet fixture, stay on `/chat` (room-less),
     * complete SIWE sign-in + on-chain ETH payment, and wait for the room-less
     * `/ws/chat` connection to open.
     */
    async onboardOnLanding(
        options: WalletBehaviorOptions & { nickname?: string } = {}
    ): Promise<{
        wallet: InstalledMockWallet;
        nickname: string;
    }> {
        const wallet = await installMockWallet(this.page, options);
        const resolvedNickname =
            options.nickname ??
            `user_${wallet.address.slice(2, 10).toLowerCase()}`;

        await this.openLanding();
        await this.connectWallet();
        await this.waitForConnectedWallet(wallet.address);
        await this.enterNickname(resolvedNickname);
        await this.payAndUnlock();
        await this.waitForCallSocketOnline();

        return { wallet, nickname: resolvedNickname };
    }

    async waitForCallSocketOnline(timeoutMs = PAGE_TIMEOUT_MS): Promise<void> {
        await this.page.waitForFunction(
            (sel) => {
                const panel = document.querySelector(sel) as HTMLElement | null;
                return Boolean(panel && !panel.hidden);
            },
            { timeout: timeoutMs },
            CALL_PANEL_ONLINE
        );
    }

    async initiateCall(targetWallet: string): Promise<void> {
        await this.page.bringToFront();
        await this.page.waitForFunction(
            (sel) => {
                const input = document.querySelector(
                    sel
                ) as HTMLInputElement | null;
                return Boolean(input && !input.closest('[hidden]'));
            },
            { timeout: PAGE_TIMEOUT_MS },
            CALL_TARGET_INPUT
        );
        await this.page.$eval(CALL_TARGET_INPUT, (el) => {
            const input = el as HTMLInputElement;
            input.value = '';
            input.dispatchEvent(new Event('input', { bubbles: true }));
        });
        await this.page.type(CALL_TARGET_INPUT, targetWallet);
        await this.page.waitForFunction(
            (sel) => {
                const btn = document.querySelector(
                    sel
                ) as HTMLButtonElement | null;
                return Boolean(
                    btn && !btn.disabled && !btn.closest('[hidden]')
                );
            },
            { timeout: PAGE_TIMEOUT_MS },
            CALL_INITIATE_BTN
        );
        await this.page.click(CALL_INITIATE_BTN);
    }

    async waitForCallNotice(
        expectedSubstring: string,
        timeoutMs = PAGE_TIMEOUT_MS
    ): Promise<string> {
        await this.waitForContainerText(
            CALL_NOTICE,
            expectedSubstring,
            timeoutMs
        );
        return this.page.$eval(
            CALL_NOTICE,
            (el) => el.textContent?.trim() ?? ''
        );
    }

    async callNoticeText(): Promise<string> {
        return this.page.$eval(
            CALL_NOTICE,
            (el) => el.textContent?.trim() ?? ''
        );
    }

    async callErrorText(): Promise<string> {
        return this.page.$eval(
            CALL_ERROR,
            (el) => el.textContent?.trim() ?? ''
        );
    }

    async waitForCallError(
        expectedSubstring: string,
        timeoutMs = PAGE_TIMEOUT_MS
    ): Promise<string> {
        await this.waitForContainerText(
            CALL_ERROR,
            expectedSubstring,
            timeoutMs
        );
        return this.callErrorText();
    }
}
