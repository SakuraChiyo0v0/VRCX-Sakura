import { useEffect, useState } from 'react';

import { useLinkedScreenshots } from '@/components/dialogs/useLinkedScreenshots';
import {
    commands,
    type ScreenshotLibraryImage
} from '@/platform/tauri/bindings';
import {
    getCurrentScreenshotLibraryScanStatus,
    startScreenshotLibraryScan,
    subscribeScreenshotLibraryScanStatus
} from '@/services/screenshotLibraryScanService';
import { useRuntimeStore } from '@/state/runtimeStore';

export function useAvatarScreenshots(avatarId: string) {
    const [images, setImages] = useState<ScreenshotLibraryImage[]>([]);
    const [loading, setLoading] = useState(true);
    const [scanning, setScanning] = useState(false);
    const [queryFailed, setQueryFailed] = useState(false);
    const [scanFailed, setScanFailed] = useState(false);
    const [refreshToken, setRefreshToken] = useState(0);

    useEffect(() => {
        let disposed = false;
        let request = 0;
        let running = false;
        let timer: number | undefined;

        async function load() {
            const current = ++request;
            setLoading(true);
            try {
                const result = await commands.appQueryScreenshots({
                    text: avatarId.trim().toLowerCase()
                });
                if (disposed || current !== request) return;
                setImages(result.images);
                setQueryFailed(false);
            } catch {
                if (!disposed && current === request) setQueryFailed(true);
            } finally {
                if (!disposed && current === request) setLoading(false);
            }
        }

        // The scan service publishes both command replies and desktop events.
        const unsubscribeScan = subscribeScreenshotLibraryScanStatus(
            (status) => {
                const completed = running && !status.running;
                running = status.running;
                setScanning(running);
                setScanFailed(!running && Boolean(status.error));
                if (completed) void load();
            }
        );

        async function checkIndex() {
            setScanning(true);
            setScanFailed(false);
            try {
                const status = await getCurrentScreenshotLibraryScanStatus();
                if (disposed || status?.running) return;
                if (!status?.lastScanAt || refreshToken > 0) {
                    running = true;
                    setScanning(true);
                    const started = await startScreenshotLibraryScan();
                    if (!started && !disposed) {
                        running = false;
                        setScanning(false);
                    }
                }
            } catch {
                if (!disposed) {
                    running = false;
                    setScanning(false);
                    setScanFailed(true);
                }
            }
        }

        const unsubscribePhotos = useRuntimeStore.subscribe(
            (next, previous) => {
                if (
                    next.gameState.screenshotRevision ===
                    previous.gameState.screenshotRevision
                )
                    return;
                window.clearTimeout(timer);
                timer = window.setTimeout(() => void load(), 150);
            }
        );
        void load();
        void checkIndex();

        return () => {
            disposed = true;
            window.clearTimeout(timer);
            unsubscribePhotos();
            unsubscribeScan();
        };
    }, [avatarId, refreshToken]);

    const linked = useLinkedScreenshots(
        'avatar',
        avatarId.trim().toLowerCase(),
        images
    );
    return {
        images: linked ?? images,
        loading,
        scanning,
        queryFailed,
        scanFailed,
        refresh: () => setRefreshToken((token) => token + 1)
    };
}
