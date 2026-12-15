import { useQuery } from '@tanstack/react-query';
import { HistoryIcon, RefreshCwIcon } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands, type GameDownload } from '@/platform/tauri/bindings';
import { gameRate, gameMedian } from '@/services/resourceCatalog';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent } from '@/ui/shadcn/card';

function rate(value: number | null) {
    if (value === null) return '—';
    return (value < 0.01 ? '< 0.01' : value.toFixed(2)) + ' MB/s';
}

const kinds = ['world', 'avatar'] as const;
export function GameDownloads({ owner }: { owner: string }) {
    const { t } = useTranslation();
    const [kind, setKind] = useState<GameDownload['kind'] | null>(null);
    const [limit, setLimit] = useState(50);
    const records = useQuery({
        queryKey: ['resource-downloads', owner],
        queryFn: () => commands.assetBundleRecentDownloads(),
        retry: false,
        gcTime: 0,
        refetchOnWindowFocus: false
    });
    const items = records.data ?? [];
    const shown = items.filter((item) => !kind || item.kind === kind);
    return (
        <div className="flex flex-col gap-4">
            <div className="flex flex-wrap items-center gap-3">
                <h2 className="flex items-center gap-2 text-sm font-semibold">
                    <HistoryIcon className="size-4" />
                    {t('catalog.logTitle')}
                </h2>
                <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="ml-auto"
                    disabled={records.isFetching}
                    onClick={() => void records.refetch()}
                >
                    <RefreshCwIcon />
                    {t('common.actions.refresh')}
                </Button>
            </div>
            <p className="text-muted-foreground text-xs">
                {t('catalog.logNote')}
            </p>
            {records.isError ? (
                <p role="alert" className="text-sm">
                    {t('catalog.logUnavailable')}
                </p>
            ) : null}
            {items.length ? (
                <>
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                        {kinds.map((k) => {
                            const matches = items.filter(
                                (item) => item.kind === k
                            );
                            const queued = matches.filter(
                                (item) => item.queuedSeconds > 0
                            );
                            return (
                                <Card
                                    key={k}
                                    className={
                                        kind === k ? 'ring-primary ring-1' : ''
                                    }
                                >
                                    <CardContent>
                                        <button
                                            type="button"
                                            className="flex w-full cursor-pointer flex-col gap-1 text-left"
                                            aria-pressed={kind === k}
                                            onClick={() => {
                                                setKind(kind === k ? null : k);
                                                setLimit(50);
                                            }}
                                        >
                                            <span className="text-muted-foreground text-xs">
                                                {t('speed_test.' + k)} ·{' '}
                                                {t('catalog.median')}
                                            </span>
                                            <strong className="text-xl font-semibold tabular-nums">
                                                {rate(gameMedian(matches))}
                                            </strong>
                                            <span className="text-muted-foreground text-xs">
                                                {t('catalog.waits', {
                                                    total: matches.length,
                                                    queued: queued.length,
                                                    seconds: Math.max(
                                                        0,
                                                        ...queued.map(
                                                            (x) =>
                                                                x.queuedSeconds
                                                        )
                                                    )
                                                })}
                                            </span>
                                        </button>
                                    </CardContent>
                                </Card>
                            );
                        })}
                    </div>
                    <div className="overflow-x-auto rounded-lg border">
                        <table className="w-full text-right text-sm whitespace-nowrap tabular-nums">
                            <thead className="bg-muted/50 text-muted-foreground text-xs">
                                <tr>
                                    {[
                                        'time',
                                        'kind',
                                        'size',
                                        'queue',
                                        'transfer',
                                        'estimated'
                                    ].map((k) => (
                                        <th
                                            key={k}
                                            scope="col"
                                            className="px-3 py-2 font-medium first:text-left"
                                        >
                                            {t('catalog.' + k)}
                                        </th>
                                    ))}
                                </tr>
                            </thead>
                            <tbody>
                                {shown.slice(0, limit).map((item, i) => (
                                    <tr key={i} className="border-t">
                                        <td className="px-3 py-2 text-left">
                                            {item.localTime}
                                        </td>
                                        <td className="px-3">
                                            {t('speed_test.' + item.kind)}
                                        </td>
                                        <td className="px-3">
                                            {item.megabytes === null
                                                ? '—'
                                                : item.megabytes.toFixed(1) +
                                                  ' MB'}
                                        </td>
                                        <td className="px-3">
                                            {item.queuedSeconds} s
                                        </td>
                                        <td className="px-3">
                                            {item.transferSeconds
                                                ? item.transferSeconds + ' s'
                                                : '< 1 s'}
                                        </td>
                                        <td className="px-3 font-medium">
                                            {rate(gameRate(item))}
                                        </td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                    {shown.length > limit ? (
                        <Button
                            type="button"
                            variant="outline"
                            onClick={() => setLimit(limit + 50)}
                        >
                            {t('catalog.more')}
                        </Button>
                    ) : null}
                </>
            ) : records.isError ? null : (
                <p
                    role="status"
                    className="text-muted-foreground py-10 text-center text-sm"
                >
                    {records.isPending
                        ? t('catalog.loading')
                        : t('catalog.noTransfers')}
                </p>
            )}
        </div>
    );
}
