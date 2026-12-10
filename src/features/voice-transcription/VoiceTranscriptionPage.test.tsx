// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { VoiceSnapshot } from '@/platform/tauri/bindings';
import { useNavigationCacheStore } from '@/state/navigationCacheStore';

import { VoiceTranscriptionPage } from './VoiceTranscriptionPage';

const { bridge, translate, translationConfig } = vi.hoisted(() => ({
    bridge: {
        appVoiceChatboxSnapshot: vi.fn(),
        appVoiceChatboxDevices: vi.fn(),
        appVoiceChatboxSave: vi.fn(),
        appVoiceChatboxStart: vi.fn(),
        appVoiceChatboxStop: vi.fn(),
        appVoiceChatboxSend: vi.fn(),
        appVoiceChatboxGoogleTranslate: vi.fn(),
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
    preview: null,
    partial: null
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
        useNavigationCacheStore.setState({ hydrated: true, settingsCards: {} });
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
        expect(
            screen.getByRole('heading', { name: 'voice_tool.source_result' })
        ).toBeTruthy();
        expect(
            screen.getByRole('heading', {
                name: 'voice_tool.translation_result'
            })
        ).toBeTruthy();
        await user.click(
            screen.getByRole('tab', { name: 'voice_tool.transcribe' })
        );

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
            screen.getByRole('combobox', {
                name: 'view.tools.chatbox.voice.target_language'
            })
        );
        await user.click(
            await screen.findByRole('option', { name: /Français/ })
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.manual_input' })
        );
        await user.type(
            await screen.findByRole('textbox', {
                name: 'voice_tool.manual_text'
            }),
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

    it('shows the input controls and the specific microphone failure', async () => {
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            issue: 'mic_busy'
        });
        renderPage();
        const error = await screen.findByRole('alert');
        expect(error.textContent).toBe('voice_tool.mic_busy');
        expect(
            screen.getByRole('combobox', {
                name: 'view.tools.chatbox.voice.microphone'
            })
        ).toBeTruthy();
    });

    it('replaces the in-progress message with a recoverable local timeout', async () => {
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            listening: true,
            phase: 'transcribing'
        });
        renderPage();
        expect(
            await screen.findAllByText('voice_tool.phase.transcribing')
        ).toHaveLength(2);
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            issue: 'timeout'
        });
        const error = await screen.findByRole('alert');
        expect(error.textContent).toBe('voice_tool.local_timeout');
        const start = screen.getByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(start.hasAttribute('disabled')).toBe(false);
    });

    it('shows partial Kikitan results and uses Google for finalized and typed text', async () => {
        const user = userEvent.setup();
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            settings: {
                ...idle.settings,
                provider: 'kikitan',
                sourceLanguage: 'chinese'
            }
        });
        bridge.appVoiceChatboxGoogleTranslate.mockResolvedValue('hello');
        renderPage();
        await screen.findByText('voice_tool.kikitan_notice');
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.manual_input' })
        );
        await user.type(
            await screen.findByRole('textbox', {
                name: 'voice_tool.manual_text'
            }),
            '你好'
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.translate_text' })
        );
        await waitFor(() =>
            expect(bridge.appVoiceChatboxGoogleTranslate).toHaveBeenCalledWith(
                '你好',
                'en'
            )
        );
        bridge.appVoiceChatboxStart.mockImplementation(async () =>
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                settings: {
                    ...idle.settings,
                    provider: 'kikitan',
                    sourceLanguage: 'chinese'
                },
                listening: true,
                phase: 'listening',
                partial: '还在说'
            })
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.start_listening' })
        );
        const clientUpdate = screen.findByText('还在说');
        await waitFor(() =>
            expect(bridge.appVoiceChatboxStart).toHaveBeenCalledWith(
                'translation'
            )
        );
        await clientUpdate;
        expect(bridge.appVoiceChatboxGoogleTranslate).not.toHaveBeenCalledWith(
            '还在说',
            'en'
        );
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
