// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { WorldPreload } from '@/components/world/WorldPreload';
import { commands } from '@/platform/tauri/bindings';
import { lookupWorld } from '@/services/resourceCatalog';

import { WorldStage } from './WorldStage';

const auth = vi.hoisted(() => ({ currentUserId: 'user' }));
vi.mock('@/state/runtimeStore', () => ({
    useRuntimeStore: Object.assign(() => auth.currentUserId, {
        getState: () => ({ auth })
    })
}));
vi.mock('@/state/vrchatConfigStore', () => ({
    useVrchatConfigStore: { getState: () => ({}) }
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (s: string) => s })
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        assetBundleScanInventory: vi.fn(),
        assetBundleStageWorld: vi.fn(),
        assetBundleDownloadTestWorld: vi.fn(),
        assetBundleWorldTransferProgress: vi.fn()
    }
}));
vi.mock('@/services/resourceCatalog', async (importOriginal) => ({
    ...(await importOriginal<typeof import('@/services/resourceCatalog')>()),
    lookupWorld: vi.fn()
}));
const key = {
    directory: 'B0AB5102509D4590',
    version: '502a206b000000000000000013000000',
    worldId: 'wrld_00000000-0000-4000-8000-000000000001',
    name: 'Test',
    checkedAt: 1
};
function begin(locked = false) {
    render(
        <WorldStage
            owner="user"
            token="root"
            busy={false}
            worldId={key.worldId}
            entries={[
                {
                    directory: key.directory,
                    version: key.version,
                    bytes: 1024,
                    complete: true,
                    touched: 1,
                    modified: 1,
                    locked,
                    kind: 'world'
                }
            ]}
        />
    );
    fireEvent.click(screen.getByText('catalog.stage.check'));
}
beforeEach(() => {
    vi.resetAllMocks();
    auth.currentUserId = 'user';
    vi.mocked(lookupWorld).mockResolvedValue(key);
});
afterEach(cleanup);
describe('world detail preload', () => {
    const scan = {
        store: { id: '@local', label: '', scannedAt: 1, online: true },
        inventory: { entries: [], skipped: 0 },
        mappings: [],
        cleanupToken: null,
        localRoot: null
    };
    function open(releaseStatus = 'public') {
        const view = render(
            <WorldPreload worldId={key.worldId} releaseStatus={releaseStatus} />
        );
        expect(lookupWorld).not.toHaveBeenCalled();
        expect(commands.assetBundleScanInventory).not.toHaveBeenCalled();
        fireEvent.click(screen.getByText('catalog.stage.preload'));
        return view;
    }
    it('checks on demand, requires confirmation, cancels on world switch', async () => {
        vi.mocked(commands.assetBundleScanInventory).mockResolvedValue(scan);
        vi.mocked(commands.assetBundleDownloadTestWorld).mockReturnValue(
            new Promise(() => {})
        );
        const view = open();
        const button = await screen.findByText('catalog.stage.download');
        expect(lookupWorld).toHaveBeenCalledWith(key.worldId, '');
        expect(commands.assetBundleDownloadTestWorld).not.toHaveBeenCalled();
        fireEvent.click(button);
        expect(commands.assetBundleDownloadTestWorld).toHaveBeenCalledWith(
            'user',
            expect.any(String),
            key
        );
        vi.mocked(commands.assetBundleWorldTransferProgress).mockResolvedValue([
            0, 0
        ]);
        view.rerender(<WorldPreload worldId="other" releaseStatus="public" />);
        expect(commands.assetBundleWorldTransferProgress).toHaveBeenCalledWith(
            expect.any(String),
            true
        );
        expect(screen.getByText('catalog.stage.preload')).toBeTruthy();
    });
    it('skips the download for an existing current cache', async () => {
        vi.mocked(commands.assetBundleScanInventory).mockResolvedValue({
            ...scan,
            inventory: {
                skipped: 0,
                entries: [
                    {
                        directory: key.directory,
                        version: key.version,
                        bytes: 1024,
                        complete: true,
                        touched: 1,
                        modified: 1,
                        locked: false,
                        kind: 'world'
                    }
                ]
            }
        });
        open();
        await screen.findByText('catalog.stage.cached');
        expect(screen.queryByText('catalog.stage.download')).toBeNull();
    });
    it('explains unavailable private worlds without starting a request', async () => {
        open('private');
        await screen.findByText('catalog.stage.unavailable');
        expect(lookupWorld).not.toHaveBeenCalled();
    });
    it('distinguishes a scan error from a cache miss', async () => {
        vi.mocked(commands.assetBundleScanInventory).mockRejectedValue(
            new Error('no directory')
        );
        open();
        await screen.findByText('catalog.stage.unscanned');
        expect(screen.getByText('catalog.stage.download')).toBeTruthy();
    });
});
describe('isolated world download', () => {
    async function prepare() {
        vi.mocked(lookupWorld).mockResolvedValue({ ...key, version: 'new' });
        vi.mocked(commands.assetBundleWorldTransferProgress).mockResolvedValue([
            256, 512
        ]);
        begin();
        return screen.findByText('catalog.stage.download');
    }
    it('downloads only on request and distinguishes a raw package from a cache copy', async () => {
        vi.mocked(commands.assetBundleDownloadTestWorld).mockResolvedValue([
            'done',
            'temporary-world'
        ]);
        const button = await prepare();
        expect(commands.assetBundleDownloadTestWorld).not.toHaveBeenCalled();
        fireEvent.click(button);
        await screen.findByText('temporary-world');
        expect(screen.getByText('catalog.stage.downloaded')).toBeTruthy();
        expect(commands.assetBundleStageWorld).not.toHaveBeenCalled();
    });
    it('reports partial progress and cancels the same transfer', async () => {
        let finish!: (result: [string, string]) => void;
        vi.mocked(commands.assetBundleDownloadTestWorld).mockReturnValue(
            new Promise<[string, string]>((resolve) => {
                finish = resolve;
            })
        );
        fireEvent.click(await prepare());
        await screen.findByText(/50\.0%/);
        fireEvent.click(screen.getByText('common.actions.cancel'));
        const id = vi.mocked(commands.assetBundleDownloadTestWorld).mock
            .calls[0][1];
        expect(commands.assetBundleWorldTransferProgress).toHaveBeenCalledWith(
            id,
            true
        );
        finish(['cancelled', '']);
        await screen.findByText('catalog.stage.cancelled');
        expect(screen.queryByText('catalog.stage.downloaded')).toBeNull();
    });
    it.each(['unavailable', 'changed', 'transfer'])(
        'does not expose a path on %s',
        async (reason) => {
            vi.mocked(commands.assetBundleDownloadTestWorld).mockResolvedValue([
                reason,
                ''
            ]);
            fireEvent.click(await prepare());
            await screen.findByText(
                'catalog.stage.' +
                    (reason === 'transfer' ? 'transferFailed' : reason)
            );
            expect(screen.queryByText('catalog.stage.downloaded')).toBeNull();
        }
    );
});
describe('native world staging', () => {
    it('requires confirmation and a second check', async () => {
        vi.mocked(commands.assetBundleStageWorld).mockResolvedValue(
            'test-root'
        );
        begin();
        const button = await screen.findByText('catalog.stage.create');
        expect(commands.assetBundleStageWorld).not.toHaveBeenCalled();
        fireEvent.click(button);
        await screen.findByText('test-root');
        expect(lookupWorld).toHaveBeenCalledTimes(2);
        expect(commands.assetBundleStageWorld).toHaveBeenCalledWith(
            'user',
            'root',
            key,
            expect.objectContaining({ version: key.version, bytes: 1024 })
        );
    });
    it.each(['changed', 'failed', 'locked', 'missing'])(
        'blocks %s',
        async (reason) => {
            if (reason === 'missing')
                vi.mocked(lookupWorld).mockResolvedValue({
                    ...key,
                    version: 'new'
                });
            begin(reason === 'locked');
            if (reason === 'changed' || reason === 'failed') {
                const button = await screen.findByText('catalog.stage.create');
                if (reason === 'changed')
                    vi.mocked(lookupWorld).mockResolvedValue({
                        ...key,
                        version: 'new'
                    });
                else auth.currentUserId = 'other';
                fireEvent.click(button);
            }
            await screen.findByText('catalog.stage.' + reason);
            expect(commands.assetBundleStageWorld).not.toHaveBeenCalled();
        }
    );
    it('does not report success after a copy error', async () => {
        vi.mocked(commands.assetBundleStageWorld).mockRejectedValue(
            new Error('disk')
        );
        begin();
        fireEvent.click(await screen.findByText('catalog.stage.create'));
        await screen.findByText('catalog.stage.failed');
        expect(screen.queryByText('catalog.stage.done')).toBeNull();
    });
});
