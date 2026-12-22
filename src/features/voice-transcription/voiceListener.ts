import { onlineManager, useQuery } from '@tanstack/react-query';

import {
    STORAGE_KEYS,
    readStoredText,
    writeStoredText
} from '@/lib/browserStorage';
import { commands, type VoiceListeningMode } from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';

export function useVoiceListenerStatus(owner: string | null) {
    // No microphone levels, transcript, translation or credentials outside the tool.
    return useQuery({
        enabled: !!owner,
        queryKey: ['voice-chatbox', 'listener-status', owner],
        queryFn: () => commands.appVoiceChatboxListenerStatus(),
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

// Remember the mode only, never the microphone's on/off state.
const modes = new Map<string, VoiceListeningMode>();

export function lastVoiceMode(owner: string | null): VoiceListeningMode {
    if (!owner) return 'translation';
    const cached = modes.get(owner);
    if (cached) return cached;
    try {
        if (
            readStoredText(STORAGE_KEYS.voiceModePrefix + owner) ===
            'transcription'
        )
            return 'transcription';
    } catch {
        // Storage may be blocked in the webview.
    }
    return 'translation';
}

export async function startVoiceListener(
    owner: string | null,
    mode?: VoiceListeningMode
) {
    if (!onlineManager.isOnline() || !navigator.onLine)
        throw new Error('offline');
    const next = mode ?? lastVoiceMode(owner);
    await commands.appVoiceChatboxStart(next);
    if (owner && useRuntimeStore.getState().auth.currentUserId === owner) {
        modes.set(owner, next);
        try {
            writeStoredText(STORAGE_KEYS.voiceModePrefix + owner, next);
        } catch {
            // A preference write failure must not mask a running microphone.
        }
    }
}
