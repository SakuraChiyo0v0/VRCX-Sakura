// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { startVoiceListener } from '@/features/voice-transcription/voiceListener';
import { useChatboxStore } from '@/state/chatboxStore';
import { useRuntimeStore } from '@/state/runtimeStore';

import { useCommunicationToggles } from './useCommunicationToggles';

const bridge = vi.hoisted(() => ({
    appChatboxEditorStateGet: vi.fn(),
    appChatboxEnabledSet: vi.fn(),
    appVoiceChatboxListenerStatus: vi.fn(),
    appVoiceChatboxStart: vi.fn(),
    appVoiceChatboxStop: vi.fn(),
    appVoiceChatboxSnapshot: vi.fn()
}));
const add = vi.hoisted(() => vi.fn());
vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('@/services/toastService', () => ({ toast: { add } }));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

beforeEach(() => {
    vi.resetAllMocks();
    localStorage.clear();
    useRuntimeStore.setState(({ auth }) => ({
        auth: { ...auth, currentUserId: 'owner' }
    }));
    bridge.appChatboxEditorStateGet.mockResolvedValue({
        config: { enabled: false }
    });
    bridge.appVoiceChatboxListenerStatus.mockResolvedValue({ status: 'idle' });
});

afterEach(() => {
    cleanup();
    useChatboxStore.setState({ savedConfig: null });
    useRuntimeStore.setState(useRuntimeStore.getInitialState());
});

function setup() {
    const client = new QueryClient();
    const { result } = renderHook(
        () => useCommunicationToggles(new Map(), true),
        {
            wrapper: ({ children }) => (
                <QueryClientProvider client={client}>
                    {children}
                </QueryClientProvider>
            )
        }
    );
    return Object.assign((key: string) => result.current.get(key)?.toggle, {
        voiceStatus: () => result.current.get('voice-transcription')
    });
}

it('shares the saved Chatbox config and keeps it when saving fails', async () => {
    const toggle = setup();
    await waitFor(() => expect(toggle('chatbox')?.enabled).toBe(false));
    bridge.appChatboxEnabledSet.mockResolvedValueOnce({ enabled: true });
    act(() => {
        void toggle('chatbox')?.setEnabled(true);
    });
    await waitFor(() => expect(toggle('chatbox')?.enabled).toBe(true));
    expect(useChatboxStore.getState().savedConfig?.enabled).toBe(true);
    bridge.appChatboxEnabledSet.mockRejectedValueOnce(new Error());
    act(() => {
        void toggle('chatbox')?.setEnabled(false);
    });
    await waitFor(() => expect(add).toHaveBeenCalled());
    expect(toggle('chatbox')?.enabled).toBe(true);
});

it('can stop reconnecting and resume the last mode without querying transcript data', async () => {
    await startVoiceListener('owner', 'transcription');
    expect(localStorage.getItem('VRCX_0_VoiceMode:owner')).toBe(
        'transcription'
    );
    bridge.appVoiceChatboxListenerStatus.mockResolvedValueOnce({
        status: 'reconnecting'
    });
    const toggle = setup();
    const voice = () => toggle('voice-transcription');
    await waitFor(() => expect(voice()?.enabled).toBe(true));
    expect(toggle.voiceStatus()).toMatchObject({
        tone: 'warning',
        label: 'voice_tool.reconnecting_short'
    });
    act(() => {
        void voice()?.setEnabled(false);
    });
    await waitFor(() => expect(voice()?.enabled).toBe(false));
    expect(bridge.appVoiceChatboxStop).toHaveBeenCalledOnce();
    bridge.appVoiceChatboxListenerStatus.mockResolvedValue({
        status: 'listening'
    });
    act(() => {
        void voice()?.setEnabled(true);
    });
    await waitFor(() => expect(voice()?.enabled).toBe(true));
    expect(bridge.appVoiceChatboxStart).toHaveBeenNthCalledWith(
        2,
        'transcription'
    );
    expect(toggle.voiceStatus()?.label).toBe('voice_tool.transcribing_active');
    expect(bridge.appVoiceChatboxSnapshot).not.toHaveBeenCalled();
});

it('defaults another account to translation and reports a denied microphone', async () => {
    useRuntimeStore.setState(({ auth }) => ({
        auth: { ...auth, currentUserId: 'other' }
    }));
    bridge.appVoiceChatboxStart.mockRejectedValueOnce('mic_permission');
    const toggle = setup();
    await waitFor(() =>
        expect(toggle('voice-transcription')?.enabled).toBe(false)
    );
    act(() => {
        void toggle('voice-transcription')?.setEnabled(true);
    });
    await waitFor(() =>
        expect(add).toHaveBeenCalledWith({
            type: 'error',
            title: 'voice_tool.mic_permission'
        })
    );
    expect(bridge.appVoiceChatboxStart).toHaveBeenCalledWith('translation');
    expect(toggle('voice-transcription')?.enabled).toBe(false);
});

it('restores the saved mode without starting the microphone or replacing it on failure', async () => {
    useRuntimeStore.setState(({ auth }) => ({
        auth: { ...auth, currentUserId: 'returning' }
    }));
    const key = 'VRCX_0_VoiceMode:returning';
    localStorage.setItem(key, 'transcription');
    const toggle = setup();
    await waitFor(() =>
        expect(toggle.voiceStatus()?.label).toBe('voice_tool.transcribe')
    );
    expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
    bridge.appVoiceChatboxStart.mockRejectedValueOnce('mic_permission');
    await expect(startVoiceListener('returning', 'translation')).rejects.toBe(
        'mic_permission'
    );
    expect(localStorage.getItem(key)).toBe('transcription');
    await startVoiceListener('returning');
    expect(bridge.appVoiceChatboxStart).toHaveBeenLastCalledWith(
        'transcription'
    );
});

it('falls back to translation for an invalid preference', async () => {
    useRuntimeStore.setState(({ auth }) => ({
        auth: { ...auth, currentUserId: 'unknown' }
    }));
    localStorage.setItem('VRCX_0_VoiceMode:unknown', 'invalid');
    bridge.appVoiceChatboxListenerStatus.mockResolvedValue({
        status: 'listening'
    });
    const toggle = setup();
    await waitFor(() =>
        expect(toggle.voiceStatus()?.label).toBe(
            'voice_tool.translating_active'
        )
    );
});
