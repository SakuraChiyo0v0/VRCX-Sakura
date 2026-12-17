import { useQuery } from '@tanstack/react-query';
import { useEffect, useEffectEvent } from 'react';
import { useTranslation } from 'react-i18next';
import { useLocation, useNavigate } from 'react-router';

import { isTauri } from '@/platform/tauri/assets';
import { commands } from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useSessionStore } from '@/state/sessionStore';

import { voiceErrorLabel } from './voiceErrorLabel';

const voicePage = '/tools/voice-transcription';

export function VoiceListenerStatusHost() {
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    const ready = useSessionStore((state) => state.sessionPhase === 'ready');
    const { pathname } = useLocation();
    if (!owner || !ready || !isTauri() || pathname === voicePage) return null;
    return <ListenerNotice key={owner} owner={owner} />;
}

function ListenerNotice({ owner }: { owner: string }) {
    const { t } = useTranslation();
    const navigate = useNavigate();
    // No microphone levels, transcript, translation or credentials outside the tool.
    const { data } = useQuery({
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
    const stopped = data?.status === 'stopped' ? data.issue : null;
    const reconnecting = data?.status === 'reconnecting';
    const notify = useEffectEvent(() =>
        toast.add({
            type: stopped ? 'error' : 'info',
            title: t(
                stopped
                    ? 'voice_tool.unexpected_stop'
                    : 'voice_tool.phase.reconnecting'
            ),
            description: t(
                stopped ? voiceErrorLabel(stopped) : 'voice_tool.auto_retry'
            ),
            position: 'bottom-right',
            timeout: 0,
            actionProps: {
                children: t('voice_tool.title'),
                onClick: () => navigate(voicePage)
            },
            data: { closeButton: true }
        })
    );

    useEffect(() => {
        if (!stopped && !reconnecting) return;
        let notice: string | undefined;
        // The speech service also recycles healthy connections between turns.
        const timer = window.setTimeout(
            () => {
                notice = notify();
            },
            stopped ? 0 : 3500
        );
        return () => {
            window.clearTimeout(timer);
            if (notice) toast.close(notice);
        };
    }, [reconnecting, stopped]);
    return null;
}
