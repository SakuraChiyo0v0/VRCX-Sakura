import type { FavoriteKind } from '@/domain/favorites/types';
import type {
    FavoriteBulkRemoveInput,
    FavoriteBulkRemoveResult
} from '@/platform/tauri/bindings';

import type { FavoriteGroupView, FavoriteItem } from './favoritesTypes';

export function favoriteCleanupCandidates(
    kind: FavoriteKind,
    {
        selectedGroup,
        isSearchActive,
        contentItems
    }: {
        selectedGroup: FavoriteGroupView | null;
        isSearchActive: boolean;
        contentItems: FavoriteItem[];
    }
) {
    if (isSearchActive || selectedGroup?.source !== 'remote') return [];
    return contentItems.filter(
        (item) =>
            item.kind === kind &&
            item.source === 'remote' &&
            item.groupKey === selectedGroup.key &&
            !item.isLoadingDetail &&
            ((kind === 'avatar' && item.isUnknownAvatar) ||
                (kind === 'world' && item.isDeleted && !item.isPrivate))
    );
}

export function buildFavoriteBulkRemoveInput({
    items,
    kind
}: {
    items: FavoriteItem[];
    kind: FavoriteKind;
}): FavoriteBulkRemoveInput {
    const batchItems = items.map((item) => {
        if (item.source === 'history') {
            throw new Error(
                'Favorite history entries cannot be removed as favorites.'
            );
        }
        return {
            key: item.key,
            source: item.source,
            entityId: item.id,
            groupId: item.source === 'local' ? Number(item.groupKey) : null
        };
    });
    return {
        kind,
        items: batchItems
    };
}

export function favoriteBulkRemoveSuccessfulKeys(
    result: FavoriteBulkRemoveResult
): Set<string> {
    return new Set(
        result.items
            .filter((item) => item.state === 'removed')
            .map((item) => item.key)
    );
}
