import type {
    DatabaseConnectionInput,
    DatasetDedupPreview,
    DatasetDedupResult,
    ProfileRestoreValidationOutcome
} from '@/platform/tauri/bindings';
import { normalizePlatformError } from '@/platform/tauri/errors';
import { invokeTauri } from '@/platform/tauri/invoke';

export interface DatasetSyncStatus {
    target: string | null;
    phase: 'unconfigured' | 'ready' | 'paused' | 'error';
    pending: number;
    conflicts: number;
    syncedRecords: number;
    lastSuccessAt: string | null;
    lastError: string | null;
    appliedLocal: number;
    profileHistoryUploadEnabled: boolean;
}

export interface DatasetSyncPreview {
    target: string;
    previewToken: string;
    localRecords: number;
    configuredRemote: boolean;
}

export interface DatasetSyncConflict {
    dataset: string;
    key: string;
    localPreview: string | null;
    remotePreview: string | null;
    revision: string;
}

export interface DatasetSyncBackup {
    id: string;
    createdAt: string;
    byteLen: string;
}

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
    connect: (input: DatabaseConnectionInput) =>
        invoke<DatasetSyncPreview>('app__dataset_sync_connect', { input }),
    confirmConnect: (previewToken: string) =>
        invoke<DatasetSyncStatus>('app__dataset_sync_confirm_connect', {
            previewToken
        }),
    sync: () => invoke<DatasetSyncStatus>('app__dataset_sync_sync_now'),
    previewDedup: () =>
        invoke<DatasetDedupPreview>('app__dataset_sync_dedup_preview'),
    confirmDedup: (token: string) =>
        invoke<DatasetDedupResult>('app__dataset_sync_dedup_confirm', {
            token
        }),
    pause: (paused: boolean) =>
        invoke<DatasetSyncStatus>('app__dataset_sync_pause', { paused }),
    enableProfileHistory: () =>
        invoke<DatasetSyncStatus>('app__dataset_sync_enable_profile_history'),
    disconnect: () => invoke<DatasetSyncStatus>('app__dataset_sync_disconnect'),
    conflicts: () =>
        invoke<DatasetSyncConflict[]>('app__dataset_sync_conflicts'),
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
