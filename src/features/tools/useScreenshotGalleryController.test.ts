// @vitest-environment jsdom

import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    currentScan: vi.fn(),
    startScan: vi.fn(),
    getFolderTree: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appGetScreenshotFolderTree: mocks.getFolderTree,
        appGetScreenshotFolderImages: vi.fn().mockResolvedValue([])
    }
}));

vi.mock('@/repositories/configRepository', () => ({
    default: {
        getString: vi.fn().mockResolvedValue(''),
        getObject: vi.fn().mockResolvedValue({}),
        setString: vi.fn().mockResolvedValue(undefined),
        setObject: vi.fn().mockResolvedValue(undefined)
    }
}));

vi.mock('@/services/screenshotLibraryScanService', () => ({
    getCurrentScreenshotLibraryScanStatus: mocks.currentScan,
    startScreenshotLibraryScan: mocks.startScan,
    subscribeScreenshotLibraryScanStatus: () => () => {}
}));

vi.mock('@/services/toastService', () => ({
    toast: { add: vi.fn() }
}));

import { useScreenshotGalleryController } from './useScreenshotGalleryController';

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
});

async function openGalleryThenDetail(
    lastScanAt: string,
    error: string | null = null
) {
    const status = { running: false, lastScanAt, error };
    mocks.currentScan.mockResolvedValue(status);
    mocks.startScan.mockResolvedValue(status);
    mocks.getFolderTree.mockResolvedValue({
        rootPath: 'C:/Shots',
        folders: []
    });
    const setSearchParams = vi.fn();
    const hook = renderHook(
        (isGalleryMode) =>
            useScreenshotGalleryController({
                isGalleryMode,
                routeFolder: '',
                screenshotCacheStatus: {
                    supported: true,
                    enabled: true,
                    available: true
                },
                setSearchParams
            }),
        { initialProps: true }
    );
    await waitFor(() => expect(hook.result.current.galleryRevision).toBe(1));
    expect(mocks.startScan).toHaveBeenCalledExactlyOnceWith(false);
    hook.rerender(false);
    return hook;
}

describe('useScreenshotGalleryController', () => {
    it('scans the library once when the page opens, not again for every folder picked', async () => {
        mocks.currentScan.mockResolvedValue({
            running: false,
            error: null,
            lastScanAt: null
        });
        mocks.startScan.mockResolvedValue({ running: false, error: null });
        mocks.getFolderTree.mockResolvedValue({
            rootPath: 'C:/Shots',
            folders: []
        });
        const setSearchParams = vi.fn();
        const { rerender } = renderHook(
            ({ routeFolder }) =>
                useScreenshotGalleryController({
                    isGalleryMode: true,
                    routeFolder,
                    screenshotCacheStatus: {
                        supported: true,
                        enabled: true,
                        available: true,
                        reason: ''
                    },
                    setSearchParams
                }),
            { initialProps: { routeFolder: '' } }
        );
        await waitFor(() => expect(mocks.startScan).toHaveBeenCalledTimes(1));

        rerender({ routeFolder: 'C:/Shots/2026-10' });
        rerender({ routeFolder: 'C:/Shots/2026-11' });
        await new Promise((resolve) => setTimeout(resolve, 20));

        expect(mocks.startScan).toHaveBeenCalledTimes(1);
    });

    it('reuses the same recently scanned index on return and still allows forced refresh', async () => {
        const { rerender, result } = await openGalleryThenDetail(
            new Date().toISOString()
        );
        rerender(true);
        await waitFor(() => expect(result.current.galleryRevision).toBe(2));
        expect(mocks.startScan).toHaveBeenCalledTimes(1);
        expect(mocks.getFolderTree).toHaveBeenCalledTimes(2);

        await act(() => result.current.refreshGallery(true));
        expect(mocks.startScan).toHaveBeenNthCalledWith(2, true);
    });

    it('scans a new photo directory even when the previous root was scanned recently', async () => {
        const { rerender } = await openGalleryThenDetail(
            new Date().toISOString()
        );
        mocks.getFolderTree.mockResolvedValue({
            rootPath: 'C:/Other',
            folders: []
        });
        rerender(true);
        await waitFor(() =>
            expect(mocks.startScan).toHaveBeenNthCalledWith(2, false)
        );
    });

    it.each([
        ['expired', -31_000, null],
        ['future', 60_000, null],
        ['failed', 0, 'incomplete']
    ] as const)('rescans after a %s scan', async (_, offset, error) => {
        const { rerender } = await openGalleryThenDetail(
            new Date(Date.now() + offset).toISOString(),
            error
        );
        rerender(true);
        await waitFor(() =>
            expect(mocks.startScan).toHaveBeenNthCalledWith(2, false)
        );
    });
});
