import {
    useEffect,
    useLayoutEffect,
    useMemo,
    useState,
    type RefObject
} from 'react';

import { isTauri } from '@/platform/tauri/assets';
import {
    createUgcThumbnailRequest,
    lookupUgcThumbnail,
    refreshUgcThumbnail,
    subscribeToUgcThumbnailInvalidation,
    subscribeToUgcThumbnailRefresh
} from '@/services/ugcThumbnailService';
import { useRuntimeStore } from '@/state/runtimeStore';

export type UgcThumbnailOptions =
    | 'asset'
    | {
          key: string;
          priority?: 'detail';
      };

type Preview = {
    key: string;
    source: string;
    image?: Blob;
    directUrl?: string;
    status: 'image' | 'direct' | 'missing';
};

export function useUgcThumbnailSource(
    rawSrc: string,
    options: UgcThumbnailOptions | undefined,
    lazy: boolean,
    target: RefObject<Element | null>
) {
    const enabled = Boolean(options && isTauri());
    const accountId = useRuntimeStore((state) =>
        enabled ? state.auth.currentUserId : null
    );
    const endpoint = useRuntimeStore((state) =>
        enabled ? state.auth.currentUserEndpoint : ''
    );
    const entityKey = options === 'asset' ? '' : (options?.key ?? '');
    const detail = options !== 'asset' && options?.priority === 'detail';
    const request = useMemo(
        () =>
            accountId
                ? createUgcThumbnailRequest(
                      rawSrc,
                      accountId,
                      endpoint,
                      entityKey
                  )
                : undefined,
        [accountId, endpoint, entityKey, rawSrc]
    );
    const [visible, setVisible] = useState(false);
    const [preview, setPreview] = useState<Preview>();
    const [objectUrl, setObjectUrl] = useState<{
        key: string;
        url: string;
        image: Blob;
    }>();

    useEffect(() => {
        if (!request || visible || !lazy || detail) {
            return;
        }
        const element = target.current?.parentElement ?? target.current;
        if (!element) {
            return;
        }
        if (typeof IntersectionObserver === 'undefined') {
            setVisible(true);
            return;
        }
        const observer = new IntersectionObserver(
            (entries) => {
                if (entries.some((entry) => entry.isIntersecting)) {
                    setVisible(true);
                    observer.disconnect();
                }
            },
            { rootMargin: '240px' }
        );
        observer.observe(element);
        return () => observer.disconnect();
    }, [detail, lazy, request, target, visible]);

    useEffect(() => {
        if (!request || (lazy && !detail && !visible)) {
            return;
        }
        let active = true;
        let invalidated = false;
        let loading = false;
        let displayed: Awaited<ReturnType<typeof lookupUgcThumbnail>>;
        const identity = { key: request.key, source: request.source.url };
        const unsubscribe = subscribeToUgcThumbnailInvalidation(
            request.key,
            (source) => {
                if (source && source !== identity.source) {
                    return;
                }
                invalidated = true;
                displayed = undefined;
                setPreview({ ...identity, status: 'missing' });
            }
        );
        const load = async (force: boolean) => {
            if (loading) {
                return;
            }
            if (force) {
                // A failed browser fallback may need to load the very same URL again.
                setPreview((current) =>
                    current?.status === 'direct' ? undefined : current
                );
            }
            loading = true;
            invalidated = false;
            let cached = await lookupUgcThumbnail(request);
            if (!active || invalidated) {
                loading = false;
                return;
            }
            // IndexedDB clones blobs. Keep the live object URL for the same
            // revision so window focus changes don't restart cached animations.
            if (
                displayed &&
                cached &&
                cached.source === displayed.source &&
                cached.validatedAt === displayed.validatedAt &&
                !cached.noCache
            ) {
                cached = displayed;
            }
            if (cached && !cached.noCache) {
                displayed = cached;
                setPreview({
                    ...identity,
                    image: cached.image,
                    status: 'image'
                });
            }
            const result = await refreshUgcThumbnail(request, cached, force);
            loading = false;
            if (active && !invalidated) {
                if (
                    result.kind !== 'image' ||
                    result.image !== displayed?.image
                ) {
                    displayed = undefined;
                }
                setPreview(
                    result.kind === 'image'
                        ? { ...identity, image: result.image, status: 'image' }
                        : {
                              ...identity,
                              status: result.kind,
                              directUrl:
                                  result.kind === 'direct'
                                      ? result.url
                                      : undefined
                          }
                );
            }
        };
        void load(detail);
        const unsubscribeRefresh = subscribeToUgcThumbnailRefresh(
            request.entityKey,
            (mode) => {
                const image = target.current;
                if (
                    mode === 'retry' &&
                    image instanceof HTMLImageElement &&
                    image.naturalWidth > 0
                )
                    return;
                void load(Boolean(mode));
            }
        );
        return () => {
            active = false;
            unsubscribe();
            unsubscribeRefresh();
        };
    }, [detail, lazy, request, target, visible]);

    const activePreview = preview?.key === request?.key ? preview : undefined;
    const image = activePreview?.image;
    const key = activePreview?.key;
    useLayoutEffect(() => {
        if (!image || !key) {
            return;
        }
        const url = URL.createObjectURL(image);
        setObjectUrl({ key, url, image });
        return () => URL.revokeObjectURL(url);
    }, [image, key]);

    const direct =
        activePreview?.status === 'direct' &&
        activePreview.source === request?.source.url;
    return {
        src: !request
            ? rawSrc
            : direct
              ? (activePreview.directUrl ?? rawSrc)
              : image &&
                  objectUrl?.key === request.key &&
                  objectUrl.image === image
                ? objectUrl.url
                : '',
        direct,
        managed: Boolean(request && !direct),
        deferred: Boolean(request && lazy && !detail && !visible),
        missing:
            activePreview?.status === 'missing' &&
            activePreview.source === request?.source.url
    };
}
