// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import { lookupWorld } from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';

import { WorldLookup } from './WorldLookup';

const owner = 'usr_test';
const current = vi.hoisted(() => ({ currentUserId: 'usr_test' }));
vi.mock('@/state/runtimeStore', () => ({
    useRuntimeStore: { getState: () => ({ auth: current }) }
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
    const result = render(<WorldLookup catalog={catalog} />);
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
afterEach(cleanup);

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
