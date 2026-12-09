import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';

import { userFacingErrorMessage } from '@/lib/errorDisplay';
import {
    datasetSyncService,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import { Button } from '@/ui/shadcn/button';

import type { RunDatasetSyncAction } from './DatasetSyncDialogs';

const scope = 'view.settings.integrations.dataset_sync';
export const datasetSyncConflictsKey = ['dataset-sync', 'conflicts'] as const;

export function DatasetSyncConflicts({
    busy,
    onStatus,
    run
}: {
    busy: boolean;
    onStatus: (status: DatasetSyncStatus) => void;
    run: RunDatasetSyncAction;
}) {
    const { t } = useTranslation();
    const { data, isPending, isError, error } = useQuery({
        queryKey: datasetSyncConflictsKey,
        queryFn: datasetSyncService.conflicts,
        retry: false,
        refetchInterval: 4_000
    });

    return (
        <section
            className="space-y-2 py-2"
            aria-label={t(`${scope}.conflicts_title`)}
        >
            <p className="text-muted-foreground text-sm">
                {t(`${scope}.conflicts_description`)}
            </p>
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
            <div className="grid max-h-96 gap-2 overflow-auto">
                {data?.map((conflict) => (
                    <details
                        key={JSON.stringify([conflict.dataset, conflict.key])}
                        className="rounded-lg border px-3 py-2"
                    >
                        <summary className="cursor-pointer text-sm font-medium break-all">
                            {conflict.dataset} · {conflict.key}
                        </summary>
                        <div className="mt-3 grid gap-3 sm:grid-cols-2">
                            {(['local', 'remote'] as const).map((choice) => (
                                <div
                                    key={choice}
                                    className="bg-muted/45 flex min-w-0 flex-col gap-2 rounded-md p-2.5"
                                >
                                    <p className="text-muted-foreground text-xs font-medium">
                                        {t(`${scope}.${choice}_version`)}
                                    </p>
                                    <p className="max-h-40 flex-1 overflow-auto text-sm break-words whitespace-pre-wrap">
                                        {(choice === 'local'
                                            ? conflict.localPreview
                                            : conflict.remotePreview) ??
                                            t(`${scope}.deleted`)}
                                    </p>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        className="self-start"
                                        disabled={busy}
                                        onClick={() =>
                                            run(
                                                () =>
                                                    datasetSyncService.resolve(
                                                        conflict,
                                                        choice
                                                    ),
                                                onStatus
                                            )
                                        }
                                    >
                                        {t(`${scope}.choose_${choice}`)}
                                    </Button>
                                </div>
                            ))}
                        </div>
                    </details>
                ))}
            </div>
        </section>
    );
}
