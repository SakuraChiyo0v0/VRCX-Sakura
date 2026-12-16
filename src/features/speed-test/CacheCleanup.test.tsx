// @vitest-environment jsdom

import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
    commands,
    type CacheSnapshot,
    type WorldMapping
} from '@/platform/tauri/bindings';
import {
    cleanupCandidates,
    cleanConfirmed,
    verifyCleanup
} from '@/services/cacheCleanup';
import { lookupWorld } from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';

import { CacheCleanup } from './CacheCleanup';

const state = vi.hoisted(() => ({
    auth: { currentUserId: 'usr_test' },
    gameState: { isGameRunning: false }
}));
vi.mock('@/state/runtimeStore', () => ({
    useRuntimeStore: Object.assign(
        (pick: (s: typeof state) => unknown) => pick(state),
        { getState: () => state }
    )
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        assetBundleCleanOldVersions: vi.fn(),
        appDatasetSyncCleanCacheVersions: vi.fn()
    }
}));
vi.mock('@/services/resourceCatalog', async (original) => ({
    ...(await original<typeof import('@/services/resourceCatalog')>()),
    lookupWorld: vi.fn()
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const oldVersion = '01000000000000000000000013000000';
const newVersion = '02000000000000000000000013000000';
function world(n: number): WorldMapping {
    return {
        directory: 'ABCD0123456789A' + n,
        version: newVersion,
        worldId: 'wrld_00000000-0000-4000-8000-00000000000' + n,
        name: 'World ' + n,
        checkedAt: Math.floor(Date.now() / 1000)
    };
}
function entry(n: number) {
    return {
        directory: world(n).directory,
        version: oldVersion,
        kind: 'world' as const,
        bytes: n * 1024,
        modified: 3,
        touched: 5,
        complete: true,
        locked: false
    };
}
function setup(
    local = false,
    token: string | null = 'worker'
): ResourceCatalog & { data: CacheSnapshot } {
    const store = {
        id: local ? '@local' : 'home',
        label: 'Home',
        online: true,
        scannedAt: 5
    };
    const data: CacheSnapshot = {
        store,
        localRoot: local ? 'root' : null,
        cleanupToken: token,
        mappings: [world(1), world(2)],
        inventory: {
            entries: [entry(1), { ...entry(1), version: newVersion }, entry(2)],
            skipped: 0
        }
    };
    return {
        owner: 'usr_test',
        workspace: 'workspace',
        stores: [store],
        id: store.id,
        configured: true,
        useLocal: local,
        failed: false,
        stale: false,
        loading: false,
        remember: vi.fn(),
        refresh: vi.fn().mockResolvedValue(data),
        select: vi.fn(),
        data
    };
}

function open(catalog: ResourceCatalog) {
    render(<CacheCleanup catalog={catalog} busy={false} />);
    fireEvent.click(
        screen.getByRole('button', { name: 'catalog.cleanupTitle' })
    );
}

beforeEach(() => {
    vi.resetAllMocks();
    state.auth.currentUserId = 'usr_test';
    state.gameState.isGameRunning = false;
    vi.mocked(lookupWorld).mockImplementation(async (id) =>
        world(Number(id.slice(-1)))
    );
    vi.mocked(commands.appDatasetSyncCleanCacheVersions).mockResolvedValue([
        'removed'
    ]);
    vi.mocked(commands.assetBundleCleanOldVersions).mockResolvedValue([
        'removed'
    ]);
});
afterEach(cleanup);

describe('old version review', () => {
    it('distinguishes older packages with the same file version without changing the selection', async () => {
        const catalog = setup();
        catalog.data.mappings[1].version = '01000000000000000000000015000000';
        open(catalog);
        await screen.findByText('catalog.olderBundle');
        expect(screen.getAllByText('v19')).toHaveLength(2);
        expect(screen.getByText('v21')).toBeTruthy();
        expect(document.body.textContent).not.toContain(oldVersion);
        const check = screen.getAllByRole('checkbox')[0];
        expect(check.getAttribute('aria-checked')).toBe('false');
        fireEvent.click(
            screen.getAllByRole('button', {
                name: 'catalog.technicalDetails'
            })[0]
        );
        await screen.findByText(world(1).directory + '/' + oldVersion);
        expect(check.getAttribute('aria-checked')).toBe('false');
        expect(
            commands.appDatasetSyncCleanCacheVersions
        ).not.toHaveBeenCalled();
    });

    it('excludes unknowns, locked and incomplete packages, newer variants and rollbacks', () => {
        const data = setup().data;
        data.inventory.entries.push(
            { ...entry(2), version: '03000000000000000000000013000000' },
            { ...entry(2), version: '01000000000000000000000014000000' },
            { ...entry(1), kind: 'other' },
            { ...entry(1), kind: 'unknown' },
            { ...entry(1), locked: true },
            { ...entry(1), complete: false },
            { ...entry(1), version: '00000000000000000000000013000000' },
            { ...entry(1), version: '00000000111111111111111111000000' },
            entry(3)
        );
        expect(
            cleanupCandidates(data).map((i) => [
                i.current.name,
                i.allowMissingCurrent
            ])
        ).toEqual([
            ['World 1', false],
            ['World 2', true]
        ]);
        data.mappings[1].version = '01000000000000000000000015000000';
        expect(cleanupCandidates(data).at(-1)?.current.name).toBe('World 2');
    });
    it.each([
        { locked: true },
        { complete: false },
        { kind: 'unknown' as const }
    ])('skips a present but unusable current version %j', (patch) => {
        const data = setup().data;
        Object.assign(data.inventory.entries[1], patch);
        expect(
            cleanupCandidates(data).map((item) => item.current.name)
        ).toEqual(['World 2']);
    });
    it('bulk selection excludes the sole old copy, verifies on demand and requires confirmation', async () => {
        const catalog = setup();
        open(catalog);
        const copies = await screen.findByText('catalog.cleanupCopies');
        expect(
            screen
                .getAllByRole('checkbox')
                .every((el) => el.getAttribute('aria-checked') === 'false')
        ).toBe(true);
        fireEvent.click(copies);
        expect(
            screen
                .getAllByRole('checkbox')
                .map((el) => el.getAttribute('aria-checked'))
        ).toEqual(['true', 'false']);
        expect(lookupWorld).not.toHaveBeenCalled();
        fireEvent.click(screen.getByText('catalog.cleanupCheck'));
        const confirm = await screen.findByRole('button', {
            name: 'catalog.cleanupConfirm'
        });
        expect(lookupWorld).toHaveBeenCalledTimes(1);
        expect(screen.queryByText('World 2')).toBeNull();
        expect((confirm as HTMLButtonElement).disabled).toBe(true);
        expect(
            commands.appDatasetSyncCleanCacheVersions
        ).not.toHaveBeenCalled();
        fireEvent.click(screen.getByRole('checkbox'));
        fireEvent.click(confirm);
        await screen.findByText('catalog.cleanupStatus_removed');
        expect(commands.appDatasetSyncCleanCacheVersions).toHaveBeenCalledWith(
            'usr_test',
            'workspace',
            'home',
            'worker',
            [
                expect.objectContaining({
                    entry: entry(1),
                    allowMissingCurrent: false
                })
            ]
        );
        expect(commands.assetBundleCleanOldVersions).not.toHaveBeenCalled();
        expect(catalog.refresh).toHaveBeenCalledTimes(2);
    });
    it('warns and permits explicit local cleanup of the only cached version', async () => {
        const catalog = setup(true, 'root');
        open(catalog);
        fireEvent.click((await screen.findAllByRole('checkbox'))[1]);
        expect(screen.getByText('catalog.cleanupDownload')).toBeTruthy();
        fireEvent.click(screen.getByText('catalog.cleanupCheck'));
        await screen.findByText('catalog.cleanupReview');
        expect(screen.getByText('catalog.cleanupDownload')).toBeTruthy();
        expect(screen.queryByText('World 1')).toBeNull();
        fireEvent.click(screen.getByRole('checkbox'));
        fireEvent.click(screen.getByText('catalog.cleanupConfirm'));
        await screen.findByText('catalog.cleanupSummary');
        expect(commands.assetBundleCleanOldVersions).toHaveBeenCalledWith(
            'usr_test',
            'root',
            [
                expect.objectContaining({
                    entry: entry(2),
                    allowMissingCurrent: true
                })
            ]
        );
        expect(
            commands.appDatasetSyncCleanCacheVersions
        ).not.toHaveBeenCalled();
    });
    it('keeps a shared read-only store read-only and never substitutes local actions', async () => {
        open(setup(false, null));
        await screen.findByText('catalog.cleanupReadOnly');
        expect(screen.queryByText('catalog.cleanupCheck')).toBeNull();
        expect(screen.queryByText('catalog.cleanupCopies')).toBeNull();
        expect(commands.assetBundleCleanOldVersions).not.toHaveBeenCalled();
    });
    it('offers a read-only preview for a network folder in local game settings', async () => {
        open(setup(true, null));
        await screen.findByText('catalog.cleanupNetwork');
        expect(screen.queryByText('catalog.cleanupCheck')).toBeNull();
        expect(commands.assetBundleCleanOldVersions).not.toHaveBeenCalled();
    });
    it('drops a changed current version and does not promote copies to sole copies', async () => {
        const catalog = setup();
        const planned = cleanupCandidates(catalog.data);
        catalog.data.inventory.entries.splice(1, 1);
        vi.mocked(lookupWorld).mockResolvedValue({
            ...world(2),
            version: oldVersion
        });
        const result = await verifyCleanup(
            catalog,
            planned,
            '',
            new AbortController().signal,
            vi.fn()
        );
        expect(result).toEqual({ approved: [], remaining: [] });
        expect(lookupWorld).toHaveBeenCalledTimes(1);
        expect(lookupWorld).toHaveBeenCalledWith(world(2).worldId, '');
    });
    it('leaves enough time to confirm without losing later choices on a very long review', async () => {
        const catalog = setup();
        const items = cleanupCandidates(catalog.data);
        vi.mocked(lookupWorld).mockResolvedValueOnce({
            ...world(1),
            checkedAt: Math.floor(Date.now() / 1000) - 245
        });
        const result = await verifyCleanup(
            catalog,
            items,
            '',
            new AbortController().signal,
            vi.fn()
        );
        expect(result.approved.map((i) => i.entry)).toEqual([entry(1)]);
        expect(result.remaining).toEqual([items[1]]);
        expect(lookupWorld).toHaveBeenCalledTimes(1);
        expect(
            commands.appDatasetSyncCleanCacheVersions
        ).not.toHaveBeenCalled();
    });
    it('requires a new confirmation before removing the rest of a long review', async () => {
        vi.mocked(lookupWorld).mockResolvedValueOnce({
            ...world(1),
            checkedAt: Math.floor(Date.now() / 1000) - 245
        });
        open(setup());
        for (const checkbox of await screen.findAllByRole('checkbox'))
            fireEvent.click(checkbox);
        fireEvent.click(screen.getByText('catalog.cleanupCheck'));
        await screen.findByText('catalog.cleanupRemaining');
        expect(screen.queryByText('World 2')).toBeNull();
        fireEvent.click(screen.getByRole('checkbox'));
        fireEvent.click(screen.getByText('catalog.cleanupConfirm'));
        fireEvent.click(await screen.findByText('catalog.cleanupContinue'));
        await screen.findByText('catalog.cleanupReview');
        expect(screen.getByText('World 2')).toBeTruthy();
        expect(screen.getByText('catalog.cleanupDownload')).toBeTruthy();
        expect(
            screen.getByRole('checkbox').getAttribute('aria-checked')
        ).toEqual('false');
        expect(
            (screen.getByText('catalog.cleanupConfirm') as HTMLButtonElement)
                .disabled
        ).toBe(true);
        expect(commands.appDatasetSyncCleanCacheVersions).toHaveBeenCalledTimes(
            1
        );
        fireEvent.click(screen.getByRole('checkbox'));
        fireEvent.click(screen.getByText('catalog.cleanupConfirm'));
        await screen.findByText('catalog.cleanupSummary');
        expect(
            vi
                .mocked(commands.appDatasetSyncCleanCacheVersions)
                .mock.calls.map((call) => call[4].map((i) => i.entry))
        ).toEqual([[entry(1)], [entry(2)]]);
    });
    it('cancels verification on close without submitting late lookups', async () => {
        const reply = Promise.withResolvers<WorldMapping>();
        vi.mocked(lookupWorld).mockReturnValueOnce(reply.promise);
        open(setup());
        fireEvent.click(await screen.findByText('catalog.cleanupCopies'));
        fireEvent.click(screen.getByText('catalog.cleanupCheck'));
        await waitFor(() => expect(lookupWorld).toHaveBeenCalledTimes(1));
        fireEvent.click(screen.getByText('common.actions.cancel'));
        reply.resolve(world(1));
        await reply.promise;
        expect(screen.queryByText('catalog.cleanupConfirm')).toBeNull();
        expect(
            commands.appDatasetSyncCleanCacheVersions
        ).not.toHaveBeenCalled();
    });
    it('does not submit on failed checks or retry an ambiguous response', async () => {
        const catalog = setup();
        vi.mocked(lookupWorld).mockRejectedValueOnce(new Error('429'));
        vi.mocked(
            commands.appDatasetSyncCleanCacheVersions
        ).mockRejectedValueOnce(new Error('timeout'));
        open(catalog);
        fireEvent.click(await screen.findByText('catalog.cleanupCopies'));
        fireEvent.click(screen.getByText('catalog.cleanupCheck'));
        await screen.findByText('catalog.cleanupCheckFailed');
        expect(
            commands.appDatasetSyncCleanCacheVersions
        ).not.toHaveBeenCalled();
        fireEvent.click(screen.getByText('catalog.cleanupCheck'));
        await screen.findByText('catalog.cleanupReview');
        fireEvent.click(screen.getByRole('checkbox'));
        fireEvent.click(screen.getByText('catalog.cleanupConfirm'));
        await screen.findByText('catalog.cleanupUnknown');
        await waitFor(() => expect(catalog.refresh).toHaveBeenCalledTimes(3));
        expect(commands.appDatasetSyncCleanCacheVersions).toHaveBeenCalledTimes(
            1
        );
        expect(commands.assetBundleCleanOldVersions).not.toHaveBeenCalled();
    });
    it.each(['game', 'owner', 'scope', 'token', 'lock', 'age', 'stop'])(
        'rejects confirmation after %s change',
        async (reason) => {
            const catalog = setup();
            const plan = cleanupCandidates(catalog.data);
            const controller = new AbortController();
            if (reason === 'game') state.gameState.isGameRunning = true;
            if (reason === 'owner') state.auth.currentUserId = 'usr_two';
            if (reason === 'scope') catalog.stale = true;
            if (reason === 'token') catalog.data.cleanupToken = 'new';
            if (reason === 'lock')
                catalog.data.inventory.entries[0] = {
                    ...entry(1),
                    locked: true
                };
            if (reason === 'age') plan[0].current.checkedAt -= 360;
            if (reason === 'stop') controller.abort();
            await expect(
                cleanConfirmed(catalog, 'worker', plan, controller.signal)
            ).rejects.toThrow();
            expect(
                commands.appDatasetSyncCleanCacheVersions
            ).not.toHaveBeenCalled();
            expect(commands.assetBundleCleanOldVersions).not.toHaveBeenCalled();
        }
    );
});
