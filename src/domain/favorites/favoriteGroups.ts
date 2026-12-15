import type {
    FavoriteGroup,
    FavoriteGroupMap,
    FavoriteGroupView,
    FavoriteKind,
    LocalFavoriteGroup
} from './types';

export const FAVORITE_TRANSFER_RECOVERED_GROUP_NAME = 'Recovered';

export function buildRemoteFavoriteGroups(
    kind: FavoriteKind,
    sourceGroups: readonly FavoriteGroup[]
): FavoriteGroupView[] {
    return sourceGroups.map((group) => {
        const key = String(group.key ?? '');
        return {
            source: 'remote',
            key,
            name: String(group.name ?? '') || key.split(':').pop() || '',
            type: String(group.type ?? '') || kind,
            label: String(group.displayName || group.name || key),
            count: Number(group.count) || 0,
            capacity: Number(group.capacity) || 0,
            visibility: String(group.visibility ?? '')
        };
    });
}

export function buildLocalFavoriteGroups(
    groups: readonly LocalFavoriteGroup[],
    source: FavoriteGroupMap
): FavoriteGroupView[] {
    return groups.map((group) => {
        const key = String(group.id);
        return {
            source: 'local',
            key,
            label: group.name,
            count: Array.isArray(source[key]) ? source[key].length : 0,
            visibility: ''
        };
    });
}

export function isFavoriteMoveTargetOverCapacity(
    target: FavoriteGroupView,
    additionalCount: number
): boolean {
    if (typeof target.capacity !== 'number' || target.capacity <= 0) {
        return false;
    }
    const currentCount = typeof target.count === 'number' ? target.count : 0;
    return currentCount + additionalCount > target.capacity;
}
