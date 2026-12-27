import { useEffect, useState } from 'react';

import {
    commands,
    type ScreenshotLibraryImage
} from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';

export function useLinkedScreenshots(
    kind: 'player' | 'avatar' | 'world',
    id: string,
    revision: number | ScreenshotLibraryImage[]
) {
    const owner = useRuntimeStore((s) => s.auth.currentUserId);
    const [result, setResult] = useState<{
        owner: string;
        id: string;
        revision: typeof revision;
        images: ScreenshotLibraryImage[];
    }>();
    useEffect(() => {
        setResult(undefined);
        if (!owner || !id) return;
        let current = true;
        async function load(owner: string) {
            try {
                const images = await commands.appLinkedScreenshots(
                    owner,
                    kind,
                    id
                );
                if (current && images)
                    setResult({ owner, id, revision, images });
            } catch (error) {
                if (current)
                    console.warn(
                        'Shared album unavailable, using local photos',
                        error
                    );
            }
        }
        void load(owner);
        return () => {
            current = false;
        };
    }, [owner, kind, id, revision]);
    return result &&
        result.owner === owner &&
        result.id === id &&
        result.revision === revision
        ? result.images
        : undefined;
}
