import type {
    CollectorStatus,
    DatabaseConnectionInput,
    DatasetStatus as DatasetSyncStatus,
    DatasetPreview as DatasetSyncPreview,
    DatasetConflict as DatasetSyncConflict,
    DatasetBackup as DatasetSyncBackup,
    DatasetUploads,
    DatasetDedupPreview,
    DatasetDedupResult,
    ProfileRestoreValidationOutcome
} from '@/platform/tauri/bindings';
import { normalizePlatformError } from '@/platform/tauri/errors';
import { invokeTauri } from '@/platform/tauri/invoke';

export type {
    CollectorStatus,
    DatasetSyncStatus,
    DatasetSyncPreview,
    DatasetSyncConflict,
    DatasetSyncBackup,
    DatasetUploads
};

async function invoke<T>(
    name: string,
    args?: Record<string, unknown>
): Promise<T> {
    return invokeTauri<T>(name, args).catch((error: unknown) => {
        throw normalizePlatformError(error);
    });
}

export const datasetSyncService = {
    status: () => invoke<DatasetSyncStatus>('app__dataset_sync_status'),
    collectorStatus: (owner: string) =>
        invoke<CollectorStatus>('app__dataset_sync_collector_status', {
            owner
        }),
    setCollector: (
        binding: Pick<CollectorStatus, 'owner' | 'workspace' | 'generation'> & {
            device: string;
            enabled: boolean;
        }
    ) => invoke<CollectorStatus>('app__dataset_sync_set_collector', binding),
    connect: (input: DatabaseConnectionInput) =>
        invoke<DatasetSyncPreview>('app__dataset_sync_connect', { input }),
    confirmConnect: (previewToken: string, uploads: DatasetUploads) =>
        invoke<DatasetSyncStatus>('app__dataset_sync_confirm_connect', {
            previewToken,
            uploads
        }),
    sync: () => invoke<DatasetSyncStatus>('app__dataset_sync_sync_now'),
    previewDedup: () =>
        invoke<DatasetDedupPreview>('app__dataset_sync_dedup_preview'),
    confirmDedup: (token: string, selected: number[]) =>
        invoke<DatasetDedupResult>('app__dataset_sync_dedup_confirm', {
            token,
            selected
        }),
    pause: (paused: boolean) =>
        invoke<DatasetSyncStatus>('app__dataset_sync_pause', { paused }),
    setUploads: (uploads: DatasetUploads) =>
        invoke<DatasetSyncStatus>('app__dataset_sync_set_uploads', { uploads }),
    disconnect: () => invoke<DatasetSyncStatus>('app__dataset_sync_disconnect'),
    conflicts: (offset: number) =>
        invoke<DatasetSyncConflict[]>('app__dataset_sync_conflicts', {
            offset
        }),
    resolve: (conflict: DatasetSyncConflict, choice: 'local' | 'remote') =>
        invoke<DatasetSyncStatus>('app__dataset_sync_resolve', {
            dataset: conflict.dataset,
            key: conflict.key,
            revision: conflict.revision,
            choice
        }),
    createBackup: () =>
        invoke<DatasetSyncBackup>('app__dataset_sync_backup_create'),
    backups: () => invoke<DatasetSyncBackup[]>('app__dataset_sync_backups'),
    stageBackup: (id: string) =>
        invoke<ProfileRestoreValidationOutcome>(
            'app__dataset_sync_backup_stage',
            {
                id
            }
        )
};
