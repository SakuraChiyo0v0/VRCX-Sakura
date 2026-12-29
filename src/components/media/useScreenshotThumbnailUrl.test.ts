// @vitest-environment jsdom

import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import {
    getRememberedScreenshotThumbnailUrl,
    getScreenshotRevision,
    rememberScreenshotThumbnailUrl
} from './screenshotThumbnailUrlCache';
import { useScreenshotThumbnailUrl } from './useScreenshotThumbnailUrl';

const mocks = vi.hoisted(() => ({
    ensure: vi.fn<(path: string) => Promise<string>>()
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appEnsureScreenshotThumbnail: mocks.ensure }
}));
vi.mock('@/platform/tauri/assets', () => ({
    convertFileSrc: (file: string, protocol: string) => `${protocol}://${file}`
}));

afterEach(() => {
    cleanup();
    mocks.ensure.mockReset();
});

describe('screenshot thumbnail reuse', () => {
    it('shows a matching revision immediately on remount without invoking the backend', async () => {
        const revision = getScreenshotRevision({
            modifiedAt: 10,
            sizeBytes: 32_000_000
        });
        mocks.ensure.mockResolvedValue('cached.webp');
        const first = renderHook(() =>
            useScreenshotThumbnailUrl('cached.png', revision)
        );
        await waitFor(() =>
            expect(first.result.current.loadState).toBe('ready')
        );
        first.unmount();

        const second = renderHook(() =>
            useScreenshotThumbnailUrl('cached.png', revision)
        );
        expect(second.result.current).toMatchObject({
            loadState: 'ready',
            thumbnailUrl: 'vrcx-0-thumb://cached.webp'
        });
        expect(getRememberedScreenshotThumbnailUrl('cached.png')).toBe(
            'vrcx-0-thumb://cached.webp'
        );
        expect(mocks.ensure).toHaveBeenCalledTimes(1);
    });

    it('ignores a late result for an old revision, and hides the previous image on a path change', async () => {
        let finishOld!: (value: string) => void;
        mocks.ensure
            .mockReturnValueOnce(
                new Promise((resolve) => {
                    finishOld = resolve;
                })
            )
            .mockResolvedValueOnce('new.webp');
        const { result, rerender } = renderHook(
            ({ path, revision }) => useScreenshotThumbnailUrl(path, revision),
            { initialProps: { path: 'updated.png', revision: '1:10' } }
        );
        rerender({ path: 'updated.png', revision: '1:20' });
        await waitFor(() =>
            expect(result.current.thumbnailUrl).toBe('vrcx-0-thumb://new.webp')
        );
        await act(async () => finishOld('old.webp'));
        expect(getRememberedScreenshotThumbnailUrl('updated.png', '1:10')).toBe(
            ''
        );
        expect(getRememberedScreenshotThumbnailUrl('updated.png', '1:20')).toBe(
            'vrcx-0-thumb://new.webp'
        );

        rerender({ path: '', revision: '1:20' });
        expect(result.current).toMatchObject({
            loadState: 'idle',
            thumbnailUrl: ''
        });
        expect(mocks.ensure).toHaveBeenCalledTimes(2);
    });

    it('promotes a scrolled-in card without restarting an active request', async () => {
        const pending = Promise.withResolvers<string>();
        mocks.ensure.mockReturnValue(pending.promise);
        const { result, rerender } = renderHook(
            (prefetch) =>
                useScreenshotThumbnailUrl('scroll.png', '1:20', prefetch),
            { initialProps: true }
        );
        await waitFor(() => expect(mocks.ensure).toHaveBeenCalledTimes(1));
        rerender(false);
        await act(async () => pending.resolve('scroll.webp'));
        expect(result.current.thumbnailUrl).toBe('vrcx-0-thumb://scroll.webp');
        expect(mocks.ensure).toHaveBeenCalledTimes(1);
    });

    it('rebuilds an evicted WebP once and stops on repeated image failures', async () => {
        rememberScreenshotThumbnailUrl(
            'gone.png',
            'vrcx-0-thumb://gone.webp',
            '2:10'
        );
        mocks.ensure.mockResolvedValue('gone.webp');
        const { result } = renderHook(() =>
            useScreenshotThumbnailUrl('gone.png', '2:10')
        );
        act(() => result.current.onThumbnailError());
        expect(result.current).toMatchObject({
            loadState: 'loading',
            thumbnailUrl: ''
        });
        expect(getRememberedScreenshotThumbnailUrl('gone.png')).toBe('');
        await waitFor(() => expect(result.current.loadState).toBe('ready'));
        act(() => result.current.onThumbnailError());
        expect(result.current).toMatchObject({
            loadState: 'error',
            thumbnailUrl: ''
        });
        expect(getRememberedScreenshotThumbnailUrl('gone.png')).toBe('');
        expect(mocks.ensure).toHaveBeenCalledTimes(1);
    });

    it('revalidates album covers without a revision', async () => {
        rememberScreenshotThumbnailUrl('album.png', 'old.webp', '3:10');
        mocks.ensure.mockResolvedValue('album.webp');
        const { result } = renderHook(() =>
            useScreenshotThumbnailUrl('album.png')
        );
        expect(result.current.loadState).toBe('loading');
        await waitFor(() =>
            expect(result.current.thumbnailUrl).toBe(
                'vrcx-0-thumb://album.webp'
            )
        );
        expect(mocks.ensure).toHaveBeenCalledExactlyOnceWith('album.png');
    });
});
