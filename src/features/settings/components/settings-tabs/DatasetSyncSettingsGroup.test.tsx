// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor,
    within
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { DatasetSyncStatus } from '@/services/datasetSyncService';
import { useProfileBackupStore } from '@/state/profileBackupStore';

const toastAdd = vi.hoisted(() => vi.fn());
vi.mock('@/services/toastService', () => ({ toast: { add: toastAdd } }));

const mocks = vi.hoisted(() => ({
    status: vi.fn(),
    connect: vi.fn(),
    confirmConnect: vi.fn(),
    enableProfileHistory: vi.fn(),
    previewDedup: vi.fn(),
    confirmDedup: vi.fn(),
    conflicts: vi.fn(),
    resolve: vi.fn(),
    disconnect: vi.fn(),
    backups: vi.fn(),
    stageBackup: vi.fn()
}));

vi.mock('@/services/datasetSyncService', () => ({ datasetSyncService: mocks }));

import { DatasetSyncSettingsGroup } from './DatasetSyncSettingsGroup';

const labels = 'view.settings.integrations.dataset_sync';
const fields = 'view.settings.integrations.dataset_sync.fields';
const localStatus: DatasetSyncStatus = {
    target: null,
    phase: 'unconfigured',
    pending: 0,
    conflicts: 0,
    syncedRecords: 0,
    lastSuccessAt: null,
    lastError: null,
    appliedLocal: 0,
    profileHistoryUploadEnabled: false
};
const connectedStatus: DatasetSyncStatus = {
    ...localStatus,
    syncedRecords: 659,
    lastSuccessAt: '2026-12-09T09:41:00Z',
    target: 'db.example.test:5432/vrcx',
    phase: 'ready'
};

function renderSettings() {
    const client = new QueryClient({
        defaultOptions: { queries: { retry: false } }
    });
    return render(
        <QueryClientProvider client={client}>
            <DatasetSyncSettingsGroup />
        </QueryClientProvider>
    );
}

describe('DatasetSyncSettingsGroup', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        useProfileBackupStore.getState().resetProfileBackupState();
        mocks.status.mockResolvedValue(localStatus);
    });

    afterEach(cleanup);

    it('previews duplicates before submitting the token and reports the result', async () => {
        const dedup = `${labels}.dedup`;
        mocks.status.mockResolvedValue(connectedStatus);
        mocks.previewDedup.mockResolvedValue({
            token: 'cleanup-preview',
            total: 4,
            local: 4,
            remote: 2,
            hasMore: false
        });
        mocks.confirmDedup.mockResolvedValue({
            total: 4,
            local: 4,
            remote: 2,
            pendingLocal: false,
            localChanged: true
        });
        renderSettings();
        fireEvent.click(
            await screen.findByRole('button', { name: `${dedup}.scan` })
        );
        const confirmation = within(await screen.findByRole('alertdialog'));
        expect(
            confirmation.getByText(new RegExp(`${dedup}.preview_counts`))
        ).toBeTruthy();
        expect(mocks.confirmDedup).not.toHaveBeenCalled();
        fireEvent.click(
            confirmation.getByRole('button', { name: `${dedup}.confirm` })
        );
        await waitFor(() =>
            expect(toastAdd).toHaveBeenCalledWith({
                type: 'success',
                title: `${dedup}.completed`,
                description: `${dedup}.locations`
            })
        );
        expect(mocks.confirmDedup).toHaveBeenCalledWith('cleanup-preview');
    });

    it('requires explicit confirmation before enabling profile history uploads', async () => {
        const history = 'dialog.user.profile_history';
        mocks.status.mockResolvedValue(connectedStatus);
        mocks.enableProfileHistory.mockImplementation(async () => {
            const enabled = {
                ...connectedStatus,
                profileHistoryUploadEnabled: true
            };
            mocks.status.mockResolvedValue(enabled);
            return enabled;
        });
        renderSettings();
        const open = await screen.findByRole('button', {
            name: `${history}.sync_enable`
        });
        fireEvent.click(open);
        const confirmation = within(screen.getByRole('alertdialog'));
        expect(confirmation.getByText(`${history}.sync_confirm`)).toBeTruthy();
        expect(mocks.enableProfileHistory).not.toHaveBeenCalled();
        fireEvent.click(
            confirmation.getByRole('button', { name: `${history}.sync_enable` })
        );
        await screen.findByText(`${history}.enabled`);
        expect(mocks.enableProfileHistory).toHaveBeenCalledOnce();
    });

    it('previews the filtered dataset and confirms the exact connection preview', async () => {
        mocks.connect.mockResolvedValue({
            target: connectedStatus.target,
            previewToken: 'full-dataset-preview',
            localRecords: 36,
            configuredRemote: false
        });
        mocks.confirmConnect.mockImplementation(async () => {
            mocks.status.mockResolvedValue(connectedStatus);
            return connectedStatus;
        });
        const app = renderSettings();
        await screen.findByText(`${labels}.status.unconfigured`);
        expect(
            screen.queryByRole('button', { name: `${labels}.sync_now` })
        ).toBeNull();
        fireEvent.click(
            screen.getByRole('button', { name: `${labels}.connect` })
        );
        const dialog = within(screen.getByRole('dialog'));
        const password = dialog.getByLabelText(`${fields}.password`);
        expect(password.getAttribute('type')).toBe('password');
        fireEvent.change(dialog.getByLabelText(`${fields}.host`), {
            target: { value: 'db.example.test' }
        });
        fireEvent.change(dialog.getByLabelText(`${fields}.database_name`), {
            target: { value: 'vrcx' }
        });
        fireEvent.change(dialog.getByLabelText(`${fields}.username`), {
            target: { value: 'sync_user' }
        });
        fireEvent.change(password, { target: { value: 'local-test-value' } });
        const form = app.baseElement.querySelector('form');
        if (!form) throw new Error('The connection form was not rendered');
        fireEvent.submit(form);
        await dialog.findByText(`${labels}.preview_initialize`);
        expect(dialog.getByText(`${labels}.local_only_data`)).toBeTruthy();
        expect(mocks.confirmConnect).not.toHaveBeenCalled();
        fireEvent.click(
            dialog.getByRole('button', { name: `${labels}.test_again` })
        );
        await waitFor(() => expect(mocks.connect).toHaveBeenCalledTimes(2));
        await dialog.findByText(`${labels}.preview_initialize`);
        expect(mocks.connect.mock.calls[0]).toEqual(
            mocks.connect.mock.calls[1]
        );
        expect(
            (
                dialog.getByRole('button', {
                    name: `${labels}.confirm_connect`
                }) as HTMLButtonElement
            ).disabled
        ).toBe(false);
        expect(dialog.queryByLabelText(`${fields}.password`)).toBeNull();
        fireEvent.submit(form);
        await waitFor(() =>
            expect(mocks.confirmConnect).toHaveBeenCalledWith(
                'full-dataset-preview'
            )
        );
        expect(await screen.findByText(`${labels}.status.ready`)).toBeTruthy();
        expect(
            screen.getByText(new RegExp(`${labels}.synced_records`))
        ).toBeTruthy();
        expect(
            screen.getByText(new RegExp(`${labels}.last_success`))
        ).toBeTruthy();
        expect(screen.queryByText(`${labels}.pending`)).toBeNull();
        expect(screen.queryByText(`${labels}.conflict_count`)).toBeNull();
    });

    it('uses the exact conflict revision shown in the full data panel', async () => {
        const conflict = {
            dataset: 'world_memos',
            key: 'wrld_test',
            localPreview: 'local world memo',
            remotePreview: null,
            revision: 'reviewed-revision'
        };
        mocks.status.mockResolvedValue({ ...connectedStatus, conflicts: 1 });
        mocks.conflicts.mockResolvedValue([conflict]);
        mocks.resolve.mockResolvedValue(connectedStatus);
        renderSettings();

        fireEvent.click(await screen.findByText('world_memos · wrld_test'));
        expect(screen.getByText('local world memo')).toBeTruthy();
        expect(screen.getByText(`${labels}.deleted`)).toBeTruthy();
        fireEvent.click(
            screen.getByRole('button', { name: `${labels}.choose_remote` })
        );
        await waitFor(() =>
            expect(mocks.resolve).toHaveBeenCalledWith(conflict, 'remote')
        );
    });

    it('requires confirmation before disconnecting and keeps showing stored pending changes', async () => {
        const pending = { ...localStatus, pending: 3 };
        mocks.status.mockResolvedValue({ ...connectedStatus, pending: 3 });
        mocks.disconnect.mockImplementation(async () => {
            mocks.status.mockResolvedValue(pending);
            return pending;
        });
        renderSettings();

        await screen.findByText(`${labels}.status.ready`);
        fireEvent.click(
            screen.getByRole('button', { name: 'common.actions.open' })
        );
        fireEvent.click(
            screen.getByRole('button', { name: `${labels}.disconnect` })
        );
        const dialog = within(await screen.findByRole('alertdialog'));
        expect(mocks.disconnect).not.toHaveBeenCalled();
        fireEvent.click(
            dialog.getByRole('button', { name: `${labels}.disconnect` })
        );
        await screen.findByText(`${labels}.status.unconfigured`);
        expect(mocks.disconnect).toHaveBeenCalledOnce();
        expect(screen.getByText(`${labels}.pending`)).toBeTruthy();
        expect(
            screen.queryByRole('button', { name: `${labels}.sync_now` })
        ).toBeNull();
    });

    it('stages cloud backup validation for the existing restore confirmation', async () => {
        const validation = { stagedSha256: 'verified-archive' };
        mocks.status.mockResolvedValue(connectedStatus);
        mocks.backups.mockResolvedValue([
            {
                id: 'cloud-archive',
                createdAt: '2026-12-09T03:00:00Z',
                byteLen: '100'
            }
        ]);
        mocks.stageBackup.mockResolvedValue({ validation });
        renderSettings();

        await screen.findByText(`${labels}.status.ready`);
        fireEvent.click(
            screen.getByRole('button', { name: `${labels}.cloud_backups` })
        );
        fireEvent.click(
            await screen.findByRole('button', {
                name: `${labels}.review_restore`
            })
        );
        await waitFor(() =>
            expect(useProfileBackupStore.getState().restoreFlow).toBe('confirm')
        );
        expect(mocks.stageBackup).toHaveBeenCalledWith('cloud-archive');
        expect(useProfileBackupStore.getState().restoreValidation).toEqual(
            validation
        );
    });
});
