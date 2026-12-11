// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/repositories/configRepository', () => ({
    default: {
        getString: vi.fn().mockResolvedValue(''),
        getObject: vi.fn().mockResolvedValue({})
    }
}));

const mocks = vi.hoisted(() => ({
    getFolderTree: vi.fn().mockResolvedValue({ rootPath: '', folders: [] }),
    getFolderImages: vi.fn().mockResolvedValue([])
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appGetScreenshotFolderTree: mocks.getFolderTree,
        appGetScreenshotFolderImages: mocks.getFolderImages,
        appQueryScreenshots: vi.fn().mockResolvedValue({ images: [] })
    }
}));
vi.mock('@/services/screenshotLibraryScanService', () => ({
    getCurrentScreenshotLibraryScanStatus: vi
        .fn()
        .mockResolvedValue({ running: true }),
    subscribeScreenshotLibraryScanStatus: () => () => undefined
}));
vi.mock('@/services/toastService', () => ({ toast: { add: vi.fn() } }));

import { useRuntimeStore } from '@/state/runtimeStore';

import { useScreenshotGalleryController } from './useScreenshotGalleryController';

afterEach(cleanup);

describe('returning to the screenshot gallery', () => {
    it.each(['C:\\VRChat\\2026-09', ''])(
        'keeps the folder path when clicking back from detail (%s)',
        async (routeFolder) => {
            const setSearchParams = vi.fn();
            function Harness() {
                const { openGalleryRoute, selectedGalleryFolder } =
                    useScreenshotGalleryController({
                        isGalleryMode: false,
                        routeFolder,
                        screenshotCacheStatus: {
                            supported: true,
                            enabled: false,
                            available: false
                        },
                        setSearchParams
                    });
                return (
                    <>
                        <button onClick={openGalleryRoute}>Gallery</button>
                        <output data-testid="folder">
                            {selectedGalleryFolder}
                        </output>
                    </>
                );
            }

            render(<Harness />);
            fireEvent.click(screen.getByRole('button', { name: 'Gallery' }));

            await waitFor(() => {
                expect(screen.getByTestId('folder').textContent).toBe(
                    routeFolder
                );
            });
            expect(setSearchParams).toHaveBeenCalledTimes(1);
            const params = setSearchParams.mock.calls[0][0];
            expect(params).toBeInstanceOf(URLSearchParams);
            expect(params.get('folder')).toBe(routeFolder || null);
            expect(params.has('path')).toBe(false);
        }
    );
});

describe('refreshing after new screenshots', () => {
    it('reloads the indexed gallery and advances the album revision once for a burst', async () => {
        mocks.getFolderTree.mockClear();
        const setSearchParams = vi.fn();
        function Harness() {
            const { galleryRevision } = useScreenshotGalleryController({
                isGalleryMode: true,
                routeFolder: '',
                screenshotCacheStatus: {
                    supported: true,
                    enabled: true,
                    available: true
                },
                setSearchParams
            });
            return <output data-testid="revision">{galleryRevision}</output>;
        }

        render(<Harness />);
        await waitFor(() =>
            expect(screen.getByTestId('revision').textContent).toBe('1')
        );
        const runtime = useRuntimeStore.getState();
        const revision = runtime.gameState.screenshotRevision;
        act(() => {
            runtime.setGameState({
                lastScreenshotPath: 'C:/VRChat/first.png',
                screenshotRevision: revision + 1
            });
            runtime.setGameState({
                lastScreenshotPath: 'C:/VRChat/second.png',
                screenshotRevision: revision + 2
            });
        });

        await waitFor(() =>
            expect(screen.getByTestId('revision').textContent).toBe('2')
        );
        expect(mocks.getFolderTree).toHaveBeenCalledTimes(2);
    });
});
