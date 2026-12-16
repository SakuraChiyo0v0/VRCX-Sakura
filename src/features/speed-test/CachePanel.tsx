import {
    ChevronRightIcon,
    DatabaseIcon,
    FolderIcon,
    Globe2Icon,
    HardDriveIcon,
    RefreshCwIcon
} from 'lucide-react';
import { useLayoutEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    ResourceBadge,
    StorePicker
} from '@/components/resource-cache/ResourceStatus';
import { cn } from '@/lib/utils';
import { openWorldDialog } from '@/services/dialogService';
import {
    formatBytes,
    joinInventory,
    type ResourceRow,
    versionNumbers
} from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';

import { CacheCleanup } from './CacheCleanup';
import { WorldLookup } from './WorldLookup';
import { useWorldLookup } from './WorldLookupProvider';

function when(seconds: number | null) {
    return seconds ? new Date(seconds * 1000).toLocaleString() : '—';
}

function Version({ value }: { value: string }) {
    const pair = versionNumbers(value);
    return (
        <span className="font-mono text-xs break-all">
            {pair ? 'v' + pair.file + ' · ' + pair.variant : value}
        </span>
    );
}

function ResourceLine({ row }: { row: ResourceRow }) {
    const { t } = useTranslation();
    const { entry, link, state } = row;
    const [expanded, setExpanded] = useState(false);
    return (
        <li className="border-b last:border-0">
            <button
                type="button"
                aria-expanded={expanded}
                className="hover:bg-muted/45 flex w-full cursor-pointer flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2.5 text-left"
                onClick={() => setExpanded(!expanded)}
            >
                <ChevronRightIcon
                    className={cn(
                        'text-muted-foreground size-3.5',
                        expanded && 'rotate-90'
                    )}
                />
                {entry.kind === 'world' ? (
                    <Globe2Icon className="text-primary size-4" />
                ) : (
                    <FolderIcon className="text-muted-foreground size-4" />
                )}
                <span className="flex min-w-36 flex-1 flex-col gap-0.5">
                    <span className="truncate text-sm font-medium">
                        {link?.name ?? entry.directory}
                    </span>
                    <span className="text-muted-foreground truncate text-xs">
                        {link
                            ? entry.directory
                            : t('catalog.kind_' + entry.kind)}
                    </span>
                </span>
                {entry.locked ? (
                    <span className="text-muted-foreground text-xs">
                        {t('catalog.lock')}
                    </span>
                ) : null}
                <ResourceBadge state={state} />
                <span className="ml-auto min-w-20 text-right text-xs tabular-nums">
                    {formatBytes(entry.bytes)}
                </span>
            </button>
            {expanded ? (
                <div className="bg-muted/35 flex flex-col gap-2 px-4 py-3 text-xs">
                    {state === 'fileChanged' || state === 'variantChanged' ? (
                        <p className="font-medium">
                            {t(
                                state === 'fileChanged'
                                    ? 'catalog.fileHint'
                                    : 'catalog.variantHint'
                            )}
                        </p>
                    ) : null}
                    <div className="grid gap-x-4 gap-y-2 sm:grid-cols-2">
                        {link ? (
                            <>
                                <div>
                                    {t('catalog.onDisk')}{' '}
                                    <Version value={entry.version} />
                                </div>
                                <div>
                                    {t('catalog.onServer')}{' '}
                                    <Version value={link.version} />
                                </div>
                            </>
                        ) : null}
                        <div>
                            {t('catalog.modified')}{' '}
                            <span className="tabular-nums">
                                {when(entry.modified)}
                            </span>
                        </div>
                        <div>
                            {t('catalog.touched')}{' '}
                            <span className="tabular-nums">
                                {when(entry.touched)}
                            </span>
                        </div>
                    </div>
                    <code className="text-muted-foreground break-all">
                        {entry.directory}/{entry.version}
                    </code>
                    {entry.locked ? (
                        <p className="text-muted-foreground">
                            {t('catalog.lockNote')}
                        </p>
                    ) : null}
                    {link ? (
                        <div className="flex flex-wrap items-center gap-2">
                            <code className="break-all">{link.worldId}</code>
                            <span className="text-muted-foreground">
                                {t('catalog.checked')} {when(link.checkedAt)}
                            </span>
                            <Button
                                type="button"
                                size="sm"
                                variant="outline"
                                className="ml-auto"
                                onClick={() =>
                                    openWorldDialog({ worldId: link.worldId })
                                }
                            >
                                {t('catalog.details')}
                            </Button>
                        </div>
                    ) : null}
                </div>
            ) : null}
        </li>
    );
}

const filters = ['worlds', 'changed', 'unmapped', 'all'] as const;
type Filter = (typeof filters)[number];
function matches(row: ResourceRow, filter: Filter) {
    if (filter === 'all') return true;
    if (filter === 'changed')
        return row.state === 'variantChanged' || row.state === 'fileChanged';
    if (filter === 'unmapped') return row.entry.kind === 'world' && !row.link;
    return row.entry.kind === 'world';
}

function Contents({ catalog }: { catalog: ResourceCatalog }) {
    const { t } = useTranslation();
    const [filter, setFilter] = useState<Filter>('worlds');
    const [search, setSearch] = useState('');
    const [limit, setLimit] = useState(40);
    const { data } = catalog;
    const rows = useMemo(
        () => (data ? joinInventory(data.inventory, data.mappings) : []),
        [data]
    );
    const summary = useMemo(
        () => ({
            total: rows.reduce((sum, { entry }) => sum + entry.bytes, 0),
            worldSize: rows.reduce(
                (sum, { entry }) =>
                    sum + (entry.kind === 'world' ? entry.bytes : 0),
                0
            ),
            counts: filters.map(
                (f) => rows.filter((item) => matches(item, f)).length
            )
        }),
        [rows]
    );
    const visible = useMemo(() => {
        const needle = search.trim().toLowerCase();
        return rows.filter(
            (row) =>
                matches(row, filter) &&
                (!needle ||
                    [
                        row.link?.name,
                        row.link?.worldId,
                        row.entry.directory,
                        row.entry.version
                    ].some((s) => s?.toLowerCase().includes(needle)))
        );
    }, [rows, filter, search]);
    if (!data) return null;
    return (
        <>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm">
                <span className="flex items-center gap-1.5">
                    <DatabaseIcon className="text-muted-foreground size-4" />
                    {t('catalog.usage')}{' '}
                    <strong className="font-semibold tabular-nums">
                        {formatBytes(summary.total)}
                    </strong>
                </span>
                <span>
                    {t('catalog.sceneSize')}{' '}
                    <strong className="font-semibold tabular-nums">
                        {formatBytes(summary.worldSize)}
                    </strong>
                </span>
                <span className="text-muted-foreground text-xs">
                    {t('catalog.skipped', { folders: data.inventory.skipped })}
                </span>
            </div>
            {!catalog.stale ? <WorldLookup /> : null}
            <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap gap-1">
                    {filters.map((f, i) => (
                        <Button
                            key={f}
                            type="button"
                            size="sm"
                            variant={filter === f ? 'secondary' : 'ghost'}
                            aria-pressed={filter === f}
                            onClick={() => {
                                setFilter(f);
                                setLimit(40);
                            }}
                        >
                            {t('catalog.' + f)}{' '}
                            <span className="text-muted-foreground tabular-nums">
                                {summary.counts[i]}
                            </span>
                        </Button>
                    ))}
                </div>
                <Input
                    className="min-w-44 flex-1 sm:max-w-64"
                    type="search"
                    placeholder={t('catalog.search')}
                    aria-label={t('catalog.search')}
                    value={search}
                    onChange={(e) => {
                        setSearch(e.target.value);
                        setLimit(40);
                    }}
                />
            </div>
            <p className="text-muted-foreground text-xs">
                {t('catalog.versionNote')}
            </p>
            {visible.length ? (
                <ul className="rounded-lg border">
                    {visible.slice(0, limit).map((row) => (
                        <ResourceLine
                            key={row.entry.directory + '/' + row.entry.version}
                            row={row}
                        />
                    ))}
                </ul>
            ) : (
                <p className="text-muted-foreground py-8 text-center text-sm">
                    {t('catalog.empty')}
                </p>
            )}
            {visible.length > limit ? (
                <Button
                    variant="outline"
                    type="button"
                    onClick={() => setLimit(limit + 40)}
                >
                    {t('catalog.more')}
                </Button>
            ) : null}
        </>
    );
}

export function CachePanel({ owner }: { owner: string }) {
    const { t } = useTranslation();
    const { catalog, setVisible, busy } = useWorldLookup();
    useLayoutEffect(() => {
        setVisible(true);
        return () => setVisible(false);
    }, [setVisible]);
    if (catalog.owner !== owner) return null;
    const {
        id,
        data,
        useLocal,
        loading,
        failed,
        stale,
        workspace,
        configured,
        refresh
    } = catalog;
    return (
        <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-2">
                <StorePicker catalog={catalog} />
                {data ? (
                    <>
                        <Badge variant={stale ? 'destructive' : 'outline'}>
                            {t(
                                stale
                                    ? 'catalog.stale'
                                    : useLocal
                                      ? 'catalog.localScan'
                                      : 'catalog.shared'
                            )}
                        </Badge>
                        <span className="text-muted-foreground text-xs">
                            {t('catalog.scanned')} {when(data.store.scannedAt)}
                        </span>
                    </>
                ) : null}
                <div className="ml-auto flex flex-wrap items-center gap-2">
                    {data ? (
                        <CacheCleanup
                            key={JSON.stringify([owner, workspace, id])}
                            catalog={catalog}
                            busy={busy}
                        />
                    ) : null}
                    <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={loading}
                        onClick={() => void refresh()}
                    >
                        <RefreshCwIcon
                            className={
                                loading
                                    ? 'animate-spin motion-reduce:animate-none'
                                    : ''
                            }
                        />
                        {t(
                            useLocal ? 'catalog.scan' : 'common.actions.refresh'
                        )}
                    </Button>
                </div>
            </div>
            {failed || stale ? (
                <p role="alert" className="text-destructive text-sm">
                    {t(
                        stale
                            ? 'catalog.staleNote'
                            : useLocal
                              ? 'catalog.localError'
                              : 'catalog.sharedError'
                    )}
                </p>
            ) : null}
            {data ? (
                <Contents
                    key={JSON.stringify([owner, workspace, id])}
                    catalog={catalog}
                />
            ) : !failed ? (
                <div className="flex flex-col items-center gap-3 rounded-lg border border-dashed px-5 py-10 text-center">
                    <HardDriveIcon className="text-muted-foreground size-6" />
                    <h2 className="text-sm font-medium">
                        {t(
                            loading
                                ? 'catalog.loading'
                                : useLocal
                                  ? 'catalog.scanTitle'
                                  : configured
                                    ? 'catalog.noStores'
                                    : 'catalog.unbound'
                        )}
                    </h2>
                    {!loading ? (
                        <p className="text-muted-foreground max-w-md text-xs">
                            {t(useLocal ? 'catalog.scanNote' : 'catalog.setup')}
                        </p>
                    ) : null}
                </div>
            ) : null}
        </div>
    );
}
