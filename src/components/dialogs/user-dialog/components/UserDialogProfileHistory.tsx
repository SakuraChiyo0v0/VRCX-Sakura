import { useInfiniteQuery } from '@tanstack/react-query';
import { ArrowLeftIcon, HistoryIcon, RotateCwIcon } from 'lucide-react';
import { useEffect, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';

import { EmptyState, LoadingState } from '@/components/layout/PageScaffold';
import { formatDateTime } from '@/lib/dateTime';
import { userFacingErrorMessage } from '@/lib/errorDisplay';
import { commands, type ProfileHistoryCursor } from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/ui/shadcn/tooltip';

import {
    profileHistoryScope as scope,
    type ProfileTextField
} from '../profileHistoryDiff';
import { UserDialogProfileChangeDiff } from './UserDialogProfileChangeDiff';

const titles = {
    bio: `${scope}.title`,
    statusDescription: `${scope}.signature_title`
};

export function ProfileHistoryButton({
    field,
    onOpen
}: {
    field: ProfileTextField;
    onOpen: (trigger: HTMLButtonElement) => void;
}) {
    const { t } = useTranslation();
    const label = t(titles[field]);
    return (
        <Tooltip>
            <TooltipTrigger
                render={
                    <Button
                        type="button"
                        size="icon-xs"
                        variant="ghost"
                        className={
                            field === 'statusDescription'
                                ? '-my-0.5'
                                : undefined
                        }
                        aria-label={label}
                        data-profile-history-trigger={field}
                        onClick={(event) => onOpen(event.currentTarget)}
                    >
                        <HistoryIcon className="size-3.5" />
                    </Button>
                }
            />
            <TooltipContent>{label}</TooltipContent>
        </Tooltip>
    );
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
    field,
    onBack
}: {
    ownerId: string;
    targetUserId: string;
    field: ProfileTextField;
    onBack: () => void;
}) {
    const { t } = useTranslation();
    const headingId = useId();
    const backButton = useRef<HTMLButtonElement>(null);
    const fields = [field];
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
        enabled: Boolean(ownerId && targetUserId),
        staleTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });
    const entries =
        query.data?.pages.flatMap((page) =>
            page.entries.filter((entry) => entry.field === field)
        ) ?? [];

    useEffect(() => {
        backButton.current?.focus();
        const panel = backButton.current?.closest('[role="tabpanel"]');
        if (panel) panel.scrollTop = 0;
    }, [ownerId, targetUserId, field]);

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
                        {t(titles[field])}
                    </h2>
                </div>
                <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="shrink-0"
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
            {query.isSuccess && !entries.length ? (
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
                                className="min-w-0 space-y-2 rounded-xl border p-3 @lg/history:p-4"
                            >
                                <time
                                    dateTime={observedAt}
                                    className="text-muted-foreground block text-xs tabular-nums"
                                >
                                    {formatTime(observedAt)}
                                </time>
                                <UserDialogProfileChangeDiff
                                    field={field}
                                    change={entry}
                                />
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
                    disabled={query.isFetching}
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
