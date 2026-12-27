import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    commands,
    type ScreenshotLibraryImage
} from '@/platform/tauri/bindings';
import {
    subscribeSharedFavorites,
    isSharedPhoto
} from '@/services/linkedScreenshots';
import { toast } from '@/services/toastService';

export function useScreenshotFavorites(
    enabled: boolean,
    owner?: string | null
) {
    const { t } = useTranslation();
    const requestRef = useRef(0);
    const [loadedOwner, setLoadedOwner] = useState(owner);
    const [favoriteImages, setFavoriteImages] = useState<
        ScreenshotLibraryImage[]
    >([]);
    const [favoritePaths, setFavoritePaths] = useState<ReadonlySet<string>>(
        () => new Set()
    );
    const [missingCount, setMissingCount] = useState(0);
    const [isLoading, setIsLoading] = useState(false);

    const reloadFavorites = useCallback(async () => {
        const requestId = requestRef.current + 1;
        requestRef.current = requestId;
        setIsLoading(true);
        try {
            const favorites = await commands.appGetFavoriteScreenshots();
            if (requestRef.current !== requestId) {
                return;
            }
            setLoadedOwner(owner);
            setFavoriteImages(favorites.images);
            setFavoritePaths(new Set(favorites.paths));
            setMissingCount(favorites.missingCount);
        } catch (error) {
            if (requestRef.current === requestId) {
                toast.add({
                    type: 'error',
                    title:
                        error instanceof Error
                            ? error.message
                            : t('common.error.action_failed')
                });
            }
        } finally {
            if (requestRef.current === requestId) {
                setIsLoading(false);
            }
        }
    }, [t, owner]);

    useEffect(() => {
        if (!enabled) return;
        void reloadFavorites();
        const unsubscribe = subscribeSharedFavorites(
            () => void reloadFavorites()
        );
        return () => {
            requestRef.current += 1;
            unsubscribe();
        };
    }, [enabled, reloadFavorites]);

    const pendingCount = useMemo(
        () =>
            [...favoritePaths].filter((path) =>
                path.startsWith('vrcx-sync-missing:')
            ).length,
        [favoritePaths]
    );
    useEffect(() => {
        if (!enabled || !owner || !pendingCount) return;
        const refresh = () => {
            if (!document.hidden) void reloadFavorites();
        };
        const timer = window.setInterval(refresh, 30000);
        window.addEventListener('online', refresh);
        return () => {
            window.clearInterval(timer);
            window.removeEventListener('online', refresh);
        };
    }, [enabled, owner, pendingCount, reloadFavorites]);

    const forgetFavoritePaths = useCallback((paths: string[]) => {
        requestRef.current += 1;
        setIsLoading(false);
        const removed = new Set(paths);
        setFavoriteImages((current) =>
            current.filter((image) => !removed.has(image.path))
        );
        setFavoritePaths(
            (current) =>
                new Set([...current].filter((path) => !removed.has(path)))
        );
    }, []);

    const setFavorite = useCallback(
        async (path: string, favorite: boolean) => {
            try {
                await commands.appSetScreenshotFavorite(path, favorite);
                if (favorite || isSharedPhoto(path)) {
                    await reloadFavorites();
                } else {
                    forgetFavoritePaths([path]);
                }
            } catch (error) {
                toast.add({
                    type: 'error',
                    title:
                        error instanceof Error
                            ? error.message
                            : t('common.error.action_failed')
                });
            }
        },
        [forgetFavoritePaths, reloadFavorites, t]
    );

    const forgetMissingFavorites = useCallback(async () => {
        try {
            await commands.appForgetMissingScreenshotFavorites();
            await reloadFavorites();
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('common.error.action_failed')
            });
        }
    }, [reloadFavorites, t]);

    return useMemo(
        () => ({
            favoriteImages: loadedOwner === owner ? favoriteImages : [],
            favoritePaths:
                loadedOwner === owner ? favoritePaths : new Set<string>(),
            pendingCount: loadedOwner === owner ? pendingCount : 0,
            forgetFavoritePaths,
            forgetMissingFavorites,
            isLoading,
            missingCount,
            reloadFavorites,
            setFavorite
        }),
        [
            loadedOwner,
            owner,
            pendingCount,
            favoriteImages,
            favoritePaths,
            forgetFavoritePaths,
            forgetMissingFavorites,
            isLoading,
            missingCount,
            reloadFavorites,
            setFavorite
        ]
    );
}
