import { useMutation } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';

import { commands } from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { useChatboxStore } from '@/state/chatboxStore';

import type { ToolStatusSummary } from './useToolStatusSummaries';

export function useCommunicationToggles(
    summaries: Map<string, ToolStatusSummary>,
    chatboxAvailable: boolean
) {
    const { t } = useTranslation();
    const enabled = useChatboxStore((state) => state.savedConfig?.enabled);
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
        mutationFn: commands.appChatboxEnabledSet,
        onSuccess: (config) =>
            useChatboxStore.getState().setSavedConfig(config),
        onError: () => {
            toast.add({
                type: 'error',
                title: t('view.tools.chatbox.save_failed')
            });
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
    return result;
}
