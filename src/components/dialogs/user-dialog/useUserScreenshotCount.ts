import { useQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';

import { useLinkedScreenshots } from '@/components/dialogs/useLinkedScreenshots';
import { commands } from '@/platform/tauri/bindings';
import { subscribeScreenshotLibraryScanStatus } from '@/services/screenshotLibraryScanService';
import { useRuntimeStore } from '@/state/runtimeStore';

export function useUserScreenshotCount(userId: string) {
    const ownerId = useRuntimeStore((state) => state.auth.currentUserId);
    const [revision, setRevision] = useState(0);

    useEffect(() => {
        let timer: number | undefined;
        function refresh() {
            window.clearTimeout(timer);
            timer = window.setTimeout(() => setRevision((n) => n + 1), 150);
        }
        const unsubscribePhotos = useRuntimeStore.subscribe(
            (next, previous) => {
                if (
                    next.gameState.screenshotRevision !==
                    previous.gameState.screenshotRevision
                ) {
                    refresh();
                }
            }
        );
        const unsubscribeScan = subscribeScreenshotLibraryScanStatus(
            (status) => {
                if (!status.running) refresh();
            }
        );
        return () => {
            window.clearTimeout(timer);
            unsubscribePhotos();
            unsubscribeScan();
        };
    }, []);

    const filter = { people: [userId] };
    const count = useQuery({
        queryKey: ['user-screenshot-count', ownerId, userId, revision],
        queryFn: () => commands.appCountScreenshots(filter),
        networkMode: 'always',
        gcTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });
    const linked = useLinkedScreenshots('player', userId, revision);
    return { filter, count, linked };
}
