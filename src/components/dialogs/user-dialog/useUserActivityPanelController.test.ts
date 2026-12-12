// @vitest-environment jsdom

import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { useOfflineRecordStore } from '@/state/offlineRecordStore';

import { useUserActivityPanelController } from './useUserActivityPanelController';

const api = vi.hoisted(() => ({
    loadActivityView: vi.fn(),
    loadOverlapView: vi.fn()
}));
vi.mock('@/repositories/configRepository', () => ({
    default: {
        getString: async (_: string, fallback: string) => fallback,
        getBool: async (_: string, fallback: boolean) => fallback
    }
}));
vi.mock('@/services/userActivityViewService', () => ({
    userActivityViewService: api
}));
vi.mock('@/services/toastService', () => ({ toast: { add: vi.fn() } }));

beforeEach(() => {
    vi.resetAllMocks();
    api.loadActivityView.mockResolvedValue({
        hasAnyData: true,
        filteredEventCount: 1
    });
    api.loadOverlapView.mockResolvedValue({
        hasOverlapData: true,
        overlapPercent: 20
    });
});
afterEach(cleanup);

function openPanel() {
    return renderHook(
        (active) =>
            useUserActivityPanelController({
                active,
                activityContextKey: 'usr_current:usr_friend',
                currentUserId: 'usr_current',
                userId: 'usr_friend',
                dayLabels: [],
                failedToLoadMessage: 'Failed'
            }),
        { initialProps: true }
    );
}

it('refreshes both views after sync, deferring queries while the tab is inactive', async () => {
    const { result, rerender } = openPanel();
    await act(async () => {});
    expect(result.current.filteredEventCount).toBe(1);
    api.loadActivityView.mockResolvedValue({
        hasAnyData: true,
        filteredEventCount: 2
    });
    api.loadOverlapView.mockResolvedValue({
        hasOverlapData: true,
        overlapPercent: 30
    });
    await act(async () => useOfflineRecordStore.getState().markBackfilled());
    expect(result.current.filteredEventCount).toBe(2);
    expect(result.current.overlapPercent).toBe(30);
    expect(api.loadOverlapView).toHaveBeenLastCalledWith(
        expect.objectContaining({
            ownerUserId: 'usr_current',
            targetUserId: 'usr_friend',
            forceRefresh: true
        })
    );

    rerender(false);
    act(() => useOfflineRecordStore.getState().markBackfilled());
    expect(api.loadActivityView).toHaveBeenCalledTimes(2);
    rerender(true);
    await act(async () => {});
    expect(api.loadActivityView).toHaveBeenCalledTimes(3);
    expect(api.loadActivityView).toHaveBeenLastCalledWith(
        expect.objectContaining({
            ownerUserId: 'usr_current',
            userId: 'usr_friend',
            forceRefresh: true
        })
    );
});

it('retries an interrupted backfill when the same tab opens again', async () => {
    const { result, rerender } = openPanel();
    await act(async () => {});
    const stale = Promise.withResolvers<unknown>();
    api.loadActivityView
        .mockReturnValueOnce(stale.promise)
        .mockResolvedValueOnce({ hasAnyData: true, filteredEventCount: 3 });
    act(() => useOfflineRecordStore.getState().markBackfilled());
    rerender(false);
    rerender(true);
    await act(async () =>
        stale.resolve({ hasAnyData: true, filteredEventCount: 2 })
    );
    expect(result.current.filteredEventCount).toBe(3);
});
