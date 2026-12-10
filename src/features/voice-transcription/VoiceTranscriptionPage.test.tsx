// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { VoiceSnapshot } from '@/platform/tauri/bindings';

import { VoiceTranscriptionPage } from './VoiceTranscriptionPage';

const bridge = vi.hoisted(() => ({
    appVoiceChatboxSnapshot: vi.fn(),
    appVoiceChatboxDevices: vi.fn(),
    appVoiceChatboxSave: vi.fn(),
    appVoiceChatboxStart: vi.fn(),
    appVoiceChatboxStop: vi.fn(),
    appHostTtsVoices: vi.fn(),
    appHostTtsSpeak: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const idle: VoiceSnapshot = {
    supported: true,
    listening: false,
    phase: 'idle',
    settings: {
        deviceId: null,
        sourceLanguage: 'chinese',
        targetLanguage: 'en'
    },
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
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(idle);
        bridge.appVoiceChatboxDevices.mockResolvedValue([
            { id: 'usb', name: 'USB Microphone' }
        ]);
        bridge.appVoiceChatboxStart.mockResolvedValue(undefined);
        bridge.appVoiceChatboxStop.mockResolvedValue(undefined);
    });
    afterEach(cleanup);

    it('automatically lists input devices and shows live partials only after an explicit start', async () => {
        const user = userEvent.setup();
        const view = renderPage();
        const start = await screen.findByRole('button', {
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
        expect(screen.queryByRole('textbox')).toBeNull();
        expect(
            screen.queryByRole('combobox', {
                name: 'view.tools.chatbox.voice.provider'
            })
        ).toBeNull();

        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                phase: 'listening',
                partial: '正在说话'
            });
        });
        await user.click(start);
        expect(bridge.appVoiceChatboxStart).toHaveBeenCalledWith('translation');
        await screen.findByText('正在说话');
        expect(screen.getByText('voice_tool.send_on_phrase_end')).toBeTruthy();
        expect(screen.queryByRole('switch')).toBeNull();
        expect(
            screen.queryByRole('button', {
                name: 'view.tools.chatbox.voice.send'
            })
        ).toBeNull();
        view.unmount();
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
    });

    it('shows automatic delivery and OSC errors without any send control', async () => {
        const preview = {
            id: 7,
            transcript: '来看看这个',
            translation: 'Take a look at this.',
            sendText: 'Take a look at this.',
            sent: false
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            listening: true,
            phase: 'listening',
            preview,
            issue: 'chatbox_isolated'
        });
        renderPage();
        expect((await screen.findByRole('alert')).textContent).toBe(
            'voice_tool.chatbox_isolated'
        );
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            listening: true,
            phase: 'listening',
            preview: { ...preview, sent: true }
        });
        await screen.findByText('voice_tool.chatbox_sent');
        expect(screen.queryByRole('alert')).toBeNull();
        expect(screen.queryByRole('switch')).toBeNull();
    });

    it('uses the same controls in transcription and reports automatic delivery', async () => {
        const user = userEvent.setup();
        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                phase: 'listening',
                preview: {
                    id: 12,
                    transcript: '你好',
                    translation: null,
                    sendText: '你好',
                    sent: true
                }
            });
        });
        renderPage();
        await user.click(
            screen.getByRole('tab', { name: 'voice_tool.transcribe' })
        );
        expect(
            screen.queryByRole('combobox', {
                name: 'view.tools.chatbox.voice.target_language'
            })
        ).toBeNull();
        const device = await screen.findByRole('combobox', {
            name: 'view.tools.chatbox.voice.microphone'
        });
        const start = screen.getByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(
            device.compareDocumentPosition(start) &
                Node.DOCUMENT_POSITION_FOLLOWING
        ).toBeTruthy();
        await user.click(start);
        expect(bridge.appVoiceChatboxStart).toHaveBeenCalledWith(
            'transcription'
        );
        await screen.findByText('你好');
        await screen.findByText('voice_tool.chatbox_sent');
    });

    it('keeps settings and mode changes available while listening', async () => {
        const user = userEvent.setup();
        let snapshot = idle;
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => snapshot);
        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            snapshot = { ...snapshot, listening: true, phase: 'listening' };
        });
        bridge.appVoiceChatboxStop.mockImplementation(async () => {
            snapshot = { ...snapshot, listening: false, phase: 'idle' };
        });
        bridge.appVoiceChatboxSave.mockImplementation(async (settings) => {
            snapshot = { ...snapshot, settings };
        });
        renderPage();
        await user.click(
            await screen.findByRole('button', {
                name: 'voice_tool.start_listening'
            })
        );
        await screen.findByRole('button', {
            name: 'voice_tool.stop_listening'
        });
        for (const name of [
            'source_language',
            'target_language',
            'microphone'
        ]) {
            expect(
                screen
                    .getByRole('combobox', {
                        name: 'view.tools.chatbox.voice.' + name
                    })
                    .getAttribute('aria-disabled')
            ).not.toBe('true');
        }
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();

        await user.click(
            screen.getByRole('tab', { name: 'voice_tool.transcribe' })
        );
        await waitFor(() =>
            expect(bridge.appVoiceChatboxStart).toHaveBeenLastCalledWith(
                'transcription'
            )
        );
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
    });

    it('uses native speech only for explicit TTS play and stop actions', async () => {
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
