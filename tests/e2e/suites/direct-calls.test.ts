/**
 * direct-calls.test.ts — Multi-browser E2E verification of room-less `/ws/chat`,
 * direct 1-on-1 wallet calls, automatic private room creation + `?autovoice=1`
 * WebRTC voice negotiation, closed-room 403 ACL enforcement, decline/ban/cancel
 * flows, multi-tab call dismissal, and calling from a public room message.
 *
 * All DOM/navigation interactions go strictly through Page Objects in `tests/e2e/pages/`.
 */
import puppeteer, { Browser } from 'puppeteer';
import {
    ChatOnboardingPage,
    ChatRoomPage,
    createIsolatedPageSession,
} from '../pages';

const baseUrl = () => `http://chat.localhost:${process.env.E2E_SERVER_PORT}`;

const shortWallet = (wallet: string): string =>
    `${wallet.slice(0, 6)}…${wallet.slice(-4)}`;

let browser: Browser;

beforeAll(async () => {
    browser = await puppeteer.launch({
        headless: true,
        args: [
            '--no-sandbox',
            '--disable-setuid-sandbox',
            '--use-fake-ui-for-media-stream',
            '--use-fake-device-for-media-stream',
            '--host-resolver-rules=MAP chat.localhost 127.0.0.1',
        ],
    });
});

afterAll(async () => {
    await browser.close();
});

describe('direct 1-on-1 calls, room-less /ws/chat, and private room ACL E2E', () => {
    test('room-less call from /chat creates shared private room, auto-joins voice, exchanges messages, and enforces 403 ACL for third party', async () => {
        const suffix = Date.now();
        const aliceSession = await createIsolatedPageSession(browser);
        const bobSession = await createIsolatedPageSession(browser);
        const charlieSession = await createIsolatedPageSession(browser);

        try {
            const aliceLanding = new ChatOnboardingPage(
                aliceSession.page,
                baseUrl()
            );
            const bobLanding = new ChatOnboardingPage(
                bobSession.page,
                baseUrl()
            );
            const charlieLanding = new ChatOnboardingPage(
                charlieSession.page,
                baseUrl()
            );

            // Alice, Bob, and Charlie all stay on /chat (room-less /ws/chat)
            const [alice, bob] = await Promise.all([
                aliceLanding.onboardOnLanding({ nickname: `alice_${suffix}` }),
                bobLanding.onboardOnLanding({ nickname: `bob_${suffix}` }),
                charlieLanding.onboardOnLanding({
                    nickname: `charlie_${suffix}`,
                }),
            ]);

            // Alice calls Bob by Ethereum wallet address from /chat
            await aliceLanding.initiateCall(bob.wallet.address);

            const [aliceBanner, bobBanner] = await Promise.all([
                aliceLanding.calls.waitForOutgoingRinging(),
                bobLanding.calls.waitForIncomingCall(),
            ]);
            expect(aliceBanner).toContain(shortWallet(bob.wallet.address));
            expect(bobBanner).toContain(shortWallet(alice.wallet.address));

            // Bob accepts -> both land in the exact same /chat/private/<slug> with ?autovoice=1 stripped
            await bobLanding.calls.clickAccept();

            const aliceRoom = new ChatRoomPage(aliceSession.page, baseUrl());
            const bobRoom = new ChatRoomPage(bobSession.page, baseUrl());

            const [aliceSlug, bobSlug] = await Promise.all([
                aliceRoom.waitForPrivateRoomUrl(),
                bobRoom.waitForPrivateRoomUrl(),
            ]);
            expect(aliceSlug).toBe(bobSlug);
            expect(aliceSlug).toMatch(/^[0-9a-f]{32}$/);

            await Promise.all([
                aliceRoom.waitUntilReady(),
                bobRoom.waitUntilReady(),
            ]);

            // Private room headers show each peer's nickname rather than raw hex slug
            expect(await aliceRoom.pageHeading()).toBe(
                `Direct chat with ${bob.nickname}`
            );
            expect(await bobRoom.pageHeading()).toBe(
                `Direct chat with ${alice.nickname}`
            );

            // Both peers automatically negotiate WebRTC voice and appear in voice participants
            await Promise.all([
                aliceRoom.waitForVoiceInCall(),
                bobRoom.waitForVoiceInCall(),
            ]);
            await Promise.all([
                aliceRoom.waitForVoiceStatus('Connected'),
                bobRoom.waitForVoiceStatus('Connected'),
                aliceRoom.waitForVoiceParticipant(alice.nickname),
                aliceRoom.waitForVoiceParticipant(bob.nickname),
                bobRoom.waitForVoiceParticipant(alice.nickname),
                bobRoom.waitForVoiceParticipant(bob.nickname),
            ]);

            // Private 1-on-1 text messaging works identically inside the closed room
            await aliceRoom.sendMessage('private hello from alice');
            await bobRoom.waitForMessage('private hello from alice');
            await bobRoom.sendMessage('private reply from bob');
            await aliceRoom.waitForMessage('private reply from bob');

            // Charlie (3rd authenticated paid wallet) is rejected with custom HTML 403 Forbidden
            const charlieRoom = new ChatRoomPage(
                charlieSession.page,
                baseUrl()
            );
            const forbidden = await charlieRoom.openPrivateRoomRaw(aliceSlug);
            expect(forbidden.status).toBe(403);
            expect(forbidden.heading).toContain('Access Restricted');
            expect(forbidden.bodyText).toContain('403 Forbidden');

            await Promise.all([aliceRoom.leaveVoice(), bobRoom.leaveVoice()]);

            expect(aliceSession.errors).toEqual([]);
            expect(bobSession.errors).toEqual([]);
            expect(charlieSession.errors).toEqual([]);
        } finally {
            await Promise.all([
                aliceSession.close(),
                bobSession.close(),
                charlieSession.close(),
            ]);
        }
    });

    test('decline shows notice and enforces 1-hour ban until callee calls back, and cancel dismisses incoming overlay', async () => {
        const suffix = Date.now();
        const aliceSession = await createIsolatedPageSession(browser);
        const bobSession = await createIsolatedPageSession(browser);

        try {
            const aliceLanding = new ChatOnboardingPage(
                aliceSession.page,
                baseUrl()
            );
            const bobLanding = new ChatOnboardingPage(
                bobSession.page,
                baseUrl()
            );

            const [alice, bob] = await Promise.all([
                aliceLanding.onboardOnLanding({ nickname: `aliced_${suffix}` }),
                bobLanding.onboardOnLanding({ nickname: `bobd_${suffix}` }),
            ]);

            // 1. Alice calls Bob -> Bob declines -> Alice sees declined notice and stays on /chat
            await aliceLanding.initiateCall(bob.wallet.address);
            await Promise.all([
                aliceLanding.calls.waitForOutgoingRinging(),
                bobLanding.calls.waitForIncomingCall(),
            ]);
            await bobLanding.calls.clickDecline();

            await Promise.all([
                aliceLanding.calls.waitForHidden(),
                bobLanding.calls.waitForHidden(),
                aliceLanding.waitForCallNotice('Call declined.'),
            ]);
            expect(aliceLanding.currentUrl()).toBe(`${baseUrl()}/`);

            // 2. Immediate retry by Alice is rejected by the persisted 1-hour decline ban
            await aliceLanding.initiateCall(bob.wallet.address);
            await aliceLanding.waitForCallNotice('Call declined.');
            await bobLanding.calls.waitForHidden();

            // 3. Reverse call from Bob lifts the ban; Bob cancels -> Alice's overlay disappears
            await bobLanding.initiateCall(alice.wallet.address);
            await Promise.all([
                bobLanding.calls.waitForOutgoingRinging(),
                aliceLanding.calls.waitForIncomingCall(),
            ]);
            await bobLanding.calls.clickCancel();
            await Promise.all([
                bobLanding.calls.waitForHidden(),
                aliceLanding.calls.waitForHidden(),
            ]);

            // 4. Alice can now call Bob again, and canceling dismisses Bob's incoming overlay
            await aliceLanding.initiateCall(bob.wallet.address);
            await Promise.all([
                aliceLanding.calls.waitForOutgoingRinging(),
                bobLanding.calls.waitForIncomingCall(),
            ]);
            await aliceLanding.calls.clickCancel();
            await Promise.all([
                aliceLanding.calls.waitForHidden(),
                bobLanding.calls.waitForHidden(),
            ]);

            expect(aliceSession.errors).toEqual([]);
            expect(bobSession.errors).toEqual([]);
        } finally {
            await Promise.all([aliceSession.close(), bobSession.close()]);
        }
    });

    test('multi-tab callee receives call on both tabs and accepting on Tab 1 silently dismisses Tab 2', async () => {
        const suffix = Date.now();
        const aliceSession = await createIsolatedPageSession(browser);
        const bobSession = await createIsolatedPageSession(browser);

        try {
            const aliceLanding = new ChatOnboardingPage(
                aliceSession.page,
                baseUrl()
            );
            const bobTab1 = new ChatOnboardingPage(bobSession.page, baseUrl());

            const [alice, bob] = await Promise.all([
                aliceLanding.onboardOnLanding({ nickname: `alicem_${suffix}` }),
                bobTab1.onboardOnLanding({ nickname: `bobm_${suffix}` }),
            ]);

            // Bob opens a second tab on /chat sharing the same authenticated cookie
            const bobSecondPage = await bobSession.openTab();
            const bobTab2 = new ChatOnboardingPage(bobSecondPage, baseUrl());
            await bobTab2.openLanding();
            await bobTab2.waitForCallSocketOnline();

            // Alice calls Bob -> incoming overlay appears on BOTH of Bob's tabs
            await aliceLanding.initiateCall(bob.wallet.address);
            await Promise.all([
                aliceLanding.calls.waitForOutgoingRinging(),
                bobTab1.calls.waitForIncomingCall(),
                bobTab2.calls.waitForIncomingCall(),
            ]);

            // Bob accepts on Tab 1 -> Tab 2 silently dismisses (HANDLED_ELSEWHERE) without notice/error
            await bobTab1.calls.clickAccept();

            const aliceRoom = new ChatRoomPage(aliceSession.page, baseUrl());
            const bobRoom = new ChatRoomPage(bobSession.page, baseUrl());

            const [aliceSlug, bobSlug] = await Promise.all([
                aliceRoom.waitForPrivateRoomUrl(),
                bobRoom.waitForPrivateRoomUrl(),
                bobTab2.calls.waitForHidden(),
            ]);
            expect(aliceSlug).toBe(bobSlug);
            expect(bobTab2.currentUrl()).toBe(`${baseUrl()}/`);
            expect(await bobTab2.callNoticeText()).toBe('');
            expect(await bobTab2.callErrorText()).toBe('');

            await Promise.all([
                aliceRoom.waitForVoiceInCall(),
                bobRoom.waitForVoiceInCall(),
            ]);
            await Promise.all([aliceRoom.leaveVoice(), bobRoom.leaveVoice()]);

            expect(alice.wallet.address).not.toBe(bob.wallet.address);
            expect(aliceSession.errors).toEqual([]);
            expect(bobSession.errors).toEqual([]);
        } finally {
            await Promise.all([aliceSession.close(), bobSession.close()]);
        }
    });

    test('quick Call button on a peer message in a public room transitions both users into a private room', async () => {
        const suffix = Date.now();
        const publicRoom = `lobby-${suffix}`;
        const aliceSession = await createIsolatedPageSession(browser);
        const bobSession = await createIsolatedPageSession(browser);

        try {
            const aliceOnboarding = new ChatOnboardingPage(
                aliceSession.page,
                baseUrl()
            );
            const bobOnboarding = new ChatOnboardingPage(
                bobSession.page,
                baseUrl()
            );

            const [alice, bob] = await Promise.all([
                aliceOnboarding.onboardAndEnterRoom(publicRoom, {
                    nickname: `alicer_${suffix}`,
                }),
                bobOnboarding.onboardAndEnterRoom(publicRoom, {
                    nickname: `bobr_${suffix}`,
                }),
            ]);

            // Bob sends a message in the public room; Alice clicks Call next to Bob's message
            await bob.roomPage.sendMessage('ping from public lobby');
            await alice.roomPage.waitForMessage('ping from public lobby');
            await alice.roomPage.clickMessageCallButton(bob.wallet.address);

            await Promise.all([
                alice.roomPage.calls.waitForOutgoingRinging(),
                bob.roomPage.calls.waitForIncomingCall(),
            ]);
            await bob.roomPage.calls.clickAccept();

            const [aliceSlug, bobSlug] = await Promise.all([
                alice.roomPage.waitForPrivateRoomUrl(),
                bob.roomPage.waitForPrivateRoomUrl(),
            ]);
            expect(aliceSlug).toBe(bobSlug);
            expect(await alice.roomPage.pageHeading()).toBe(
                `Direct chat with ${bob.nickname}`
            );
            expect(await bob.roomPage.pageHeading()).toBe(
                `Direct chat with ${alice.nickname}`
            );

            await Promise.all([
                alice.roomPage.waitForVoiceInCall(),
                bob.roomPage.waitForVoiceInCall(),
            ]);
            await Promise.all([
                alice.roomPage.leaveVoice(),
                bob.roomPage.leaveVoice(),
            ]);

            expect(aliceSession.errors).toEqual([]);
            expect(bobSession.errors).toEqual([]);
        } finally {
            await Promise.all([aliceSession.close(), bobSession.close()]);
        }
    });

    test('closing caller originating tab cancels outgoing call even with another caller tab open, and Enable Audio recovers from NotAllowedError', async () => {
        const suffix = Date.now();
        const aliceSession = await createIsolatedPageSession(browser);
        const bobSession = await createIsolatedPageSession(browser);

        try {
            const aliceTab1 = new ChatOnboardingPage(
                aliceSession.page,
                baseUrl()
            );
            const bobLanding = new ChatOnboardingPage(
                bobSession.page,
                baseUrl()
            );

            const [alice, bob] = await Promise.all([
                aliceTab1.onboardOnLanding({ nickname: `alices_${suffix}` }),
                bobLanding.onboardOnLanding({ nickname: `bobs_${suffix}` }),
            ]);

            // Alice opens a second tab on /chat; then initiates call from Tab 1 and closes Tab 1
            const aliceSecondPage = await aliceSession.openTab();
            const aliceTab2 = new ChatOnboardingPage(
                aliceSecondPage,
                baseUrl()
            );
            await aliceTab2.openLanding();
            await aliceTab2.waitForCallSocketOnline();

            await aliceTab1.initiateCall(bob.wallet.address);
            await Promise.all([
                aliceTab1.calls.waitForOutgoingRinging(),
                bobLanding.calls.waitForIncomingCall(),
            ]);

            // Closing the active calling tab cancels the call immediately even though Tab 2 stays online
            await aliceTab1.closePage();
            await bobLanding.calls.waitForHidden();

            // Next call from Alice Tab 2 with simulated browser autoplay block on Bob's room page
            const bobRoom = new ChatRoomPage(bobSession.page, baseUrl());
            await bobRoom.installAutoplayBlockOnce();

            await aliceTab2.initiateCall(bob.wallet.address);
            await Promise.all([
                aliceTab2.calls.waitForOutgoingRinging(),
                bobLanding.calls.waitForIncomingCall(),
            ]);
            await bobLanding.calls.clickAccept();

            const aliceRoom = new ChatRoomPage(aliceSecondPage, baseUrl());
            await Promise.all([
                aliceRoom.waitForPrivateRoomUrl(),
                bobRoom.waitForPrivateRoomUrl(),
            ]);
            await Promise.all([
                aliceRoom.waitForVoiceStatus('Connected'),
                bobRoom.waitForVoiceStatus('Connected'),
                bobRoom.waitForEnableAudioButton(),
            ]);

            // Clicking Enable Audio resumes playback and hides the fallback button without dropping voice
            await bobRoom.clickEnableAudio();
            await bobRoom.waitForEnableAudioButtonHidden();
            await bobRoom.waitForVoiceStatus('Connected');

            await Promise.all([aliceRoom.leaveVoice(), bobRoom.leaveVoice()]);

            expect(alice.wallet.address).not.toBe(bob.wallet.address);
            expect(aliceSession.errors).toEqual([]);
            expect(bobSession.errors).toEqual([]);
        } finally {
            await Promise.all([aliceSession.close(), bobSession.close()]);
        }
    });
});
