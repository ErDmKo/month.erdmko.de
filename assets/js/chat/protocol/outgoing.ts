import {
    encodeClientFrame,
    CLIENT_FRAME_PAYLOAD_VARIANT,
    CLIENT_FRAME_PAYLOAD_VALUE,
    CLIENT_FRAME_JOIN,
    CLIENT_FRAME_LEAVE_ROOM,
    CLIENT_FRAME_MESSAGE,
    CLIENT_FRAME_DELETE,
    CLIENT_FRAME_UPLOAD_START,
    CLIENT_FRAME_DOWNLOAD_REQUEST,
    CLIENT_FRAME_VOICE_JOIN,
    CLIENT_FRAME_VOICE_LEAVE,
    CLIENT_FRAME_CALL_INITIATE,
    CLIENT_FRAME_CALL_ACCEPT,
    CLIENT_FRAME_CALL_DECLINE,
    CLIENT_FRAME_CALL_CANCEL,
    CLIENT_JOIN_ROOM_SLUG,
    CLIENT_LEAVE_ROOM_ROOM_ID,
    CLIENT_MESSAGE_BODY,
    CLIENT_MESSAGE_ROOM_ID,
    CLIENT_DELETE_MESSAGE_ID,
    CLIENT_DELETE_ROOM_ID,
    CLIENT_UPLOAD_START_ROOM_ID,
    CLIENT_DOWNLOAD_REQUEST_ATTACHMENT_ID,
    CLIENT_DOWNLOAD_REQUEST_ROOM_ID,
    CLIENT_VOICE_JOIN_ROOM_ID,
    CLIENT_VOICE_LEAVE_ROOM_ID,
    CLIENT_CALL_INITIATE_TARGET_WALLET,
    CLIENT_CALL_ACCEPT_CALL_ID,
    CLIENT_CALL_DECLINE_CALL_ID,
    CLIENT_CALL_CANCEL_CALL_ID,
} from '@month/gen/chat';
import type { ClientFramePayload } from '@month/gen/chat';
import { MAX_MESSAGE_LEN } from '../chat-ui/message-form-handler';

const ROOM_SLUG_RE = /^[a-zA-Z0-9_-]{1,64}$/;
const WALLET_ADDRESS_RE = /^0x[0-9a-fA-F]{40}$/;

const validateRoomSlugField = (roomSlug: string): string | null =>
    ROOM_SLUG_RE.test(roomSlug.trim())
        ? null
        : 'Room slug must be 1 to 64 ASCII letters, digits, hyphens, or underscores.';

const validateRoomIdField = (roomId: number): string | null =>
    Number.isInteger(roomId) && roomId > 0
        ? null
        : 'Room id must be a positive integer.';

const validateWalletAddressField = (wallet: string): string | null =>
    WALLET_ADDRESS_RE.test(wallet.trim())
        ? null
        : 'Target wallet must be a valid 0x Ethereum address.';

const validateCallIdField = (callId: number): string | null =>
    Number.isInteger(callId) && callId > 0
        ? null
        : 'Call id must be a positive integer.';

export const serializeCommand = (
    ctx: Window,
    command: ClientFramePayload
): ArrayBuffer => encodeClientFrame(ctx, command).buffer as ArrayBuffer;

// ── Validation ────────────────────────────────────────────────────────────────

export const validateOutgoingCommand = (
    command: ClientFramePayload
): string | null => {
    const variant = command[CLIENT_FRAME_PAYLOAD_VARIANT];

    if (variant === CLIENT_FRAME_JOIN) {
        return validateRoomSlugField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_JOIN_ROOM_SLUG]
        );
    }

    if (variant === CLIENT_FRAME_LEAVE_ROOM) {
        return validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_LEAVE_ROOM_ROOM_ID]
        );
    }

    if (variant === CLIENT_FRAME_MESSAGE) {
        const roomErr = validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_MESSAGE_ROOM_ID]
        );
        if (roomErr) return roomErr;
        const body =
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_MESSAGE_BODY].trim();
        if (body.length === 0 || body.length > MAX_MESSAGE_LEN) {
            return `Message must be between 1 and ${MAX_MESSAGE_LEN} characters.`;
        }
        return null;
    }

    if (variant === CLIENT_FRAME_DELETE) {
        const roomErr = validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_DELETE_ROOM_ID]
        );
        if (roomErr) return roomErr;
        const messageId =
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_DELETE_MESSAGE_ID];
        if (!Number.isInteger(messageId) || messageId <= 0) {
            return 'Message id must be a positive integer.';
        }
        return null;
    }

    if (variant === CLIENT_FRAME_UPLOAD_START) {
        return validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_UPLOAD_START_ROOM_ID]
        );
    }

    if (variant === CLIENT_FRAME_DOWNLOAD_REQUEST) {
        const roomErr = validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_DOWNLOAD_REQUEST_ROOM_ID]
        );
        if (roomErr) return roomErr;
        const attachmentId =
            command[CLIENT_FRAME_PAYLOAD_VALUE][
                CLIENT_DOWNLOAD_REQUEST_ATTACHMENT_ID
            ];
        if (!Number.isInteger(attachmentId) || attachmentId <= 0) {
            return 'Attachment id must be a positive integer.';
        }
        return null;
    }

    if (variant === CLIENT_FRAME_VOICE_JOIN) {
        return validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_VOICE_JOIN_ROOM_ID]
        );
    }

    if (variant === CLIENT_FRAME_VOICE_LEAVE) {
        return validateRoomIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_VOICE_LEAVE_ROOM_ID]
        );
    }

    if (variant === CLIENT_FRAME_CALL_INITIATE) {
        return validateWalletAddressField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][
                CLIENT_CALL_INITIATE_TARGET_WALLET
            ]
        );
    }

    if (variant === CLIENT_FRAME_CALL_ACCEPT) {
        return validateCallIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_ACCEPT_CALL_ID]
        );
    }

    if (variant === CLIENT_FRAME_CALL_DECLINE) {
        return validateCallIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_DECLINE_CALL_ID]
        );
    }

    if (variant === CLIENT_FRAME_CALL_CANCEL) {
        return validateCallIdField(
            command[CLIENT_FRAME_PAYLOAD_VALUE][CLIENT_CALL_CANCEL_CALL_ID]
        );
    }

    return null;
};
