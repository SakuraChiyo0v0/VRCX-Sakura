// @vitest-environment jsdom

import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { useOfflineRecordStore } from '@/state/offlineRecordStore';

import { useActivityHeatmap } from './useActivityHeatmap';
import { useActivityPageResource } from './useActivityPageResource';

const api = vi.hoisted(() => ({
    appActivityPageView: vi.fn(),
    loadActivityView: vi.fn()
}));
vi.mock('@/platform/tauri/bindings', () => ({ commands: api }));
vi.mock('@/services/userActivityViewService', () => ({
    userActivityViewService: api
}));

afterEach(cleanup);

it('reloads the current activity range on sync and ignores late results for a previous account', async () => {
    const stalePage = Promise.withResolvers<unknown>();
    const staleHeatmap = Promise.withResolvers<unknown>();
    api.appActivityPageView
        .mockReturnValueOnce(stalePage.promise)
        .mockResolvedValueOnce({ windowToMs: 123 })
        .mockResolvedValueOnce({ windowToMs: 456 });
    api.loadActivityView
        .mockReturnValueOnce(staleHeatmap.promise)
        .mockResolvedValueOnce({ rawBuckets: [2] })
        .mockResolvedValueOnce({ rawBuckets: [3] });
    const { result, rerender } = renderHook(
        (owner) => ({
            page: useActivityPageResource(owner, 90, null, 'days'),
            heatmap: useActivityHeatmap(owner, '90')
        }),
        { initialProps: 'usr_previous' }
    );
    rerender('usr_current');
    await act(async () => {});
    expect(result.current.page.view?.windowToMs).toBe(123);
    expect(result.current.heatmap.rawBuckets).toEqual([2]);

    await act(async () => useOfflineRecordStore.getState().markBackfilled());
    expect(api.appActivityPageView).toHaveBeenLastCalledWith(
        expect.objectContaining({
            ownerUserId: 'usr_current',
            rangeDays: 90,
            companionOrder: 'days'
        })
    );
    expect(api.loadActivityView).toHaveBeenLastCalledWith(
        expect.objectContaining({
            ownerUserId: 'usr_current',
            userId: 'usr_current',
            rangeDays: 90,
            isSelf: true
        })
    );
    await act(async () => {
        stalePage.resolve({ windowToMs: 1 });
        staleHeatmap.resolve({ rawBuckets: [1] });
    });
    expect(result.current.page.view?.windowToMs).toBe(456);
    expect(result.current.heatmap.rawBuckets).toEqual([3]);
});
