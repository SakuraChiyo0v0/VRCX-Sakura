import { useQuery } from '@tanstack/react-query';
import { ChevronRightIcon } from 'lucide-react';
import { useTranslation } from 'react-i18next';

import { userFacingErrorMessage } from '@/lib/errorDisplay';
import {
    datasetSyncService,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import { Button } from '@/ui/shadcn/button';
import {
    Collapsible,
    CollapsibleContent,
    CollapsibleTrigger
} from '@/ui/shadcn/collapsible';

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
            className="flex w-full min-w-0 flex-col gap-2"
            aria-label={t(`${scope}.conflicts_title`)}
        >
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
            <div className="flex max-h-96 flex-col gap-2 overflow-auto">
                {data?.map((conflict) => (
                    <Collapsible
                        key={JSON.stringify([conflict.dataset, conflict.key])}
                        className="border-stroke-subtle rounded-lg border"
                    >
                        <CollapsibleTrigger className="focus-visible:ring-ring flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left transition-colors duration-(--motion-fast) ease-(--ease-out-ui) outline-none hover:bg-(--state-hover-surface) focus-visible:ring-2 aria-expanded:bg-(--state-pressed-surface) motion-reduce:transition-none">
                            <ChevronRightIcon
                                aria-hidden="true"
                                className="text-muted-foreground size-4 shrink-0 transition-transform duration-(--motion-fast) ease-(--ease-out-ui) aria-expanded:rotate-90 motion-reduce:transition-none"
                            />
                            <span className="min-w-0 flex-1 text-sm font-medium break-all">
                                {conflict.dataset} · {conflict.key}
                            </span>
                        </CollapsibleTrigger>
                        <CollapsibleContent keepMounted>
                            <div className="border-stroke-subtle flex flex-col gap-3 border-t p-3 sm:flex-row">
                                {(['local', 'remote'] as const).map(
                                    (choice) => (
                                        <div
                                            key={choice}
                                            className="bg-muted/40 flex min-w-0 flex-1 flex-col gap-2 rounded-lg p-2.5"
                                        >
                                            <p className="text-muted-foreground text-xs font-medium">
                                                {t(
                                                    `${scope}.${choice}_version`
                                                )}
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
                                    )
                                )}
                            </div>
                        </CollapsibleContent>
                    </Collapsible>
                ))}
            </div>
        </section>
    );
}
