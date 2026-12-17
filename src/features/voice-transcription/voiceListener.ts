import { onlineManager, useQuery } from '@tanstack/react-query';

import { commands, type VoiceListeningMode } from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';

export function useVoiceListenerStatus(owner: string | null) {
    // No microphone levels, transcript, translation or credentials outside the tool.
    return useQuery({
        enabled: !!owner,
        queryKey: ['voice-chatbox', 'listener-status', owner],
        queryFn: commands.appVoiceChatboxListenerStatus,
        gcTime: 0,
        networkMode: 'always',
        retry: false,
        refetchInterval: ({ state }) =>
            state.status === 'error' ||
            state.data?.status === 'listening' ||
            state.data?.status === 'reconnecting'
                ? 2000
                : false,
        refetchIntervalInBackground: true
    });
}

// Keep only the last successful mode in this window, separately for each account.
const modes = new Map<string, VoiceListeningMode>();

export async function startVoiceListener(
    owner: string | null,
    mode?: VoiceListeningMode
) {
    if (!onlineManager.isOnline() || !navigator.onLine)
        throw new Error('offline');
    const next =
        mode ?? (owner ? modes.get(owner) : undefined) ?? 'translation';
    await commands.appVoiceChatboxStart(next);
    if (owner && useRuntimeStore.getState().auth.currentUserId === owner)
        modes.set(owner, next);
}
