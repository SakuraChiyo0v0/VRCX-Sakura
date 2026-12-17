import { useEffect, useRef, useState } from 'react';

import { useFeedHiddenUserFilters } from '@/components/feed/useFeedHiddenUserFilters';
import {
    toDateInputValue,
    toIsoRangeEnd,
    toIsoRangeStart
} from '@/lib/dateRange';
import { useTodayDate } from '@/lib/useTodayDate';
import feedRepository from '@/repositories/feedRepository';
import { dateFromUnknown } from '@/shared/utils/dateTime';
import { usePreferencesStore } from '@/state/preferencesStore';
import { useRuntimeStore } from '@/state/runtimeStore';

type Scope = ReturnType<typeof useFeedHiddenUserFilters>;

const PAGE_SIZE = 16;
const HIT_TTL = 60_000;

// Live entries precede persisted rows, so a full page may have gaps on
// either side. Probe only contiguous days without a known hit.
export async function emptyFeedDays(
    userId: string,
    scope: Scope,
    month: Date,
    today: Date,
    signal: AbortSignal,
    hits = new Map<string, number>()
) {
    const start = new Date(month.getFullYear(), month.getMonth(), 1);
    const end = new Date(month.getFullYear(), month.getMonth() + 2, 0);
    const cursor = new Date(Math.min(end.getTime(), today.getTime()));
    const days: Date[] = [];
    while (cursor >= start) {
        days.push(new Date(cursor));
        cursor.setDate(cursor.getDate() - 1);
    }
    const now = Date.now();
    for (const [key, expiry] of hits) {
        if (expiry <= now) hits.delete(key);
    }
    const empty: Date[] = [];
    let i = 0;
    while (i < days.length && !signal.aborted) {
        if (hits.has(toDateInputValue(days[i]))) {
            i++;
            continue;
        }
        let endIndex = i + 1;
        while (
            endIndex < days.length &&
            !hits.has(toDateInputValue(days[endIndex]))
        )
            endIndex++;
        const from = toDateInputValue(days[endIndex - 1]);
        const to = toDateInputValue(days[i]);
        const rows = await feedRepository.queryFeed({
            userId,
            excludedFavoriteUserIds: scope.excludedUserIds,
            locationHiddenUserIds: scope.locationHiddenUserIds,
            dateFrom: toIsoRangeStart(from),
            dateTo: toIsoRangeEnd(to),
            maxEntries: PAGE_SIZE
        });
        if (signal.aborted) return [];
        for (const row of rows) {
            const key = toDateInputValue(dateFromUnknown(row.created_at));
            if (!key || key > to || key < from)
                throw new Error('Invalid feed calendar timestamp');
            hits.set(key, now + HIT_TTL);
        }
        if (rows.length < PAGE_SIZE) {
            empty.push(
                ...days
                    .slice(i, endIndex)
                    .filter((day) => !hits.has(toDateInputValue(day)))
            );
            i = endIndex;
        }
    }
    return empty;
}

export function useFeedCalendar() {
    const userId = useRuntimeStore((state) => state.auth.currentUserId);
    const scope = useFeedHiddenUserFilters();
    const disabled = usePreferencesStore(
        (state) => state.feedPersistenceDisabled
    );
    const hits = useRef(new Map<string, number>());
    useEffect(() => {
        hits.current.clear();
    }, [userId, scope, disabled]);
    const today = useTodayDate();
    const [month, onVisibleMonthChange] = useState<Date | null>(null);
    const [mutedDates, setMutedDates] = useState<Date[]>();
    useEffect(() => {
        setMutedDates(undefined);
        if (!month || !userId) return;
        const controller = new AbortController();
        const { signal } = controller;
        const timer = setTimeout(() => {
            emptyFeedDays(userId, scope, month, today, signal, hits.current)
                .then((dates) => {
                    if (!signal.aborted) setMutedDates(dates);
                })
                .catch((error: unknown) => {
                    if (!signal.aborted) console.error(error);
                });
        }, 120);
        return () => {
            clearTimeout(timer);
            controller.abort();
        };
    }, [month, scope, today, userId, disabled]);
    return { onVisibleMonthChange, mutedDates };
}
