import { useInfiniteQuery } from '@tanstack/react-query';
import { ArrowLeftIcon, HistoryIcon, RotateCwIcon } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { EmptyState, LoadingState } from '@/components/layout/PageScaffold';
import {
    readStoredJson,
    STORAGE_KEYS,
    writeStoredText
} from '@/lib/browserStorage';
import { formatDateTime } from '@/lib/dateTime';
import { userFacingErrorMessage } from '@/lib/errorDisplay';
import { commands, type ProfileHistoryCursor } from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { ToggleGroup, ToggleGroupItem } from '@/ui/shadcn/toggle-group';

import {
    profileHistoryFieldLabels as fieldLabels,
    profileHistoryFields,
    profileHistoryScope as scope
} from '../profileHistoryDiff';
import { UserDialogProfileChangeDiff } from './UserDialogProfileChangeDiff';

function readFields() {
    const stored = readStoredJson(STORAGE_KEYS.userDialogProfileHistoryFields);
    return Array.isArray(stored)
        ? profileHistoryFields.filter((field) => stored.includes(field))
        : profileHistoryFields;
}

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
    const [fields, setFields] = useState(readFields);
    const hasSelection = fields.length > 0;
    const query = useInfiniteQuery({
        queryKey: ['profile-history', ownerId, targetUserId, fields],
        initialPageParam: null as ProfileHistoryCursor | null,
        queryFn: ({ pageParam }) =>
            commands.appProfileHistoryQuery({
                expectedOwnerUserId: ownerId,
                targetUserId,
                fields,
                cursor: pageParam
            }),
        getNextPageParam: (page) => page.nextCursor,
        enabled: Boolean(ownerId && targetUserId && hasSelection),
        staleTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });
    const entries = query.data?.pages.flatMap((page) => page.entries) ?? [];

    useEffect(() => {
        backButton.current?.focus();
        const panel = backButton.current?.closest('[role="tabpanel"]');
        if (panel) panel.scrollTop = 0;
    }, []);

    function updateFields(next: string[]) {
        const selected = profileHistoryFields.filter((field) =>
            next.includes(field)
        );
        setFields(selected);
        writeStoredText(
            STORAGE_KEYS.userDialogProfileHistoryFields,
            JSON.stringify(selected)
        );
    }

    return (
        <section
            className="@container/history flex min-w-0 flex-col gap-5"
            aria-labelledby={headingId}
        >
            <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
                <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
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
                    <h2 id={headingId} className="text-lg font-semibold">
                        {t(`${scope}.title`)}
                    </h2>
                </div>
                <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="shrink-0"
                    disabled={!hasSelection || query.isFetching}
                    onClick={() => void query.refetch()}
                >
                    <RotateCwIcon data-icon="inline-start" />
                    {t('common.actions.refresh')}
                </Button>
            </div>
            <ToggleGroup
                aria-label={t(`${scope}.filter_by_field`)}
                className="w-full min-w-0 flex-wrap gap-2"
                multiple
                value={fields}
                onValueChange={updateFields}
            >
                {profileHistoryFields.map((field) => (
                    <ToggleGroupItem
                        key={field}
                        value={field}
                        className="bg-muted/45 text-muted-foreground data-pressed:border-primary/20 data-pressed:bg-primary/10 data-pressed:text-foreground max-w-full rounded-full px-3 text-sm whitespace-normal"
                    >
                        {t(`${scope}.fields.${fieldLabels[field]}`)}
                    </ToggleGroupItem>
                ))}
            </ToggleGroup>
            {!hasSelection ? (
                <EmptyState
                    variant="table"
                    icon={HistoryIcon}
                    title={t(`${scope}.select_fields`)}
                />
            ) : null}
            {hasSelection && query.isPending ? (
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
            {hasSelection && query.isSuccess && !entries.length ? (
                <EmptyState
                    variant="table"
                    icon={HistoryIcon}
                    title={t(`${scope}.no_history`)}
                    description={t(`${scope}.no_history_detail`)}
                />
            ) : null}
            {entries.length ? (
                <ol className="flex min-w-0 flex-col gap-4">
                    {entries.map((entry) => {
                        const { observedAt, rowId, source } = entry.cursor;
                        return (
                            <li
                                key={`${source}/${rowId}`}
                                className="min-w-0 space-y-3 rounded-xl border p-4 @lg/history:p-5"
                            >
                                <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
                                    <h3 className="text-sm font-medium">
                                        {t(
                                            `${scope}.fields.${fieldLabels[entry.field]}`
                                        )}
                                    </h3>
                                    <time
                                        dateTime={observedAt}
                                        className="text-muted-foreground ml-auto text-right text-xs whitespace-nowrap tabular-nums"
                                    >
                                        {formatTime(observedAt)}
                                    </time>
                                </div>
                                <UserDialogProfileChangeDiff change={entry} />
                            </li>
                        );
                    })}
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
