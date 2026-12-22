import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
    buildFavoriteTargetsForFriend,
    favoriteFriendFromRow
} from '@/domain/favorites/friendFavoriteTargets';
import type { FavoriteGroupView } from '@/domain/favorites/types';
import i18n from '@/services/i18nService';
import { useFavoriteStore } from '@/state/favoriteStore';
import { useModalStore } from '@/state/modalStore';
import { useRuntimeStore } from '@/state/runtimeStore';

import { quickAddFriendFavorite } from './quickFriendFavoriteService';

const mocks = vi.hoisted(() => ({
    invoke: vi.fn(),
    toast: vi.fn()
}));
vi.mock('@/platform/tauri/generatedInvoke', () => ({ invoke: mocks.invoke }));
vi.mock('@/services/toastService', () => ({ toast: { add: mocks.toast } }));

const owner = 'usr_owner';
const friend = favoriteFriendFromRow({ id: 'usr_fern', displayName: 'Fern' });
const target: FavoriteGroupView = {
    source: 'remote',
    key: 'friend:group_1',
    label: 'Party'
};
const local: FavoriteGroupView = { source: 'local', key: '42', label: 'Party' };
const add = (group = target) => quickAddFriendFavorite(friend, group, i18n.t);

function favorite(tag: string) {
    return {
        id: 'fav_' + tag,
        type: 'friend',
        favoriteId: friend.id,
        tags: [tag]
    };
}

function setAccount(currentUserId: string) {
    useRuntimeStore.setState((s) => ({
        auth: { ...s.auth, currentUserId, currentUserEndpoint: 'vrchat.com' }
    }));
}

beforeEach(() => {
    vi.resetAllMocks();
    setAccount(owner);
    useFavoriteStore.getState().setFavoritesSnapshot({
        currentUserId: owner,
        favoriteFriendGroups: [
            {
                key: 'friend:group_0',
                name: 'group_0',
                displayName: 'Games',
                capacity: 150
            },
            {
                key: target.key,
                name: 'group_1',
                displayName: target.label,
                capacity: 1
            }
        ],
        localFriendFavoriteGroups: [
            { id: 42, name: local.label, kind: 'friend', shared: false },
            { id: 43, name: 'Photos', kind: 'friend', shared: false }
        ],
        localFriendFavorites: { 43: [friend.id] }
    });
});

afterEach(() => {
    vi.restoreAllMocks();
    useFavoriteStore.getState().resetFavorites();
    useRuntimeStore.setState(useRuntimeStore.getInitialState());
});

describe('quick friend favorites', () => {
    it('uses the VRChat tag, not the label, and suppresses concurrent duplicates', async () => {
        mocks.invoke.mockResolvedValue({
            status: 200,
            data: JSON.stringify(favorite('group_1'))
        });
        await Promise.all([add(), add()]);
        expect(mocks.invoke).toHaveBeenCalledExactlyOnceWith(
            'app__vrchat_favorite_add',
            {
                input: {
                    type: 'friend',
                    favoriteId: friend.id,
                    tags: 'group_1'
                }
            },
            undefined
        );
        expect(mocks.toast).toHaveBeenCalledWith(
            expect.objectContaining({ type: 'success' })
        );
    });

    it('adds to another local group without moving online or removing another membership', async () => {
        useFavoriteStore.getState().addRemoteFavorite(favorite('group_0'));
        mocks.invoke.mockResolvedValue(1);
        await add(local);
        expect(mocks.invoke).toHaveBeenCalledExactlyOnceWith(
            'app__local_favorite_add',
            { input: { kind: 'friend', entityId: friend.id, groupId: 42 } },
            undefined
        );
        expect(useFavoriteStore.getState().localFriendFavorites[43]).toEqual([
            friend.id
        ]);
    });

    it('rejects duplicates, full and missing groups, unavailable snapshots and the current user', async () => {
        useFavoriteStore.getState().addRemoteFavorite(favorite('group_1'));
        await add();
        await add({ ...local, key: '43' });
        await add({ ...local, key: '404' });
        await quickAddFriendFavorite({ ...friend, id: owner }, local, i18n.t);
        await quickAddFriendFavorite(
            { ...friend, id: 'usr_other' },
            target,
            i18n.t
        );
        useFavoriteStore.getState().setFavoritesLoading(owner);
        await add(local);
        expect(mocks.invoke).not.toHaveBeenCalled();
    });

    it('offers only local groups for non-friends and never guesses an unknown online source', () => {
        const state = useFavoriteStore.getState();
        expect(
            buildFavoriteTargetsForFriend(state, {
                ...friend,
                localOnly: true
            }).map(({ group }) => group.key)
        ).toEqual(['42', '43']);
        state.addRemoteFavorite(favorite('group_unknown'));
        expect(
            buildFavoriteTargetsForFriend(
                useFavoriteStore.getState(),
                friend
            ).map(({ action }) => action)
        ).toEqual(['unavailable', 'unavailable', 'add', 'present']);
    });

    it('asks before moving and does not mutate when cancelled', async () => {
        useFavoriteStore.getState().addRemoteFavorite(favorite('group_0'));
        const confirm = vi
            .spyOn(useModalStore.getState(), 'confirm')
            .mockResolvedValue({ ok: false, reason: 'cancel' });
        await add();
        expect(confirm.mock.calls[0]?.[0]?.description).toMatch(
            /Fern.*Games.*Party/
        );
        expect(mocks.invoke).not.toHaveBeenCalled();
    });

    it.each(['account', 'group', 'full'])(
        'rechecks %s after confirmation',
        async (change) => {
            useFavoriteStore.getState().addRemoteFavorite(favorite('group_0'));
            vi.spyOn(useModalStore.getState(), 'confirm').mockImplementation(
                async () => {
                    if (change === 'account') setAccount('usr_other');
                    if (change === 'group')
                        useFavoriteStore
                            .getState()
                            .removeRemoteFavorite(friend.id);
                    if (change === 'full')
                        useFavoriteStore.getState().addRemoteFavorite({
                            ...favorite('group_1'),
                            favoriteId: 'usr_other'
                        });
                    return { ok: true, reason: 'ok' };
                }
            );
            await add();
            expect(mocks.invoke).not.toHaveBeenCalled();
        }
    );

    it.each(['moved', 'restoredToSource', 'savedToLocalFallback', 'failed'])(
        'uses one recoverable transfer and reflects the actual result: %s',
        async (status) => {
            useFavoriteStore.getState().addRemoteFavorite(favorite('group_0'));
            vi.spyOn(useModalStore.getState(), 'confirm').mockResolvedValue({
                ok: true,
                reason: 'ok'
            });
            const remoteFavorite =
                status === 'moved'
                    ? favorite('group_1')
                    : status === 'restoredToSource'
                      ? favorite('group_0')
                      : null;
            mocks.invoke.mockResolvedValue({
                remoteChanged: status !== 'failed',
                items: [
                    {
                        status,
                        remoteFavorite,
                        stage:
                            status === 'failed' ? 'deleteRemote' : 'addRemote'
                    }
                ]
            });
            await add();
            expect(mocks.invoke).toHaveBeenCalledExactlyOnceWith(
                'app__favorites_transfer_selection',
                {
                    input: {
                        batches: [
                            {
                                mode: 'move',
                                kind: 'friend',
                                source: {
                                    location: 'remote',
                                    group: 'group_0'
                                },
                                target: {
                                    location: 'remote',
                                    group: 'group_1',
                                    favoriteType: 'friend'
                                },
                                items: [
                                    {
                                        key: friend.id,
                                        entityId: friend.id,
                                        entity: null
                                    }
                                ]
                            }
                        ]
                    }
                },
                undefined
            );
            const saved =
                useFavoriteStore.getState().remoteFavoritesByObjectId[
                    friend.id
                ];
            expect(saved?.tags?.[0]).toBe(
                status === 'moved'
                    ? 'group_1'
                    : status === 'savedToLocalFallback'
                      ? undefined
                      : 'group_0'
            );
            expect(mocks.toast).toHaveBeenCalledWith(
                expect.objectContaining({
                    type: status === 'moved' ? 'success' : 'error'
                })
            );
            if (status === 'savedToLocalFallback') {
                expect(mocks.toast.mock.calls[0][0].title).toContain(
                    'Recovered'
                );
            }
        }
    );

    it('reports failed writes without a false checkmark and allows a retry', async () => {
        mocks.invoke
            .mockRejectedValueOnce(new Error('offline'))
            .mockResolvedValueOnce(1);
        await add(local);
        expect(mocks.toast).toHaveBeenCalledWith({
            type: 'error',
            title: 'offline'
        });
        expect(useFavoriteStore.getState().localFriendFavorites[42]).toEqual(
            []
        );
        await add(local);
        expect(mocks.invoke).toHaveBeenCalledTimes(2);
        expect(mocks.toast).toHaveBeenLastCalledWith(
            expect.objectContaining({ type: 'success' })
        );
    });
});
