import type { Page } from 'puppeteer';
import { $chat__call_banner_text } from '../../../assets/js/gen/styles';
import { PAGE_TIMEOUT_MS } from '../helpers/constants';

const CALL_OVERLAY = '[data-call-overlay="1"]';
const CALL_BANNER_TEXT = `.${$chat__call_banner_text}`;
const CALL_CANCEL_BTN = '[data-call-cancel-btn="1"]';
const CALL_ACCEPT_BTN = '[data-call-accept-btn="1"]';
const CALL_DECLINE_BTN = '[data-call-decline-btn="1"]';

export class CallOverlayPage {
    constructor(private readonly page: Page) {}

    async waitForOutgoingRinging(timeoutMs = PAGE_TIMEOUT_MS): Promise<string> {
        await this.page.waitForFunction(
            (overlaySel, cancelSel) => {
                const overlay = document.querySelector(
                    overlaySel
                ) as HTMLElement | null;
                const btn = document.querySelector(
                    cancelSel
                ) as HTMLButtonElement | null;
                return Boolean(
                    overlay &&
                    !overlay.hidden &&
                    btn &&
                    !btn.closest('[hidden]')
                );
            },
            { polling: 50, timeout: timeoutMs },
            CALL_OVERLAY,
            CALL_CANCEL_BTN
        );
        return this.bannerText();
    }

    async waitForIncomingCall(timeoutMs = PAGE_TIMEOUT_MS): Promise<string> {
        await this.page.waitForFunction(
            (overlaySel, acceptSel) => {
                const overlay = document.querySelector(
                    overlaySel
                ) as HTMLElement | null;
                const btn = document.querySelector(
                    acceptSel
                ) as HTMLButtonElement | null;
                return Boolean(
                    overlay &&
                    !overlay.hidden &&
                    btn &&
                    !btn.closest('[hidden]')
                );
            },
            { polling: 50, timeout: timeoutMs },
            CALL_OVERLAY,
            CALL_ACCEPT_BTN
        );
        return this.bannerText();
    }

    async waitForHidden(timeoutMs = PAGE_TIMEOUT_MS): Promise<void> {
        await this.page.waitForFunction(
            (overlaySel) => {
                const overlay = document.querySelector(
                    overlaySel
                ) as HTMLElement | null;
                return !overlay || overlay.hidden;
            },
            { polling: 50, timeout: timeoutMs },
            CALL_OVERLAY
        );
    }

    async bannerText(): Promise<string> {
        return this.page.$eval(
            CALL_BANNER_TEXT,
            (el) => el.textContent?.trim() ?? ''
        );
    }

    async clickCancel(): Promise<void> {
        await this.page.bringToFront();
        await this.page.click(CALL_CANCEL_BTN);
    }

    async clickAccept(): Promise<void> {
        await this.page.bringToFront();
        await this.page.click(CALL_ACCEPT_BTN);
    }

    async clickDecline(): Promise<void> {
        await this.page.bringToFront();
        await this.page.click(CALL_DECLINE_BTN);
    }
}
