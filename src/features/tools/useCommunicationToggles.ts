import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';

import { voiceErrorLabel } from '@/features/voice-transcription/voiceErrorLabel';
import {
    lastVoiceMode,
    startVoiceListener,
    useVoiceListenerStatus
} from '@/features/voice-transcription/voiceListener';
import { commands } from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { useChatboxStore } from '@/state/chatboxStore';
import { useRuntimeStore } from '@/state/runtimeStore';

import type { ToolStatusSummary } from './useToolStatusSummaries';

export function useCommunicationToggles(
    summaries: Map<string, ToolStatusSummary>,
    chatboxAvailable: boolean
) {
    const { t } = useTranslation();
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    const enabled = useChatboxStore((state) => state.savedConfig?.enabled);
    const client = useQueryClient();
    const listener = useVoiceListenerStatus(owner);

    useEffect(() => {
        if (!chatboxAvailable || enabled !== undefined) return;
        void commands.appChatboxEditorStateGet().then(
            ({ config }) => {
                const store = useChatboxStore.getState();
                if (!store.savedConfig) store.setSavedConfig(config);
            },
            (error: unknown) =>
                console.warn('Failed to load Chatbox settings:', error)
        );
    }, [chatboxAvailable, enabled]);

    const chatbox = useMutation({
        networkMode: 'always',
        mutationFn: (enabled: boolean) =>
            commands.appChatboxEnabledSet(enabled),
        onSuccess: (config) =>
            useChatboxStore.getState().setSavedConfig(config),
        onError: () => {
            toast.add({
                type: 'error',
                title: t('view.tools.chatbox.save_failed')
            });
        }
    });
    const voice = useMutation({
        networkMode: 'always',
        mutationFn: async (next: boolean) => {
            if (next) await startVoiceListener(owner);
            else await commands.appVoiceChatboxStop();
        },
        onError: (error) => {
            toast.add({ type: 'error', title: t(voiceErrorLabel(error)) });
        },
        onSettled: async () => {
            await Promise.all(
                ['listener-status', 'snapshot'].map((key) =>
                    client.invalidateQueries({
                        queryKey: ['voice-chatbox', key, owner]
                    })
                )
            );
        }
    });

    const result = new Map(summaries);
    if (chatboxAvailable && enabled !== undefined) {
        result.set('chatbox', {
            label: '',
            tone: enabled ? 'active' : 'neutral',
            toggle: {
                enabled,
                pending: chatbox.isPending,
                setEnabled: chatbox.mutate
            }
        });
    }
    if (listener.data) {
        const reconnecting = listener.data.status === 'reconnecting';
        const listening = listener.data.status === 'listening' || reconnecting;
        const transcribing = lastVoiceMode(owner) === 'transcription';
        const label = reconnecting
            ? t('voice_tool.reconnecting_short')
            : listening
              ? t(
                    transcribing
                        ? 'voice_tool.transcribing_active'
                        : 'voice_tool.translating_active'
                )
              : t(
                    transcribing
                        ? 'voice_tool.transcribe'
                        : 'voice_tool.translate'
                );
        result.set('voice-transcription', {
            label,
            tone: reconnecting ? 'warning' : listening ? 'active' : 'neutral',
            toggle: {
                enabled: listening,
                pending: voice.isPending,
                setEnabled: voice.mutate
            }
        });
    }
    return result;
}
