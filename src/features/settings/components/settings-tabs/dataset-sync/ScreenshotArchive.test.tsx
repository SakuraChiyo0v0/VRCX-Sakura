// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import type { DatasetSyncStatus } from '@/services/datasetSyncService';
import { useRuntimeStore } from '@/state/runtimeStore';

import { ScreenshotArchive } from './ScreenshotArchive';

const api = vi.hoisted(() => ({ archiveStatus: vi.fn(), setArchive: vi.fn() }));
vi.mock('@/services/datasetSyncService', () => ({ datasetSyncService: api }));
const scope = 'view.settings.integrations.dataset_sync.archive';
const info = {
    workspace: 'test',
    root: null,
    verified: 0,
    players: false,
    room: false,
    failure: null
};

function panel(phase: DatasetSyncStatus['phase']) {
    useRuntimeStore.getState().setAuthBootstrap({ currentUserId: 'usr_test' });
    const status: DatasetSyncStatus = {
        target: 'db',
        phase,
        pending: 0,
        conflicts: 0,
        syncedRecords: 0,
        lastSuccessAt: null,
        lastError: null,
        appliedLocal: 0,
        uploads: { assistant: false, memos: true, profileHistory: false }
    };
    render(
        <QueryClientProvider client={new QueryClient()}>
            <ScreenshotArchive
                status={status}
                busy={false}
                run={(action, success) => void action().then(success)}
            />
        </QueryClientProvider>
    );
}

afterEach(() => {
    cleanup();
    useRuntimeStore.getState().resetRuntimeState();
    vi.resetAllMocks();
});

it('keeps archiving off after cancelling the picker and only opts into selected indexes', async () => {
    api.archiveStatus.mockResolvedValue(info);
    api.setArchive
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce({ ...info, root: 'NAS', players: true });
    panel('ready');
    await screen.findByText(scope + '.off');
    const enable = screen.getByText(scope + '.enable');
    fireEvent.click(enable);
    await waitFor(() =>
        expect(api.setArchive).toHaveBeenCalledWith(
            'usr_test',
            'test',
            true,
            false,
            false
        )
    );
    fireEvent.click(screen.getAllByRole('checkbox')[0]!);
    fireEvent.click(enable);
    await screen.findByText(scope + '.disable');
    expect(api.setArchive).toHaveBeenLastCalledWith(
        'usr_test',
        'test',
        true,
        true,
        false
    );
});

it('keeps the stop action available during pause and reports pending errors', async () => {
    api.archiveStatus.mockResolvedValue({
        ...info,
        root: 'NAS',
        failure: 'offline'
    });
    api.setArchive.mockResolvedValue(info);
    panel('paused');
    await screen.findByText('offline');
    fireEvent.click(screen.getByText(scope + '.disable'));
    const enable = await screen.findByText(scope + '.enable');
    expect(enable.hasAttribute('disabled')).toBe(true);
});

it('shows the network index without exposing copy controls', async () => {
    api.archiveStatus.mockResolvedValue({
        ...info,
        root: 'NAS',
        inPlace: true,
        verified: 5
    });
    panel('ready');
    await screen.findByText(scope + '.indexed');
    expect(screen.queryByRole('checkbox')).toBeNull();
    fireEvent.click(screen.getByText(scope + '.index_refresh'));
    await waitFor(() => expect(api.archiveStatus).toHaveBeenCalledTimes(2));
    expect(api.setArchive).not.toHaveBeenCalled();
});
