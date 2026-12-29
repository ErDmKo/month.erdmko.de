import { test } from 'node:test';
import * as assert from 'node:assert/strict';
import {
    DOM_PROPS,
    DOM_CHILDREN,
    domCreator,
    PROP,
    PROP_TYPE,
    PROP_KEY,
} from '@month/utils';
import { chatMessageTemplate } from './messages/template';
import { MAX_MESSAGE_LEN } from './chat-ui/message-form-handler';
import { serializeCommand, validateOutgoingCommand } from './protocol/outgoing';
import {
    CLIENT_FRAME_JOIN,
    CLIENT_FRAME_LEAVE_ROOM,
    CLIENT_FRAME_MESSAGE,
    CLIENT_FRAME_DELETE,
    CLIENT_FRAME_PAYLOAD_VARIANT,
    CLIENT_FRAME_PAYLOAD_VALUE,
    CLIENT_JOIN_REQUEST_ID,
    CLIENT_JOIN_ROOM_SLUG,
    CLIENT_LEAVE_ROOM_REQUEST_ID,
    CLIENT_LEAVE_ROOM_ROOM_ID,
    CLIENT_MESSAGE_REQUEST_ID,
    CLIENT_MESSAGE_BODY,
    CLIENT_MESSAGE_ROOM_ID,
    CLIENT_DELETE_REQUEST_ID,
    CLIENT_DELETE_MESSAGE_ID,
    CLIENT_DELETE_ROOM_ID,
    CLIENT_FRAME_CALL_INITIATE,
    CLIENT_FRAME_CALL_ACCEPT,
    CLIENT_FRAME_CALL_DECLINE,
    CLIENT_FRAME_CALL_CANCEL,
    CLIENT_CALL_INITIATE_REQUEST_ID,
    CLIENT_CALL_INITIATE_TARGET_WALLET,
    CLIENT_CALL_ACCEPT_REQUEST_ID,
    CLIENT_CALL_ACCEPT_CALL_ID,
    CLIENT_CALL_DECLINE_REQUEST_ID,
    CLIENT_CALL_DECLINE_CALL_ID,
    CLIENT_CALL_CANCEL_REQUEST_ID,
    CLIENT_CALL_CANCEL_CALL_ID,
    SERVER_FRAME_PAYLOAD_VARIANT,
    SERVER_FRAME_PAYLOAD_VALUE,
    SERVER_FRAME_CALL_RINGING,
    SERVER_FRAME_CALL_INCOMING,
    SERVER_FRAME_CALL_ACCEPTED,
    SERVER_FRAME_CALL_ENDED,
    SERVER_CALL_RINGING_REQUEST_ID,
    SERVER_CALL_RINGING_CALL_ID,
    SERVER_CALL_RINGING_TARGET_WALLET,
    SERVER_CALL_INCOMING_CALL_ID,
    SERVER_CALL_INCOMING_CALLER_WALLET,
    SERVER_CALL_ACCEPTED_REQUEST_ID,
    SERVER_CALL_ACCEPTED_CALL_ID,
    SERVER_CALL_ACCEPTED_ROOM_SLUG,
    SERVER_CALL_ACCEPTED_PEER_WALLET,
    SERVER_CALL_ENDED_REQUEST_ID,
    SERVER_CALL_ENDED_CALL_ID,
    SERVER_CALL_ENDED_REASON,
    SERVER_CALL_ENDED_MESSAGE,
    CALL_END_REASON_UNSPECIFIED,
    CALL_END_REASON_DECLINED,
    CALL_END_REASON_CANCELED,
    CALL_END_REASON_TIMEOUT,
    CALL_END_REASON_BUSY,
    CALL_END_REASON_OFFLINE,
    CALL_END_REASON_HANDLED_ELSEWHERE,
    CALL_END_REASON_NOT_REGISTERED,
    decodeClientFrame,
    encodeServerFrame,
    decodeServerFrame,
} from '@month/gen/chat';

import { createTestWindow } from '../test-window';

const ctx = createTestWindow();

test('join encode/decode round-trip', () => {
    const buf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_JOIN, ['join-1', 'general']])
    );
    const frame = decodeClientFrame(ctx, buf);
    assert.ok(frame !== null);
    assert.equal(frame![CLIENT_FRAME_PAYLOAD_VARIANT], CLIENT_FRAME_JOIN);
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_JOIN_REQUEST_ID],
        'join-1'
    );
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_JOIN_ROOM_SLUG],
        'general'
    );
});

test('leave_room encode/decode round-trip', () => {
    const buf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_LEAVE_ROOM, ['leave-1', 7]])
    );
    const frame = decodeClientFrame(ctx, buf);
    assert.ok(frame !== null);
    assert.equal(frame![CLIENT_FRAME_PAYLOAD_VARIANT], CLIENT_FRAME_LEAVE_ROOM);
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_LEAVE_ROOM_REQUEST_ID],
        'leave-1'
    );
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_LEAVE_ROOM_ROOM_ID],
        7
    );
});

test('message encode/decode round-trip', () => {
    const buf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_MESSAGE, ['msg-1', 'hello', 7]])
    );
    const frame = decodeClientFrame(ctx, buf);
    assert.ok(frame !== null);
    assert.equal(frame![CLIENT_FRAME_PAYLOAD_VARIANT], CLIENT_FRAME_MESSAGE);
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_MESSAGE_REQUEST_ID],
        'msg-1'
    );
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_MESSAGE_BODY],
        'hello'
    );
    assert.equal(frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_MESSAGE_ROOM_ID], 7);
});

test('delete encode/decode round-trip', () => {
    const buf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_DELETE, ['del-1', 42, 7]])
    );
    const frame = decodeClientFrame(ctx, buf);
    assert.ok(frame !== null);
    assert.equal(frame![CLIENT_FRAME_PAYLOAD_VARIANT], CLIENT_FRAME_DELETE);
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_DELETE_REQUEST_ID],
        'del-1'
    );
    assert.equal(
        frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_DELETE_MESSAGE_ID],
        42
    );
    assert.equal(frame![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_DELETE_ROOM_ID], 7);
});

test('validation rejects invalid room_slug on join and non-positive room_id on leave_room', () => {
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_JOIN, ['join-2', '  ']]) !== null
    );
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_JOIN, ['join-3', 'bad/slug']]) !==
            null
    );
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_LEAVE_ROOM, ['lv-1', 0]]) !== null
    );
});

test('validation rejects empty message or missing room_id', () => {
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_MESSAGE, ['msg-2', '', 7]]) !==
            null
    );
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_MESSAGE, ['msg-2b', 'hi', 0]]) !==
            null
    );
});

test('validation rejects oversized message', () => {
    assert.ok(
        validateOutgoingCommand([
            CLIENT_FRAME_MESSAGE,
            ['msg-3', 'x'.repeat(MAX_MESSAGE_LEN + 1), 7],
        ]) !== null
    );
});

test('validation accepts valid trimmed message', () => {
    assert.equal(
        validateOutgoingCommand([CLIENT_FRAME_MESSAGE, ['msg-4', ' ok ', 7]]),
        null
    );
});

test('validation accepts valid delete', () => {
    assert.equal(
        validateOutgoingCommand([CLIENT_FRAME_DELETE, ['del-2', 100, 7]]),
        null
    );
});

const MESSAGE_CHILD_BODY = 1 as const;

test('message template renders body as plain text (XSS guard)', () => {
    const xssPayload = '<img src=x onerror=alert(1) />';
    const struct = chatMessageTemplate(10, 'alice', xssPayload);
    const body = struct[DOM_CHILDREN][MESSAGE_CHILD_BODY];
    for (const node of [struct, body]) {
        assert.equal(
            node[DOM_PROPS].some(
                (prop) =>
                    prop[PROP_TYPE] === PROP && prop[PROP_KEY] === 'innerHTML'
            ),
            false
        );
    }
    assert.deepEqual(body[DOM_CHILDREN], [xssPayload]);
});

test('message template renders delete button only when isOwn is true', () => {
    const ul = ctx.document.createElement('ul');
    domCreator(
        ctx,
        ul,
        chatMessageTemplate(11, 'other', 'foreign message', [], '12:00', false)
    );
    domCreator(
        ctx,
        ul,
        chatMessageTemplate(12, 'me', 'own message', [], '12:01', true)
    );
    const deleteButtons = ul.querySelectorAll('[data-delete-id]');
    assert.equal(deleteButtons.length, 1);
    assert.equal(deleteButtons[0].getAttribute('data-delete-id'), '12');
});

test('call signaling client frames encode/decode round-trip and validation', () => {
    const targetWallet = '0x2222222222222222222222222222222222222222';

    const initBuf = new Uint8Array(
        serializeCommand(ctx, [
            CLIENT_FRAME_CALL_INITIATE,
            ['call-1', targetWallet],
        ])
    );
    const initDecoded = decodeClientFrame(ctx, initBuf);
    assert.ok(initDecoded !== null);
    assert.equal(
        initDecoded![CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_INITIATE
    );
    assert.equal(
        initDecoded![CLIENT_FRAME_PAYLOAD_VALUE][
            CLIENT_CALL_INITIATE_REQUEST_ID
        ],
        'call-1'
    );
    assert.equal(
        initDecoded![CLIENT_FRAME_PAYLOAD_VALUE][
            CLIENT_CALL_INITIATE_TARGET_WALLET
        ],
        targetWallet
    );

    const accBuf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_CALL_ACCEPT, ['acc-1', 42]])
    );
    const accDecoded = decodeClientFrame(ctx, accBuf);
    assert.equal(
        accDecoded![CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_ACCEPT
    );
    assert.equal(
        accDecoded![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_ACCEPT_REQUEST_ID],
        'acc-1'
    );
    assert.equal(
        accDecoded![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_ACCEPT_CALL_ID],
        42
    );

    const decBuf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_CALL_DECLINE, ['dec-1', 42]])
    );
    const decDecoded = decodeClientFrame(ctx, decBuf);
    assert.equal(
        decDecoded![CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_DECLINE
    );
    assert.equal(
        decDecoded![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_DECLINE_REQUEST_ID],
        'dec-1'
    );
    assert.equal(
        decDecoded![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_DECLINE_CALL_ID],
        42
    );

    const canBuf = new Uint8Array(
        serializeCommand(ctx, [CLIENT_FRAME_CALL_CANCEL, ['can-1', 42]])
    );
    const canDecoded = decodeClientFrame(ctx, canBuf);
    assert.equal(
        canDecoded![CLIENT_FRAME_PAYLOAD_VARIANT],
        CLIENT_FRAME_CALL_CANCEL
    );
    assert.equal(
        canDecoded![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_CANCEL_REQUEST_ID],
        'can-1'
    );
    assert.equal(
        canDecoded![CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_CANCEL_CALL_ID],
        42
    );

    assert.equal(
        validateOutgoingCommand([
            CLIENT_FRAME_CALL_INITIATE,
            ['c-ok', targetWallet],
        ]),
        null
    );
    assert.ok(
        validateOutgoingCommand([
            CLIENT_FRAME_CALL_INITIATE,
            ['c-bad', 'alice'],
        ]) !== null
    );
    assert.equal(
        validateOutgoingCommand([CLIENT_FRAME_CALL_ACCEPT, ['a-ok', 1]]),
        null
    );
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_CALL_ACCEPT, ['a-bad', 0]]) !==
            null
    );
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_CALL_DECLINE, ['d-bad', -1]]) !==
            null
    );
    assert.ok(
        validateOutgoingCommand([CLIENT_FRAME_CALL_CANCEL, ['k-bad', 0]]) !==
            null
    );
});

test('call signaling server frames and all CallEndReason variants round-trip', () => {
    const callerWallet = '0x1111111111111111111111111111111111111111';
    const targetWallet = '0x2222222222222222222222222222222222222222';
    const roomSlug = '0123456789abcdef0123456789abcdef';

    const ringDecoded = decodeServerFrame(
        ctx,
        encodeServerFrame(ctx, [
            SERVER_FRAME_CALL_RINGING,
            ['call-1', 42, targetWallet],
        ])
    );
    assert.equal(
        ringDecoded![SERVER_FRAME_PAYLOAD_VARIANT],
        SERVER_FRAME_CALL_RINGING
    );
    assert.equal(
        ringDecoded![SERVER_FRAME_PAYLOAD_VALUE][
            SERVER_CALL_RINGING_REQUEST_ID
        ],
        'call-1'
    );
    assert.equal(
        ringDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_RINGING_CALL_ID],
        42
    );
    assert.equal(
        ringDecoded![SERVER_FRAME_PAYLOAD_VALUE][
            SERVER_CALL_RINGING_TARGET_WALLET
        ],
        targetWallet
    );

    const inDecoded = decodeServerFrame(
        ctx,
        encodeServerFrame(ctx, [SERVER_FRAME_CALL_INCOMING, [42, callerWallet]])
    );
    assert.equal(
        inDecoded![SERVER_FRAME_PAYLOAD_VARIANT],
        SERVER_FRAME_CALL_INCOMING
    );
    assert.equal(
        inDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_INCOMING_CALL_ID],
        42
    );
    assert.equal(
        inDecoded![SERVER_FRAME_PAYLOAD_VALUE][
            SERVER_CALL_INCOMING_CALLER_WALLET
        ],
        callerWallet
    );

    const accDecoded = decodeServerFrame(
        ctx,
        encodeServerFrame(ctx, [
            SERVER_FRAME_CALL_ACCEPTED,
            ['acc-1', 42, roomSlug, callerWallet],
        ])
    );
    assert.equal(
        accDecoded![SERVER_FRAME_PAYLOAD_VARIANT],
        SERVER_FRAME_CALL_ACCEPTED
    );
    assert.equal(
        accDecoded![SERVER_FRAME_PAYLOAD_VALUE][
            SERVER_CALL_ACCEPTED_REQUEST_ID
        ],
        'acc-1'
    );
    assert.equal(
        accDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_ACCEPTED_CALL_ID],
        42
    );
    assert.equal(
        accDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_ACCEPTED_ROOM_SLUG],
        roomSlug
    );
    assert.equal(
        accDecoded![SERVER_FRAME_PAYLOAD_VALUE][
            SERVER_CALL_ACCEPTED_PEER_WALLET
        ],
        callerWallet
    );

    const reasons = [
        CALL_END_REASON_UNSPECIFIED,
        CALL_END_REASON_DECLINED,
        CALL_END_REASON_CANCELED,
        CALL_END_REASON_TIMEOUT,
        CALL_END_REASON_BUSY,
        CALL_END_REASON_OFFLINE,
        CALL_END_REASON_HANDLED_ELSEWHERE,
        CALL_END_REASON_NOT_REGISTERED,
    ] as const;

    for (const reason of reasons) {
        const endMsg =
            reason === CALL_END_REASON_HANDLED_ELSEWHERE
                ? ''
                : `reason-${reason}`;
        const endDecoded = decodeServerFrame(
            ctx,
            encodeServerFrame(ctx, [
                SERVER_FRAME_CALL_ENDED,
                ['end-1', 42, reason, endMsg],
            ])
        );
        assert.equal(
            endDecoded![SERVER_FRAME_PAYLOAD_VARIANT],
            SERVER_FRAME_CALL_ENDED
        );
        assert.equal(
            endDecoded![SERVER_FRAME_PAYLOAD_VALUE][
                SERVER_CALL_ENDED_REQUEST_ID
            ],
            'end-1'
        );
        assert.equal(
            endDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_ENDED_CALL_ID],
            42
        );
        assert.equal(
            endDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_ENDED_REASON],
            reason
        );
        assert.equal(
            endDecoded![SERVER_FRAME_PAYLOAD_VALUE][SERVER_CALL_ENDED_MESSAGE],
            endMsg
        );
    }
});
