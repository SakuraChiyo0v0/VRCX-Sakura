// @vitest-environment jsdom

import { act, cleanup, render, screen, waitFor } from '@testing-library/react';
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
