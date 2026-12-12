import { useEffect, useState } from 'react';

import {
    forgetScreenshotThumbnailUrl,
    getRememberedScreenshotThumbnailUrl,
    rememberScreenshotThumbnailUrl
} from '@/components/media/screenshotThumbnailUrlCache';
import { convertFileSrc } from '@/platform/tauri/assets';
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
    revision: string | number = ''
) {
    const [state, setState] = useState(() => initialState(path, revision));
    if (state.path !== path || state.revision !== revision) {
        setState(initialState(path, revision));
    }

    useEffect(() => {
        if (state.loadState !== 'loading') {
            return undefined;
        }
        let active = true;
        const request = requestScreenshotThumbnail(state.path, state.revision);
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
    }, [state]);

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
