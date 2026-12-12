import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { userFacingErrorMessage } from '@/lib/errorDisplay';
import {
    datasetSyncService,
    type DatasetSyncPreview,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import { formatBytes } from '@/shared/utils/formatBytes';
import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';

import {
    buildDatabaseConnectionInput,
    DatabaseConnectionForm,
    emptyDatabaseConnectionDraft
} from './DatabaseConnectionForm';
import {
    DatasetPreviewCounts,
    DatasetUploadOptions
} from './DatasetUploadOptions';

const scope = 'view.settings.integrations.dataset_sync';

export const datasetSyncBackupsKey = ['dataset-sync', 'backups'] as const;

export type RunDatasetSyncAction = <T>(
    action: () => Promise<T>,
    onSuccess?: (result: T) => void
) => void;

export function DatasetConnectionDialog({
    busy,
    onClose,
    onStatus,
    run
}: {
    busy: boolean;
    onClose: () => void;
    onStatus: (status: DatasetSyncStatus) => void;
    run: RunDatasetSyncAction;
}) {
    const { t } = useTranslation();
    const [draft, setDraft] = useState(emptyDatabaseConnectionDraft);
    const [preview, setPreview] = useState<DatasetSyncPreview | null>(null);
    const input = buildDatabaseConnectionInput(draft);

    function submit() {
        if (preview) {
            run(
                () =>
                    datasetSyncService.confirmConnect(
                        preview.previewToken,
                        preview.uploads
                    ),
                (status) => {
                    onStatus(status);
                    onClose();
                }
            );
        } else {
            testConnection();
        }
    }

    function testConnection() {
        if (!input) return;
        setPreview(null);
        run(() => datasetSyncService.connect(input), setPreview);
    }

    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && !busy) onClose();
            }}
        >
            <DialogContent className="max-h-[calc(100dvh-5rem)] min-w-0 overflow-x-hidden overflow-y-auto sm:max-w-lg">
                <DialogHeader>
                    <DialogTitle>{t(`${scope}.connection`)}</DialogTitle>
                    <DialogDescription>
                        {t(`${scope}.connection_description`)}
                    </DialogDescription>
                </DialogHeader>
                <form
                    className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4"
                    onSubmit={(event) => {
                        event.preventDefault();
                        submit();
                    }}
                >
                    {preview ? (
                        <div className="bg-muted/40 min-w-0 space-y-2 rounded-lg p-3 text-sm">
                            <p className="font-medium break-all">
                                {preview.target}
                            </p>
                            {preview.switchingWorkspace && (
                                <p className="font-medium">
                                    {t(`${scope}.uploads.switching`)}
                                </p>
                            )}
                            <p>{t(`${scope}.uploads.scope`)}</p>
                            <DatasetUploadOptions
                                preview
                                busy={busy}
                                uploads={preview.uploads}
                                onChange={(uploads) =>
                                    setPreview({ ...preview, uploads })
                                }
                            />
                            <p className="text-muted-foreground">
                                {t(`${scope}.uploads.description`)}
                            </p>
                            <DatasetPreviewCounts preview={preview} />
                            <p className="text-muted-foreground">
                                {t(
                                    preview.configuredRemote
                                        ? `${scope}.preview_existing`
                                        : `${scope}.preview_initialize`
                                )}
                            </p>
                            <p className="text-muted-foreground">
                                {t(`${scope}.local_only_data`)}
                            </p>
                        </div>
                    ) : (
                        <DatabaseConnectionForm
                            draft={draft}
                            onChange={setDraft}
                            disabled={busy}
                        />
                    )}
                    <DialogFooter className="flex-wrap">
                        {preview && (
                            <Button
                                type="button"
                                variant="ghost"
                                onClick={testConnection}
                                disabled={busy}
                                className="sm:mr-auto"
                            >
                                {t(`${scope}.test_again`)}
                            </Button>
                        )}
                        <Button
                            type="button"
                            variant="outline"
                            onClick={onClose}
                            disabled={busy}
                        >
                            {t('common.actions.cancel')}
                        </Button>
                        <Button
                            type="submit"
                            disabled={busy || (!preview && !input)}
                        >
                            {t(
                                preview
                                    ? `${scope}.confirm_connect`
                                    : `${scope}.preview_connection`
                            )}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

export function DatasetBackupsDialog({
    busy,
    onClose,
    onStage
}: {
    busy: boolean;
    onClose: () => void;
    onStage: (id: string) => void;
}) {
    const { t, i18n } = useTranslation();
    const { data, isPending, isError, error } = useQuery({
        queryKey: datasetSyncBackupsKey,
        queryFn: datasetSyncService.backups,
        retry: false
    });
    const formatter = new Intl.DateTimeFormat(i18n.resolvedLanguage, {
        dateStyle: 'medium',
        timeStyle: 'short'
    });

    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && !busy) onClose();
            }}
        >
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t(`${scope}.cloud_backups`)}</DialogTitle>
                    <DialogDescription>
                        {t(`${scope}.backups_description`)}
                    </DialogDescription>
                </DialogHeader>
                {isPending ? (
                    <p className="text-muted-foreground text-sm" role="status">
                        {t(`${scope}.loading`)}
                    </p>
                ) : null}
                {isError ? (
                    <p className="text-destructive text-sm" role="alert">
                        {userFacingErrorMessage(
                            error,
                            t(`${scope}.operation_failed`)
                        )}
                    </p>
                ) : null}
                {data?.length === 0 ? (
                    <p className="text-muted-foreground text-sm">
                        {t(`${scope}.no_backups`)}
                    </p>
                ) : null}
                {data?.length ? (
                    <ul className="max-h-72 space-y-2 overflow-y-auto">
                        {data.map((backup) => {
                            const date = new Date(backup.createdAt);
                            const bytes = Number(backup.byteLen);
                            return (
                                <li
                                    key={backup.id}
                                    className="border-stroke-subtle flex items-center justify-between gap-3 rounded-lg border p-3"
                                >
                                    <div className="min-w-0">
                                        <p className="text-sm font-medium">
                                            {Number.isNaN(date.valueOf())
                                                ? backup.createdAt
                                                : formatter.format(date)}
                                        </p>
                                        {Number.isFinite(bytes) &&
                                        bytes >= 0 ? (
                                            <p className="text-muted-foreground text-xs">
                                                {formatBytes(bytes)}
                                            </p>
                                        ) : null}
                                    </div>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        disabled={busy}
                                        onClick={() => onStage(backup.id)}
                                    >
                                        {t(`${scope}.review_restore`)}
                                    </Button>
                                </li>
                            );
                        })}
                    </ul>
                ) : null}
                <DialogFooter>
                    <Button
                        type="button"
                        variant="outline"
                        onClick={onClose}
                        disabled={busy}
                    >
                        {t('common.actions.close')}
                    </Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
