import { isFavoriteMoveTargetOverCapacity } from '@/domain/favorites/favoriteGroups';
import type { FavoriteRecord } from '@/domain/favorites/types';
import type { FavoriteKind } from '@/domain/favorites/types';
import type {
    FavoriteTransferInput,
    FavoriteTransferItemResult,
    FavoriteTransferItemStatus,
    FavoriteTransferLocation,
    FavoriteTransferMode
} from '@/platform/tauri/bindings';

import { favoriteGroupType, normalizeFavoriteEntityId } from './favoritesItems';
import type {
    FavoriteGroupView,
    FavoriteItem,
    FavoriteSource
} from './favoritesTypes';

export {
    FAVORITE_TRANSFER_RECOVERED_GROUP_NAME,
    isFavoriteMoveTargetOverCapacity
} from '@/domain/favorites/favoriteGroups';

type BuildFavoriteTransferTargetsInput = {
    remoteGroups: FavoriteGroupView[];
    localGroups: FavoriteGroupView[];
    selectedSource: FavoriteSource;
    selectedGroupKey: string;
};

type BuildFavoriteTransferInputOptions = {
    kind: FavoriteKind;
    mode?: FavoriteTransferMode;
    sourceGroup: FavoriteGroupView;
    targetGroup: FavoriteGroupView;
    selectedItems: FavoriteItem[];
};

type BuildFavoriteTransferFailureDescriptionInput = {
    results: FavoriteTransferItemResult[];
    selectedItems: FavoriteItem[];
    fallbackMessage: string;
    maxItems?: number;
};

export type FavoriteTransferStatusSummary = {
    succeeded: number;
    skippedAlreadyPresent: number;
    restoredToSource: number;
    savedToLocalFallback: number;
    targetAddedSourceDeleteFailed: number;
    failed: number;
};

function favoriteTransferLocation(
    source: FavoriteSource
): FavoriteTransferLocation {
    if (source === 'remote') {
        return 'remote';
    }
    return 'local';
}

function remoteGroupName(group: FavoriteGroupView): string {
    return (
        normalizeFavoriteEntityId(group.name) ||
        normalizeFavoriteEntityId(group.key).split(':').pop() ||
        ''
    );
}

function transferGroupName(group: FavoriteGroupView): string {
    return group.source === 'remote'
        ? remoteGroupName(group)
        : normalizeFavoriteEntityId(group.key);
}

function buildTransferItem(item: FavoriteItem) {
    return {
        key: item.key,
        entityId: item.id,
        entity: item.seedData ?? null
    };
}

export function buildFavoriteTransferSuccessfulKeys(
    results: FavoriteTransferItemResult[]
): Set<string> {
    return new Set(
        results
            .filter((result) => result.status !== 'failed')
            .map((result) => result.key)
            .filter(Boolean)
    );
}

export function buildFavoriteTransferFailureDescription({
    results,
    selectedItems,
    fallbackMessage,
    maxItems = 5
}: BuildFavoriteTransferFailureDescriptionInput): string {
    const itemsByKey = new Map(selectedItems.map((item) => [item.key, item]));
    return results
        .filter((result) => result.status === 'failed')
        .slice(0, maxItems)
        .map((result) => {
            const item = itemsByKey.get(result.key);
            const label = item?.title || result.entityId || result.key;
            const message = result.message || fallbackMessage;
            return `${label} [${result.stage}]: ${message}`;
        })
        .join('\n');
}

function favoriteItemSourceGroupBatchKey(item: FavoriteItem): string {
    return `${item.source}:${item.groupKey ?? ''}`;
}

export function groupFavoriteItemsBySourceGroup(
    items: FavoriteItem[]
): FavoriteItem[][] {
    const buckets = new Map<string, FavoriteItem[]>();
    for (const item of items) {
        const batchKey = favoriteItemSourceGroupBatchKey(item);
        const bucket = buckets.get(batchKey);
        if (bucket) {
            bucket.push(item);
        } else {
            buckets.set(batchKey, [item]);
        }
    }
    return Array.from(buckets.values());
}

export function resolveFavoriteSourceGroup({
    item,
    remoteGroups,
    localGroups
}: {
    item: FavoriteItem;
    remoteGroups: FavoriteGroupView[];
    localGroups: FavoriteGroupView[];
}): FavoriteGroupView {
    const candidates = item.source === 'remote' ? remoteGroups : localGroups;
    const matched = candidates.find((group) => group.key === item.groupKey);
    if (matched) {
        return matched;
    }
    return {
        key: item.groupKey || '',
        source: item.source,
        label: item.groupLabel || item.groupKey || ''
    };
}

export function buildFavoriteTransferTargets({
    remoteGroups,
    localGroups,
    selectedSource,
    selectedGroupKey
}: BuildFavoriteTransferTargetsInput): FavoriteGroupView[] {
    return [...remoteGroups, ...localGroups].filter(
        (group) =>
            group.source !== 'history' &&
            !(group.source === selectedSource && group.key === selectedGroupKey)
    );
}

export function buildFavoriteTransferInput({
    kind,
    mode = 'move',
    sourceGroup,
    targetGroup,
    selectedItems
}: BuildFavoriteTransferInputOptions): FavoriteTransferInput {
    return {
        kind,
        mode,
        source: {
            location: favoriteTransferLocation(sourceGroup.source),
            group: transferGroupName(sourceGroup)
        },
        target: {
            location: favoriteTransferLocation(targetGroup.source),
            group: transferGroupName(targetGroup),
            favoriteType:
                targetGroup.source === 'remote'
                    ? favoriteGroupType(kind, targetGroup)
                    : null
        },
        items: selectedItems.map((item) => buildTransferItem(item))
    };
}

export function selectedItemsHaveOnlineFavoriteConflict({
    selectedItems,
    selectedSource,
    selectedGroupKey,
    remoteFavoritesByObjectId
}: {
    selectedItems: FavoriteItem[];
    selectedSource: FavoriteSource;
    selectedGroupKey: string;
    remoteFavoritesByObjectId: Record<string, FavoriteRecord | undefined>;
}): boolean {
    return selectedItems.some((item) => {
        const remoteFavorite = remoteFavoritesByObjectId[item.id];
        if (!remoteFavorite) {
            return false;
        }
        if (selectedSource === 'remote' && item.groupKey === selectedGroupKey) {
            return false;
        }
        return true;
    });
}

export function filterFavoriteTransferTargetsForOnlineUniqueness({
    targets,
    hasOnlineConflict
}: {
    targets: FavoriteGroupView[];
    hasOnlineConflict: boolean;
}): FavoriteGroupView[] {
    if (!hasOnlineConflict) {
        return targets;
    }
    return targets.filter((target) => target.source !== 'remote');
}

export function buildFavoriteCopyTargets({
    remoteGroups,
    localGroups,
    selectedSource,
    selectedGroupKey,
    selectedItems,
    remoteFavoritesByObjectId
}: BuildFavoriteTransferTargetsInput & {
    selectedItems: FavoriteItem[];
    remoteFavoritesByObjectId: Record<string, FavoriteRecord | undefined>;
}): FavoriteGroupView[] {
    const baseTargets = buildFavoriteTransferTargets({
        remoteGroups,
        localGroups,
        selectedSource,
        selectedGroupKey
    });
    const hasOnlineConflict =
        selectedSource === 'remote' ||
        selectedItemsHaveOnlineFavoriteConflict({
            selectedItems,
            selectedSource,
            selectedGroupKey,
            remoteFavoritesByObjectId
        });
    return filterFavoriteTransferTargetsForOnlineUniqueness({
        targets: baseTargets,
        hasOnlineConflict
    });
}

export function buildFavoriteMoveTargets({
    remoteGroups,
    localGroups,
    selectedSource,
    selectedGroupKey,
    selectedItems,
    remoteFavoritesByObjectId
}: BuildFavoriteTransferTargetsInput & {
    selectedItems: FavoriteItem[];
    remoteFavoritesByObjectId: Record<string, FavoriteRecord | undefined>;
}): FavoriteGroupView[] {
    const baseTargets = buildFavoriteTransferTargets({
        remoteGroups,
        localGroups,
        selectedSource,
        selectedGroupKey
    });
    const hasOnlineConflict = selectedItemsHaveOnlineFavoriteConflict({
        selectedItems,
        selectedSource,
        selectedGroupKey,
        remoteFavoritesByObjectId
    });
    return filterFavoriteTransferTargetsForOnlineUniqueness({
        targets: baseTargets,
        hasOnlineConflict
    });
}

export type FavoriteCardDropAction =
    | 'move'
    | 'present'
    | 'full'
    | 'unavailable';

export function resolveFavoriteCardDropAction({
    item,
    targetGroup,
    remoteGroups,
    localGroups,
    remoteFavoritesByObjectId
}: {
    item: FavoriteItem;
    targetGroup: FavoriteGroupView;
    remoteGroups: FavoriteGroupView[];
    localGroups: FavoriteGroupView[];
    remoteFavoritesByObjectId: Record<string, FavoriteRecord | undefined>;
}): FavoriteCardDropAction {
    const sourceGroup = resolveFavoriteSourceGroup({
        item,
        remoteGroups,
        localGroups
    });
    if (
        sourceGroup.source === targetGroup.source &&
        sourceGroup.key === targetGroup.key
    ) {
        return 'present';
    }
    if (targetGroup.source === 'history') {
        return 'unavailable';
    }
    const targets = buildFavoriteMoveTargets({
        remoteGroups,
        localGroups,
        selectedSource: item.source,
        selectedGroupKey: item.groupKey || '',
        selectedItems: [item],
        remoteFavoritesByObjectId
    });
    if (
        !targets.some(
            (target) =>
                target.source === targetGroup.source &&
                target.key === targetGroup.key
        )
    ) {
        return 'unavailable';
    }
    return isFavoriteMoveTargetOverCapacity(targetGroup, 1) ? 'full' : 'move';
}

const FAVORITE_TRANSFER_SUCCESS_STATUSES = new Set<FavoriteTransferItemStatus>([
    'moved',
    'copied'
]);

export function summarizeFavoriteTransferStatuses(
    results: FavoriteTransferItemResult[]
): FavoriteTransferStatusSummary {
    const summary: FavoriteTransferStatusSummary = {
        succeeded: 0,
        skippedAlreadyPresent: 0,
        restoredToSource: 0,
        savedToLocalFallback: 0,
        targetAddedSourceDeleteFailed: 0,
        failed: 0
    };
    for (const result of results) {
        if (FAVORITE_TRANSFER_SUCCESS_STATUSES.has(result.status)) {
            summary.succeeded += 1;
        } else if (result.status === 'skippedAlreadyPresent') {
            summary.skippedAlreadyPresent += 1;
        } else if (result.status === 'restoredToSource') {
            summary.restoredToSource += 1;
        } else if (result.status === 'savedToLocalFallback') {
            summary.savedToLocalFallback += 1;
        } else if (result.status === 'targetAddedSourceDeleteFailed') {
            summary.targetAddedSourceDeleteFailed += 1;
        } else if (result.status === 'failed') {
            summary.failed += 1;
        }
    }
    return summary;
}
