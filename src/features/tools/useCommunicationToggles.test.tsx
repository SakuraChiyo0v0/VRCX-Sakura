// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { useChatboxStore } from '@/state/chatboxStore';

import { useCommunicationToggles } from './useCommunicationToggles';

const bridge = vi.hoisted(() => ({
    appChatboxEditorStateGet: vi.fn(),
    appChatboxEnabledSet: vi.fn()
}));
const add = vi.hoisted(() => vi.fn());
vi.mock('@/platform/tauri/bindings', () => ({ commands: bridge }));
vi.mock('@/services/toastService', () => ({ toast: { add } }));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

beforeEach(() => {
    vi.resetAllMocks();
    bridge.appChatboxEditorStateGet.mockResolvedValue({
        config: { enabled: false }
    });
});

afterEach(() => {
    cleanup();
    useChatboxStore.setState({ savedConfig: null });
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
    return (key: string) => result.current.get(key)?.toggle;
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
