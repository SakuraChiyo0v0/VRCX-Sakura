// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { useLayoutEffect } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import { lookupWorld } from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';

import { WorldLookup } from './WorldLookup';
import { WorldLookupProvider, useWorldLookup } from './WorldLookupProvider';

const owner = 'usr_test';
const current = vi.hoisted(() => ({ currentUserId: 'usr_test' }));
const selection = vi.hoisted(() => ({
    catalog: null as ResourceCatalog | null
}));
vi.mock('@/services/useResourceCatalog', () => ({
    useResourceCatalog: () => selection.catalog
}));
vi.mock('@/state/runtimeStore', () => ({
    useRuntimeStore: Object.assign(() => current.currentUserId, {
        getState: () => ({ auth: current })
    })
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appGameLogRecentWorldIds: vi.fn() }
}));
vi.mock('@/services/resourceCatalog', async (importOriginal) => ({
    ...(await importOriginal<typeof import('@/services/resourceCatalog')>()),
    lookupWorld: vi.fn()
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const link: WorldMapping = {
    worldId: 'wrld_00000000-0000-4000-8000-000000000001',
    name: 'Moonlit Bay',
    directory: 'B0AB5102509D4590',
    version: '502a206b000000000000000013000000',
    checkedAt: 5
};
function Page() {
    const { setVisible } = useWorldLookup();
    useLayoutEffect(() => {
        setVisible(true);
        return () => setVisible(false);
    }, [setVisible]);
    return <WorldLookup />;
}

function route(showPanel: boolean) {
    return (
        <WorldLookupProvider>
            {showPanel ? <Page /> : <div>other route</div>}
        </WorldLookupProvider>
    );
}

function show() {
    const remember = vi.fn().mockResolvedValue(undefined);
    const store = { label: 'Home', id: 'home', online: true, scannedAt: 5 };
    const catalog: ResourceCatalog = {
        owner,
        id: store.id,
        workspace: 'ws',
        stores: [store],
        configured: true,
        useLocal: false,
        failed: false,
        stale: false,
        loading: false,
        remember,
        refresh: vi.fn(),
        select: vi.fn(),
        data: {
            store,
            localRoot: null,
            cleanupToken: null,
            mappings: [],
            inventory: {
                skipped: 0,
                entries: [
                    {
                        directory: link.directory,
                        version: link.version,
                        kind: 'world',
                        bytes: 2048,
                        modified: 3,
                        touched: 5,
                        locked: false,
                        complete: true
                    }
                ]
            }
        }
    };
    selection.catalog = catalog;
    const result = render(route(true));
    return { ...result, remember };
}

beforeEach(() => {
    vi.resetAllMocks();
    current.currentUserId = owner;
    vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue([
        link.worldId,
        link.worldId
    ]);
    vi.mocked(lookupWorld).mockResolvedValue(link);
});
afterEach(() => {
    cleanup();
    vi.useRealTimers();
});

describe('world identification', () => {
    it('looks up only on request and writes just the matching world once', async () => {
        const { remember } = show();
        expect(commands.appGameLogRecentWorldIds).not.toHaveBeenCalled();
        expect(lookupWorld).not.toHaveBeenCalled();
        fireEvent.click(screen.getByText('catalog.recent'));
        await screen.findByText('catalog.identified');
        expect(commands.appGameLogRecentWorldIds).toHaveBeenCalledWith(owner);
        expect(lookupWorld).toHaveBeenCalledTimes(1);
        expect(remember).toHaveBeenCalledWith([link]);
    });
    it.each(['stop', 'unmount', 'account'])(
        'ignores a late response after %s',
        async (way) => {
            const lookup = Promise.withResolvers<WorldMapping>();
            vi.mocked(lookupWorld).mockReturnValue(lookup.promise);
            const { unmount, remember } = show();
            fireEvent.click(screen.getByText('catalog.recent'));
            await waitFor(() => expect(lookupWorld).toHaveBeenCalledTimes(1));
            if (way === 'stop')
                fireEvent.click(screen.getByText('speed_test.stop'));
            if (way === 'unmount') unmount();
            if (way === 'account') current.currentUserId = 'usr_changed';
            await act(async () => {
                lookup.resolve(link);
                await lookup.promise;
            });
            expect(remember).not.toHaveBeenCalled();
            if (way === 'stop')
                expect(screen.getByText('catalog.stopped')).toBeTruthy();
        }
    );
    it('continues after navigation, saves every 20 checks and throttles across the boundary', async () => {
        vi.useFakeTimers();
        const ids = Array.from(
            { length: 43 },
            (_, i) => link.worldId.slice(0, -4) + String(i).padStart(4, '0')
        );
        vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue(ids);
        vi.mocked(lookupWorld).mockImplementation(async (id) => ({
            ...link,
            worldId: id
        }));
        const { remember, rerender } = show();
        fireEvent.click(screen.getByText('catalog.recent'));
        await act(() => vi.advanceTimersByTimeAsync(1500 * 4));
        expect(lookupWorld).toHaveBeenCalledTimes(5);
        rerender(route(false));
        await act(() => vi.advanceTimersByTimeAsync(1500 * 15 + 1499));
        expect(lookupWorld).toHaveBeenCalledTimes(20);
        expect(remember).toHaveBeenCalledTimes(1);
        expect(remember.mock.calls[0][0]).toHaveLength(20);
        await act(() => vi.advanceTimersByTimeAsync(1));
        rerender(route(true));
        expect(
            screen.getByRole('progressbar').getAttribute('aria-valuenow')
        ).toBe('21');
        expect(
            screen.getByRole('progressbar').getAttribute('aria-valuemax')
        ).toBe('43');
        expect(screen.getByText('speed_test.stop')).toBeTruthy();
        await act(() => vi.advanceTimersByTimeAsync(1500 * 22));
        expect(vi.mocked(lookupWorld).mock.calls.map(([id]) => id)).toEqual(
            ids
        );
        expect(remember.mock.calls.map(([matches]) => matches.length)).toEqual([
            20, 20, 3
        ]);
        expect(commands.appGameLogRecentWorldIds).toHaveBeenCalledTimes(1);
        expect(screen.getByText('catalog.identified')).toBeTruthy();
    });
    it('stops between requests, keeps completed matches and resumes at the next world', async () => {
        vi.useFakeTimers();
        const second = link.worldId.slice(0, -1) + '2';
        vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue([
            link.worldId,
            second
        ]);
        const { remember } = show();
        fireEvent.click(screen.getByText('catalog.recent'));
        await act(() => vi.advanceTimersByTimeAsync(200));
        fireEvent.click(screen.getByText('speed_test.stop'));
        await act(() => vi.advanceTimersByTimeAsync(4000));
        expect(remember).toHaveBeenCalledWith([link]);
        expect(lookupWorld).toHaveBeenCalledTimes(1);
        fireEvent.click(screen.getByText('catalog.continue'));
        await act(() => vi.advanceTimersByTimeAsync(0));
        expect(lookupWorld).toHaveBeenCalledTimes(2);
        expect(lookupWorld).toHaveBeenLastCalledWith(
            second,
            expect.any(String)
        );
        expect(screen.getByText('catalog.identified')).toBeTruthy();
    });
    it('stops on a failed lookup without burning through the remaining worlds', async () => {
        vi.useFakeTimers();
        const second = link.worldId.slice(0, -1) + '2';
        vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue([
            link.worldId,
            second,
            link.worldId.slice(0, -1) + '3'
        ]);
        vi.mocked(lookupWorld)
            .mockResolvedValueOnce(link)
            .mockRejectedValueOnce(new Error('429'));
        const { remember } = show();
        fireEvent.click(screen.getByText('catalog.recent'));
        await act(() => vi.advanceTimersByTimeAsync(9000));
        expect(screen.getByText('catalog.lookupFailed')).toBeTruthy();
        expect(remember).toHaveBeenCalledWith([link]);
        expect(lookupWorld).toHaveBeenCalledTimes(2);
        fireEvent.click(screen.getByText('catalog.continue'));
        await act(() => vi.advanceTimersByTimeAsync(0));
        expect(lookupWorld).toHaveBeenLastCalledWith(
            second,
            expect.any(String)
        );
    });
    it('does not resume an interrupted single world when the user starts a recent-world run', async () => {
        vi.mocked(lookupWorld).mockRejectedValueOnce(new Error('offline'));
        const id = link.worldId.slice(0, -1) + '3';
        show();
        fireEvent.change(screen.getByRole('textbox'), {
            target: { value: id }
        });
        fireEvent.click(screen.getByText('catalog.verify'));
        await screen.findByText('catalog.lookupFailed');
        fireEvent.click(screen.getByText('catalog.recent'));
        await screen.findByText('catalog.identified');
        expect(commands.appGameLogRecentWorldIds).toHaveBeenCalledTimes(1);
        expect(
            vi.mocked(lookupWorld).mock.calls.map(([world]) => world)
        ).toEqual([id, link.worldId]);
    });
    it('retries only the unsaved checks after the store rejects a batch', async () => {
        vi.useFakeTimers();
        const ids = Array.from(
            { length: 22 },
            (_, i) => link.worldId.slice(0, -2) + String(i + 1).padStart(2, '0')
        );
        vi.mocked(commands.appGameLogRecentWorldIds).mockResolvedValue(ids);
        const { remember } = show();
        remember
            .mockResolvedValueOnce(undefined)
            .mockRejectedValueOnce(new Error('store'));
        fireEvent.click(screen.getByText('catalog.recent'));
        await act(() => vi.advanceTimersByTimeAsync(40_000));
        expect(screen.getByText('catalog.lookupFailed')).toBeTruthy();
        fireEvent.click(screen.getByText('catalog.continue'));
        await act(() => vi.advanceTimersByTimeAsync(3_000));
        expect(
            vi.mocked(lookupWorld).mock.calls.map(([world]) => world)
        ).toEqual([...ids, ...ids.slice(20)]);
        expect(remember.mock.calls.map(([items]) => items.length)).toEqual([
            20, 2, 2
        ]);
        expect(screen.getByText('catalog.identified')).toBeTruthy();
    });
    it.each([
        { id: 'other' },
        { workspace: 'other' },
        { failed: true },
        { stale: true }
    ])('rejects in-flight lookups after catalog changes %j', async (patch) => {
        const response = Promise.withResolvers<WorldMapping>();
        vi.mocked(lookupWorld).mockReturnValue(response.promise);
        const { remember, rerender } = show();
        fireEvent.click(screen.getByText('catalog.recent'));
        await waitFor(() => expect(lookupWorld).toHaveBeenCalledTimes(1));
        selection.catalog = { ...selection.catalog!, ...patch };
        rerender(route(true));
        await act(async () => {
            response.resolve(link);
            await response.promise;
        });
        expect(remember).not.toHaveBeenCalled();
        expect(screen.queryByText('speed_test.stop')).toBeNull();
    });
    it('discards a late result after rescanning a different local cache root', async () => {
        const response = Promise.withResolvers<WorldMapping>();
        vi.mocked(lookupWorld).mockReturnValue(response.promise);
        const { remember, rerender } = show();
        const local = { ...selection.catalog!, id: '@local', useLocal: true };
        selection.catalog = {
            ...local,
            data: { ...local.data!, localRoot: 'first' }
        };
        rerender(route(true));
        fireEvent.click(screen.getByText('catalog.recent'));
        await waitFor(() => expect(lookupWorld).toHaveBeenCalledTimes(1));
        selection.catalog = {
            ...local,
            data: { ...local.data!, localRoot: 'second' }
        };
        rerender(route(true));
        await act(async () => {
            response.resolve(link);
            await response.promise;
        });
        expect(remember).not.toHaveBeenCalled();
        expect(screen.queryByText('speed_test.stop')).toBeNull();
    });
    it('does not upload a world outside the selected inventory or query local visits for a manual link', async () => {
        vi.mocked(lookupWorld).mockResolvedValue({
            ...link,
            directory: 'ABCDEF0123456789'
        });
        const { remember } = show();
        fireEvent.change(screen.getByRole('textbox'), {
            target: { value: 'https://vrchat.com/home/world/' + link.worldId }
        });
        fireEvent.click(screen.getByText('catalog.verify'));
        await screen.findByText('catalog.notFound');
        expect(lookupWorld).toHaveBeenCalledWith(
            link.worldId,
            expect.any(String)
        );
        expect(commands.appGameLogRecentWorldIds).not.toHaveBeenCalled();
        expect(remember).not.toHaveBeenCalled();
    });
});
