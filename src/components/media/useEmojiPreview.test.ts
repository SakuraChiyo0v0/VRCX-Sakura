// @vitest-environment jsdom
import { cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { queryClient } from '@/lib/queryClient';
import { commands } from '@/platform/tauri/bindings';

import { useEmojiPreview } from './useEmojiPreview';

afterEach(() => {
    cleanup();
    queryClient.clear();
    vi.restoreAllMocks();
});

it('uses file metadata for old previews without ever displaying the whole sheet while loading', async () => {
    const url = 'https://example.test/image/file_anim/1/64';
    const animation = { frames: 19, framesOverTime: 12, loopStyle: 'pingpong' };
    const get = vi.spyOn(commands, 'appFileMetadataGet').mockResolvedValue({
        id: 'file_anim',
        name: '',
        ownerId: '',
        avatarName: null,
        ...animation
    });
    const { result } = renderHook(() => useEmojiPreview(url, undefined, true));
    expect(result.current.imageUrl).toBe('');
    await waitFor(() =>
        expect(result.current).toEqual({ imageUrl: url, animation })
    );
    expect(get).toHaveBeenCalledWith('file_anim');
    const second = renderHook(() => useEmojiPreview(url, undefined, true));
    expect(second.result.current.animation).toEqual(animation);
    expect(get).toHaveBeenCalledTimes(1);
});

it('leaves defaults and known frames alone and falls back when metadata is unavailable', async () => {
    const url = 'https://example.test/image/file_static/1/64';
    const get = vi
        .spyOn(commands, 'appFileMetadataGet')
        .mockResolvedValue(null);
    const animation = { frames: 3, framesOverTime: 10, loopStyle: 'loop' };
    expect(
        renderHook(() => useEmojiPreview(url, animation, true)).result.current
            .animation
    ).toEqual(animation);
    expect(
        renderHook(() => useEmojiPreview(url, undefined, false)).result.current
            .imageUrl
    ).toEqual(url);
    expect(get).not.toHaveBeenCalled();
    const { result } = renderHook(() => useEmojiPreview(url, undefined, true));
    await waitFor(() =>
        expect(result.current).toEqual({ imageUrl: url, animation: undefined })
    );
});
