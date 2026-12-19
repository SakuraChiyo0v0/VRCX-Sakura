// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor,
    within
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type {
    CollectorStatus,
    DatasetSyncStatus
} from '@/services/datasetSyncService';
import {
    collectorGap,
    collectorGapSeconds,
    collectorTime
} from '@/services/useCollectorStatus';
import { usePreferencesStore } from '@/state/preferencesStore';
import { useRuntimeStore } from '@/state/runtimeStore';

import { DatasetCollector } from './DatasetCollector';

const api = vi.hoisted(() => ({
    collectorStatus: vi.fn(),
    setCollector: vi.fn()
}));
vi.mock('@/services/datasetSyncService', () => ({ datasetSyncService: api }));

const label = 'view.settings.integrations.dataset_sync.collector';
const status: DatasetSyncStatus = {
    target: 'db.example.test:5432/vrcx',
    phase: 'ready',
    pending: 0,
    conflicts: 0,
    syncedRecords: 0,
    lastSuccessAt: null,
    lastError: null,
    appliedLocal: 0,
    uploads: { assistant: false, memos: true, profileHistory: false }
};
const ready: CollectorStatus = {
    owner: 'usr_self',
    workspace: 'space_a',
    device: 'device_a',
    generation: '7',
    managed: false,
    ready: true,
    online: true,
    releasing: false,
    lastHeartbeatAt: '2026-12-09T09:42:00Z',
    lastUploadAt: null,
    pending: 0,
    localStandby: false,
    localBuffered: 0,
    localPending: 0,
    localRecovered: 0,
    localIsolated: 0,
    profileHistory: false,
    blocker: null,
    gap: null
};

function openPanel(
    values: Partial<CollectorStatus> = {},
    phase: DatasetSyncStatus['phase'] = 'ready'
) {
    const client = new QueryClient();
    api.collectorStatus.mockResolvedValue({ ...ready, ...values });
    render(
        <QueryClientProvider client={client}>
            <DatasetCollector
                busy={false}
                status={{ ...status, phase }}
                run={(action, success) => void action().then(success)}
            />
        </QueryClientProvider>
    );
    return client;
}

describe('NAS collection mode', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        useRuntimeStore
            .getState()
            .setAuthBootstrap({ currentUserId: ready.owner });
    });
    afterEach(() => {
        cleanup();
        usePreferencesStore.setState({ feedPersistenceDisabled: false });
        vi.useRealTimers();
        useRuntimeStore.getState().resetRuntimeState();
    });

    it('distinguishes a saved buffer, disabled recording and a disconnected VRChat session', async () => {
        usePreferencesStore.setState({ feedPersistenceDisabled: true });
        openPanel(
            {
                managed: true,
                online: false,
                ready: false,
                localStandby: true,
                localBuffered: 20,
                localPending: 20,
                localIsolated: 2,
                localRecovered: 3
            },
            'error'
        );
        await screen.findByText(`${label}.buffered`);
        for (const key of [
            'local_offline',
            'local_disabled',
            'isolated',
            'recovered',
            'resume'
        ]) {
            expect(screen.getByText(`${label}.${key}`)).toBeTruthy();
        }
        act(() => {
            useRuntimeStore
                .getState()
                .setTransportState({ websocketConnected: true });
            usePreferencesStore.setState({ feedPersistenceDisabled: false });
        });
        expect(screen.queryByText(`${label}.local_offline`)).toBeNull();
        expect(screen.queryByText(`${label}.local_disabled`)).toBeNull();
    });

    it('keeps existing counts visible if the desktop writer fails', async () => {
        openPanel(
            {
                managed: true,
                online: false,
                ready: false,
                localStandby: false,
                localBuffered: 5,
                localPending: 5
            },
            'error'
        );
        await screen.findByText(`${label}.local_unavailable`);
        expect(screen.getByText(`${label}.buffered`)).toBeTruthy();
        expect(screen.queryByText(`${label}.local_offline`)).toBeNull();
    });

    it('uses local calendar days and times for possible NAS gaps', () => {
        const start = '2026-12-16T18:27:56.284803982+00:00';
        const end = '2026-12-16T18:31:02.153248476+00:00';
        const nextDay = '2026-12-17T18:31:02.153248476+00:00';
        const closed =
            '2026-12-19T12:06:22.304721677+00:00 / 2026-12-19T12:06:50.339749551+00:00';
        expect(collectorGapSeconds(closed)).toBe(28);
        expect(collectorGapSeconds(start + ' / open')).toBeNull();
        expect(collectorGap(closed, 'zh-CN', '至今')).toMatch(/:22.*:50/);
        const first = collectorTime(start, 'zh-CN');
        expect(first).not.toBe('-');
        const short = collectorGap(`${start} / ${end}`, 'zh-CN', '至今');
        expect(short).toContain(first);
        expect(short).toContain(':31');
        expect(short).not.toMatch(/284803982|T18|\+00:00/);
        expect(collectorGap(`${start} / open`, 'zh-CN', '至今')).toBe(
            `${first} – 至今`
        );
        expect(
            collectorGap(`${start} / ${nextDay}`, 'zh-CN', '至今')
        ).toContain(collectorTime(nextDay, 'zh-CN'));
        expect(collectorGap('raw diagnostic text', 'zh-CN', '至今')).toBe('—');
    });

    it('requires confirmation and submits the exact previewed binding', async () => {
        openPanel();
        api.setCollector.mockImplementation(async () => {
            const managed = { ...ready, managed: true };
            api.collectorStatus.mockResolvedValue(managed);
            return managed;
        });
        fireEvent.click(
            await screen.findByRole('button', { name: `${label}.enable` })
        );
        const confirmation = within(screen.getByRole('alertdialog'));
        expect(confirmation.getByText(`${label}.confirm_devices`)).toBeTruthy();
        expect(confirmation.getByText(`${label}.outage`)).toBeTruthy();
        expect(confirmation.getByText(status.target!)).toBeTruthy();
        expect(confirmation.getByText(`${label}.profiles_off`)).toBeTruthy();
        const confirm = confirmation.getByRole<HTMLButtonElement>('button', {
            name: `${label}.enable`
        });
        expect(confirm.disabled).toBe(true);
        expect(api.setCollector).not.toHaveBeenCalled();
        fireEvent.click(confirmation.getByRole('checkbox'));
        fireEvent.click(confirm);
        await screen.findByText(`${label}.managed`);
        expect(api.setCollector).toHaveBeenCalledExactlyOnceWith({
            owner: 'usr_self',
            workspace: 'space_a',
            device: 'device_a',
            generation: '7',
            enabled: true
        });
    });

    it('drops the confirmation if another device is selected in the meantime', async () => {
        const client = openPanel();
        fireEvent.click(
            await screen.findByRole('button', { name: `${label}.enable` })
        );
        expect(screen.getByRole('alertdialog')).toBeTruthy();
        api.collectorStatus.mockResolvedValue({
            ...ready,
            device: 'device_b',
            generation: '8'
        });
        await client.invalidateQueries({
            queryKey: ['dataset-sync', 'collector']
        });
        await waitFor(() =>
            expect(screen.queryByRole('alertdialog')).toBeNull()
        );
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('drops confirmation if the offline recorder becomes active while the dialog is open', async () => {
        vi.useFakeTimers();
        openPanel();
        await act(async () => {
            await vi.advanceTimersByTimeAsync(1);
        });
        fireEvent.click(
            screen.getByRole('button', { name: `${label}.enable` })
        );
        fireEvent.click(screen.getByRole('checkbox'));
        api.collectorStatus.mockResolvedValue({
            ...ready,
            blocker: 'Finish offline recovery'
        });
        await act(async () => {
            await vi.advanceTimersByTimeAsync(15_001);
        });
        expect(api.collectorStatus).toHaveBeenCalledTimes(2);
        expect(screen.queryByRole('alertdialog')).toBeNull();
        expect(screen.getByText('Finish offline recovery')).toBeTruthy();
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('polls the handover until the backend confirms standalone mode', async () => {
        vi.useFakeTimers();
        openPanel({ managed: true, releasing: true });
        await act(async () => {
            await vi.advanceTimersByTimeAsync(1);
        });
        expect(screen.getByText(`${label}.releasing`)).toBeTruthy();
        api.collectorStatus.mockResolvedValue({ ...ready, generation: '8' });
        await act(async () => {
            await vi.advanceTimersByTimeAsync(4_001);
        });
        expect(screen.getByText(`${label}.standalone`)).toBeTruthy();
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('does not allow another account to confirm an old dialog', async () => {
        openPanel();
        fireEvent.click(
            await screen.findByRole('button', { name: `${label}.enable` })
        );
        act(() =>
            useRuntimeStore
                .getState()
                .setAuthBootstrap({ currentUserId: 'usr_other' })
        );
        await screen.findByText(`${label}.unavailable`);
        expect(screen.queryByRole('alertdialog')).toBeNull();
        expect(
            screen.queryByRole('button', { name: `${label}.enable` })
        ).toBeNull();
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('waits for the NAS to drain before returning to standalone', async () => {
        openPanel({ managed: true, ready: false });
        api.setCollector.mockImplementation(async () => {
            const releasing = {
                ...ready,
                managed: true,
                releasing: true,
                pending: 2
            };
            api.collectorStatus.mockResolvedValue(releasing);
            return releasing;
        });
        fireEvent.click(
            await screen.findByRole('button', { name: `${label}.disable` })
        );
        const confirmation = within(screen.getByRole('alertdialog'));
        fireEvent.click(
            confirmation.getByRole('button', { name: `${label}.disable` })
        );
        await screen.findByText(`${label}.releasing`);
        expect(screen.getByText(new RegExp(`${label}.pending`))).toBeTruthy();
        expect(screen.queryByText(`${label}.standalone`)).toBeNull();
        expect(api.setCollector).toHaveBeenCalledExactlyOnceWith(
            expect.objectContaining({ enabled: false })
        );
    });

    it('never switches automatically after losing the collector', async () => {
        openPanel({ managed: true, online: false, ready: false, gap: 'gap' });
        await screen.findByText(`${label}.managed`);
        expect(screen.getByText(`${label}.offline`)).toBeTruthy();
        expect(screen.getByText(`${label}.gap`)).toBeTruthy();
        expect(
            screen.getByRole<HTMLButtonElement>('button', {
                name: `${label}.disable`
            }).disabled
        ).toBe(true);
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('does not report a missed heartbeat when only the database is unreachable', async () => {
        openPanel({
            managed: true,
            online: false,
            ready: false,
            blocker: 'Connection failed'
        });
        await screen.findByText(`${label}.managed`);
        expect(screen.getByText(`${label}.unavailable`)).toBeTruthy();
        expect(screen.queryByText(`${label}.offline`)).toBeNull();
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('keeps the last mode and blocks transitions when sync is paused', async () => {
        openPanel({ managed: true }, 'paused');
        await screen.findByText(`${label}.managed`);
        expect(screen.getByText(`${label}.unavailable`)).toBeTruthy();
        expect(
            screen.queryByRole('button', { name: `${label}.disable` })
        ).toBeNull();
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('blocks activation until old collector uploads have been resolved', async () => {
        openPanel({ pending: 3 });
        await screen.findByText(`${label}.clear_pending`);
        expect(
            screen.getByRole<HTMLButtonElement>('button', {
                name: `${label}.enable`
            }).disabled
        ).toBe(true);
        expect(api.setCollector).not.toHaveBeenCalled();
    });

    it('shows a blocker without switching the mode', async () => {
        openPanel({ blocker: 'Finish offline recovery' });
        await screen.findByText('Finish offline recovery');
        expect(
            screen.getByRole<HTMLButtonElement>('button', {
                name: `${label}.enable`
            }).disabled
        ).toBe(true);
        expect(api.setCollector).not.toHaveBeenCalled();
    });
});
