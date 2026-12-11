import { useInfiniteQuery } from '@tanstack/react-query';
import { ArrowLeftIcon, HistoryIcon, RotateCwIcon } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { EmptyState, LoadingState } from '@/components/layout/PageScaffold';
import { formatDateTime } from '@/lib/dateTime';
import { userFacingErrorMessage } from '@/lib/errorDisplay';
import { commands, type ProfileHistoryCursor } from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';

import {
    compareProfileHistory,
    groupProfileHistory,
    profileHistoryFieldLabels as fieldLabels,
    profileHistoryScope as scope
} from '../profileHistoryDiff';
import { UserDialogProfileChangeDiff } from './UserDialogProfileChangeDiff';

function formatTime(time: string) {
    return formatDateTime(time, {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit'
    });
}

export function UserDialogProfileHistory({
    ownerId,
    targetUserId,
    onBack
}: {
    ownerId: string;
    targetUserId: string;
    onBack: () => void;
}) {
    const { t } = useTranslation();
    const headingId = useId();
    const backButton = useRef<HTMLButtonElement>(null);
    const [bioOnly, setBioOnly] = useState(true);
    const [selected, setSelected] = useState<string[]>([]);
    const query = useInfiniteQuery({
        queryKey: ['profile-history', ownerId, targetUserId, bioOnly],
        initialPageParam: null as ProfileHistoryCursor | null,
        queryFn: ({ pageParam }) =>
            commands.appProfileHistoryQuery({
                expectedOwnerUserId: ownerId,
                targetUserId,
                bioOnly,
                cursor: pageParam
            }),
        getNextPageParam: (page) => page.nextCursor,
        enabled: Boolean(ownerId && targetUserId),
        staleTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });
    const groups = groupProfileHistory(
        query.data?.pages.flatMap((page) => page.entries) ?? []
    );
    const comparison = compareProfileHistory(groups, selected);

    useEffect(() => {
        backButton.current?.focus();
        const panel = backButton.current?.closest('[role="tabpanel"]');
        if (panel) panel.scrollTop = 0;
    }, []);

    function setFilter(next: boolean) {
        if (next === bioOnly) return;
        setSelected([]);
        setBioOnly(next);
    }

    return (
        <section
            className="flex min-w-0 flex-col gap-3"
            aria-labelledby={headingId}
        >
            <div className="flex flex-wrap items-center gap-2">
                <Button
                    ref={backButton}
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={onBack}
                >
                    <ArrowLeftIcon data-icon="inline-start" />
                    {t(`${scope}.back`)}
                </Button>
                <h2 id={headingId} className="text-base font-semibold">
                    {t(`${scope}.title`)}
                </h2>
            </div>
            <div className="flex flex-wrap gap-2">
                {[true, false].map((value) => (
                    <Button
                        key={String(value)}
                        type="button"
                        size="sm"
                        variant={bioOnly === value ? 'secondary' : 'ghost'}
                        aria-pressed={bioOnly === value}
                        onClick={() => setFilter(value)}
                    >
                        {t(`${scope}.${value ? 'bio_only' : 'all_fields'}`)}
                    </Button>
                ))}
                <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="ml-auto"
                    disabled={query.isFetching}
                    onClick={() => void query.refetch()}
                >
                    <RotateCwIcon data-icon="inline-start" />
                    {t('common.actions.refresh')}
                </Button>
            </div>
            {query.isPending ? (
                <LoadingState label={t(`${scope}.loading`)} />
            ) : null}
            {query.isError ? (
                <div role="alert" className="flex flex-wrap items-center gap-2">
                    <span>
                        {userFacingErrorMessage(
                            query.error,
                            t(`${scope}.error`)
                        )}
                    </span>
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => void query.refetch()}
                    >
                        {t(`${scope}.retry`)}
                    </Button>
                </div>
            ) : null}
            {query.isSuccess && !groups.length ? (
                <EmptyState
                    variant="table"
                    icon={HistoryIcon}
                    title={t(`${scope}.no_history`)}
                    description={t(`${scope}.no_history_detail`)}
                />
            ) : null}
            {comparison ? (
                <section
                    className="flex flex-col gap-2 rounded-xl border p-3"
                    aria-live="polite"
                >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                        <h3 className="font-medium">{t(`${scope}.compare`)}</h3>
                        <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            onClick={() => setSelected([])}
                        >
                            {t(`${scope}.clear_comparison`)}
                        </Button>
                    </div>
                    <p className="text-muted-foreground text-xs">
                        {formatTime(comparison.older)} →{' '}
                        {formatTime(comparison.newer)}
                    </p>
                    {comparison.changes.length ? (
                        comparison.changes.map((change) => (
                            <div key={change.field} className="space-y-1">
                                <h4 className="text-sm font-medium">
                                    {t(
                                        `${scope}.fields.${fieldLabels[change.field]}`
                                    )}
                                </h4>
                                <UserDialogProfileChangeDiff change={change} />
                            </div>
                        ))
                    ) : (
                        <p className="text-muted-foreground text-sm">
                            {t(`${scope}.no_difference`)}
                        </p>
                    )}
                </section>
            ) : null}
            {groups.length ? (
                <ol className="flex min-w-0 flex-col gap-2">
                    {groups.map((group) => (
                        <li
                            key={group.id}
                            className="flex min-w-0 items-start gap-2 rounded-xl border p-3"
                        >
                            <details className="min-w-0 flex-1">
                                <summary className="cursor-pointer text-sm font-medium">
                                    {group.entries
                                        .map((entry) =>
                                            t(
                                                `${scope}.fields.${fieldLabels[entry.field]}`
                                            )
                                        )
                                        .join(' · ')}
                                    <time
                                        dateTime={group.observedAt}
                                        className="text-muted-foreground ml-2 inline-block text-xs font-normal tabular-nums"
                                    >
                                        {t(`${scope}.observed_at`, {
                                            time: formatTime(group.observedAt)
                                        })}
                                    </time>
                                </summary>
                                <div className="mt-3 flex min-w-0 flex-col gap-3">
                                    {group.entries.map((entry) => (
                                        <div
                                            key={entry.field}
                                            className="space-y-1"
                                        >
                                            {group.entries.length > 1 ? (
                                                <h4 className="text-sm font-medium">
                                                    {t(
                                                        `${scope}.fields.${fieldLabels[entry.field]}`
                                                    )}
                                                </h4>
                                            ) : null}
                                            {entry.priorObservedAt ? (
                                                <p className="text-muted-foreground text-xs">
                                                    {t(
                                                        `${scope}.previously_seen`,
                                                        {
                                                            time: formatTime(
                                                                entry.priorObservedAt
                                                            )
                                                        }
                                                    )}
                                                </p>
                                            ) : null}
                                            <UserDialogProfileChangeDiff
                                                change={entry}
                                            />
                                        </div>
                                    ))}
                                </div>
                            </details>
                            <Button
                                type="button"
                                variant={
                                    selected.includes(group.id)
                                        ? 'secondary'
                                        : 'ghost'
                                }
                                size="sm"
                                aria-pressed={selected.includes(group.id)}
                                onClick={() =>
                                    setSelected((current) =>
                                        current.includes(group.id)
                                            ? current.filter(
                                                  (id) => id !== group.id
                                              )
                                            : [...current.slice(-1), group.id]
                                    )
                                }
                            >
                                {t(`${scope}.select_version`)}
                            </Button>
                        </li>
                    ))}
                </ol>
            ) : null}
            {query.hasNextPage ? (
                <Button
                    className="self-start"
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={query.isFetchingNextPage}
                    onClick={() => void query.fetchNextPage()}
                >
                    {t(
                        `${scope}.${query.isFetchingNextPage ? 'loading' : 'load_more'}`
                    )}
                </Button>
            ) : null}
        </section>
    );
}
