// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { VoiceSnapshot } from '@/platform/tauri/bindings';

import { VoiceTranscriptionPage } from './VoiceTranscriptionPage';

const { bridge, translate, translationConfig } = vi.hoisted(() => ({
    bridge: {
        appVoiceChatboxSnapshot: vi.fn(),
        appVoiceChatboxDevices: vi.fn(),
        appVoiceChatboxSave: vi.fn(),
        appVoiceChatboxStart: vi.fn(),
        appVoiceChatboxStop: vi.fn(),
        appVoiceChatboxSend: vi.fn(),
        appHostTtsVoices: vi.fn(),
        appHostTtsSpeak: vi.fn()
    },
    translate: vi.fn(),
    translationConfig: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('@/services/translationService', () => ({
    getTranslationConfig: translationConfig,
    translateTextDetailed: translate
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const idle: VoiceSnapshot = {
    supported: true,
    listening: false,
    phase: 'idle',
    settings: {
        provider: 'local',
        autoSend: false,
        translate: false,
        deviceId: null,
        sourceLanguage: 'auto',
        targetLanguage: 'english',
        speechModel: 'whisper-large-v3-turbo',
        translationModel: 'llama-3.3-70b-versatile'
    },
    hasApiKey: false,
    modelDownloadProgress: null,
    issue: null,
    preview: null
};

function renderPage() {
    const client = new QueryClient({
        defaultOptions: { queries: { retry: false } }
    });
    return render(
        <MemoryRouter>
            <QueryClientProvider client={client}>
                <VoiceTranscriptionPage />
            </QueryClientProvider>
        </MemoryRouter>
    );
}

describe('VoiceTranscriptionPage', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(idle);
        bridge.appVoiceChatboxDevices.mockResolvedValue([
            { id: 'usb', name: 'USB Microphone' }
        ]);
        bridge.appVoiceChatboxStart.mockResolvedValue(undefined);
        bridge.appVoiceChatboxStop.mockResolvedValue(undefined);
        translationConfig.mockResolvedValue({ enabled: true });
    });
    afterEach(cleanup);

    it('loads input devices automatically and listens only after clicking start', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        await waitFor(() =>
            expect(bridge.appVoiceChatboxDevices).toHaveBeenCalled()
        );
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();

        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                phase: 'listening'
            });
        });
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.start_listening' })
        );
        expect(bridge.appVoiceChatboxStart).toHaveBeenCalledWith(
            'transcription'
        );

        bridge.appVoiceChatboxStop.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue(idle);
        });
        await user.click(
            await screen.findByRole('button', {
                name: 'voice_tool.stop_listening'
            })
        );
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
    });

    it('translates typed French and passes confirmed speech translations to the preview sender', async () => {
        const user = userEvent.setup();
        translate.mockImplementation(async (text: string) => ({
            text: text === 'Hello' ? 'Bonjour' : 'Bienvenue'
        }));
        renderPage();
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        await user.click(
            screen.getByRole('tab', { name: 'voice_tool.translate' })
        );
        await user.click(
            screen.getByRole('combobox', {
                name: 'view.tools.chatbox.voice.target_language'
            })
        );
        await user.click(
            await screen.findByRole('option', { name: /Français/ })
        );
        await user.type(
            screen.getByRole('textbox', { name: 'voice_tool.manual_text' }),
            'Hello'
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.translate_text' })
        );
        await screen.findByText('Bonjour');
        expect(translate).toHaveBeenCalledWith('Hello', 'fr');

        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                phase: 'listening',
                preview: {
                    id: 7,
                    transcript: 'Welcome',
                    sendText: 'Welcome',
                    translation: null,
                    sent: false
                }
            });
        });
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.start_listening' })
        );
        await screen.findByText('Bienvenue');
        expect(translate).toHaveBeenCalledWith('Welcome', 'fr');
        expect(bridge.appVoiceChatboxSend).not.toHaveBeenCalled();
        await user.click(
            screen.getByRole('button', {
                name: 'view.tools.chatbox.voice.send'
            })
        );
        expect(bridge.appVoiceChatboxSend).toHaveBeenCalledWith(7, 'Bienvenue');
    });

    it('uses native speech only for explicit play and stop actions', async () => {
        const user = userEvent.setup();
        bridge.appHostTtsVoices.mockResolvedValue([
            { id: 'system-en', name: 'Test voice', language: 'en-US' }
        ]);
        bridge.appHostTtsSpeak.mockResolvedValue(undefined);
        renderPage();
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        await user.type(
            await screen.findByRole('textbox', { name: 'voice_tool.tts_text' }),
            'Hello'
        );
        expect(bridge.appHostTtsSpeak).not.toHaveBeenCalled();
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.play' })
        );
        await waitFor(() =>
            expect(bridge.appHostTtsSpeak).toHaveBeenCalledWith(
                'Hello',
                null,
                100
            )
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_playback' })
        );
        expect(bridge.appHostTtsSpeak).toHaveBeenCalledWith('', null, 0);
    });
});
