// @vitest-environment jsdom
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { decodeImage } from '@/components/media/imageDecodeCache';
import { commands } from '@/platform/tauri/bindings';

import { useScreenshotDetailPreview } from './useScreenshotDetailPreview';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appEnsureScreenshotDetailPreview: vi.fn() }
}));
vi.mock('@/platform/tauri/assets', () => ({
    convertFileSrc: (path: string, scheme: string) => `${scheme}://${path}`
}));
vi.mock('@/components/media/imageDecodeCache', () => ({
    decodeImage: vi.fn()
}));

const ensure = vi.mocked(commands.appEnsureScreenshotDetailPreview);
function photo(id: number) {
    return { path: `${id}.png`, revision: '100:32000000:0' };
}
function props(id: number) {
    return {
        ...photo(id),
        paused: false,
        previous: photo(id - 1),
        next: photo(id + 1)
    };
}
function advance(ms: number) {
    return act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
    });
}

describe('screenshot detail preview', () => {
    beforeEach(() => {
        vi.useFakeTimers();
        ensure.mockImplementation(async (path) => `${path}.webp`);
        vi.mocked(decodeImage).mockResolvedValue();
    });
    afterEach(() => {
        cleanup();
        vi.useRealTimers();
        vi.resetAllMocks();
    });

    it('prefetches one local preview after settling and reuses it when paging', async () => {
        const { result, rerender } = renderHook(useScreenshotDetailPreview, {
            initialProps: props(10)
        });
        expect(result.current).toBe('');
        await advance(80);
        expect(result.current).toBe('vrcx-0-thumb://10.png.webp');
        expect(ensure.mock.calls).toEqual([['10.png']]);
        await advance(500);
        rerender(props(11));
        await advance(10);
        expect(result.current).toBe('vrcx-0-thumb://11.png.webp');
        expect(ensure.mock.calls).toEqual([['10.png'], ['11.png']]);
        rerender(props(10));
        await advance(10);
        await advance(500);
        expect(ensure.mock.calls).toEqual([['10.png'], ['11.png'], ['9.png']]);
        expect(vi.mocked(decodeImage).mock.calls.flat()).toEqual([
            'vrcx-0-thumb://10.png.webp',
            'vrcx-0-thumb://11.png.webp',
            'vrcx-0-thumb://9.png.webp'
        ]);
    });

    it('skips intermediate photos, caps active native calls and ignores late replies', async () => {
        const pending = new Map<string, (path: string) => void>();
        ensure.mockImplementation(
            (path) => new Promise((resolve) => pending.set(path, resolve))
        );
        const { result, rerender } = renderHook(useScreenshotDetailPreview, {
            initialProps: props(1)
        });
        await advance(80);
        rerender(props(2));
        await advance(80);
        rerender(props(3));
        await advance(80);
        for (let index = 4; index <= 11; index++) {
            rerender(props(index));
            await advance(15);
        }
        await advance(80);
        expect(ensure.mock.calls).toEqual([['1.png'], ['2.png']]);
        await act(async () => pending.get('2.png')?.('2.webp'));
        expect(ensure.mock.calls).toEqual([['1.png'], ['2.png'], ['11.png']]);
        expect(result.current).toBe('');
        await act(async () => pending.get('11.png')?.('11.webp'));
        await act(async () => pending.get('1.png')?.('1.webp'));
        expect(result.current).toBe('vrcx-0-thumb://11.webp');
    });

    it('shares in-flight prefetch and invalidates when the photo changes', async () => {
        let finish!: (path: string) => void;
        const { rerender, result } = renderHook(useScreenshotDetailPreview, {
            initialProps: props(1)
        });
        await advance(80);
        ensure.mockImplementationOnce(
            () =>
                new Promise((resolve) => {
                    finish = resolve;
                })
        );
        await advance(500);
        rerender(props(2));
        await advance(80);
        await act(async () => finish('2.webp'));
        expect(result.current).toBe('vrcx-0-thumb://2.webp');
        expect(ensure).toHaveBeenCalledTimes(2);
        rerender({ ...props(2), revision: '101:9000:0' });
        expect(result.current).toBe('');
        await advance(80);
        expect(ensure).toHaveBeenCalledTimes(3);
    });

    it('rechecks expired previews and retries a failed preview on the next visit', async () => {
        const { rerender, result } = renderHook(useScreenshotDetailPreview, {
            initialProps: props(1)
        });
        await advance(80);
        rerender({ ...props(1), path: '' });
        await advance(31_000);
        ensure.mockRejectedValueOnce(new Error('temporarily unavailable'));
        rerender(props(1));
        expect(result.current).toBe('');
        await advance(80);
        expect(result.current).toBeUndefined();
        rerender({ ...props(1), path: '' });
        rerender(props(1));
        expect(result.current).toBe('');
        await advance(80);
        expect(result.current).toBe('vrcx-0-thumb://1.png.webp');
        expect(ensure).toHaveBeenCalledTimes(3);
    });

    it('does not queue hidden or fullscreen photos and falls back only after failure', async () => {
        const { rerender, result } = renderHook(useScreenshotDetailPreview, {
            initialProps: props(1)
        });
        await advance(80);
        rerender({ ...props(1), paused: true });
        await advance(500);
        expect(result.current).toBe('vrcx-0-thumb://1.png.webp');
        rerender({ ...props(2), paused: true });
        await advance(500);
        rerender({ ...props(3), path: '' });
        await advance(500);
        expect(ensure.mock.calls).toEqual([['1.png']]);
        ensure.mockRejectedValueOnce(new Error('cannot generate'));
        rerender(props(4));
        expect(result.current).toBe('');
        await advance(80);
        expect(result.current).toBeUndefined();
        vi.mocked(decodeImage).mockRejectedValueOnce(new Error('bad WebP'));
        rerender(props(5));
        await advance(80);
        expect(result.current).toBeUndefined();
        await advance(500);
        expect(ensure.mock.calls).toEqual([['1.png'], ['4.png'], ['5.png']]);
    });
});
