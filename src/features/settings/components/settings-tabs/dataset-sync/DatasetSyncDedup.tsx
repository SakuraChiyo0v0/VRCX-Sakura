import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import type { DatasetDedupPreview } from '@/platform/tauri/bindings';
import { datasetSyncService } from '@/services/datasetSyncService';
import { toast } from '@/services/toastService';
import {
    AlertDialog,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle
} from '@/ui/shadcn/alert-dialog';
import { Button } from '@/ui/shadcn/button';

import { Field } from '../../SettingsField';
import type { RunDatasetSyncAction } from './DatasetSyncDialogs';

const scope = 'view.settings.integrations.dataset_sync.dedup';

export function DatasetSyncDedup({
    busy,
    run
}: {
    busy: boolean;
    run: RunDatasetSyncAction;
}) {
    const { t } = useTranslation();
    const [preview, setPreview] = useState<DatasetDedupPreview | null>(null);
    return (
        <Field
            settingId="integrations.dataset-sync.dedup"
            label={t(`${scope}.title`)}
            description={t(`${scope}.description`)}
        >
            <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() =>
                    run(datasetSyncService.previewDedup, (result) => {
                        if (result.total > 0) {
                            setPreview(result);
                        } else {
                            toast.add({
                                type: 'info',
                                title: t(`${scope}.empty`)
                            });
                        }
                    })
                }
            >
                {t(`${scope}.scan`)}
            </Button>
            <AlertDialog
                open={preview !== null}
                onOpenChange={(open) => {
                    if (!open && !busy) setPreview(null);
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t(`${scope}.preview`)}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {t(`${scope}.preview_counts`, {
                                count: preview?.total ?? 0,
                                local: preview?.local ?? 0,
                                remote: preview?.remote ?? 0
                            })}{' '}
                            {t(`${scope}.confirm_description`)}
                            {preview?.hasMore ? ` ${t(`${scope}.more`)}` : null}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <Button
                            type="button"
                            variant="outline"
                            disabled={busy}
                            onClick={() => setPreview(null)}
                        >
                            {t('common.actions.cancel')}
                        </Button>
                        <Button
                            type="button"
                            variant="destructive"
                            disabled={busy || !preview}
                            onClick={() => {
                                if (!preview) return;
                                const token = preview.token;
                                setPreview(null);
                                run(
                                    () =>
                                        datasetSyncService.confirmDedup(token),
                                    (result) => {
                                        toast.add({
                                            type: result.pendingLocal
                                                ? 'info'
                                                : 'success',
                                            title: t(
                                                `${scope}.${result.pendingLocal ? 'completed_pending' : 'completed'}`,
                                                { count: result.total }
                                            ),
                                            description: t(
                                                `${scope}.locations`,
                                                {
                                                    local: result.local,
                                                    remote: result.remote
                                                }
                                            )
                                        });
                                    }
                                );
                            }}
                        >
                            {t(`${scope}.confirm`)}
                        </Button>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </Field>
    );
}
