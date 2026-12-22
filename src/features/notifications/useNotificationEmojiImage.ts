import { useQuery } from '@tanstack/react-query';

import { useEmojiPreview } from '@/components/media/useEmojiPreview';
import { boopAnimation } from '@/domain/entities/boopEmoji';
import { resolveInventoryImageUrl } from '@/domain/entities/inventory';
import { entityQueryPolicies, queryKeys } from '@/lib/entityQueryCache';
import vrchatMediaRepository from '@/repositories/vrchatMediaRepository';
import {
    convertFileUrlToImageUrl,
    defaultBoopPreviewSrc
} from '@/services/entityMediaService';
import { useRuntimeStore } from '@/state/runtimeStore';

import type { NotificationViewModelEmoji } from './notificationViewModel';

export function useNotificationEmojiImage(emoji: NotificationViewModelEmoji) {
    const endpoint = useRuntimeStore((state) => state.auth.currentUserEndpoint);
    const inventoryId = emoji.kind === 'inventory' ? emoji.id : '';
    const userId = emoji.kind === 'inventory' ? emoji.senderUserId : '';

    const itemQuery = useQuery({
        queryKey: queryKeys.boopEmoji(userId, inventoryId, endpoint),
        queryFn: () =>
            vrchatMediaRepository.getUserInventoryItem({ userId, inventoryId }),
        enabled: Boolean(userId && inventoryId),
        ...entityQueryPolicies.boopEmojiLookup
    });

    const item = itemQuery.data?.json;
    const imageUrl =
        emoji.kind === 'default'
            ? defaultBoopPreviewSrc(emoji.id, emoji.imageUrl)
            : emoji.kind === 'custom'
              ? emoji.imageUrl
              : item
                ? convertFileUrlToImageUrl(resolveInventoryImageUrl(item), 64)
                : '';
    const animation =
        emoji.kind === 'inventory'
            ? boopAnimation(item?.metadata)
            : emoji.animation;
    return useEmojiPreview(imageUrl, animation, emoji.kind !== 'default');
}
