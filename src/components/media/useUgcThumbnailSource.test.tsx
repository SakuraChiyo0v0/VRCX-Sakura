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

import { useRuntimeStore } from '@/state/runtimeStore';

import { FadeInImage } from './FadeInImage';

const mocks = vi.hoisted(() => ({
    lookup: vi.fn(),
    refresh: vi.fn(),
    createObjectUrl: vi.fn()
}));

vi.mock('@/platform/tauri/assets', () => ({ isTauri: () => true }));
vi.mock('@/services/ugcThumbnailService', async (importOriginal) => ({
    ...(await importOriginal<
        typeof import('@/services/ugcThumbnailService')
    >()),
    lookupUgcThumbnail: mocks.lookup,
    refreshUgcThumbnail: mocks.refresh
}));

const src = 'https://api.vrchat.cloud/api/1/image/file_abcd/2/128';
const thumb = () => (
    <FadeInImage src={src} alt="cover" ugcThumbnail={{ key: 'world:one' }} />
);

function setViewer(currentUserId: string | null) {
    useRuntimeStore.setState((state) => ({
        auth: {
            ...state.auth,
            currentUserId,
            currentUserEndpoint: 'https://api.vrchat.cloud/api/1'
        }
    }));
}

describe('UGC thumbnail view', () => {
    beforeEach(() => {
        setViewer('usr_first');
        vi.stubGlobal(
            'URL',
            class extends URL {
                static createObjectURL = mocks.createObjectUrl;
                static revokeObjectURL = vi.fn();
            }
        );
        mocks.refresh.mockReset();
        mocks.lookup.mockReset();
        mocks.createObjectUrl.mockReset();
    });

    afterEach(() => {
        cleanup();
        setViewer(null);
        vi.unstubAllGlobals();
    });

    it('keeps a lazy avatar static outside the viewport and covered until its blob loads', async () => {
        let intersect!: () => void;
        vi.stubGlobal(
            'IntersectionObserver',
            class {
                constructor(
                    notify: (entries: { isIntersecting: boolean }[]) => void
                ) {
                    intersect = () => notify([{ isIntersecting: true }]);
                }
                observe() {}
                disconnect() {}
            }
        );
        const disk = Promise.withResolvers<undefined>();
        mocks.lookup.mockReturnValue(disk.promise);
        mocks.refresh.mockResolvedValue({
            kind: 'image',
            image: new Blob(['avatar'])
        });
        mocks.createObjectUrl.mockReturnValue('blob:avatar');
        render(
            <FadeInImage
                src={src}
                alt="Player"
                loading="lazy"
                ugcThumbnail={{ key: 'user:one' }}
            />
        );
        const avatar = () => screen.getByAltText('Player');
        expect(avatar().className).toContain('vrcx-0-image-loading');
        expect(avatar().className).not.toContain('animate-pulse');
        expect(mocks.lookup).not.toHaveBeenCalled();
        act(intersect);
        expect(avatar().className).toContain('motion-safe:animate-pulse');
        expect(avatar().hasAttribute('src')).toBe(false);
        await act(() => disk.resolve(undefined));
        expect(avatar().getAttribute('src')).toBe('blob:avatar');
        expect(avatar().getAttribute('aria-busy')).toBe('true');
        fireEvent.load(avatar());
        expect(avatar().hasAttribute('aria-busy')).toBe(false);
        expect(avatar().className).not.toContain('vrcx-0-image-loading');
        expect(mocks.lookup).toHaveBeenCalledOnce();
        expect(mocks.refresh).toHaveBeenCalledOnce();
    });

    it('replaces a confirmed missing thumbnail with the supplied fallback', async () => {
        mocks.lookup.mockResolvedValue(undefined);
        mocks.refresh.mockResolvedValue({ kind: 'missing' });
        render(
            <FadeInImage
                src={src}
                alt="Cover"
                ugcThumbnail={{ key: 'world:one' }}
                fallback={<span>World</span>}
            />
        );
        expect(await screen.findByText('World')).not.toBeNull();
        expect(screen.queryByAltText('Cover')).toBeNull();
        expect(mocks.createObjectUrl).not.toHaveBeenCalled();
    });

    it('shows the disk image while the new version is checked and then switches to the new image', async () => {
        const oldImage = new Blob(['old']);
        const newImage = new Blob(['new']);
        mocks.lookup.mockResolvedValue({ image: oldImage });
        const fresh = Promise.withResolvers<{ kind: 'image'; image: Blob }>();
        mocks.refresh.mockReturnValue(fresh.promise);
        mocks.createObjectUrl
            .mockReturnValueOnce('blob:old')
            .mockReturnValueOnce('blob:new');
        render(thumb());
        await waitFor(() =>
            expect(screen.getByAltText('cover').getAttribute('src')).toBe(
                'blob:old'
            )
        );
        await act(() => fresh.resolve({ kind: 'image', image: newImage }));
        expect(screen.getByAltText('cover').getAttribute('src')).toBe(
            'blob:new'
        );
    });

    it('shows the live URL when a newer image cannot be persisted', async () => {
        const newer = src.replace('/2/', '/3/');
        mocks.lookup.mockResolvedValue({ image: new Blob(['old']) });
        mocks.createObjectUrl.mockReturnValue('blob:old');
        mocks.refresh.mockResolvedValue({ kind: 'direct', url: newer });
        render(thumb());
        await waitFor(() =>
            expect(screen.getByAltText('cover').getAttribute('src')).toBe(newer)
        );
    });

    it('drops the previous account image when the viewer changes', async () => {
        mocks.lookup
            .mockResolvedValueOnce({ image: new Blob(['first account']) })
            .mockResolvedValue(undefined);
        mocks.refresh.mockReturnValue(new Promise(() => {}));
        mocks.createObjectUrl.mockReturnValue('blob:first-account');
        render(thumb());
        await waitFor(() =>
            expect(screen.getByAltText('cover').getAttribute('src')).toBe(
                'blob:first-account'
            )
        );
        await act(() => setViewer('usr_second'));
        expect(screen.getByAltText('cover').getAttribute('src')).toBeNull();
    });
});
