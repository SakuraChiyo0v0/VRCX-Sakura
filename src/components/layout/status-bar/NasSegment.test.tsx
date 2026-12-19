// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, act, waitFor } from '@testing-library/react';
import { afterEach, describe, it, expect, vi } from 'vitest';

import { useRuntimeStore } from '@/state/runtimeStore';

import { NasSegment } from './NasSegment';

const blink = vi.hoisted(() => vi.fn(() => ({ cancel: vi.fn() })));
vi.mock('@/lib/dimBlink', () => ({ dimBlink: blink }));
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
    blink.mockImplementation(() => ({ cancel: vi.fn() }));
});
describe('NAS status bar', () => {
    it('reads local counts on a cold start while the database is unavailable', async () => {
        useRuntimeStore
            .getState()
            .setTransportState({ websocketConnected: true });
        api.status.mockResolvedValue({ target: 'test', phase: 'error' });
        api.collectorStatus.mockResolvedValue({
            ...normal,
            online: false,
            ready: false,
            blocker: 'unreachable',
            localStandby: true,
            localBuffered: 17,
            localPending: 17
        });
        const client = mount();
        await screen.findByText(key + 'managed');
        expect(screen.queryByText(key + 'local')).toBeNull();
        expect(blink).not.toHaveBeenCalled();
        expect(screen.queryByText('17')).toBeNull();
        expect(screen.getByText(key + 'unavailable')).toBeTruthy();
        act(() =>
            useRuntimeStore
                .getState()
                .setTransportState({ websocketConnected: false })
        );
        expect(screen.getByText(key + 'at_risk')).toBeTruthy();
        expect(blink).toHaveBeenCalledTimes(1);
        expect(screen.queryByText('17')).toBeNull();
        api.collectorStatus.mockResolvedValue({
            ...normal,
            localStandby: true,
            localBuffered: 0,
            localPending: 0
        });
        api.status.mockResolvedValue({ target: 'test', phase: 'ready' });
        await client.invalidateQueries();
        await screen.findByText(key + 'active');
        expect(screen.queryByText('17')).toBeNull();
    });
    it.each([
        ['active', {}, 'status-online'],
        [
            'active',
            {
                localIsolated: 278,
                localStandby: true,
                localBuffered: 6,
                localPending: 0,
                gap: '2026-12-19T12:06:22Z / 2026-12-19T12:06:50Z'
            },
            'status-online'
        ],
        ['active', { localIsolated: 278, localPending: 1 }, 'status-active'],
        ['active', { gap: '2026-12-19T12:06:22Z / open' }, 'status-active'],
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
