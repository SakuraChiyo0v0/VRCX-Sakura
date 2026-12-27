// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { commands } from '@/platform/tauri/bindings';
import { handleScreenshotLibraryScanStatusEvent } from '@/services/screenshotLibraryScanService';
import { useDialogStore } from '@/state/dialogStore';
import { useRuntimeStore } from '@/state/runtimeStore';

import { UserDialogActivitySummaryPanel } from './UserDialogInfoTab';

vi.mock('@/platform/tauri/bindings', async () =>
    (await import('@/test/mockCommands')).mockBindingsModule()
);
vi.mock('@/components/economy/useEconomyBalance', () => ({
    useEconomyBalance: () => ({ data: 0 })
}));
vi.mock('react-i18next', async (original) => ({
    ...(await original<typeof import('react-i18next')>()),
    useTranslation: () => ({
        i18n: { language: 'en' },
        t: (key: string, args?: { count: number }) =>
            args ? String(args.count) : key
    })
}));

const player = 'usr_11111111-1111-1111-1111-111111111111';
const other = 'usr_22222222-2222-2222-2222-222222222222';
const initial = useRuntimeStore.getState();
const count = vi.mocked(commands.appCountScreenshots);
const photoButton = () => screen.getByRole('button', { name: /shared_photos/ });

function setAvailable(available: boolean) {
    useRuntimeStore.setState((state) => ({
        hostCapabilities: {
            ...state.hostCapabilities,
            screenshotCache: { supported: true, enabled: true, available }
        }
    }));
}

function summary(id = player, isCurrentUser = false, isFriend = false) {
    return (
        <UserDialogActivitySummaryPanel
            profile={{ id, displayName: 'Alex' }}
            isCurrentUser={isCurrentUser}
            isFriend={isFriend}
            lastSeen={null}
            friendedAt={null}
            presenceActivityAt={null}
            userTimeSpent={null}
            userJoinCount={null}
        />
    );
}

beforeEach(() => {
    setAvailable(true);
    count.mockReset();
});

afterEach(() => {
    cleanup();
    useRuntimeStore.setState(initial);
    useDialogStore.getState().clearDialogState();
});

it.each([0, 361])(
    'opens the player filter from %i shared photos',
    async (n) => {
        const user = userEvent.setup();
        count.mockResolvedValue(n);
        useDialogStore.getState().openDialog({
            kind: 'user',
            entityId: player,
            title: 'Alex'
        });
        const router = createMemoryRouter([
            { path: '/', element: summary(player, false, n > 0) },
            { path: '/tools/screenshot-metadata', element: <div>Results</div> }
        ]);
        render(
            <QueryClientProvider client={new QueryClient()}>
                <RouterProvider router={router} />
            </QueryClientProvider>
        );
        await screen.findByText(String(n));
        expect(count).toHaveBeenCalledWith({ people: [player] });
        expect(commands.appQueryScreenshots).not.toHaveBeenCalled();
        expect(commands.appStartScreenshotLibraryScan).not.toHaveBeenCalled();
        photoButton().focus();
        await user.keyboard('{Enter}');
        await screen.findByText('Results');
        expect(useDialogStore.getState().activeDialog).toBeNull();
        const params = new URLSearchParams(router.state.location.search);
        expect(JSON.parse(params.get('filter') ?? '{}')).toEqual({
            people: [player]
        });
        expect(router.state.location.state).toEqual({
            screenshotPersonName: 'Alex'
        });
    }
);

it('ignores late counts and refreshes after capture and scan completion', async () => {
    const first = Promise.withResolvers<number>();
    count.mockReturnValueOnce(first.promise).mockResolvedValueOnce(5);
    const client = new QueryClient();
    const view = (id: string) => (
        <QueryClientProvider client={client}>
            <MemoryRouter>{summary(id)}</MemoryRouter>
        </QueryClientProvider>
    );
    const page = render(view(player));
    page.rerender(view(other));
    await screen.findByText('5');
    await act(async () => first.resolve(77));
    expect(photoButton().textContent).toContain('5');
    expect(count).toHaveBeenLastCalledWith({ people: [other] });
    count.mockResolvedValueOnce(6);
    act(() => {
        const runtime = useRuntimeStore.getState();
        runtime.setGameState({ screenshotRevision: 1 });
        runtime.setGameState({ screenshotRevision: 2 });
    });
    await screen.findByText('6');
    expect(count).toHaveBeenCalledTimes(3);
    count.mockResolvedValueOnce(8);
    act(() =>
        handleScreenshotLibraryScanStatusEvent({
            running: false,
            lastScanAt: '2026-12-16',
            scanned: 8,
            indexed: 8,
            changed: 2,
            skipped: 0,
            deleted: 0,
            error: null
        })
    );
    await screen.findByText('8');
});

it('does not mistake an unavailable count for zero', async () => {
    count.mockRejectedValue(new Error('read failed'));
    render(
        <QueryClientProvider client={new QueryClient()}>
            <MemoryRouter>{summary()}</MemoryRouter>
        </QueryClientProvider>
    );
    await screen.findByText('dialog.user.info.shared_photos_unavailable');
    expect(photoButton().textContent).not.toContain('0');
});

it('skips self, invalid IDs and unavailable screenshot hosts', () => {
    const page = render(summary(player, true));
    expect(screen.queryByText(/shared_photos/)).toBeNull();
    page.rerender(summary('invalid'));
    expect(screen.queryByText(/shared_photos/)).toBeNull();
    act(() => setAvailable(false));
    page.rerender(summary());
    expect(screen.queryByText(/shared_photos/)).toBeNull();
    expect(count).not.toHaveBeenCalled();
});

it('uses the merged count for the active owner and drops it on logout', async () => {
    const owner = 'usr_reader';
    useRuntimeStore.setState((s) => ({
        auth: { ...s.auth, currentUserId: owner }
    }));
    count.mockResolvedValue(1);
    vi.mocked(commands.appLinkedScreenshots).mockResolvedValueOnce(
        ['local', 'sakura-gallery:[]'].map(
            (path) =>
                ({
                    path
                }) as import('@/platform/tauri/bindings').ScreenshotLibraryImage
        )
    );
    render(
        <QueryClientProvider client={new QueryClient()}>
            <MemoryRouter>{summary(player)}</MemoryRouter>
        </QueryClientProvider>
    );
    await screen.findByText('2');
    expect(commands.appLinkedScreenshots).toHaveBeenCalledWith(
        owner,
        'player',
        player
    );
    act(() => useRuntimeStore.setState({ auth: initial.auth }));
    await screen.findByText('1');
    expect(screen.queryByText('2')).toBeNull();
});
