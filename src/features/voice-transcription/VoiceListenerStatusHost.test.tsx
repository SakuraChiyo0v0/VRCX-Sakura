// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, waitFor } from '@testing-library/react';
import { MemoryRouter, useLocation } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { VoiceListenerStatusHost } from './VoiceListenerStatusHost';

const mocks = vi.hoisted(() => ({
    status: vi.fn(),
    snapshot: vi.fn(),
    add: vi.fn(),
    close: vi.fn(),
    owner: 'listener',
    ready: true
}));

vi.mock('@/platform/tauri/assets', () => ({ isTauri: () => true }));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appVoiceChatboxListenerStatus: mocks.status,
        appVoiceChatboxSnapshot: mocks.snapshot
    }
}));
vi.mock('@/services/toastService', () => ({
    toast: { add: mocks.add, close: mocks.close }
}));
vi.mock('@/state/runtimeStore', () => ({ useRuntimeStore: () => mocks.owner }));
vi.mock('@/state/sessionStore', () => ({ useSessionStore: () => mocks.ready }));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const voicePath = '/tools/voice-transcription';

function Page() {
    const { pathname } = useLocation();
    return (
        <>
            <span>{pathname}</span>
            <VoiceListenerStatusHost />
        </>
    );
}

function renderHost(path = '/tools') {
    const client = new QueryClient();
    const tree = (
        <MemoryRouter initialEntries={[path]}>
            <QueryClientProvider client={client}>
                <Page />
            </QueryClientProvider>
        </MemoryRouter>
    );
    return { client, ...render(tree) };
}

describe('VoiceListenerStatusHost', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        mocks.ready = true;
        mocks.owner = 'listener';
        mocks.add.mockReturnValue('notice');
        mocks.status.mockResolvedValue({ status: 'idle' });
    });
    afterEach(() => {
        cleanup();
        vi.useRealTimers();
    });

    it('reads only listener status outside the voice page and opens the tool on a permanent stop', async () => {
        mocks.status.mockResolvedValue({
            status: 'stopped',
            issue: 'mic_permission'
        });
        const view = renderHost();
        await waitFor(() => expect(mocks.add).toHaveBeenCalledTimes(1));
        const toast = mocks.add.mock.calls[0][0];
        expect(toast).toMatchObject({
            type: 'error',
            title: 'voice_tool.unexpected_stop',
            description: 'voice_tool.mic_permission',
            timeout: 0
        });
        expect(mocks.snapshot).not.toHaveBeenCalled();
        await act(async () => {
            await view.client.invalidateQueries();
        });
        expect(mocks.add).toHaveBeenCalledTimes(1);
        await act(async () => {
            await toast.actionProps.onClick();
        });
        expect(view.getByText(voicePath)).toBeTruthy();
        expect(mocks.close).toHaveBeenCalledWith('notice');
    });

    it('does not query while signed out, before session readiness or on the voice page', () => {
        renderHost(voicePath).unmount();
        mocks.owner = '';
        renderHost().unmount();
        mocks.owner = 'listener';
        mocks.ready = false;
        renderHost();
        expect(mocks.status).not.toHaveBeenCalled();
        expect(mocks.add).not.toHaveBeenCalled();
    });

    it('ignores brief reconnects, closes a prolonged retry notice on recovery and stays quiet after a manual pause', async () => {
        vi.useFakeTimers();
        mocks.status.mockResolvedValue({ status: 'reconnecting' });
        renderHost();
        const tick = async (ms: number) => {
            await act(async () => {
                await vi.advanceTimersByTimeAsync(ms);
            });
        };
        await tick(100);
        mocks.status.mockResolvedValue({ status: 'listening' });
        await tick(2100);
        await tick(2100);
        expect(mocks.add).not.toHaveBeenCalled();
        mocks.status.mockResolvedValue({ status: 'reconnecting' });
        await tick(2100);
        await tick(3900);
        expect(mocks.add).toHaveBeenCalledTimes(1);
        expect(mocks.add).toHaveBeenCalledWith(
            expect.objectContaining({
                type: 'info',
                description: 'voice_tool.auto_retry'
            })
        );
        mocks.status.mockResolvedValue({ status: 'listening' });
        await tick(2100);
        expect(mocks.close).toHaveBeenCalledWith('notice');
        mocks.status.mockResolvedValue({ status: 'idle' });
        await tick(2100);
        const before = mocks.status.mock.calls.length;
        await tick(8000);
        expect(mocks.status).toHaveBeenCalledTimes(before);
        expect(mocks.add).toHaveBeenCalledTimes(1);
        expect(mocks.snapshot).not.toHaveBeenCalled();
    });
});
