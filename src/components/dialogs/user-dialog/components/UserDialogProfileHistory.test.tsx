// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    within
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { commands, type ProfileHistoryEntry } from '@/platform/tauri/bindings';

import { UserDialogProfileHistory } from './UserDialogProfileHistory';

vi.mock('@/platform/tauri/bindings', async () =>
    (await import('@/test/mockCommands')).mockBindingsModule()
);
afterEach(cleanup);

it('shows a local diff and compares two selected versions', async () => {
    const entries: ProfileHistoryEntry[] = [
        {
            cursor: {
                observedAt: '2026-12-11T11:00:05Z',
                source: 4,
                rowId: '2'
            },
            field: 'bio',
            before: '"Previous"',
            after: '"Updated"',
            priorObservedAt: null
        },
        {
            cursor: {
                observedAt: '2026-12-11T11:00:01Z',
                source: 4,
                rowId: '1'
            },
            field: 'bio',
            before: '"Original"',
            after: '"Previous"',
            priorObservedAt: null
        }
    ];
    const query = vi.mocked(commands.appProfileHistoryQuery);
    query.mockResolvedValue({ entries, nextCursor: null });
    const client = new QueryClient();
    const onBack = vi.fn();
    render(
        <QueryClientProvider client={client}>
            <UserDialogProfileHistory
                ownerId="usr_owner"
                targetUserId="usr_friend"
                onBack={onBack}
            />
        </QueryClientProvider>
    );
    await screen.findAllByText('dialog.user.profile_history.fields.bio');
    expect(query).toHaveBeenCalledWith({
        expectedOwnerUserId: 'usr_owner',
        targetUserId: 'usr_friend',
        bioOnly: true,
        cursor: null
    });
    const versions = screen.getAllByRole('button', {
        name: 'dialog.user.profile_history.select_version'
    });
    fireEvent.click(versions[0]);
    fireEvent.click(versions[1]);
    const comparisonHeading = screen.getByRole('heading', {
        name: 'dialog.user.profile_history.compare'
    });
    const comparison = within(comparisonHeading.closest('section')!);
    expect(comparison.getByText('Previous')).toBeTruthy();
    expect(comparison.getByText('Updated')).toBeTruthy();
    fireEvent.click(
        screen.getByRole('button', { name: 'dialog.user.profile_history.back' })
    );
    expect(onBack).toHaveBeenCalledOnce();
});
