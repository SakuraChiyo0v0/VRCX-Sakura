import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { SettingsCard } from '@/components/layout/SettingsCard';
import { userFacingErrorMessage } from '@/lib/errorDisplay';
import {
    datasetSyncService,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import { profileRestoreFailureKey } from '@/services/profileBackupI18n';
import { toast } from '@/services/toastService';
import {
    datasetStatusKey as statusKey,
    datasetCollectorKey
} from '@/services/useCollectorStatus';
import { formatDateTimeWithPreferences } from '@/shared/utils/dateTime';
import { useProfileBackupStore } from '@/state/profileBackupStore';
import { useRuntimeStore } from '@/state/runtimeStore';
import {
    AlertDialog,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle
} from '@/ui/shadcn/alert-dialog';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';

import { Field } from '../SettingsField';
import { DatasetCollector } from './dataset-sync/DatasetCollector';
import {
    DatasetSyncConflicts,
    datasetSyncConflictsKey
} from './dataset-sync/DatasetSyncConflicts';
import { DatasetSyncDedup } from './dataset-sync/DatasetSyncDedup';
import {
    DatasetBackupsDialog,
    DatasetConnectionDialog,
    datasetSyncBackupsKey,
    type RunDatasetSyncAction
} from './dataset-sync/DatasetSyncDialogs';
import { DatasetUploadOptions } from './dataset-sync/DatasetUploadOptions';
import { ScreenshotArchive } from './dataset-sync/ScreenshotArchive';

const scope = 'view.settings.integrations.dataset_sync';
const historyScope = 'dialog.user.profile_history';

export function DatasetSyncSettingsGroup() {
    const { t, i18n } = useTranslation();
    const client = useQueryClient();
    const [dialog, setDialog] = useState<
        'connection' | 'disconnect' | 'backups' | 'profile-history' | null
    >(null);
    const [busy, setBusy] = useState(false);
    const active = useRef(false);
    const query = useQuery({
        queryKey: statusKey,
        queryFn: datasetSyncService.status,
        retry: false,
        refetchInterval: 4_000
    });
    const status = query.data;
    const phase = status?.phase ?? (query.isError ? 'error' : 'loading');
    const connected = Boolean(status?.target) && phase !== 'unconfigured';
    const pending = status?.pending ?? 0;
    const conflicts = status?.conflicts ?? 0;
    const lastError =
        status?.lastError ??
        (query.isError
            ? userFacingErrorMessage(
                  query.error,
                  t(`${scope}.operation_failed`)
              )
            : null);
    const lastSuccess = status?.lastSuccessAt
        ? formatDateTimeWithPreferences(
              status.lastSuccessAt,
              {
                  month: 'short',
                  day: 'numeric',
                  hour: '2-digit',
                  minute: '2-digit'
              },
              { appLocale: i18n?.language }
          )
        : null;

    function setStatus(next: DatasetSyncStatus) {
        if (
            client.getQueryData<DatasetSyncStatus>(statusKey)?.target !==
            next.target
        ) {
            client.removeQueries({ queryKey: datasetSyncBackupsKey });
        }
        client.setQueryData(statusKey, next);
    }

    const run: RunDatasetSyncAction = (action, onSuccess) => {
        if (active.current) return;
        active.current = true;
        setBusy(true);
        void action()
            .then(onSuccess)
            .catch((error: unknown) => {
                toast.add({
                    type: 'error',
                    title: userFacingErrorMessage(
                        error,
                        t(`${scope}.operation_failed`)
                    )
                });
            })
            .finally(() => {
                active.current = false;
                setBusy(false);
                void client.invalidateQueries({ queryKey: statusKey });
                void client.invalidateQueries({
                    queryKey: datasetCollectorKey
                });
                void client.invalidateQueries({
                    queryKey: datasetSyncConflictsKey
                });
            });
    };

    function stageBackup(id: string) {
        run(async () => {
            const restore = useProfileBackupStore.getState();
            if (restore.restoreFlow !== 'idle') {
                throw new Error(t(`${scope}.restore_in_progress`));
            }
            setDialog(null);
            restore.beginRestoreValidation();
            try {
                const outcome = await datasetSyncService.stageBackup(id);
                if (!outcome.validation) {
                    throw new Error(
                        t(
                            outcome.failure
                                ? profileRestoreFailureKey(outcome.failure.code)
                                : 'profile_backup.error.unknown'
                        )
                    );
                }
                restore.showRestoreConfirmation(outcome.validation);
            } catch (error) {
                restore.closeRestoreFlow();
                throw error;
            }
        });
    }

    return (
        <SettingsCard
            cardId="integrations.dataset-sync"
            title={t(`${scope}.header`)}
            description={t(`${scope}.description`)}
        >
            <Field
                settingId="integrations.dataset-sync.connection"
                label={t(`${scope}.connection`)}
                description={
                    status?.target ? (
                        <span className="break-all">{status.target}</span>
                    ) : (
                        t(`${scope}.connection_description`)
                    )
                }
            >
                <div className="flex flex-wrap justify-end gap-2">
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => setDialog('connection')}
                        disabled={busy}
                    >
                        {t(
                            connected
                                ? `${scope}.reconnect`
                                : `${scope}.connect`
                        )}
                    </Button>
                    {connected ? (
                        <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={() => setDialog('disconnect')}
                            disabled={busy}
                        >
                            {t(`${scope}.disconnect`)}
                        </Button>
                    ) : null}
                </div>
            </Field>
            <Field
                settingId="integrations.dataset-sync.status"
                label={
                    <span className="flex flex-wrap items-center gap-2">
                        {t(`${scope}.status_label`)}
                        <Badge variant="secondary" aria-live="polite">
                            {t(`${scope}.status.${phase}`)}
                        </Badge>
                    </span>
                }
                description={
                    status || lastError ? (
                        <span className="flex flex-col gap-1">
                            {connected && status ? (
                                <span>
                                    {t(`${scope}.synced_records`, {
                                        count: status.syncedRecords
                                    })}
                                    {lastSuccess ? (
                                        <>
                                            {' · '}
                                            {t(`${scope}.last_success`, {
                                                time: lastSuccess
                                            })}
                                        </>
                                    ) : null}
                                </span>
                            ) : null}
                            {pending > 0 || conflicts > 0 ? (
                                <span>
                                    {pending > 0
                                        ? t(`${scope}.pending`, {
                                              count: pending
                                          })
                                        : null}
                                    {pending > 0 && conflicts > 0
                                        ? ' · '
                                        : null}
                                    {conflicts > 0
                                        ? t(`${scope}.conflict_count`, {
                                              count: conflicts
                                          })
                                        : null}
                                </span>
                            ) : null}
                            {lastError ? (
                                <span className="text-destructive break-words">
                                    {lastError}
                                </span>
                            ) : null}
                        </span>
                    ) : undefined
                }
            >
                <div className="flex flex-wrap items-center justify-end gap-2">
                    {connected ? (
                        <>
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={busy}
                                onClick={() =>
                                    run(
                                        () =>
                                            datasetSyncService.pause(
                                                phase !== 'paused'
                                            ),
                                        setStatus
                                    )
                                }
                            >
                                {t(
                                    phase === 'paused'
                                        ? `${scope}.resume`
                                        : `${scope}.pause`
                                )}
                            </Button>
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={busy || phase === 'paused'}
                                onClick={() =>
                                    run(datasetSyncService.sync, setStatus)
                                }
                            >
                                {t(`${scope}.sync_now`)}
                            </Button>
                        </>
                    ) : null}
                </div>
            </Field>
            {status && connected && (
                <DatasetCollector
                    key={status.target}
                    status={status}
                    busy={busy}
                    run={run}
                />
            )}
            {status && <DatasetSyncDedup busy={busy || !connected} run={run} />}
            {status && connected && (
                <ScreenshotArchive
                    key={status.target}
                    status={status}
                    busy={busy}
                    run={run}
                />
            )}
            {status && connected && (
                <Field
                    settingId="integrations.dataset-sync.uploads"
                    label={t(`${scope}.uploads.title`)}
                    description={t(`${scope}.uploads.description`)}
                >
                    <DatasetUploadOptions
                        uploads={status.uploads}
                        busy={busy}
                        onChange={(uploads) =>
                            run(
                                () => datasetSyncService.setUploads(uploads),
                                setStatus
                            )
                        }
                    />
                </Field>
            )}
            {connected ? (
                <Field
                    settingId="integrations.dataset-sync.profile-history"
                    label={t(`${historyScope}.sync_title`)}
                    description={t(`${historyScope}.sync_description`)}
                >
                    {status?.uploads.profileHistory ? (
                        <div className="flex flex-wrap items-center justify-end gap-2">
                            <Badge variant="secondary">
                                {t(`${historyScope}.enabled`)}
                            </Badge>
                            <Button
                                type="button"
                                size="sm"
                                variant="outline"
                                disabled={busy}
                                onClick={() =>
                                    run(
                                        () =>
                                            datasetSyncService.setUploads({
                                                ...status.uploads,
                                                profileHistory: false
                                            }),
                                        setStatus
                                    )
                                }
                            >
                                {t(`${scope}.uploads.disable`)}
                            </Button>
                        </div>
                    ) : (
                        <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            disabled={busy}
                            onClick={() => setDialog('profile-history')}
                        >
                            {t(`${historyScope}.sync_enable`)}
                        </Button>
                    )}
                </Field>
            ) : null}
            {conflicts > 0 ? (
                <Field
                    label={t(`${scope}.conflicts_title`)}
                    description={t(`${scope}.conflicts_description`)}
                    className="lg:grid-cols-1"
                    controlClassName="lg:justify-start"
                >
                    <DatasetSyncConflicts
                        key={status?.target}
                        count={conflicts}
                        busy={busy || !connected}
                        onStatus={setStatus}
                        run={run}
                    />
                </Field>
            ) : null}
            <Field
                settingId="integrations.dataset-sync.backups"
                label={t(`${scope}.backups`)}
                description={
                    <span className="flex flex-col gap-1">
                        <span>{t(`${scope}.backups_description`)}</span>
                        <span>{t(`${scope}.uploads.backup`)}</span>
                    </span>
                }
            >
                <div className="flex flex-wrap justify-end gap-2">
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy || !connected}
                        onClick={() =>
                            run(datasetSyncService.createBackup, () => {
                                void client.invalidateQueries({
                                    queryKey: datasetSyncBackupsKey
                                });
                                toast.add({
                                    type: 'success',
                                    title: t(`${scope}.backup_created`)
                                });
                            })
                        }
                    >
                        {t(`${scope}.create_backup`)}
                    </Button>
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy || !connected}
                        onClick={() => setDialog('backups')}
                    >
                        {t(`${scope}.cloud_backups`)}
                    </Button>
                </div>
            </Field>
            <Field
                settingId="integrations.dataset-sync.local-backups"
                label={t(`${scope}.local_backups`)}
            >
                <div className="flex justify-end">
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() =>
                            useRuntimeStore
                                .getState()
                                .setSystemHostOpen('profileBackupOpen', true)
                        }
                    >
                        {t('common.actions.open')}
                    </Button>
                </div>
            </Field>
            {dialog === 'connection' ? (
                <DatasetConnectionDialog
                    busy={busy}
                    onClose={() => setDialog(null)}
                    onStatus={setStatus}
                    run={run}
                />
            ) : null}
            {dialog === 'backups' ? (
                <DatasetBackupsDialog
                    busy={busy}
                    onClose={() => setDialog(null)}
                    onStage={stageBackup}
                />
            ) : null}
            <AlertDialog
                open={dialog === 'disconnect' || dialog === 'profile-history'}
                onOpenChange={(open) => {
                    if (!open && !busy) setDialog(null);
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {dialog === 'profile-history'
                                ? t(`${historyScope}.sync_enable`)
                                : t(`${scope}.disconnect`)}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {dialog === 'profile-history'
                                ? t(`${historyScope}.sync_confirm`)
                                : t(`${scope}.disconnect_description`)}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <Button
                            type="button"
                            variant="outline"
                            disabled={busy}
                            onClick={() => setDialog(null)}
                        >
                            {t('common.actions.cancel')}
                        </Button>
                        <Button
                            type="button"
                            variant={
                                dialog === 'profile-history'
                                    ? 'default'
                                    : 'destructive'
                            }
                            disabled={busy}
                            onClick={() => {
                                if (!status) return;
                                const action =
                                    dialog === 'profile-history'
                                        ? () =>
                                              datasetSyncService.setUploads({
                                                  ...status.uploads,
                                                  profileHistory: true
                                              })
                                        : datasetSyncService.disconnect;
                                run(action, (next) => {
                                    setStatus(next);
                                    setDialog(null);
                                });
                            }}
                        >
                            {dialog === 'profile-history'
                                ? t(`${historyScope}.sync_enable`)
                                : t(`${scope}.disconnect`)}
                        </Button>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </SettingsCard>
    );
}
