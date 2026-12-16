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

export type UgcThumbnailOptions = {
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
    const entityKey = options?.key ?? '';
    const detail = options?.priority === 'detail';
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
        const identity = { key: request.key, source: request.source.url };
        const unsubscribe = subscribeToUgcThumbnailInvalidation(
            request.key,
            (source) => {
                if (source && source !== identity.source) {
                    return;
                }
                invalidated = true;
                setPreview({ ...identity, status: 'missing' });
            }
        );
        const load = async (force: boolean) => {
            if (loading) {
                return;
            }
            loading = true;
            invalidated = false;
            const cached = await lookupUgcThumbnail(request);
            if (!active || invalidated) {
                loading = false;
                return;
            }
            if (cached && !cached.noCache) {
                setPreview({
                    ...identity,
                    image: cached.image,
                    status: 'image'
                });
            }
            const result = await refreshUgcThumbnail(request, cached, force);
            loading = false;
            if (active && !invalidated) {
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
            (force) => void load(force)
        );
        return () => {
            active = false;
            unsubscribe();
            unsubscribeRefresh();
        };
    }, [detail, lazy, request, visible]);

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
        managed: Boolean(request && !direct),
        deferred: Boolean(request && lazy && !detail && !visible),
        missing:
            activePreview?.status === 'missing' &&
            activePreview.source === request?.source.url
    };
}
