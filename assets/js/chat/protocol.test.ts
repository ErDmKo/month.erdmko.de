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
    decodeClientFrame,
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
