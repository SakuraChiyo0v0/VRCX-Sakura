import { expect, it, vi } from 'vitest';

import { toDateInputValue } from '@/lib/dateRange';
import feedRepository from '@/repositories/feedRepository';

import { emptyFeedDays } from './useFeedCalendar';

vi.mock('@/repositories/feedRepository', () => ({
    default: { queryFeed: vi.fn() }
}));

const scope = {
    excludedUserIds: ['hidden'],
    locationHiddenUserIds: ['private']
};
const month = new Date(2024, 1, 9);
const today = new Date(2024, 2, 2);

it('skips empty gaps and whole occupied days using local dates without querying future days', async () => {
    const query = vi.mocked(feedRepository.queryFeed).mockReset();
    query.mockResolvedValueOnce([
        { created_at: new Date(2024, 2, 1, 0, 5).toISOString() },
        { created_at: new Date(2024, 1, 29, 23, 59).toISOString() }
    ]);
    const empty = await emptyFeedDays(
        'me',
        scope,
        month,
        today,
        new AbortController().signal
    );
    expect(query).toHaveBeenNthCalledWith(1, {
        userId: 'me',
        excludedFavoriteUserIds: ['hidden'],
        locationHiddenUserIds: ['private'],
        maxEntries: 16,
        dateFrom: new Date(2024, 1, 1).toISOString(),
        dateTo: new Date(2024, 2, 2, 23, 59, 59, 999).toISOString()
    });
    expect(query).toHaveBeenCalledTimes(1);
    const keys = empty.map(toDateInputValue);
    expect(keys).toHaveLength(29);
    expect(keys.slice(0, 2)).toEqual(['2024-03-02', '2024-02-28']);
    expect(keys.at(-1)).toBe('2024-02-01');
});

it('stops probing after the calendar closes', async () => {
    const controller = new AbortController();
    const query = vi
        .mocked(feedRepository.queryFeed)
        .mockReset()
        .mockImplementation(async () => {
            controller.abort();
            return [{ created_at: today.toISOString() }];
        });
    await emptyFeedDays('me', scope, month, today, controller.signal);
    expect(query).toHaveBeenCalledTimes(1);
});

it('rechecks both sides of a full page and reuses occupied dates across opens', async () => {
    const hit = new Date(2024, 1, 29);
    const cache = new Map<string, number>();
    const query = vi
        .mocked(feedRepository.queryFeed)
        .mockReset()
        .mockImplementation(async ({ dateFrom, dateTo, maxEntries }) =>
            dateFrom! <= hit.toISOString() && dateTo! >= hit.toISOString()
                ? Array.from({ length: maxEntries! }, () => ({
                      created_at: hit.toISOString()
                  }))
                : []
        );
    for (let i = 0; i < 2; i++) {
        const dates = await emptyFeedDays(
            'me',
            scope,
            month,
            today,
            new AbortController().signal,
            cache
        );
        expect(dates).toHaveLength(30);
        expect(dates.map(toDateInputValue)).not.toContain('2024-02-29');
    }
    expect(query).toHaveBeenCalledTimes(5);
});
