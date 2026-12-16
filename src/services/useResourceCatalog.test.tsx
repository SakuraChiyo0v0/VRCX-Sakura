// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
    commands,
    type CacheSnapshot,
    type WorldMapping
} from '@/platform/tauri/bindings';
import { datasetSyncService } from '@/services/datasetSyncService';

import { datasetStatusKey } from './useCollectorStatus';
import { LOCAL_STORE, useResourceCatalog } from './useResourceCatalog';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appDatasetSyncCacheStores: vi.fn(),
        appDatasetSyncCacheSnapshot: vi.fn(),
        appDatasetSyncRememberCacheWorlds: vi.fn(),
        assetBundleScanInventory: vi.fn()
    }
}));
vi.mock('@/services/datasetSyncService', () => ({
    datasetSyncService: { status: vi.fn() }
}));

const stores = [
    { id: 'a', label: 'Home', online: true, scannedAt: 120 },
    { id: 'b', label: 'Studio', online: true, scannedAt: 140 }
];
const inventory = { entries: [], skipped: 1 };
const first: CacheSnapshot = {
    store: stores[0],
    inventory,
    mappings: [],
    localRoot: null,
    cleanupToken: null
};
const mapping: WorldMapping = {
    directory: 'B0AB5102509D4590',
    version: '502a206b000000000000000013000000',
    worldId: 'wrld_00000000-0000-4000-8000-000000000001',
    name: 'Map',
    checkedAt: 300
};
const status = { target: 'db', phase: 'ready' } as Awaited<
    ReturnType<typeof datasetSyncService.status>
>;

function run() {
    const client = new QueryClient({
        defaultOptions: { queries: { retry: false, gcTime: 0 } }
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    return {
        client,
        ...renderHook((owner: string) => useResourceCatalog(owner), {
            initialProps: 'usr_one',
            wrapper
        })
    };
}

beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(datasetSyncService.status).mockResolvedValue(status);
    vi.mocked(commands.appDatasetSyncCacheStores).mockResolvedValue({
        workspace: 'x',
        stores
    });
    vi.mocked(commands.appDatasetSyncCacheSnapshot).mockImplementation(
        async (_owner, _ws, id) => ({
            ...first,
            store: stores.find((s) => s.id === id)!
        })
    );
    vi.mocked(commands.assetBundleScanInventory).mockResolvedValue({
        ...first,
        store: { ...first.store, id: LOCAL_STORE },
        localRoot: 'root',
        cleanupToken: 'root'
    });
});
afterEach(cleanup);

describe('store selection', () => {
    it('switches by store and keeps local scans and identifications on the device', async () => {
        const { result } = run();
        await waitFor(() =>
            expect(result.current.data?.store.label).toBe('Home')
        );
        expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
        act(() => result.current.select('b'));
        await waitFor(() =>
            expect(result.current.data?.store.label).toBe('Studio')
        );
        await act(() => result.current.remember([mapping]));
        expect(commands.appDatasetSyncRememberCacheWorlds).toHaveBeenCalledWith(
            'usr_one',
            'x',
            'b',
            [mapping]
        );
        act(() => result.current.select(LOCAL_STORE));
        expect(result.current.data).toBeUndefined();
        expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
        await act(() => result.current.refresh());
        await waitFor(() =>
            expect(result.current.data?.store.id).toBe(LOCAL_STORE)
        );
        await act(() => result.current.remember([mapping]));
        await waitFor(() =>
            expect(result.current.data?.mappings).toEqual([mapping])
        );
        expect(
            commands.appDatasetSyncRememberCacheWorlds
        ).toHaveBeenCalledTimes(1);
    });
    it('keeps read-only local mappings on the same root and discards them after a path change', async () => {
        const { result } = run();
        act(() => result.current.select(LOCAL_STORE));
        const scan = {
            ...first,
            store: { ...first.store, id: LOCAL_STORE },
            cleanupToken: null,
            localRoot: 'unc-one'
        };
        vi.mocked(commands.assetBundleScanInventory).mockResolvedValue(scan);
        await act(() => result.current.refresh());
        await waitFor(() =>
            expect(result.current.data?.localRoot).toBe('unc-one')
        );
        await act(() => result.current.remember([mapping]));
        await act(() => result.current.refresh());
        await waitFor(() =>
            expect(result.current.data?.mappings).toEqual([mapping])
        );
        const previous = result.current;
        vi.mocked(commands.assetBundleScanInventory).mockResolvedValue({
            ...scan,
            localRoot: 'unc-two'
        });
        await act(() => result.current.refresh());
        await waitFor(() => expect(result.current.data?.mappings).toEqual([]));
        await expect(previous.remember([mapping])).rejects.toThrow();
        expect(
            commands.appDatasetSyncRememberCacheWorlds
        ).not.toHaveBeenCalled();
    });
    it('retains the last good snapshot after disconnect but refuses to update it', async () => {
        const { result, client } = run();
        await waitFor(() => expect(result.current.data?.store.id).toBe('a'));
        act(() => {
            client.setQueryData(datasetStatusKey, {
                ...status,
                phase: 'paused'
            });
        });
        await waitFor(() => expect(result.current.stale).toBe(true));
        expect(result.current.data).toEqual(first);
        await expect(result.current.remember([mapping])).rejects.toThrow();
        expect(
            commands.appDatasetSyncRememberCacheWorlds
        ).not.toHaveBeenCalled();
        expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
    });
    it('does not mix owners, switched workspaces or a late response', async () => {
        const { result, rerender, client } = run();
        await waitFor(() =>
            expect(result.current.data?.store.label).toBe('Home')
        );
        const pending = Promise.withResolvers<CacheSnapshot>();
        vi.mocked(commands.appDatasetSyncCacheSnapshot).mockReturnValueOnce(
            pending.promise
        );
        act(() => result.current.select('b'));
        await waitFor(() =>
            expect(commands.appDatasetSyncCacheSnapshot).toHaveBeenCalledWith(
                'usr_one',
                'x',
                'b'
            )
        );
        vi.mocked(commands.appDatasetSyncCacheStores).mockResolvedValue({
            workspace: 'y',
            stores: []
        });
        rerender('usr_two');
        expect(result.current.data).toBeUndefined();
        await waitFor(() => expect(result.current.workspace).toBe('y'));
        await act(async () => {
            pending.resolve({ ...first, store: stores[1] });
            await pending.promise;
        });
        expect(result.current.data).toBeUndefined();
        act(() => {
            client.setQueryData(['resource-stores', 'usr_two', 'db'], {
                workspace: 'z',
                stores
            });
        });
        await waitFor(() =>
            expect(commands.appDatasetSyncCacheSnapshot).toHaveBeenCalledWith(
                'usr_two',
                'z',
                'a'
            )
        );
        expect(result.current.id).toBe('a');
    });
    it('never substitutes a local directory when the store is unreachable', async () => {
        vi.mocked(commands.appDatasetSyncCacheSnapshot).mockRejectedValue(
            new Error('unavailable')
        );
        const { result } = run();
        await waitFor(() => expect(result.current.failed).toBe(true));
        expect(result.current.data).toBeUndefined();
        expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
    });
});
