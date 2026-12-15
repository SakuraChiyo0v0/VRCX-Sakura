import type { TFunction } from 'i18next';

import { FAVORITE_TRANSFER_RECOVERED_GROUP_NAME } from '@/domain/favorites/favoriteGroups';
import {
    buildFavoriteTargetsForFriend,
    type FavoriteFriend
} from '@/domain/favorites/friendFavoriteTargets';
import type { FavoriteGroupView } from '@/domain/favorites/types';
import { commands } from '@/platform/tauri/bindings';
import favoritePersistenceRepository from '@/repositories/favoritePersistenceRepository';
import vrchatFavoriteRepository from '@/repositories/vrchatFavoriteRepository';
import { toast } from '@/services/toastService';
import { isRecord } from '@/shared/utils/record';
import { useFavoriteStore } from '@/state/favoriteStore';
import { useModalStore } from '@/state/modalStore';
import { useRuntimeStore } from '@/state/runtimeStore';

async function moveFriendFavorite(
    friend: FavoriteFriend,
    previous: FavoriteGroupView,
    group: FavoriteGroupView,
    t: TFunction,
    sameAccount: () => boolean
) {
    const result = await commands.appFavoritesTransferSelection({
        batches: [
            {
                kind: 'friend',
                mode: 'move',
                source: { location: 'remote', group: previous.name },
                target: {
                    location: 'remote',
                    group: group.name,
                    favoriteType: 'friend'
                },
                items: [{ key: friend.id, entityId: friend.id, entity: null }]
            }
        ]
    });
    if (!sameAccount()) return;
    const item = result.items[0];
    const favorite = item?.remoteFavorite;
    const favorites = useFavoriteStore.getState();
    // Transfers invalidate the baseline. Only an open favorites page reloads
    // it, so reflect the returned record for menus on other pages too.
    if (
        favorites.currentUserId ===
        useRuntimeStore.getState().auth.currentUserId
    ) {
        if (
            isRecord(favorite) &&
            favorite.type === 'friend' &&
            favorite.favoriteId === friend.id &&
            Array.isArray(favorite.tags) &&
            favorite.tags[0]
        ) {
            favorites.addRemoteFavorite(favorite);
        } else if (
            item?.status === 'savedToLocalFallback' ||
            (item?.stage === 'saveLocalFallback' && result.remoteChanged)
        ) {
            favorites.removeRemoteFavorite(friend.id);
        }
    }
    switch (item?.status) {
        case 'moved':
            return;
        case 'restoredToSource':
            throw new Error(
                t('component.favorite_action_menu.toast.move_failed_restored')
            );
        case 'savedToLocalFallback':
            throw new Error(
                t(
                    'view.favorites.dynamic.saved_value_to_local_fallback_group',
                    {
                        value: 1,
                        value2: FAVORITE_TRANSFER_RECOVERED_GROUP_NAME
                    }
                )
            );
        default:
            throw new Error(
                item?.message ||
                    result.lastError ||
                    t('view.favorites.toast.failed_to_move_selected_favorites')
            );
    }
}

// A menu closes as soon as a group is chosen. Guard both entry points until
// the command finishes, including the confirmation step for online moves.
const pending = new Set<string>();

export async function quickAddFriendFavorite(
    friend: FavoriteFriend,
    group: FavoriteGroupView,
    t: TFunction
) {
    const { currentUserId, currentUserEndpoint } =
        useRuntimeStore.getState().auth;
    const key = JSON.stringify([
        currentUserId,
        currentUserEndpoint,
        friend.id,
        group.source === 'remote' ? 'remote' : group.key
    ]);
    if (!currentUserId || pending.has(key)) return;
    function sameAccount() {
        const auth = useRuntimeStore.getState().auth;
        return (
            auth.currentUserId === currentUserId &&
            auth.currentUserEndpoint === currentUserEndpoint
        );
    }
    function currentTarget() {
        const state = useFavoriteStore.getState();
        if (!sameAccount() || state.currentUserId !== currentUserId) return;
        return buildFavoriteTargetsForFriend(state, friend).find(
            ({ group: candidate }) =>
                candidate.source === group.source && candidate.key === group.key
        );
    }

    const target = currentTarget();
    if (!target || (target.action !== 'add' && target.action !== 'move'))
        return;
    pending.add(key);
    try {
        if (target.previous) {
            const confirmed = await useModalStore.getState().confirm({
                title: t('component.friend_favorite.move_title'),
                description: t('component.friend_favorite.move_description', {
                    friend: friend.displayName,
                    from: target.previous.label,
                    to: target.group.label
                }),
                confirmText: t('view.favorite.action.move'),
                cancelText: t('common.actions.cancel')
            });
            if (!confirmed.ok || !sameAccount()) return;
            const latest = currentTarget();
            if (
                !latest?.previous ||
                latest.previous.key !== target.previous.key ||
                latest.previous.name !== target.previous.name ||
                latest.group.name !== target.group.name
            ) {
                throw new Error(t('component.friend_favorite.changed'));
            }
            await moveFriendFavorite(
                friend,
                latest.previous,
                latest.group,
                t,
                sameAccount
            );
        } else if (group.source === 'local') {
            await favoritePersistenceRepository.addLocalFavorite({
                kind: 'friend',
                entityId: friend.id,
                groupId: Number(group.key)
            });
        } else {
            await vrchatFavoriteRepository.addFavorite({
                type: 'friend',
                favoriteId: friend.id,
                tags: target.group.name
            });
        }
        if (sameAccount()) {
            toast.add({
                type: 'success',
                title: t('component.friend_favorite.added', {
                    friend: friend.displayName,
                    group: target.group.label
                })
            });
        }
    } catch (error) {
        if (!sameAccount()) return;
        toast.add({
            type: 'error',
            title:
                error instanceof Error && error.message
                    ? error.message
                    : group.source === 'local'
                      ? t(
                            'component.favorite_action_menu.toast.failed_to_add_local_favorite'
                        )
                      : t(
                            'component.favorite_action_menu.toast.failed_to_add_favorite'
                        )
        });
    } finally {
        pending.delete(key);
    }
}
