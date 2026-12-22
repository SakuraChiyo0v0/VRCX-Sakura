import { commands, type UgcThumbnailResponse } from '@/platform/tauri/bindings';
import { normalizeVrchatEndpointDomain } from '@/shared/vrchatEndpoint';

import {
    deleteUgcThumbnailGroup,
    readUgcThumbnail,
    writeUgcThumbnail,
    type CachedUgcThumbnail
} from './ugcThumbnailCacheStorage';

const VERSIONED_TTL = 24 * 60 * 60 * 1000;
const MUTABLE_TTL = 15 * 60 * 1000;
const OFFLINE_LIMIT = 7 * VERSIONED_TTL;
const IMAGE_HOSTS = new Set([
    'api.vrchat.cloud',
    'files.vrchat.cloud',
    'assets.vrchat.com',
    'd348imysud55la.cloudfront.net',
    'files.vrchat.cloud.s3.amazonaws.com'
]);
const REGIONAL_IMAGE_HOST =
    /^files\.vrchat\.cloud\.s3\.[a-z\d-]+\.amazonaws\.com$/;
const API_IMAGE = /^\/api\/1\/image\/(file_[a-f\d-]+)\/(\d+)\/(\d+)\/?$/i;
const API_FILE = /^\/api\/1\/file\/(file_[a-f\d-]+)\/(\d+)\/file\/?$/i;
const CDN_FILE = /\/(file_[a-f\d-]+)(?:\/(\d+))?(?:\/|$)/i;
const CDN_IMAGE = /\.(?:png|jpe?g|webp|gif|avif)$/i;

type ImageSource = {
    url: string;
    fileId: string;
    version: number | null;
    size: string;
};

export type UgcThumbnailRequest = {
    key: string;
    entityKey: string;
    accountId: string;
    endpoint: string;
    source: ImageSource;
};

type ThumbnailResult =
    | { kind: 'image'; image: Blob }
    | { kind: 'direct'; url?: string }
    | { kind: 'missing' };

type PendingRequest = {
    source: ImageSource;
    promise: Promise<ThumbnailResult>;
};

const pending = new Map<string, PendingRequest>();
type InvalidationListener = (source?: string) => void;
const invalidationListeners = new Map<string, Set<InvalidationListener>>();
const refreshEvent = 'vrcx:ugc-thumbnail-refresh';
let refreshSubscribers = 0;
let refreshTimer: number | undefined;

function checkVisibleUgcThumbnails() {
    if (document.visibilityState !== 'hidden') {
        window.dispatchEvent(new CustomEvent(refreshEvent));
    }
}

type RefreshRequest = { groups: string[]; mode: 'force' | 'retry' };

export function refreshVisibleUgcThumbnails(
    groups: string[],
    mode: RefreshRequest['mode'] = 'force'
) {
    window.dispatchEvent(
        new CustomEvent<RefreshRequest>(refreshEvent, {
            detail: { groups, mode }
        })
    );
}

export function subscribeToUgcThumbnailRefresh(
    entityKey: string,
    listener: (mode?: RefreshRequest['mode']) => void
) {
    const onRefresh = (event: Event) => {
        const request = (event as CustomEvent<RefreshRequest | null>).detail;
        if (!request || request.groups.includes(entityKey.split(':', 1)[0])) {
            listener(request?.mode);
        }
    };
    refreshSubscribers += 1;
    if (refreshSubscribers === 1) {
        refreshTimer = window.setInterval(
            checkVisibleUgcThumbnails,
            MUTABLE_TTL
        );
        window.addEventListener('online', checkVisibleUgcThumbnails);
        document.addEventListener(
            'visibilitychange',
            checkVisibleUgcThumbnails
        );
    }
    window.addEventListener(refreshEvent, onRefresh);
    return () => {
        window.removeEventListener(refreshEvent, onRefresh);
        refreshSubscribers -= 1;
        if (!refreshSubscribers) {
            window.clearInterval(refreshTimer);
            refreshTimer = undefined;
            window.removeEventListener('online', checkVisibleUgcThumbnails);
            document.removeEventListener(
                'visibilitychange',
                checkVisibleUgcThumbnails
            );
        }
    };
}

export async function purgeUgcThumbnailGroup(
    accountId: string,
    endpoint: string,
    entityKey: string
) {
    const prefix = `${JSON.stringify([
        accountId,
        normalizeVrchatEndpointDomain(endpoint),
        entityKey
    ]).slice(0, -1)},`;
    for (const key of pending.keys()) {
        if (key.startsWith(prefix)) {
            pending.delete(key);
        }
    }
    for (const [key, listeners] of invalidationListeners) {
        if (key.startsWith(prefix)) {
            listeners.forEach((listener) => listener());
        }
    }
    await deleteUgcThumbnailGroup(prefix).catch(() => {});
}

export function subscribeToUgcThumbnailInvalidation(
    key: string,
    listener: InvalidationListener
) {
    const listeners = invalidationListeners.get(key) ?? new Set();
    listeners.add(listener);
    invalidationListeners.set(key, listeners);
    return () => {
        listeners.delete(listener);
        if (!listeners.size) {
            invalidationListeners.delete(key);
        }
    };
}

function parseImageSource(src: string): ImageSource | undefined {
    let url: URL;
    try {
        url = new URL(src);
    } catch {
        return;
    }
    if (
        url.protocol !== 'https:' ||
        (!IMAGE_HOSTS.has(url.hostname) &&
            !REGIONAL_IMAGE_HOST.test(url.hostname)) ||
        url.port ||
        url.username ||
        url.password ||
        url.search ||
        url.hash
    ) {
        return;
    }
    const resized = API_IMAGE.exec(url.pathname);
    const original = API_FILE.exec(url.pathname);
    const sized =
        resized && Number(resized[3]) > 0 && Number(resized[3]) <= 512;
    if (
        (resized && !sized) ||
        (url.hostname === 'api.vrchat.cloud' && !resized && !original)
    ) {
        return;
    }
    const file = resized || original || CDN_FILE.exec(url.pathname);
    if (!file && !CDN_IMAGE.test(url.pathname)) {
        return;
    }
    return {
        url: url.href,
        fileId: file?.[1] ?? '',
        version: file?.[2] === undefined ? null : Number(file[2]),
        size: resized?.[3] || 'original'
    };
}

export function createUgcThumbnailRequest(
    src: string,
    accountId: string,
    endpointValue: string,
    entityKey: string
): UgcThumbnailRequest | undefined {
    const source = parseImageSource(src);
    if (!source || !accountId) {
        return;
    }
    const endpoint = normalizeVrchatEndpointDomain(endpointValue);
    // A CDN directory can contain both the static base and its animation.
    // Only API files have a unique rendition per file ID and size.
    const identity =
        entityKey ||
        (source.fileId && source.url.startsWith('https://api.vrchat.cloud/')
            ? `file:${source.fileId}`
            : `asset:${source.url}`);
    // A new original may be a sprite sheet with a different grid. Never
    // render the previous version with the current animation metadata.
    const rendition =
        !entityKey && source.size === 'original' && source.version !== null
            ? `original:${source.version}`
            : source.size;
    return {
        key: JSON.stringify([accountId, endpoint, identity, rendition]),
        entityKey: identity,
        accountId,
        endpoint,
        source
    };
}

function isNewerVersion(candidate: ImageSource, requested: ImageSource) {
    return (
        candidate.fileId !== '' &&
        candidate.fileId === requested.fileId &&
        candidate.version !== null &&
        requested.version !== null &&
        candidate.version > requested.version
    );
}

function withinOfflineLimit(entry: CachedUgcThumbnail) {
    return Date.now() - entry.validatedAt <= OFFLINE_LIMIT;
}

export async function lookupUgcThumbnail(request: UgcThumbnailRequest) {
    const entry = await readUgcThumbnail(request.key).catch(() => undefined);
    return entry && withinOfflineLimit(entry) ? entry : undefined;
}

function imageResult(image: Blob): ThumbnailResult {
    return { kind: 'image', image };
}

async function decodeThumbnail(
    base64: string,
    mimeType: string
): Promise<Blob> {
    const bytes = Uint8Array.from(atob(base64), (character) =>
        character.charCodeAt(0)
    );
    const image = new Blob([bytes], { type: mimeType });
    const url = URL.createObjectURL(image);
    try {
        const preview = new Image();
        preview.src = url;
        await preview.decode();
    } finally {
        URL.revokeObjectURL(url);
    }
    return image;
}

export function refreshUgcThumbnail(
    request: UgcThumbnailRequest,
    cached: CachedUgcThumbnail | undefined,
    force: boolean
): Promise<ThumbnailResult> {
    const previousSource = cached && parseImageSource(cached.source);
    const source =
        previousSource && isNewerVersion(previousSource, request.source)
            ? previousSource
            : request.source;
    const existing = pending.get(request.key);
    if (
        existing &&
        (existing.source.url === source.url ||
            isNewerVersion(existing.source, source))
    ) {
        return existing.promise;
    }
    const sameSource = cached?.source === source.url ? cached : undefined;
    const ttl = source.version === null ? MUTABLE_TTL : VERSIONED_TTL;
    if (
        sameSource &&
        !force &&
        !sameSource.noCache &&
        Date.now() - sameSource.validatedAt < ttl
    ) {
        return Promise.resolve(imageResult(sameSource.image));
    }

    const keepOld = (): ThumbnailResult =>
        cached && !cached.noCache && withinOfflineLimit(cached)
            ? imageResult(cached.image)
            : { kind: 'direct' };
    const updateStorage = (entry?: CachedUgcThumbnail) =>
        pending.get(request.key)?.promise === promise
            ? writeUgcThumbnail(request.key, entry).catch(() => {})
            : Promise.resolve();
    const promise: Promise<ThumbnailResult> = commands
        .appFetchUgcThumbnail(
            request.accountId,
            request.endpoint,
            source.url,
            sameSource?.etag ?? null,
            sameSource?.lastModified ?? null
        )
        .then(
            async (
                response: UgcThumbnailResponse
            ): Promise<ThumbnailResult> => {
                const latest = pending.get(request.key);
                if (latest && latest.promise !== promise) {
                    return latest.promise;
                }
                if (response.status === 404 || response.status === 410) {
                    // A missing rendition does not imply the whole file was deleted.
                    if (latest?.promise === promise) {
                        invalidationListeners
                            .get(request.key)
                            ?.forEach((listener) => listener(source.url));
                        await writeUgcThumbnail(
                            request.key,
                            undefined,
                            source.url
                        ).catch(() => {});
                    }
                    return { kind: 'missing' };
                }
                if (response.status === 401 || response.status === 403) {
                    if (pending.get(request.key)?.promise === promise) {
                        await purgeUgcThumbnailGroup(
                            request.accountId,
                            request.endpoint,
                            request.entityKey
                        );
                    }
                    return { kind: 'missing' };
                }
                if (response.status === 413) {
                    // The image can still be displayed without caching its bytes.
                    if (cached && latest?.promise === promise) {
                        await writeUgcThumbnail(
                            request.key,
                            undefined,
                            cached.source
                        ).catch(() => {});
                    }
                    return { kind: 'direct', url: source.url };
                }
                const notModified = response.status === 304 && sameSource;
                const image = notModified
                    ? sameSource.image
                    : response.status === 200 &&
                        response.base64 &&
                        response.mimeType
                      ? await decodeThumbnail(
                            response.base64,
                            response.mimeType
                        )
                      : undefined;
                if (!image) {
                    return keepOld();
                }
                const current = pending.get(request.key);
                if (current && current.promise !== promise) {
                    return current.promise;
                }
                await updateStorage(
                    response.noStore
                        ? undefined
                        : {
                              key: request.key,
                              source: source.url,
                              image,
                              validatedAt: Date.now(),
                              etag:
                                  response.etag ??
                                  (notModified ? sameSource.etag : null),
                              lastModified:
                                  response.lastModified ??
                                  (notModified
                                      ? sameSource.lastModified
                                      : null),
                              noCache:
                                  response.noCache ||
                                  Boolean(notModified && sameSource.noCache)
                          }
                );
                return imageResult(image);
            }
        )
        .catch(keepOld)
        .finally(() => {
            if (pending.get(request.key)?.promise === promise) {
                pending.delete(request.key);
            }
        });
    pending.set(request.key, { source, promise });
    return promise;
}
