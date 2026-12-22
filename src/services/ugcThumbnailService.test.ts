import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { UgcThumbnailResponse } from '@/platform/tauri/bindings';

import type { CachedUgcThumbnail } from './ugcThumbnailCacheStorage';
import {
    createUgcThumbnailRequest,
    lookupUgcThumbnail,
    purgeUgcThumbnailGroup,
    refreshUgcThumbnail,
    subscribeToUgcThumbnailInvalidation
} from './ugcThumbnailService';

const mocks = vi.hoisted(() => ({
    fetch: vi.fn(),
    entries: new Map<string, CachedUgcThumbnail>(),
    decode: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appFetchUgcThumbnail: mocks.fetch }
}));

vi.mock('./ugcThumbnailCacheStorage', () => ({
    readUgcThumbnail: async (key: string) => mocks.entries.get(key),
    writeUgcThumbnail: async (
        key: string,
        entry?: CachedUgcThumbnail,
        removeOnlySource?: string
    ) => {
        if (entry) {
            mocks.entries.set(key, entry);
        } else if (
            !removeOnlySource ||
            mocks.entries.get(key)?.source === removeOnlySource
        ) {
            mocks.entries.delete(key);
        }
    },
    deleteUgcThumbnailGroup: async (prefix: string) => {
        for (const key of mocks.entries.keys()) {
            if (key.startsWith(prefix)) {
                mocks.entries.delete(key);
            }
        }
    }
}));

const imageUrl = (version: number) =>
    `https://api.vrchat.cloud/api/1/image/file_abcd/${version}/128`;
const requestFor = (url = imageUrl(1), account = 'usr_test') =>
    createUgcThumbnailRequest(url, account, '', 'file:file_abcd')!;
const response = (
    status: number,
    fields: Partial<UgcThumbnailResponse> = {}
): UgcThumbnailResponse => ({
    status,
    mimeType: null,
    base64: null,
    etag: null,
    lastModified: null,
    noCache: false,
    noStore: false,
    ...fields
});
const updatedImage = response(200, { mimeType: 'image/png', base64: 'AQID' });

function stored(
    source: string,
    validatedAt = Date.now() - 25 * 60 * 60 * 1000
) {
    const request = requestFor(source);
    const entry: CachedUgcThumbnail = {
        key: request.key,
        source,
        validatedAt,
        image: new Blob(['previous'], { type: 'image/png' }),
        etag: '"old"',
        lastModified: 'Wed, 09 Dec 2026 00:00:00 GMT',
        noCache: false
    };
    mocks.entries.set(request.key, entry);
    return entry;
}

describe('UGC thumbnail caching', () => {
    beforeEach(() => {
        mocks.entries.clear();
        mocks.fetch.mockReset();
        mocks.decode.mockReset().mockResolvedValue(undefined);
        vi.stubGlobal(
            'Image',
            class {
                decode = mocks.decode;
            }
        );
    });

    it('uses one key per entity and size while isolating viewer accounts and endpoints', () => {
        expect(requestFor(imageUrl(1)).key).toBe(requestFor(imageUrl(2)).key);
        expect(requestFor(imageUrl(1), 'usr_other').key).not.toBe(
            requestFor().key
        );
        expect(
            createUgcThumbnailRequest(
                imageUrl(1),
                'usr_test',
                'https://example.test/api/1',
                'file:file_abcd'
            )?.key
        ).not.toBe(requestFor().key);
        expect(requestFor(imageUrl(1).replace('/128', '/64')).key).not.toBe(
            requestFor().key
        );
        for (const url of [
            'https://other.example/preview.png',
            'https://api.vrchat.cloud/api/1/auth/user',
            imageUrl(1) + '?token=example',
            imageUrl(1).replace('/128', '/1024')
        ]) {
            expect(requestFor(url)).toBeUndefined();
        }
    });

    it('shares file keys with the gallery but isolates sprite versions and CDN layers', () => {
        const asset = (url: string) =>
            createUgcThumbnailRequest(url, 'usr_test', '', '')!;
        expect(asset(imageUrl(1)).key).toEqual(requestFor().key);
        const sheet = 'https://api.vrchat.cloud/api/1/file/file_abcd/1/file';
        expect(asset(sheet).entityKey).toBe('file:file_abcd');
        expect(asset(sheet).key).not.toBe(
            asset(sheet.replace('abcd/1', 'abcd/2')).key
        );
        expect(asset(sheet).key).not.toBe(asset(imageUrl(1)).key);
        const cdn = 'https://assets.vrchat.com/file_abcd/1/';
        expect(asset(cdn + 'base.webp').key).not.toBe(
            asset(cdn + 'main.webp').key
        );
    });

    it('coalesces a simultaneous picker and profile request', async () => {
        const request = createUgcThumbnailRequest(
            'https://assets.vrchat.com/animation.webp',
            'usr_test',
            '',
            ''
        )!;
        mocks.fetch.mockResolvedValue(updatedImage);
        const first = refreshUgcThumbnail(request, undefined, false);
        const second = refreshUgcThumbnail(request, undefined, false);
        expect(await first).toMatchObject({ kind: 'image' });
        expect(await second).toBe(await first);
        expect(mocks.fetch).toHaveBeenCalledOnce();
    });

    it('reuses a fresh version without a request and sends validators when it expires', async () => {
        const cached = stored(imageUrl(1), Date.now());
        const request = requestFor();
        expect(await lookupUgcThumbnail(request)).toEqual(cached);
        expect(await refreshUgcThumbnail(request, cached, false)).toEqual({
            kind: 'image',
            image: cached.image
        });
        expect(mocks.fetch).not.toHaveBeenCalled();
        mocks.fetch.mockResolvedValueOnce(response(304));
        const forced = await refreshUgcThumbnail(request, cached, true);
        expect(forced).toEqual({ kind: 'image', image: cached.image });
        expect(mocks.fetch).toHaveBeenCalledWith(
            'usr_test',
            'https://api.vrchat.cloud/api/1',
            imageUrl(1),
            cached.etag,
            cached.lastModified
        );
        expect(mocks.entries.get(request.key)?.etag).toBe(cached.etag);
    });

    it('keeps the old image through an offline or undecodable upgrade, then commits the new version', async () => {
        const old = stored(imageUrl(1));
        const request = requestFor(imageUrl(2));
        mocks.fetch.mockRejectedValueOnce(new Error('offline'));
        expect(await refreshUgcThumbnail(request, old, false)).toEqual({
            kind: 'image',
            image: old.image
        });
        expect(mocks.entries.get(request.key)).toBe(old);
        mocks.fetch.mockResolvedValue(updatedImage);
        mocks.decode.mockRejectedValueOnce(new Error('corrupt'));
        expect(await refreshUgcThumbnail(request, old, false)).toEqual({
            kind: 'image',
            image: old.image
        });
        expect(mocks.entries.get(request.key)).toBe(old);
        await refreshUgcThumbnail(request, old, false);
        expect(mocks.entries.get(request.key)?.source).toBe(imageUrl(2));
        expect(mocks.fetch).toHaveBeenLastCalledWith(
            'usr_test',
            'https://api.vrchat.cloud/api/1',
            imageUrl(2),
            null,
            null
        );
        await refreshUgcThumbnail(
            requestFor(),
            mocks.entries.get(request.key),
            false
        );
        expect(mocks.fetch).toHaveBeenCalledTimes(3);
    });

    it('expires mutable URLs sooner and never persists a no-store image', async () => {
        const url = 'https://assets.vrchat.com/image.webp';
        const old = stored(url, Date.now() - 16 * 60 * 1000);
        mocks.fetch.mockResolvedValueOnce({ ...updatedImage, noStore: true });
        expect(
            await refreshUgcThumbnail(requestFor(url), old, false)
        ).toMatchObject({
            kind: 'image'
        });
        expect(mocks.entries.has(old.key)).toBe(false);
    });

    it.each([401, 403, 404, 410])(
        'clears persisted images for status %i',
        async (status) => {
            const cached = stored(imageUrl(1));
            const invalidate = vi.fn();
            const unsubscribe = subscribeToUgcThumbnailInvalidation(
                cached.key,
                invalidate
            );
            try {
                mocks.fetch.mockResolvedValueOnce(response(status));
                expect(
                    await refreshUgcThumbnail(requestFor(), cached, false)
                ).toEqual({
                    kind: 'missing'
                });
                expect(mocks.entries.has(cached.key)).toBe(false);
                expect(invalidate).toHaveBeenCalledOnce();
            } finally {
                unsubscribe();
            }
        }
    );

    it.each([404, 410])(
        'keeps a newer size when an old rendition returns %i',
        async (status) => {
            const small = stored(imageUrl(1));
            const large = requestFor(imageUrl(2).replace('/128', '/256'));
            const invalidate = vi.fn();
            const unsubscribe = subscribeToUgcThumbnailInvalidation(
                large.key,
                invalidate
            );
            const old = Promise.withResolvers<UgcThumbnailResponse>();
            mocks.fetch
                .mockReturnValueOnce(old.promise)
                .mockResolvedValueOnce(updatedImage);
            try {
                const pending = refreshUgcThumbnail(requestFor(), small, true);
                await refreshUgcThumbnail(large, undefined, false);
                old.resolve(response(status));
                expect(await pending).toEqual({ kind: 'missing' });
                expect(mocks.entries.has(small.key)).toBe(false);
                expect(mocks.entries.get(large.key)?.source).toBe(
                    large.source.url
                );
                expect(invalidate).not.toHaveBeenCalled();
            } finally {
                unsubscribe();
            }
        }
    );

    it('does not delete the newer version in the same size on a late failure', async () => {
        const old = stored(imageUrl(1));
        const pending = Promise.withResolvers<UgcThumbnailResponse>();
        mocks.fetch.mockReturnValueOnce(pending.promise);
        const refresh = refreshUgcThumbnail(requestFor(), old, true);
        const replacement = stored(imageUrl(2));
        pending.resolve(response(404));
        await refresh;
        expect(mocks.entries.get(old.key)).toBe(replacement);
    });

    it.each([true, false])(
        'uses a direct URL on 413, with force=%s',
        async (force) => {
            const old = stored(imageUrl(1));
            const request = requestFor(imageUrl(2));
            mocks.fetch.mockResolvedValue(response(413));
            expect(await refreshUgcThumbnail(request, old, force)).toEqual({
                kind: 'direct',
                url: imageUrl(2)
            });
            expect(mocks.entries.has(old.key)).toBe(false);
            expect(
                await refreshUgcThumbnail(request, undefined, force)
            ).toEqual({ kind: 'direct', url: imageUrl(2) });
        }
    );

    it('purges a deleted file across sizes and leaves the other account intact', async () => {
        const cached = stored(imageUrl(1));
        const small = requestFor(imageUrl(1).replace('/128', '/64'));
        const other = requestFor(imageUrl(1), 'usr_other');
        mocks.entries.set(small.key, { ...cached, key: small.key });
        mocks.entries.set(other.key, { ...cached, key: other.key });
        await purgeUgcThumbnailGroup('usr_test', '', 'file:file_abcd');
        expect([...mocks.entries.keys()]).toEqual([other.key]);
    });
});
