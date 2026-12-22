import { useQuery } from '@tanstack/react-query';

import {
    boopAnimation,
    type EmojiAnimation
} from '@/domain/entities/boopEmoji';
import { entityQueryPolicies } from '@/lib/entityQueryCache';
import { queryClient } from '@/lib/queryClient';
import { commands } from '@/platform/tauri/bindings';
import { extractFileId } from '@/shared/utils/fileUtils';
import { useRuntimeStore } from '@/state/runtimeStore';

// Inventory entries, old recent entries and incoming boops may only carry
// a file URL. Do not fetch metadata for known animations or the default pack.
export function useEmojiPreview(
    imageUrl: string,
    animation: EmojiAnimation | undefined,
    lookup: boolean
) {
    const endpoint = useRuntimeStore((state) => state.auth.currentUserEndpoint);
    const fileId = lookup && !animation ? extractFileId(imageUrl) : '';
    const metadata = useQuery(
        {
            queryKey: ['boop-file-animation', endpoint, fileId],
            queryFn: () => commands.appFileMetadataGet(fileId),
            enabled: Boolean(fileId),
            ...entityQueryPolicies.boopEmojiLookup
        },
        queryClient
    );
    return {
        imageUrl: metadata.isLoading ? '' : imageUrl,
        animation: animation ?? boopAnimation(metadata.data)
    };
}
