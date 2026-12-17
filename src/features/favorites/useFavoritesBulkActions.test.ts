// @vitest-environment jsdom
import { cleanup, renderHook } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import type { FavoriteItem } from './favoritesTypes';
import { useFavoritesBulkActions } from './useFavoritesBulkActions';

const mocks = vi.hoisted(() => ({
    auth: { currentUserId: 'usr_a', currentUserEndpoint: 'test' },
    confirm: vi.fn(),
    remove: vi.fn(),
    notify: vi.fn()
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appFavoritesRemoveSelection: mocks.remove }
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
