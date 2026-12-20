// @vitest-environment jsdom
import { cleanup, renderHook } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import type { FavoriteGroupView, FavoriteItem } from './favoritesTypes';
import { useFavoritesBulkActions } from './useFavoritesBulkActions';

const mocks = vi.hoisted(() => ({
    auth: { currentUserId: 'usr_a', currentUserEndpoint: 'test' },
    confirm: vi.fn(),
    transfer: vi.fn(),
    remove: vi.fn(),
    notify: vi.fn()
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appFavoritesRemoveSelection: mocks.remove,
        appFavoritesTransferSelection: mocks.transfer
    }
}));
vi.mock('@/services/toastService', () => ({ toast: { add: mocks.notify } }));
vi.mock('@/state/modalStore', () => ({ useModalStore: () => mocks.confirm }));
vi.mock('@/state/runtimeStore', () => ({
    useRuntimeStore: Object.assign(() => mocks.auth.currentUserId, {
        getState: () => ({ auth: mocks.auth })
    })
}));
const unknown: FavoriteItem = {
    id: 'avtr_1',
    key: 'remote:g:avtr_1',
    kind: 'avatar',
    source: 'remote',
    groupKey: 'g',
    groupLabel: 'Recent',
    isUnknownAvatar: true
};
function setup(candidate: FavoriteItem = unknown) {
    const setSelectedKeys = vi.fn();
    const { result } = renderHook(() =>
        useFavoritesBulkActions({
            kind: candidate.kind,
            currentEndpoint: 'test',
            remoteGroups: [],
            localGroups: [],
            selectedGroupKey: 'g',
            selectedSource: 'remote',
            remoteFavoritesByObjectId: {},
            selectedContentItems: [
                {
                    ...unknown,
                    id: 'avtr_keep',
                    key: 'keep',
                    isUnknownAvatar: false
                }
            ],
            setSelectedKeys
        })
    );
    return {
        run: () => result.current.cleanInvalidFavorites([candidate]),
        move: (target: FavoriteGroupView) =>
            result.current.moveFavoriteCard(candidate, target),
        moveSelection: (target: FavoriteGroupView) =>
            result.current.bulkMoveSelection(target),
        setSelectedKeys
    };
}
afterEach(() => {
    cleanup();
    vi.clearAllMocks();
    mocks.auth.currentUserId = 'usr_a';
});
it('confirms before removing deleted worlds through the remote batch command', async () => {
    const world: FavoriteItem = {
        id: 'wrld_1',
        key: 'remote:g:wrld_1',
        kind: 'world',
        source: 'remote',
        groupKey: 'g',
        groupLabel: 'Group',
        isDeleted: true
    };
    const { run } = setup(world);
    mocks.confirm.mockResolvedValueOnce({ ok: true });
    mocks.remove.mockResolvedValueOnce({
        ownerUserId: 'usr_a',
        failed: 0,
        items: [{ key: world.key, state: 'removed' }]
    });
    await run();
    expect(mocks.confirm).toHaveBeenCalledWith(
        expect.objectContaining({
            destructive: true,
            description: 'sakura_world.cleanup_warning'
        })
    );
    expect(mocks.remove).toHaveBeenCalledWith({
        kind: 'world',
        items: [
            {
                key: world.key,
                source: 'remote',
                entityId: world.id,
                groupId: null
            }
        ]
    });
});
it('does not remove on cancellation or an account switch', async () => {
    const { run } = setup();
    mocks.confirm.mockResolvedValueOnce({ ok: false });
    await run();
    mocks.confirm.mockImplementationOnce(() => {
        mocks.auth.currentUserId = 'usr_b';
        return { ok: true };
    });
    await run();
    expect(mocks.remove).not.toHaveBeenCalled();
});
it('uses only cleanup candidates, reports errors and preserves selections on failure', async () => {
    const { run, setSelectedKeys } = setup();
    mocks.confirm.mockResolvedValueOnce({ ok: true });
    mocks.remove.mockRejectedValueOnce(new Error('offline'));
    await run();
    expect(mocks.remove).toHaveBeenCalledWith({
        kind: 'avatar',
        items: [
            {
                key: unknown.key,
                entityId: unknown.id,
                source: 'remote',
                groupId: null
            }
        ]
    });
    expect(mocks.notify).toHaveBeenCalledWith({
        type: 'error',
        title: 'offline'
    });
    expect(setSelectedKeys).not.toHaveBeenCalled();
});

const targetGroup: FavoriteGroupView = {
    key: 'target',
    source: 'local',
    label: 'Target'
};

const successfulTransfer = (item: FavoriteItem) => ({
    total: 1,
    succeeded: 1,
    failed: 0,
    localChanged: true,
    remoteChanged: true,
    items: [
        {
            key: item.key,
            entityId: item.id,
            status: 'moved' as const,
            stage: 'addLocal' as const,
            message: '',
            remoteFavorite: null,
            localAffected: 1
        }
    ],
    lastError: null
});

it.each(['friend', 'world', 'avatar'] as const)(
    'moves one %s card through the same transfer command and clears its selection',
    async (kind) => {
        const item: FavoriteItem = {
            ...unknown,
            id: `${kind}_1`,
            key: `remote:g:${kind}_1`,
            kind,
            title: 'Card title'
        };
        const { move, setSelectedKeys } = setup(item);
        mocks.transfer.mockResolvedValueOnce(successfulTransfer(item));

        await move(targetGroup);

        expect(mocks.transfer).toHaveBeenCalledTimes(1);
        expect(mocks.transfer).toHaveBeenCalledWith({
            batches: [
                {
                    kind,
                    mode: 'move',
                    source: { location: 'remote', group: 'g' },
                    target: {
                        location: 'local',
                        group: 'target',
                        favoriteType: null
                    },
                    items: [
                        {
                            key: item.key,
                            entityId: item.id,
                            entity: item.seedData ?? null
                        }
                    ]
                }
            ]
        });
        expect(setSelectedKeys).toHaveBeenCalledTimes(1);
        const update = setSelectedKeys.mock.calls[0]?.[0];
        expect(typeof update).toBe('function');
        expect(update([item.key, 'keep'])).toEqual(['keep']);
        expect(mocks.notify).toHaveBeenCalledWith({
            type: 'success',
            title: 'view.favorites.dynamic.moved_value_favorites'
        });
    }
);

it('reports a rejected transfer and keeps the selection for retry', async () => {
    const { move, setSelectedKeys } = setup();
    mocks.transfer.mockRejectedValueOnce(new Error('offline'));

    await move(targetGroup);

    expect(setSelectedKeys).not.toHaveBeenCalled();
    expect(mocks.notify).toHaveBeenCalledWith({
        type: 'error',
        title: 'view.favorites.dynamic.transferred_value_value_failed'
    });
});

it('reports a failed item and only clears successful keys', async () => {
    const { move, setSelectedKeys } = setup();
    mocks.transfer.mockResolvedValueOnce({
        ...successfulTransfer(unknown),
        succeeded: 0,
        failed: 1,
        items: [
            {
                key: unknown.key,
                entityId: unknown.id,
                status: 'failed',
                stage: 'addLocal',
                message: 'Favorite limit reached',
                remoteFavorite: null,
                localAffected: 0
            }
        ]
    });

    await move(targetGroup);

    expect(setSelectedKeys).not.toHaveBeenCalled();
    expect(mocks.notify).toHaveBeenCalledWith({
        type: 'error',
        title: 'view.favorites.dynamic.transferred_value_value_failed',
        description: 'avtr_1 [addLocal]: Favorite limit reached'
    });
});

it('keeps bulk selection moves on the same transfer path', async () => {
    const { moveSelection, setSelectedKeys } = setup();
    mocks.transfer.mockResolvedValueOnce({
        ...successfulTransfer(unknown),
        succeeded: 1,
        items: [
            {
                ...successfulTransfer(unknown).items[0],
                key: 'keep',
                entityId: 'avtr_keep'
            }
        ]
    });

    await moveSelection(targetGroup);

    expect(mocks.transfer).toHaveBeenCalledWith(
        expect.objectContaining({
            batches: [
                expect.objectContaining({
                    kind: 'avatar',
                    mode: 'move',
                    items: [
                        expect.objectContaining({
                            key: 'keep',
                            entityId: 'avtr_keep'
                        })
                    ]
                })
            ]
        })
    );
    const update = setSelectedKeys.mock.calls[0]?.[0];
    expect(typeof update).toBe('function');
    expect(update(['keep', 'another'])).toEqual(['another']);
});
