import { useQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';

import { commands, type ScreenshotFacet } from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';

import {
    EMPTY_SCREENSHOT_SEARCH,
    screenshotFilterFromScope
} from './screenshotMetadataValues';

const FACET_LIMIT = 5000;

export function useScreenshotSearchFacets(
    enabled: boolean,
    refreshKey: number
) {
    const [peopleFacets, setPeopleFacets] = useState<ScreenshotFacet[]>([]);
    const [worldFacets, setWorldFacets] = useState<ScreenshotFacet[]>([]);

    useEffect(() => {
        if (!enabled) {
            return;
        }
        let active = true;
        const filter = screenshotFilterFromScope(EMPTY_SCREENSHOT_SEARCH);
        Promise.all([
            commands.appGetScreenshotPeople(filter, FACET_LIMIT),
            commands.appGetScreenshotWorlds(filter, FACET_LIMIT)
        ])
            .then(([people, worlds]) => {
                if (active) {
                    setPeopleFacets(people);
                    setWorldFacets(worlds);
                }
            })
            .catch(() => {});
        return () => {
            active = false;
        };
    }, [enabled, refreshKey]);

    const currentUserId = useRuntimeStore((state) => state.auth.currentUserId);
    const avatars = useQuery({
        queryKey: ['screenshot-avatars', currentUserId, refreshKey],
        queryFn: () => commands.appGetScreenshotAvatars(FACET_LIMIT),
        placeholderData: (previous, query) =>
            query?.queryKey[1] === currentUserId ? previous : undefined,
        enabled,
        // Revision numbers restart on remount and may name a different library.
        staleTime: 0,
        gcTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });

    return { peopleFacets, worldFacets, avatars };
}
