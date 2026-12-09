// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { VoiceSnapshot } from '@/platform/tauri/bindings';
import { useNavigationCacheStore } from '@/state/navigationCacheStore';

import { VoiceChatboxCard } from './VoiceChatboxCard';

const bridge = vi.hoisted(() => ({
    appVoiceChatboxSnapshot: vi.fn(),
    appVoiceChatboxDevices: vi.fn(),
    appVoiceChatboxSave: vi.fn(),
    appVoiceChatboxSend: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('@tauri-apps/plugin-fs', () => ({
    BaseDirectory: { AppCache: 'cache' },
    mkdir: vi.fn(),
    readTextFile: vi.fn(),
    writeTextFile: vi.fn()
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const scope = 'view.tools.chatbox.voice';
const snapshot: VoiceSnapshot = {
    supported: true,
    phase: 'idle',
    settings: {
        enabled: false,
        autoSend: false,
        translate: false,
        shortcut: 'Ctrl+Shift+F9',
        deviceId: null,
        sourceLanguage: 'auto',
        targetLanguage: 'japanese',
        speechModel: 'whisper-large-v3-turbo',
        translationModel: 'llama-3.3-70b-versatile'
    },
    hasApiKey: false,
    issue: null,
    preview: null
};

function renderCard() {
    const client = new QueryClient({
        defaultOptions: { queries: { retry: false } }
    });
    return render(
        <QueryClientProvider client={client}>
            <VoiceChatboxCard />
        </QueryClientProvider>
    );
}

describe('VoiceChatboxCard', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        useNavigationCacheStore.setState({ settingsCards: {}, hydrated: true });
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(snapshot);
        bridge.appVoiceChatboxDevices.mockResolvedValue([]);
    });
    afterEach(cleanup);

    it('loads named input devices when the user expands voice settings', async () => {
        bridge.appVoiceChatboxDevices.mockResolvedValue([
            { id: 'usb-mic', name: 'Microphone (USB Webcam)' },
            { id: 'headset', name: 'Headset microphone' },
            { id: 'unnamed', name: '' }
        ]);
        renderCard();

        const panel = await screen.findByRole('button', {
            name: `${scope}.title`
        });
        expect(bridge.appVoiceChatboxDevices).not.toHaveBeenCalled();

        fireEvent.click(panel);
        expect(
            await screen.findByRole('option', {
                name: 'Microphone (USB Webcam)'
            })
        ).toBeTruthy();
        expect(
            screen.getByRole('option', { name: 'Headset microphone' })
        ).toBeTruthy();
        expect(
            screen.getByRole('option', { name: `${scope}.unnamed_device` })
        ).toBeTruthy();
        expect(bridge.appVoiceChatboxDevices).toHaveBeenCalledTimes(1);
    });

    it('distinguishes an empty device list from a failed refresh', async () => {
        bridge.appVoiceChatboxDevices
            .mockResolvedValueOnce([])
            .mockRejectedValueOnce('device_unavailable');
        renderCard();
        fireEvent.click(
            await screen.findByRole('button', { name: `${scope}.title` })
        );
        expect(await screen.findByText(`${scope}.no_devices`)).toBeTruthy();
        fireEvent.click(
            screen.getByRole('button', { name: `${scope}.refresh_devices` })
        );
        expect(
            await screen.findByText(`${scope}.device_read_failed`)
        ).toBeTruthy();
    });

    it('guides first-time enablement and saves the selected device with the key', async () => {
        bridge.appVoiceChatboxDevices.mockResolvedValue([
            { id: 'usb-mic', name: 'Microphone (USB Webcam)' }
        ]);
        bridge.appVoiceChatboxSave.mockImplementation((settings) => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...snapshot,
                settings,
                hasApiKey: true
            });
            return Promise.resolve();
        });
        renderCard();
        fireEvent.click(
            await screen.findByRole('switch', { name: `${scope}.turn_on` })
        );
        expect(bridge.appVoiceChatboxSave).not.toHaveBeenCalled();
        await screen.findByRole('option', { name: 'Microphone (USB Webcam)' });
        fireEvent.change(
            screen.getByRole('combobox', { name: `${scope}.microphone` }),
            {
                target: { value: 'usb-mic' }
            }
        );
        fireEvent.change(screen.getByLabelText(`${scope}.api_key`), {
            target: { value: 'fixture-key' }
        });
        fireEvent.click(
            screen.getByRole('button', { name: `${scope}.save_and_enable` })
        );
        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenCalledWith(
                expect.objectContaining({ enabled: true, deviceId: 'usb-mic' }),
                { type: 'replace', value: 'fixture-key' }
            )
        );
        expect(
            await screen.findByRole('switch', { name: `${scope}.turn_off` })
        ).toBeTruthy();
    });

    it('turns a configured feature on and off directly from the header', async () => {
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...snapshot,
            hasApiKey: true
        });
        bridge.appVoiceChatboxSave.mockImplementation((settings) => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...snapshot,
                settings,
                hasApiKey: true
            });
            return Promise.resolve();
        });
        renderCard();
        fireEvent.click(
            await screen.findByRole('switch', { name: `${scope}.turn_on` })
        );
        fireEvent.click(
            await screen.findByRole('switch', { name: `${scope}.turn_off` })
        );
        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenLastCalledWith(
                expect.objectContaining({ enabled: false }),
                { type: 'keep' }
            )
        );
        expect(bridge.appVoiceChatboxDevices).not.toHaveBeenCalled();
    });

    it('sends the preview id only after the user clicks send', async () => {
        const preview = {
            id: 7,
            transcript: 'sample transcript',
            translation: 'sample translation',
            sendText: 'sample translation',
            sent: false
        };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...snapshot,
            settings: { ...snapshot.settings, enabled: true },
            preview
        });
        bridge.appVoiceChatboxSend.mockImplementation(() => {
            bridge.appVoiceChatboxSnapshot.mockResolvedValue({
                ...snapshot,
                preview: { ...preview, sent: true }
            });
            return Promise.resolve();
        });
        renderCard();

        const send = await screen.findByRole('button', {
            name: `${scope}.send`
        });
        expect(bridge.appVoiceChatboxSend).not.toHaveBeenCalled();
        fireEvent.click(send);

        await waitFor(() =>
            expect(bridge.appVoiceChatboxSend).toHaveBeenCalledWith(7)
        );
        const sent = await screen.findByRole('button', {
            name: `${scope}.sent`
        });
        expect(sent).toHaveProperty('disabled', true);
    });
});
