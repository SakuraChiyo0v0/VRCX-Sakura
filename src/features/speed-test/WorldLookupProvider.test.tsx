// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { commands } from '@/platform/tauri/bindings';
import { datasetSyncService } from '@/services/datasetSyncService';

import { WorldLookupProvider, useWorldLookup } from './WorldLookupProvider';

vi.mock('@/state/runtimeStore', () => {
    const state = { auth: { currentUserId: 'usr_one' } };
    return {
        useRuntimeStore: Object.assign(
            (select: (s: typeof state) => unknown) => select(state),
            { getState: () => state }
        )
    };
});

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appDatasetSyncCacheStores: vi.fn(),
        appDatasetSyncCacheSnapshot: vi.fn(),
        appWorldGet: vi.fn(),
        appGameLogRecentWorldIds: vi.fn(),
        assetBundleScanInventory: vi.fn()
    }
}));
vi.mock('@/services/datasetSyncService', () => ({
    datasetSyncService: { status: vi.fn() }
}));
beforeEach(() => vi.resetAllMocks());
afterEach(() => {
    cleanup();
    vi.useRealTimers();
});

it('keeps the selected store alive while the page is gone and releases it after completion', async () => {
    const stores = ['a', 'b'].map((id) => ({
        id,
        label: id,
        online: true,
        scannedAt: 120
    }));
    vi.mocked(datasetSyncService.status).mockResolvedValue({
        target: 'db',
        phase: 'ready'
    } as Awaited<ReturnType<typeof datasetSyncService.status>>);
    vi.mocked(commands.appDatasetSyncCacheStores).mockResolvedValue({
        workspace: 'x',
        stores
    });
    vi.mocked(commands.appDatasetSyncCacheSnapshot).mockImplementation(
        async (_owner, _workspace, id) => ({
            mappings: [],
            store: stores.find((s) => s.id === id)!,
            inventory: { entries: [], skipped: 0 },
            localRoot: null,
            cleanupToken: null
        })
    );
    const client = new QueryClient({
        defaultOptions: { queries: { retry: false, gcTime: 0 } }
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={client}>
            <WorldLookupProvider>{children}</WorldLookupProvider>
        </QueryClientProvider>
    );
    const reply = Promise.withResolvers<{ status: number; data: string }>();
    vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue([
        'wrld_00000000-0000-4000-8000-000000000001'
    ]);
    vi.mocked(commands.appWorldGet).mockReturnValue(reply.promise);
    const { result, unmount } = renderHook(useWorldLookup, { wrapper });
    expect(datasetSyncService.status).not.toHaveBeenCalled();
    expect(commands.appDatasetSyncCacheStores).not.toHaveBeenCalled();
    act(() => result.current.setVisible(true));
    await waitFor(() =>
        expect(result.current.catalog.data?.store.id).toBe('a')
    );
    act(() => result.current.catalog.select('b'));
    await waitFor(() =>
        expect(result.current.catalog.data?.store.id).toBe('b')
    );
    act(() => result.current.start());
    await waitFor(() => expect(commands.appWorldGet).toHaveBeenCalledTimes(1));
    act(() => result.current.setVisible(false));
    expect(result.current.busy).toBe(true);
    expect(result.current.catalog.id).toBe('b');
    await act(async () => {
        reply.resolve({ status: 404, data: '' });
        await reply.promise;
    });
    await waitFor(() => expect(result.current.busy).toBe(false));
    await waitFor(() =>
        expect(
            client.getQueryData(['shared-resources', 'usr_one', 'x', 'b'])
        ).toBeUndefined()
    );
    expect(result.current.catalog.owner).toBe('');
    expect(client.getQueryData(['resource-store', 'usr_one', 'x'])).toBe('b');
    act(() => result.current.setVisible(true));
    await waitFor(() =>
        expect(result.current.catalog.data?.store.id).toBe('b')
    );
    expect(result.current.status).toMatchObject({
        phase: 'done',
        checked: 1,
        total: 1
    });
    expect(commands.appWorldGet).toHaveBeenCalledTimes(1);
    expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
    unmount();
    client.clear();
});

it('keeps a completed local scan while away without continuing to poll the server', async () => {
    const client = new QueryClient({
        defaultOptions: { queries: { retry: false } }
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={client}>
            <WorldLookupProvider>{children}</WorldLookupProvider>
        </QueryClientProvider>
    );
    vi.mocked(datasetSyncService.status).mockResolvedValue({
        target: 'db',
        phase: 'ready'
    } as Awaited<ReturnType<typeof datasetSyncService.status>>);
    vi.mocked(commands.appDatasetSyncCacheStores).mockResolvedValue({
        workspace: 'x',
        stores: []
    });
    vi.mocked(commands.assetBundleScanInventory).mockResolvedValue({
        store: { id: '@local', label: '', online: true, scannedAt: 123 },
        localRoot: 'drive',
        cleanupToken: 'drive',
        inventory: { entries: [], skipped: 0 },
        mappings: []
    });
    vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue([]);
    const { result, unmount } = renderHook(useWorldLookup, { wrapper });
    act(() => result.current.setVisible(true));
    act(() => result.current.catalog.select('@local'));
    await act(async () => {
        await result.current.catalog.refresh();
    });
    await waitFor(() =>
        expect(result.current.catalog.data?.localRoot).toBe('drive')
    );
    await act(async () => result.current.start());
    await waitFor(() => expect(result.current.status?.phase).toBe('done'));
    vi.useFakeTimers();
    act(() => result.current.setVisible(false));
    vi.clearAllMocks();
    await act(() => vi.advanceTimersByTimeAsync(15 * 60_000));
    expect(datasetSyncService.status).not.toHaveBeenCalled();
    expect(commands.appDatasetSyncCacheStores).not.toHaveBeenCalled();
    act(() => result.current.setVisible(true));
    expect(result.current.catalog.data?.localRoot).toBe('drive');
    expect(result.current.status?.phase).toBe('done');
    expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
    unmount();
    client.clear();
});
