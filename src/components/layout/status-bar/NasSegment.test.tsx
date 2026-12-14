// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, act, waitFor } from '@testing-library/react';
import { afterEach, describe, it, expect, vi } from 'vitest';

import { useRuntimeStore } from '@/state/runtimeStore';

import { NasSegment } from './NasSegment';

const api = vi.hoisted(() => ({ status: vi.fn(), collectorStatus: vi.fn() }));
vi.mock('@/services/datasetSyncService', () => ({ datasetSyncService: api }));

const key = 'view.settings.integrations.dataset_sync.collector.';
const normal = {
    owner: 'usr_a',
    device: 'nas',
    managed: true,
    online: true,
    ready: true,
    pending: 0
};
function mount() {
    useRuntimeStore
        .getState()
        .setAuthBootstrap({ currentUserId: normal.owner });
    const client = new QueryClient();
    render(
        <QueryClientProvider client={client}>
            <NasSegment />
        </QueryClientProvider>
    );
    return client;
}
afterEach(() => {
    cleanup();
    useRuntimeStore.getState().resetRuntimeState();
    vi.resetAllMocks();
});
describe('NAS status bar', () => {
    it.each([
        ['active', {}, 'status-online'],
        ['ready', { managed: false }, 'bg-muted'],
        ['attention', { ready: false }, 'status-active'],
        ['return', { releasing: true }, 'status-active'],
        ['active', { pending: 2 }, 'status-active'],
        ['offline', { online: false }, 'status-busy'],
        ['unavailable', { online: false, blocker: 'database' }, 'status-active']
    ] as const)('shows %s for %o', async (message, overrides, color) => {
        api.status.mockResolvedValue({ target: 'test', phase: 'ready' });
        api.collectorStatus.mockResolvedValue({ ...normal, ...overrides });
        mount();
        const label = await screen.findByText(key + message);
        expect(
            label.parentElement?.previousElementSibling?.className
        ).toContain(color);
    });
    it('clears the previous account while loading the next one', async () => {
        api.status.mockResolvedValue({ target: 'test', phase: 'ready' });
        api.collectorStatus
            .mockResolvedValueOnce(normal)
            .mockResolvedValueOnce({
                ...normal,
                owner: 'usr_b',
                device: null,
                managed: false
            });
        mount();
        await screen.findByText(key + 'active');
        act(() =>
            useRuntimeStore
                .getState()
                .setAuthBootstrap({ currentUserId: 'usr_b' })
        );
        await waitFor(() =>
            expect(api.collectorStatus).toHaveBeenCalledWith('usr_b')
        );
        expect(screen.queryByText(key + 'managed')).toBeNull();
    });
    it('keeps the last mode but stops checking the collector while paused', async () => {
        api.status.mockResolvedValue({ target: 'test', phase: 'ready' });
        api.collectorStatus.mockResolvedValue(normal);
        const client = mount();
        await screen.findByText(key + 'active');
        act(() => {
            client.setQueryData(['dataset-sync', 'status'], {
                target: 'test',
                phase: 'paused'
            });
        });
        await screen.findByText(key + 'unavailable');
        await client.invalidateQueries({
            queryKey: ['dataset-sync', 'collector']
        });
        expect(api.collectorStatus).toHaveBeenCalledTimes(1);
    });
    it('removes green on a failed refresh and recovers', async () => {
        api.status.mockResolvedValue({ target: 'test', phase: 'ready' });
        api.collectorStatus
            .mockResolvedValueOnce(normal)
            .mockRejectedValueOnce(new Error('offline'))
            .mockResolvedValue(normal);
        const client = mount();
        await screen.findByText(key + 'active');
        await client.invalidateQueries();
        await screen.findByText(key + 'unavailable');
        await client.invalidateQueries();
        await screen.findByText(key + 'active');
    });
});
