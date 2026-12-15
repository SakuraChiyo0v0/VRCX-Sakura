import {
    buildLocalFavoriteGroups,
    buildRemoteFavoriteGroups,
    isFavoriteMoveTargetOverCapacity
} from './favoriteGroups';
import type { FavoriteGroupView, FavoriteStoreState } from './types';

export type FavoriteFriend = {
    id: string;
    displayName: string;
    localOnly: boolean;
};

export function favoriteFriendFromRow(row: {
    id?: string;
    displayName?: string;
    username?: string;
    isFriend?: unknown;
}): FavoriteFriend {
    const id = row.id?.trim() ?? '';
    return {
        id,
        displayName: row.displayName || row.username || id,
        localOnly: row.isFriend === false
    };
}

export type FriendFavoriteTarget = {
    group: FavoriteGroupView;
    action: 'add' | 'move' | 'present' | 'full' | 'unavailable';
    previous?: FavoriteGroupView;
};

export function buildFavoriteTargetsForFriend(
    state: FavoriteStoreState,
    friend: FavoriteFriend
): FriendFavoriteTarget[] {
    if (
        state.loadStatus !== 'ready' ||
        !friend.id ||
        friend.id === state.currentUserId
    ) {
        return [];
    }
    const remote = friend.localOnly
        ? []
        : buildRemoteFavoriteGroups('friend', state.favoriteFriendGroups);
    const local = buildLocalFavoriteGroups(
        state.localFriendFavoriteGroups,
        state.localFriendFavorites
    );
    const record = state.remoteFavoritesByObjectId[friend.id];
    const previous = remote.find(
        (group) =>
            state.groupedFavoriteFriendIdsByGroupKey[group.key]?.includes(
                friend.id
            ) ||
            record?.$groupKey === group.key ||
            record?.tags?.[0] === group.name
    );
    const unknownSource =
        !previous && (record || state.favoriteFriendIds.includes(friend.id));
    return [
        ...remote.map((group): FriendFavoriteTarget => {
            if (group === previous) return { group, action: 'present' };
            if (isFavoriteMoveTargetOverCapacity(group, 1)) {
                return { group, action: 'full' };
            }
            if (unknownSource || !group.name || !group.key) {
                return { group, action: 'unavailable' };
            }
            return previous
                ? { group, action: 'move', previous }
                : { group, action: 'add' };
        }),
        ...local.map((group): FriendFavoriteTarget => ({
            group,
            action: state.localFriendFavorites[group.key]?.includes(friend.id)
                ? 'present'
                : 'add'
        }))
    ];
}
