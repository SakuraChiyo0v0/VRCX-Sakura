// @vitest-environment jsdom

import {
    onlineManager,
    QueryClient,
    QueryClientProvider
} from '@tanstack/react-query';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { VoiceSnapshot } from '@/platform/tauri/bindings';
import { useSessionStore } from '@/state/sessionStore';

import { VoiceTranscriptionPage } from './VoiceTranscriptionPage';

const bridge = vi.hoisted(() => ({
    appVoiceChatboxSnapshot: vi.fn(),
    appVoiceChatboxDevices: vi.fn(),
    appVoiceChatboxSave: vi.fn(),
    appVoiceChatboxStart: vi.fn(),
    appVoiceChatboxStop: vi.fn(),
    appHostTtsVoices: vi.fn(),
    appVoiceTtsSpeak: vi.fn(),
    appVoiceTtsPlaying: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const idle: VoiceSnapshot = {
    supported: true,
    listening: false,
    mode: null,
    phase: 'idle',
    settings: {
        deviceId: null,
        inputThresholdEnabled: false,
        inputThresholdDb: -40,
        sourceLanguage: 'chinese',
        targetLanguage: 'en',
        translationProvider: 'google'
    },
    inputLevelDb: null,
    skippedCaptions: 0,
    droppedAudioFrames: 0,
    baiduConfigured: false,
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

function waitForSettingsSave() {
    return waitFor(() =>
        expect(
            screen
                .getByRole('checkbox', { name: 'voice_tool.input_threshold' })
                .hasAttribute('data-disabled')
        ).toBe(false)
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
        bridge.appHostTtsVoices.mockResolvedValue([]);
        bridge.appVoiceTtsPlaying.mockResolvedValue(false);
    });
    afterEach(() => {
        cleanup();
        onlineManager.setOnline(true);
        useSessionStore.getState().setLoggedIn(true);
        useSessionStore.getState().setLoggedIn(false);
    });

    it('never queues a start while offline, and stops locally without waiting for the network', async () => {
        const user = userEvent.setup();
        renderPage();
        const start = await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        onlineManager.setOnline(false);
        await user.click(start);
        await screen.findByText('voice_tool.offline');
        onlineManager.setOnline(true);
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        bridge.appVoiceChatboxStart.mockImplementationOnce(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                mode: 'translation',
                phase: 'connecting'
            });
        });
        await user.click(start);
        await screen.findByText('voice_tool.phase.connecting');
        onlineManager.setOnline(false);
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_listening' })
        );
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
        onlineManager.setOnline(true);
        expect(bridge.appVoiceChatboxStart).toHaveBeenCalledTimes(1);
    });

    it('keeps a pause in effect when the start command finishes out of order', async () => {
        const user = userEvent.setup();
        const pending = Promise.withResolvers<void>();
        let listening = false;
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => ({
            ...idle,
            listening
        }));
        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            await pending.promise;
            listening = true;
        });
        bridge.appVoiceChatboxStop.mockImplementation(async () => {
            listening = false;
        });
        renderPage();
        await user.click(
            await screen.findByRole('button', {
                name: 'voice_tool.start_listening'
            })
        );
        await user.click(
            await screen.findByRole('button', {
                name: 'voice_tool.stop_listening'
            })
        );
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
        pending.resolve();
        await waitFor(() =>
            expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(2)
        );
        expect(listening).toBe(false);
    });

    it('keeps stop available while waiting for the first state after start', async () => {
        const user = userEvent.setup();
        const pending = Promise.withResolvers<VoiceSnapshot>();
        renderPage();
        const start = await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        bridge.appVoiceChatboxSnapshot.mockReturnValueOnce(pending.promise);
        await user.click(start);
        await screen.findByText('voice_tool.phase.connecting');
        expect(screen.queryByRole('alert')).toBeNull();
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_listening' })
        );
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
        pending.resolve({
            ...idle,
            listening: true,
            mode: 'translation',
            phase: 'listening'
        });
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(screen.queryByText('voice_tool.phase.listening')).toBeNull();
    });

    it('keeps a force-stop action after a failed state read on start and on pause', async () => {
        const user = userEvent.setup();
        renderPage();
        const start = await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        bridge.appVoiceChatboxSnapshot
            .mockRejectedValueOnce(new Error('no state'))
            .mockResolvedValue({
                ...idle,
                mode: 'translation',
                listening: true,
                phase: 'reconnecting'
            });
        await user.click(start);
        await screen.findByText('voice_tool.status_unknown');
        expect(
            screen.getByRole('button', { name: 'voice_tool.force_stop' })
        ).toBeTruthy();
        await screen.findByText(
            'voice_tool.phase.reconnecting',
            {},
            { timeout: 2500 }
        );
        bridge.appVoiceChatboxSnapshot
            .mockRejectedValueOnce(new Error('no state'))
            .mockResolvedValue(idle);
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_listening' })
        );
        await user.click(
            await screen.findByRole('button', { name: 'voice_tool.force_stop' })
        );
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(2);
    });

    it('does not allow a stale mode selection before the initial snapshot', async () => {
        const user = userEvent.setup();
        const pending = Promise.withResolvers<VoiceSnapshot>();
        bridge.appVoiceChatboxSnapshot.mockReturnValueOnce(pending.promise);
        renderPage();
        const other = screen.getByRole('tab', {
            name: 'voice_tool.transcribe'
        });
        await user.click(other);
        pending.resolve({
            ...idle,
            listening: true,
            mode: 'translation',
            phase: 'listening'
        });
        await screen.findByText('voice_tool.phase.listening');
        expect(other.getAttribute('aria-selected')).toBe('false');
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        expect(screen.getByText(/voice_tool\.translation_notice/)).toBeTruthy();
    });

    it('shows the actual OSC payload and hides it along with the previous translation while speaking', async () => {
        const text = 'A'.repeat(145);
        const payload = text.slice(0, 144);
        const active = {
            ...idle,
            listening: true,
            mode: 'translation',
            phase: 'listening',
            preview: {
                id: 1,
                transcript: 'old phrase',
                translations: [{ status: 'translated', language: 'en', text }],
                truncated: true,
                sendText: payload,
                sent: true
            }
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(active);
        renderPage();
        await screen.findByText('voice_tool.truncated');
        expect(screen.getByText(payload)).toBeTruthy();
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...active,
            partial: 'next phrase'
        });
        await screen.findByText('next phrase');
        expect(screen.queryByText(text)).toBeNull();
        expect(screen.queryByText(payload)).toBeNull();
        expect(screen.queryByText('voice_tool.chatbox_sent')).toBeNull();
    });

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
            screen.getByRole('combobox', {
                name: 'voice_tool.translation_provider'
            })
        ).toBeTruthy();

        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                mode: 'translation',
                phase: 'listening',
                partial: '正在说话'
            });
        });
        await user.click(start);
        expect(bridge.appVoiceChatboxStart).toHaveBeenCalledWith('translation');
        await screen.findByText('正在说话');
        expect(screen.getByText('voice_tool.phase.listening')).toBeTruthy();
        expect(screen.getByText('voice_tool.send_on_phrase_end')).toBeTruthy();
        expect(screen.queryByRole('switch')).toBeNull();
        expect(
            screen.queryByRole('button', {
                name: 'view.tools.chatbox.voice.send'
            })
        ).toBeNull();
        view.unmount();
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
    });

    it('shows automatic delivery and OSC errors without any send control', async () => {
        const preview = {
            id: 7,
            transcript: '来看看这个',
            translations: [
                {
                    status: 'translated',
                    language: 'en',
                    text: 'Take a look at this.'
                }
            ],
            truncated: false,
            sendText: 'Take a look at this.',
            sent: false
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            listening: true,
            mode: 'translation',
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
            mode: 'translation',
            phase: 'listening',
            preview: { ...preview, sent: true }
        });
        await screen.findByText('voice_tool.chatbox_sent');
        expect(screen.queryByRole('alert')).toBeNull();
        expect(screen.queryByRole('switch')).toBeNull();
    });

    it('keeps up to four targets in selection order and saves the Chatbox original and Microsoft without credentials', async () => {
        const user = userEvent.setup();
        let snapshot: VoiceSnapshot = {
            ...idle,
            mode: 'translation',
            phase: 'listening',
            listening: true
        };
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => snapshot);
        bridge.appVoiceChatboxSave.mockImplementation(async (settings) => {
            snapshot = { ...snapshot, settings };
        });
        const view = renderPage();
        const target = await screen.findByRole('combobox', {
            name: 'view.tools.chatbox.voice.target_language'
        });
        await user.click(target);
        expect(
            (
                await screen.findByRole('option', { name: 'English' })
            ).getAttribute('aria-disabled')
        ).toBe('true');
        for (const name of ['日本語', '한국어', '中文（繁體）']) {
            await user.click(await screen.findByRole('option', { name }));
            await waitForSettingsSave();
        }
        expect(
            screen
                .getByRole('option', { name: 'Deutsch' })
                .getAttribute('aria-disabled')
        ).toBe('true');
        expect(target.textContent).toContain('4/4');
        expect(snapshot.settings.additionalTargetLanguages).toEqual([
            'ja',
            'ko',
            'zh-TW'
        ]);
        await user.click(screen.getByRole('option', { name: 'English' }));
        await waitForSettingsSave();
        expect(snapshot.settings.targetLanguage).toBe('ja');
        expect(snapshot.settings.additionalTargetLanguages).toEqual([
            'ko',
            'zh-TW'
        ]);
        await user.keyboard('{Escape}');
        const include = screen.getByRole('checkbox', {
            name: 'voice_tool.include_original'
        });
        expect(include.getAttribute('aria-checked')).toBe('false');
        await user.click(include);
        await waitForSettingsSave();
        await user.click(
            screen.getByRole('combobox', {
                name: 'voice_tool.translation_provider'
            })
        );
        await user.click(
            await screen.findByRole('option', {
                name: 'voice_tool.provider_microsoft'
            })
        );
        await waitForSettingsSave();
        expect(bridge.appVoiceChatboxSave).toHaveBeenLastCalledWith(
            {
                ...idle.settings,
                targetLanguage: 'ja',
                additionalTargetLanguages: ['ko', 'zh-TW'],
                includeOriginal: true,
                translationProvider: 'microsoft'
            },
            null
        );
        expect(screen.queryByLabelText('App ID')).toBeNull();
        expect(screen.getByText(/voice_tool\.microsoft_hint/)).toBeTruthy();
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
        view.unmount();
        renderPage();
        const restored = await screen.findByRole('checkbox', {
            name: 'voice_tool.include_original'
        });
        expect(restored.getAttribute('aria-checked')).toBe('true');
        expect(screen.getByText('3/4')).toBeTruthy();
    });

    it('shows per-language results and a combined preview without a false truncation warning', async () => {
        const snapshot: VoiceSnapshot = {
            ...idle,
            listening: true,
            mode: 'translation',
            phase: 'listening',
            settings: {
                ...idle.settings,
                includeOriginal: true,
                additionalTargetLanguages: ['ja', 'ko']
            },
            preview: {
                id: 9,
                transcript: '欢迎',
                translations: [
                    { status: 'translated', language: 'en', text: 'Welcome' },
                    { status: 'failed', language: 'ja', issue: 'rate_limited' },
                    { status: 'translated', language: 'ko', text: '환영합니다' }
                ],
                sendText: '欢迎\nWelcome\n환영합니다',
                truncated: false,
                sent: true
            }
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(snapshot);
        renderPage();
        await screen.findByText('voice_tool.rate_limited');
        expect(screen.getByText('Welcome').getAttribute('lang')).toBe('en');
        expect(screen.getByText('환영합니다').getAttribute('lang')).toBe('ko');
        expect(
            screen
                .getByText('voice_tool.chatbox_preview')
                .parentElement?.querySelector('p')?.textContent
        ).toBe(snapshot.preview?.sendText);
        expect(screen.queryByText('voice_tool.truncated')).toBeNull();
        expect(screen.getByText('voice_tool.chatbox_sent')).toBeTruthy();
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...snapshot,
            issue: 'translation_failed',
            preview: {
                ...snapshot.preview,
                translations: [
                    {
                        status: 'failed',
                        language: 'en',
                        issue: 'network_unavailable'
                    }
                ],
                sent: false,
                sendText: null
            }
        });
        await screen.findByText('voice_tool.not_sent');
        expect(screen.getByText('voice_tool.translation_failed')).toBeTruthy();
        expect(screen.queryByText('voice_tool.chatbox_preview')).toBeNull();
        expect(screen.queryByText('voice_tool.chatbox_sent')).toBeNull();
    });

    it('reports skipped phrases separately from audio loss and keeps pause working through automatic recovery', async () => {
        const user = userEvent.setup();
        const active = {
            ...idle,
            listening: true,
            mode: 'transcription',
            phase: 'listening',
            skippedCaptions: 7,
            droppedAudioFrames: 64
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(active);
        renderPage();
        await screen.findByText(/voice_tool\.skipped_captions/);
        expect(screen.getByText(/voice_tool\.skipped_audio/)).toBeTruthy();
        expect(screen.queryByText('voice_tool.include_original')).toBeNull();
        expect(screen.queryByRole('alert')).toBeNull();
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...active,
            phase: 'reconnecting',
            issue: 'timeout'
        });
        await screen.findByText('voice_tool.auto_retry');
        expect(screen.queryByText('voice_tool.streaming_failed')).toBeNull();
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
        bridge.appVoiceChatboxStop.mockImplementationOnce(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue(idle);
        });
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_listening' })
        );
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        expect(screen.queryByText('voice_tool.unexpected_stop')).toBeNull();
    });

    it('explains an unrecoverable microphone error even on the TTS tab', async () => {
        const user = userEvent.setup();
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...idle,
            mode: 'translation',
            issue: 'mic_permission'
        });
        renderPage();
        const error = await screen.findByRole('alert');
        expect(error.textContent).toContain('voice_tool.unexpected_stop');
        expect(error.textContent).toContain('voice_tool.mic_permission');
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        expect(screen.getByRole('alert')).toBe(error);
        expect(screen.queryByText('voice_tool.include_original')).toBeNull();
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
    });

    it('restores an active transcription session on return and pauses only on request', async () => {
        const user = userEvent.setup();
        bridge.appVoiceChatboxStart.mockImplementation(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                listening: true,
                mode: 'transcription',
                phase: 'listening',
                preview: {
                    id: 12,
                    transcript: '你好',
                    translations: [],
                    truncated: false,
                    sendText: '你好',
                    sent: true
                }
            });
        });
        const view = renderPage();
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

        view.unmount();
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
        renderPage();
        await screen.findByText('你好');
        expect(
            screen
                .getByRole('tab', { name: 'voice_tool.transcribe' })
                .getAttribute('aria-selected')
        ).toBe('true');
        bridge.appVoiceChatboxStop.mockImplementationOnce(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...idle,
                mode: 'transcription'
            });
        });
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_listening' })
        );
        await screen.findByRole('button', {
            name: 'voice_tool.start_listening'
        });
        expect(bridge.appVoiceChatboxStart).toHaveBeenCalledTimes(1);
        expect(bridge.appVoiceChatboxStop).toHaveBeenCalledTimes(1);
    });

    it('keeps settings and mode changes available while listening', async () => {
        const user = userEvent.setup();
        let snapshot = idle;
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => snapshot);
        bridge.appVoiceChatboxStart.mockImplementation(async (mode) => {
            snapshot = {
                ...snapshot,
                listening: true,
                mode,
                phase: 'listening'
            };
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
        await screen.findByRole('button', {
            name: 'voice_tool.stop_listening'
        });
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
    });

    it('saves the threshold without starting the microphone and restores it in both listening tabs', async () => {
        const user = userEvent.setup();
        let snapshot = idle;
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => snapshot);
        bridge.appVoiceChatboxSave.mockImplementation(async (settings) => {
            snapshot = { ...snapshot, settings };
        });
        const view = renderPage();
        const name = 'voice_tool.input_threshold';
        const checkbox = await screen.findByRole('checkbox', { name });
        const slider = screen.getByRole('slider', { name }) as HTMLInputElement;
        expect(slider.disabled).toBe(true);
        expect(slider.value).toBe('-40');
        expect(screen.queryByRole('meter')).toBeNull();
        await user.click(checkbox);
        await waitForSettingsSave();
        expect(slider.disabled).toBe(false);
        expect(bridge.appVoiceChatboxSave).toHaveBeenCalledWith(
            { ...idle.settings, inputThresholdEnabled: true },
            null
        );
        slider.focus();
        await user.keyboard('{ArrowRight}');
        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenLastCalledWith(
                {
                    ...idle.settings,
                    inputThresholdEnabled: true,
                    inputThresholdDb: -39
                },
                null
            )
        );
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        view.unmount();

        renderPage();
        await screen.findByText('-39 dBFS');
        await user.click(
            screen.getByRole('tab', { name: 'voice_tool.transcribe' })
        );
        expect(screen.getByText('-39 dBFS')).toBeTruthy();
        await user.click(screen.getByRole('checkbox', { name }));
        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenLastCalledWith(
                { ...idle.settings, inputThresholdDb: -39 },
                null
            )
        );
        await waitForSettingsSave();
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        expect(screen.queryByRole('slider', { name })).toBeNull();
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
    });

    it('shows live input levels, restores the saved threshold on failure and clears the meter on pause', async () => {
        const user = userEvent.setup();
        const active: VoiceSnapshot = {
            ...idle,
            listening: true,
            mode: 'translation',
            phase: 'listening',
            inputLevelDb: -58,
            settings: { ...idle.settings, inputThresholdEnabled: true }
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(active);
        bridge.appVoiceChatboxSave.mockRejectedValueOnce(new Error('storage'));
        bridge.appVoiceChatboxStop.mockImplementationOnce(async () => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue(idle);
        });
        renderPage();
        const meter = await screen.findByRole('meter', {
            name: 'voice_tool.input_level'
        });
        expect(meter.getAttribute('aria-valuetext')).toBe('-58 dBFS');
        const slider = screen.getByRole('slider') as HTMLInputElement;
        slider.focus();
        await user.keyboard('{ArrowLeft}');
        await screen.findByText('view.tools.chatbox.voice.issue.storage');
        expect(slider.value).toBe('-40');
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...active,
            inputLevelDb: -27
        });
        await screen.findByText('-27 dBFS');
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_listening' })
        );
        await waitFor(() => expect(screen.queryByRole('meter')).toBeNull());
    });

    it('keeps keyboard focus on the slider without submitting overlapping saves', async () => {
        const user = userEvent.setup();
        const pending = Promise.withResolvers<void>();
        let snapshot = {
            ...idle,
            settings: { ...idle.settings, inputThresholdEnabled: true }
        };
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => snapshot);
        bridge.appVoiceChatboxSave.mockImplementation(async (settings) => {
            await pending.promise;
            snapshot = { ...snapshot, settings };
        });
        renderPage();
        const slider = (await screen.findByRole('slider')) as HTMLInputElement;
        slider.focus();
        await user.keyboard('{ArrowRight}');
        await screen.findByText('-39 dBFS');
        expect(slider.disabled).toBe(false);
        expect(document.activeElement).toBe(slider);
        await user.keyboard('{ArrowRight}');
        expect(bridge.appVoiceChatboxSave).toHaveBeenCalledTimes(1);
        pending.resolve();
        await waitForSettingsSave();
        await user.keyboard('{ArrowRight}');
        await screen.findByText('-38 dBFS');
        expect(bridge.appVoiceChatboxSave).toHaveBeenCalledTimes(2);
    });

    it('switches to Baidu after saving credentials and keeps the listener running', async () => {
        const user = userEvent.setup();
        let snapshot: VoiceSnapshot = {
            ...idle,
            listening: true,
            mode: 'translation',
            phase: 'listening'
        };
        bridge.appVoiceChatboxSnapshot.mockImplementation(async () => snapshot);
        bridge.appVoiceChatboxSave.mockImplementation(
            async (settings, credentials) => {
                snapshot = {
                    ...snapshot,
                    settings,
                    baiduConfigured: Boolean(credentials)
                };
            }
        );
        renderPage();
        const provider = await screen.findByRole('combobox', {
            name: 'voice_tool.translation_provider'
        });
        await user.click(provider);
        await user.click(
            await screen.findByRole('option', {
                name: 'voice_tool.provider_baidu'
            })
        );
        expect(bridge.appVoiceChatboxSave).not.toHaveBeenCalled();
        await user.type(screen.getByLabelText('App ID'), '123456789');
        await user.type(
            screen.getByLabelText('voice_tool.baidu_secret'),
            'example-secret'
        );
        bridge.appVoiceChatboxSave.mockRejectedValueOnce(
            new Error(
                'Tauri command failed: app__voice_chatbox_save: invalid_baidu_credentials'
            )
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.save_baidu' })
        );
        expect((await screen.findByRole('alert')).textContent).toBe(
            'voice_tool.invalid_baidu_credentials'
        );
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.save_baidu' })
        );
        await screen.findByRole('button', {
            name: 'voice_tool.configure_baidu'
        });

        expect(bridge.appVoiceChatboxSave).toHaveBeenCalledWith(
            { ...idle.settings, translationProvider: 'baidu' },
            { appId: '123456789', secret: 'example-secret' }
        );
        expect(screen.queryByLabelText('voice_tool.baidu_secret')).toBeNull();
        expect(screen.queryByRole('alert')).toBeNull();
        expect(bridge.appVoiceChatboxStart).not.toHaveBeenCalled();
        expect(bridge.appVoiceChatboxStop).not.toHaveBeenCalled();
    });

    it('uses native speech only for explicit TTS play and stop actions', async () => {
        const user = userEvent.setup();
        bridge.appHostTtsVoices.mockResolvedValue([
            { id: 'system-en', name: 'Test voice', language: 'en-US' }
        ]);
        let playing = false;
        bridge.appVoiceTtsPlaying.mockImplementation(async () => playing);
        bridge.appVoiceTtsSpeak.mockImplementation(async (text: string) => {
            playing = !!text;
        });
        renderPage();
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        await user.type(
            await screen.findByRole('textbox', { name: 'voice_tool.tts_text' }),
            'Hello'
        );
        expect(bridge.appVoiceTtsSpeak).not.toHaveBeenCalled();
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.play' })
        );
        await waitFor(() =>
            expect(bridge.appVoiceTtsSpeak).toHaveBeenCalledWith(
                'Hello',
                null,
                100
            )
        );
        await user.click(
            screen.getByRole('tab', { name: 'voice_tool.translate' })
        );
        await user.click(screen.getByRole('tab', { name: 'voice_tool.tts' }));
        expect(
            ((await screen.findByRole('textbox')) as HTMLTextAreaElement).value
        ).toBe('Hello');
        const stop = screen.getByRole('button', {
            name: 'voice_tool.stop_playback'
        }) as HTMLButtonElement;
        await waitFor(() => expect(stop.disabled).toBe(false));
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.stop_playback' })
        );
        expect(bridge.appVoiceTtsSpeak).toHaveBeenCalledWith('', null, 0);
        await waitFor(() => expect(stop.disabled).toBe(true));
        await user.click(
            screen.getByRole('button', { name: 'voice_tool.play' })
        );
        await waitFor(() => expect(stop.disabled).toBe(false));
        playing = false;
        await waitFor(() => expect(stop.disabled).toBe(true));
    });
});
