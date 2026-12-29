import { genTagName, genAttr, genClass, genRef } from '@month/utils';
import {
    $chat__message,
    $chat__message__own,
    $chat__message_head,
    $chat__message_meta,
    $chat__delete,
    $chat__call_msg_btn,
    $chat__message_body,
    $chat__attachments,
} from '@month/gen/styles';
import type { AttachmentItem } from '@month/gen/chat';
import { normalizeCallTarget } from '../calls/state';

export type { AttachmentItem } from '@month/gen/chat';

export const MESSAGE_REF_ATTACHMENTS = 0 as const;

export type MessageRefs = {
    [MESSAGE_REF_ATTACHMENTS]: HTMLUListElement;
};

export const chatMessageTemplate = (
    id: number,
    senderName: string,
    body: string,
    attachments: readonly AttachmentItem[] = [],
    createdAt?: string,
    isOwn: boolean = false,
    senderId: string = '',
    callLabel: string = ''
) => {
    const callableWallet = isOwn ? null : normalizeCallTarget(senderId);
    const btnText = callLabel || 'Call';
    return genTagName(
        'li',
        [
            genClass([$chat__message, isOwn && $chat__message__own]),
            genAttr('data-message-id', id),
        ],
        [
            genTagName(
                'div',
                [genClass($chat__message_head)],
                [
                    genTagName(
                        'span',
                        [genClass($chat__message_meta)],
                        [`${senderName}${createdAt ? ` • ${createdAt}` : ''}`]
                    ),
                    ...(callableWallet
                        ? [
                              genTagName(
                                  'button',
                                  [
                                      genClass($chat__call_msg_btn),
                                      genAttr('type', 'button'),
                                      genAttr(
                                          'data-call-wallet',
                                          callableWallet
                                      ),
                                      genAttr(
                                          'aria-label',
                                          `${btnText} ${senderName}`
                                      ),
                                      genAttr(
                                          'title',
                                          `${btnText} ${senderName}`
                                      ),
                                  ],
                                  [btnText]
                              ),
                          ]
                        : []),
                    ...(isOwn
                        ? [
                              genTagName(
                                  'button',
                                  [
                                      genClass($chat__delete),
                                      genAttr('type', 'button'),
                                      genAttr('data-delete-id', id),
                                      genAttr('aria-label', 'Delete message'),
                                      genAttr('title', 'Delete message'),
                                  ],
                                  ['×']
                              ),
                          ]
                        : []),
                ]
            ),
            genTagName('div', [genClass($chat__message_body)], [body]),
            ...(attachments.length > 0
                ? [
                      genTagName('ul', [
                          genClass($chat__attachments),
                          genRef(MESSAGE_REF_ATTACHMENTS),
                      ]),
                  ]
                : []),
        ]
    );
};
