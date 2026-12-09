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

import { VoiceChatboxCard } from './VoiceChatboxCard';

const bridge = vi.hoisted(() => ({
    appVoiceChatboxSnapshot: vi.fn(),
    appVoiceChatboxDevices: vi.fn(),
    appVoiceChatboxSave: vi.fn(),
    appVoiceChatboxSend: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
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
        bridge.appVoiceChatboxSnapshot.mockResolvedValue(snapshot);
    });
    afterEach(cleanup);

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
        expect(
            await screen.findByRole('option', { name: 'Fixture input' })
        ).toBeTruthy();
        expect(bridge.appVoiceChatboxDevices).toHaveBeenCalledTimes(1);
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
