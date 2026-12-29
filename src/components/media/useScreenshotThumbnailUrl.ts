import { useEffect, useState } from 'react';

import {
    forgetScreenshotThumbnailUrl,
    getRememberedScreenshotThumbnailUrl,
    rememberScreenshotThumbnailUrl
} from '@/components/media/screenshotThumbnailUrlCache';
import { convertFileSrc } from '@/platform/tauri/assets';
import { isSharedPhoto, sharedPhotoBlob } from '@/services/linkedScreenshots';
import { requestScreenshotThumbnail } from '@/services/screenshotThumbnailQueueService';

interface ThumbnailState {
    path: string;
    revision: string | number;
    thumbnailUrl: string;
    loadState: 'idle' | 'loading' | 'ready' | 'error';
    retried: boolean;
}

function initialState(path: string, revision: string | number): ThumbnailState {
    // Album covers lack a file revision, so always revalidate those.
    const thumbnailUrl =
        revision === ''
            ? ''
            : getRememberedScreenshotThumbnailUrl(path, revision);
    return {
        path,
        revision,
        thumbnailUrl,
        loadState: !path ? 'idle' : thumbnailUrl ? 'ready' : 'loading',
        retried: false
    };
}

export function useScreenshotThumbnailUrl(
    path: string,
    revision: string | number = '',
    prefetch = false
) {
    const [state, setState] = useState(() => initialState(path, revision));
    if (state.path !== path || state.revision !== revision) {
        setState(initialState(path, revision));
    }

    // Shared blobs use a separate loader. A viewport change must not restart it.
    const queuePrefetch = prefetch && !isSharedPhoto(path);
    useEffect(() => {
        if (state.loadState !== 'loading') {
            return undefined;
        }
        let active = true;
        if (isSharedPhoto(state.path)) {
            let url = '';
            void sharedPhotoBlob(state.path, true)
                .then((blob) => {
                    if (!active) return;
                    url = URL.createObjectURL(blob);
                    setState({
                        ...state,
                        thumbnailUrl: url,
                        loadState: 'ready'
                    });
                })
                .catch(() => {
                    if (active) setState({ ...state, loadState: 'error' });
                });
            return () => {
                active = false;
            };
        }
        const request = requestScreenshotThumbnail(
            state.path,
            state.revision,
            queuePrefetch
        );
        request.promise
            .then((thumbnailPath) => {
                if (!active) {
                    return;
                }
                const thumbnailUrl = convertFileSrc(
                    String(thumbnailPath || ''),
                    'vrcx-0-thumb'
                );
                rememberScreenshotThumbnailUrl(
                    state.path,
                    thumbnailUrl,
                    state.revision
                );
                setState({ ...state, thumbnailUrl, loadState: 'ready' });
            })
            .catch(() => {
                if (active) {
                    setState({ ...state, loadState: 'error' });
                }
            });

        return () => {
            active = false;
            request.cancel();
        };
    }, [state, queuePrefetch]);

    useEffect(() => {
        if (isSharedPhoto(state.path) && state.thumbnailUrl) {
            return () => URL.revokeObjectURL(state.thumbnailUrl);
        }
    }, [state.path, state.thumbnailUrl]);

    function onThumbnailError() {
        // Disk cleanup can remove a WebP while the gallery is still open.
        forgetScreenshotThumbnailUrl(
            state.path,
            state.thumbnailUrl,
            state.revision
        );
        setState({
            ...state,
            thumbnailUrl: '',
            loadState: state.retried ? 'error' : 'loading',
            retried: true
        });
    }

    return {
        thumbnailUrl: state.thumbnailUrl,
        loadState: state.loadState,
        onThumbnailError
    };
}
