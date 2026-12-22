import type { TFunction } from 'i18next';

import {
    boopAnimation,
    type EmojiAnimation
} from '@/domain/entities/boopEmoji';
import {
    NOTIFICATION_TYPES,
    type NotificationRow
} from '@/repositories/notificationPersistenceRepository';
import { convertFileUrlToImageUrl } from '@/services/entityMediaService';
import {
    defaultEmojiName,
    defaultEmojiPreviewUrl,
    findDefaultEmoji
} from '@/shared/constants/vrchatDefaultEmojis';
import { hasGroupIdPrefix } from '@/shared/constants/vrchatIds';
import { extractFileId } from '@/shared/utils/fileUtils';
import {
    isNotificationExpired,
    isUnseenNotification
} from '@/shared/utils/notificationSeen';
import { isRecord } from '@/shared/utils/record';

const NOTIFICATION_TYPE_LABEL_PREFIX = 'view.notification.filters.';
const NOTIFICATION_TYPE_LABEL_KEY_OVERRIDES: Readonly<Record<string, string>> =
    Object.freeze({
        'invite.instance.contentGated': 'inviteInstanceContentGated'
    });

export function notificationTypeLabelKey(type: string): string {
    return `${NOTIFICATION_TYPE_LABEL_PREFIX}${
        NOTIFICATION_TYPE_LABEL_KEY_OVERRIDES[type] ?? type
    }`;
}

export type NotificationActor =
    | { kind: 'user'; id: string; name: string; imageUrl: string }
    | { kind: 'group'; id: string; name: string; imageUrl: string }
    | { kind: 'system'; name: string };

type NotificationViewModelContext = {
    location: string;
    worldName: string;
    groupName: string;
};

type NotificationViewModelLink = {
    href: string;
    text: string;
    internal: boolean;
};

export type NotificationViewModelEmoji =
    | {
          id: string;
          imageUrl: string;
          kind: 'custom' | 'default';
          animation?: EmojiAnimation;
          name: string;
      }
    | {
          id: string;
          imageUrl: '';
          kind: 'inventory';
          name: '';
          senderUserId: string;
      };

export type NotificationViewModel = {
    id: string;
    template: 'compact' | 'broadcast' | 'fallback';
    typeLabelKey: string;
    createdAt: string;
    actor: NotificationActor;
    headline: string;
    body: string;
    context: NotificationViewModelContext | null;
    emoji: NotificationViewModelEmoji | null;
    media: string;
    link: NotificationViewModelLink | null;
    unseen: boolean;
    expired: boolean;
};

export type NotificationViewModelOptions = {
    unknownLabel?: string;
    t: TFunction;
};

export function getNotificationBodyText(
    notification: NotificationRow | null | undefined,
    t: TFunction
): string {
    if (notification?.type === 'instance.closed') {
        return '';
    }
    const messageKey = notification?.details?.messageKey;
    if (typeof messageKey === 'string' && messageKey) {
        const params = notification?.details?.messageParams;
        return String(t(messageKey, isRecord(params) ? params : {}));
    }
    return text(notification?.message);
}

const BROADCAST_TYPES = new Set<string>([
    'group.announcement',
    'group.event.created',
    'group.event.starting'
]);
const GROUP_EVENT_TYPES = new Set<string>([
    'group.event.created',
    'group.event.starting'
]);
const INVITE_TYPES = new Set<string>([
    'invite',
    'requestInvite',
    'friendRequest',
    'ignoredFriendRequest',
    'inviteResponse',
    'requestInviteResponse'
]);
const PERSON_TYPES = new Set<string>(['boop', 'message']);
const SYSTEM_SENDER_NAME = 'VRChat';
const KNOWN_TYPES = new Set<string>(NOTIFICATION_TYPES);
const INTERNAL_LINK_SCHEMES = new Set<string>([
    'user',
    'group',
    'event',
    'world',
    'avatar'
]);

export function getNotificationLinkScheme(
    link: string | null | undefined
): string {
    const value = (link ?? '').trim();
    const separatorIndex = value.indexOf(':');
    if (separatorIndex <= 0) {
        return '';
    }
    return value.slice(0, separatorIndex).toLowerCase();
}

function notificationLinkIsInternal(link: string | null | undefined): boolean {
    return INTERNAL_LINK_SCHEMES.has(getNotificationLinkScheme(link));
}

function text(value: unknown): string {
    return typeof value === 'string'
        ? value.trim()
        : String(value ?? '').trim();
}

function firstText(...values: unknown[]): string {
    for (const value of values) {
        const normalized = text(value);
        if (normalized) {
            return normalized;
        }
    }
    return '';
}

function rawImageUrl(notification: NotificationRow): string {
    const imageUrl = firstText(
        notification.details?.imageUrl,
        notification.imageUrl,
        isGroupSender(notification) ? '' : notification.senderUserIcon
    );
    return imageUrl.startsWith('default_') ? '' : imageUrl;
}

function thumbnailUrl(imageUrl: string): string {
    return imageUrl ? convertFileUrlToImageUrl(imageUrl, 64) : '';
}

function eventResponseGroupId(notification: NotificationRow): string {
    const responses = Array.isArray(notification.responses)
        ? notification.responses
        : [];
    for (const response of responses) {
        if (response.type !== 'link') {
            continue;
        }
        const link = text(response.data);
        if (!link.startsWith('event:')) {
            continue;
        }
        const groupId = link.slice('event:'.length).split(',', 1)[0]?.trim();
        if (hasGroupIdPrefix(groupId)) {
            return groupId;
        }
    }
    return '';
}

function isGroupSender(notification: NotificationRow): boolean {
    const type = text(notification.type);
    return (
        hasGroupIdPrefix(text(notification.senderUserId)) ||
        type === 'event.announcement' ||
        type === 'groupChange' ||
        type.startsWith('group.') ||
        type.startsWith('moderation.')
    );
}

function groupActor(
    notification: NotificationRow
): Extract<NotificationActor, { kind: 'group' }> {
    const senderUserId = text(notification.senderUserId);
    return {
        kind: 'group',
        id: firstText(
            notification.data?.groupId,
            notification.data?.ownerId,
            notification.details?.groupId,
            eventResponseGroupId(notification),
            hasGroupIdPrefix(senderUserId) ? senderUserId : ''
        ),
        name: firstText(
            notification.data?.groupName,
            notification.data?.ownerName,
            notification.details?.groupName,
            notification.groupName,
            notification.senderUsername
        ),
        imageUrl: thumbnailUrl(rawImageUrl(notification))
    };
}

export function getNotificationGroupId(notification: NotificationRow) {
    return groupActor(notification).id;
}

function userActor(
    notification: NotificationRow,
    includeNotificationImage = true
): NotificationActor {
    return {
        kind: 'user',
        id: text(notification.senderUserId),
        name: firstText(
            notification.senderDisplayName,
            notification.details?.senderDisplayName,
            notification.data?.senderDisplayName,
            notification.senderUsername,
            notification.senderUserId
        ),
        imageUrl: thumbnailUrl(
            includeNotificationImage
                ? rawImageUrl(notification)
                : text(notification.senderUserIcon)
        )
    };
}

const LEGACY_BOOP_SUFFIX = /\b(?:booped you|boop)!\s+([a-z0-9_']+)$/i;

function defaultBoopId(value: string): string {
    const candidate = `default_${value.toLowerCase().replace(/^default_/, '')}`;
    return findDefaultEmoji(candidate)?.id ?? '';
}

function boopEmoji(
    notification: NotificationRow
): NotificationViewModelEmoji | null {
    const rawImage = firstText(
        notification.details?.imageUrl,
        notification.imageUrl
    );
    const explicitId = text(notification.details?.emojiId);
    const inventoryItemId = text(notification.details?.inventoryItemId);
    const legacyName =
        text(notification.message).match(LEGACY_BOOP_SUFFIX)?.[1] ?? '';
    const id = firstText(
        defaultBoopId(explicitId),
        explicitId,
        defaultBoopId(rawImage),
        rawImage.startsWith('default_') ? rawImage : '',
        !inventoryItemId
            ? defaultBoopId(legacyName) || extractFileId(rawImage)
            : ''
    );
    if (inventoryItemId && (!id || (!rawImage && !id.startsWith('default_')))) {
        return {
            id: inventoryItemId,
            imageUrl: '',
            kind: 'inventory',
            name: '',
            senderUserId: text(notification.senderUserId)
        };
    }
    if (!id) return null;
    if (id.startsWith('default_')) {
        return {
            id,
            imageUrl: defaultEmojiPreviewUrl(id),
            kind: 'default',
            name: defaultEmojiName(id)
        };
    }
    if (!rawImage) {
        return null;
    }
    return {
        id,
        imageUrl: thumbnailUrl(rawImage),
        animation: boopAnimation(notification.details),
        kind: 'custom',
        name: id
    };
}

function boopBody(
    notification: NotificationRow,
    emoji: NotificationViewModelEmoji | null
): string {
    const body = text(notification.message);
    if (emoji?.kind !== 'default') {
        return body;
    }
    const suffix = body.match(LEGACY_BOOP_SUFFIX)?.[1];
    return suffix && defaultBoopId(suffix) === emoji.id
        ? body.slice(0, -suffix.length).trimEnd()
        : body;
}

function buildLink(
    notification: NotificationRow,
    actor: NotificationActor
): NotificationViewModelLink | null {
    const href = text(notification.link);
    if (!href) {
        return null;
    }
    if (getNotificationLinkScheme(href) === 'user') {
        const targetId = href.slice(href.indexOf(':') + 1).trim();
        const actorId = actor.kind === 'system' ? '' : actor.id;
        if (targetId && targetId === actorId) {
            return null;
        }
    }
    return {
        href,
        text: firstText(notification.linkText, href),
        internal: notificationLinkIsInternal(href)
    };
}

function buildContext(
    notification: NotificationRow,
    includeGroupName: boolean
): NotificationViewModelContext | null {
    const location = firstText(
        notification.details?.worldId,
        notification.data?.worldId,
        notification.location
    );
    if (!location) {
        return null;
    }
    return {
        location,
        worldName: firstText(
            notification.details?.worldName,
            notification.worldName,
            notification.data?.worldName
        ),
        groupName: includeGroupName
            ? firstText(
                  notification.details?.groupName,
                  notification.data?.groupName,
                  notification.groupName
              )
            : ''
    };
}

function inviteBody(notification: NotificationRow): string {
    return firstText(
        notification.details?.inviteMessage,
        notification.details?.requestMessage,
        notification.details?.responseMessage,
        notification.inviteMessage,
        notification.requestMessage,
        notification.responseMessage
    );
}

export function toNotificationViewModel(
    notification: NotificationRow,
    { unknownLabel = '', t }: NotificationViewModelOptions
): NotificationViewModel {
    const body = getNotificationBodyText(notification, t);
    const type = text(notification.type);
    const base = {
        id: text(notification.id),
        typeLabelKey: notificationTypeLabelKey(type || 'unknown'),
        createdAt: firstText(notification.createdAt, notification.created_at),
        unseen: isUnseenNotification(notification),
        expired: isNotificationExpired(notification)
    };

    if (!type || !KNOWN_TYPES.has(type)) {
        const actor: NotificationActor = { kind: 'system', name: unknownLabel };
        return {
            ...base,
            template: 'fallback',
            actor,
            headline: '',
            body: firstText(body, notification.title),
            context: null,
            emoji: null,
            media: '',
            link: buildLink(notification, actor)
        };
    }

    if (BROADCAST_TYPES.has(type)) {
        const actor = groupActor(notification);
        const hasBanner = GROUP_EVENT_TYPES.has(type);
        return {
            ...base,
            template: 'broadcast',
            actor: hasBanner ? { ...actor, imageUrl: '' } : actor,
            headline: firstText(
                notification.data?.announcementTitle,
                notification.data?.title
            ),
            body,
            context: null,
            emoji: null,
            media: hasBanner ? rawImageUrl(notification) : '',
            link: null
        };
    }

    if (INVITE_TYPES.has(type)) {
        const actor = userActor(notification);
        return {
            ...base,
            template: 'compact',
            actor,
            headline: '',
            body: inviteBody(notification),
            context: buildContext(notification, false),
            emoji: null,
            media: '',
            link: buildLink(notification, actor)
        };
    }

    if (PERSON_TYPES.has(type)) {
        const actor = userActor(notification, type !== 'boop');
        const emoji = type === 'boop' ? boopEmoji(notification) : null;
        return {
            ...base,
            template: 'compact',
            actor,
            headline: '',
            body: type === 'boop' ? boopBody(notification, emoji) : body,
            context: buildContext(notification, true),
            emoji,
            media: '',
            link: buildLink(notification, actor)
        };
    }

    const group = isGroupSender(notification) ? groupActor(notification) : null;
    const actor: NotificationActor =
        group && (group.id || group.name)
            ? group
            : !group && text(notification.senderUserId)
              ? userActor(notification)
              : {
                    kind: 'system',
                    name: firstText(notification.title, SYSTEM_SENDER_NAME)
                };
    return {
        ...base,
        template: 'compact',
        actor,
        headline: '',
        body,
        context: buildContext(notification, true),
        emoji: null,
        media: '',
        link: buildLink(notification, actor)
    };
}
