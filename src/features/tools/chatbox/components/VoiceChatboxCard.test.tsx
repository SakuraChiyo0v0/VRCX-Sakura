// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { VoiceSnapshot } from '@/platform/tauri/bindings';

import { VoiceChatboxCard } from './VoiceChatboxCard';

const bridge = vi.hoisted(() => ({
    appVoiceChatboxSnapshot: vi.fn(),
    appVoiceChatboxDevices: vi.fn(),
    appVoiceChatboxSave: vi.fn(),
    appVoiceChatboxSend: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('@/services/toastService', () => ({ toast: { add: vi.fn() } }));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const scope = 'view.tools.chatbox.voice';
const snapshot: VoiceSnapshot = {
    supported: true,
    phase: 'idle',
    settings: {
        // 启用时，默认展开语音设置。
        enabled: true,
        provider: 'local',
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
    modelDownloadProgress: null,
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
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(snapshot);
    });
    afterEach(cleanup);

    it('enables on-device transcription without a Groq API key', async () => {
        const disabled = { ...snapshot.settings, enabled: false };
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...snapshot,
            settings: disabled
        });
        bridge.appVoiceChatboxSave.mockResolvedValue(undefined);
        renderCard();

        expect(screen.queryByLabelText(`${scope}.api_key`)).toBeNull();
        fireEvent.click(
            await screen.findByRole('switch', { name: `${scope}.enabled` })
        );

        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenCalledWith(
                { ...disabled, enabled: true },
                { type: 'keep' }
            )
        );
    });

    it('shows model preparation progress and allows retrying a model failure', async () => {
        bridge.appVoiceChatboxSnapshot.mockResolvedValueOnce({
            ...snapshot,
            phase: 'preparing',
            modelDownloadProgress: 40
        });
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...snapshot,
            issue: 'model_download_failed'
        });
        bridge.appVoiceChatboxSave.mockResolvedValue(undefined);
        renderCard();

        const progress = await screen.findByRole('progressbar', {
            name: `${scope}.phase.preparing`
        });
        expect(progress.getAttribute('aria-valuenow')).toBe('40');

        fireEvent.click(
            await screen.findByRole('button', { name: 'common.action.retry' })
        );
        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenCalledWith(
                snapshot.settings,
                { type: 'keep' }
            )
        );
    });

    it('reads no device inventory until explicitly requested', async () => {
        bridge.appVoiceChatboxDevices.mockResolvedValue([
            { id: 'mic-fixture', name: 'Fixture input' }
        ]);
        renderCard();

        const refresh = await screen.findByRole('button', {
            name: `${scope}.refresh_devices`
        });
        expect(bridge.appVoiceChatboxDevices).not.toHaveBeenCalled();

        fireEvent.click(refresh);
        const user = userEvent.setup();
        await user.click(
            await screen.findByRole('combobox', { name: `${scope}.microphone` })
        );
        expect(
            await screen.findByRole('option', { name: 'Fixture input' })
        ).toBeTruthy();
        expect(bridge.appVoiceChatboxDevices).toHaveBeenCalledTimes(1);
    });

    it('shows Groq controls only when the cloud provider is selected', async () => {
        bridge.appVoiceChatboxSnapshot.mockResolvedValue({
            ...snapshot,
            settings: { ...snapshot.settings, provider: 'groq' }
        });
        renderCard();

        expect(await screen.findByLabelText(`${scope}.api_key`)).toBeTruthy();
        expect(screen.getByText(`${scope}.cloud_usage`)).toBeTruthy();
        expect(screen.queryByText(`${scope}.local_usage`)).toBeNull();
    });

    it('saves each changed option immediately without a save button', async () => {
        bridge.appVoiceChatboxSave.mockResolvedValue(undefined);
        renderCard();

        expect(
            await screen.findByRole('button', {
                name: `${scope}.refresh_devices`
            })
        ).toBeTruthy();
        expect(screen.queryByLabelText(`${scope}.api_key`)).toBeNull();
        expect(
            screen.queryByRole('button', { name: 'common.action.save' })
        ).toBeNull();
        fireEvent.click(
            await screen.findByRole('switch', {
                name: `${scope}.translate_english`
            })
        );

        await waitFor(() =>
            expect(bridge.appVoiceChatboxSave).toHaveBeenCalledWith(
                {
                    ...snapshot.settings,
                    translate: true,
                    targetLanguage: 'english'
                },
                { type: 'keep' }
            )
        );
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
