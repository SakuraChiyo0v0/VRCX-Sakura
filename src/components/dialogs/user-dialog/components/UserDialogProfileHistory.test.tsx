// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    within
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { STORAGE_KEYS } from '@/lib/browserStorage';
import {
    commands,
    type ProfileHistoryEntry,
    type ProfileHistoryPage
} from '@/platform/tauri/bindings';

import type { ProfileTextField } from '../profileHistoryDiff';
import { UserDialogProfileHistory } from './UserDialogProfileHistory';

vi.mock('@/platform/tauri/bindings', async () =>
    (await import('@/test/mockCommands')).mockBindingsModule()
);

const scope = 'dialog.user.profile_history';
const query = vi.mocked(commands.appProfileHistoryQuery);
const bio: ProfileHistoryEntry = {
    cursor: { observedAt: '2026-12-11T11:00:05Z', source: 4, rowId: '2' },
    field: 'bio',
    before: '"Previous"',
    after: '"Updated"',
    priorObservedAt: null
};
const signature: ProfileHistoryEntry = {
    cursor: { observedAt: '2026-12-11T11:00:01Z', source: 1, rowId: '3' },
    field: 'statusDescription',
    before: '"World hopping"',
    after: '""',
    priorObservedAt: null
};

function renderHistory(field: ProfileTextField) {
    const client = new QueryClient();
    const onBack = vi.fn();
    function panel(
        selected: ProfileTextField,
        ownerId = 'usr_owner',
        targetUserId = 'usr_friend'
    ) {
        return (
            <QueryClientProvider client={client}>
                <UserDialogProfileHistory
                    ownerId={ownerId}
                    targetUserId={targetUserId}
                    field={selected}
                    onBack={onBack}
                />
            </QueryClientProvider>
        );
    }
    return { ...render(panel(field)), panel, onBack };
}

afterEach(() => {
    cleanup();
    localStorage.clear();
    vi.resetAllMocks();
});

it('shows only the bio with a plain date and time, ignoring old field preferences', async () => {
    localStorage.setItem(
        STORAGE_KEYS.userDialogProfileHistoryFields,
        '["avatar","displayName"]'
    );
    query.mockResolvedValue({
        entries: [
            bio,
            signature,
            { ...bio, field: 'avatar', after: '"https://vrchat.com/image.png"' }
        ],
        nextCursor: null
    });
    const view = renderHistory('bio');
    const rows = await screen.findAllByRole('listitem');

    expect(query).toHaveBeenCalledWith({
        expectedOwnerUserId: 'usr_owner',
        targetUserId: 'usr_friend',
        fields: ['bio'],
        cursor: null
    });
    expect(rows).toHaveLength(1);
    expect(
        screen.getByRole('heading', { name: `${scope}.title` })
    ).toBeTruthy();
    expect(within(rows[0]).getByText('Previous')).toBeTruthy();
    expect(within(rows[0]).getByText('Updated')).toBeTruthy();
    expect(rows[0].querySelector('time')?.dateTime).toBe(bio.cursor.observedAt);
    expect(rows[0].querySelector('time')?.textContent).toContain('2026');
    expect(rows[0].querySelector('time')?.textContent).not.toContain(
        'observed_at'
    );
    expect(view.container.querySelector('details, img')).toBeNull();
    expect(screen.queryByRole('group')).toBeNull();
    expect(
        screen.queryByRole('button', { name: `${scope}.select_version` })
    ).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: `${scope}.back` }));
    expect(view.onBack).toHaveBeenCalledOnce();
    expect(
        localStorage.getItem(STORAGE_KEYS.userDialogProfileHistoryFields)
    ).toBe('["avatar","displayName"]');
});

it('pages only status messages and distinguishes removed text from an unknown prior value', async () => {
    localStorage.setItem(STORAGE_KEYS.userDialogProfileHistoryFields, '[]');
    query
        .mockResolvedValueOnce({
            entries: [
                {
                    ...signature,
                    field: 'status',
                    before: '"busy"',
                    after: '"active"'
                },
                signature
            ],
            nextCursor: signature.cursor
        })
        .mockResolvedValueOnce({
            entries: [
                {
                    ...signature,
                    cursor: { ...signature.cursor, rowId: '2' },
                    before: null,
                    after: '"Earlier text"'
                }
            ],
            nextCursor: null
        });
    renderHistory('statusDescription');
    await screen.findByText('World hopping');
    expect(
        screen.getByRole('heading', { name: `${scope}.signature_title` })
    ).toBeTruthy();
    expect(screen.queryByText('active')).toBeNull();
    expect(screen.queryByText('busy')).toBeNull();
    expect(screen.getByText(`${scope}.empty_value`)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: `${scope}.load_more` }));
    await screen.findByText('Earlier text');
    expect(screen.getByText(`${scope}.unknown`)).toBeTruthy();
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    expect(
        screen.queryByRole('button', { name: `${scope}.load_more` })
    ).toBeNull();
    expect(query.mock.calls).toEqual(
        [null, signature.cursor].map((cursor) => [
            {
                expectedOwnerUserId: 'usr_owner',
                targetUserId: 'usr_friend',
                fields: ['statusDescription'],
                cursor
            }
        ])
    );
});

it('does not reuse results between fields, players or owners when requests finish late', async () => {
    const pending = Promise.withResolvers<ProfileHistoryPage>();
    query
        .mockResolvedValueOnce({ entries: [bio], nextCursor: null })
        .mockReturnValueOnce(pending.promise)
        .mockResolvedValueOnce({
            entries: [{ ...signature, before: '"Another friend"' }],
            nextCursor: null
        })
        .mockResolvedValueOnce({ entries: [], nextCursor: null });
    const { rerender, panel } = renderHistory('bio');
    await screen.findByText('Updated');
    rerender(panel('statusDescription'));
    expect(screen.queryByText('Updated')).toBeNull();
    rerender(panel('statusDescription', 'usr_owner', 'usr_other'));
    await screen.findByText('Another friend');
    await act(async () => {
        pending.resolve({ entries: [signature], nextCursor: null });
        await pending.promise;
    });
    expect(screen.queryByText('World hopping')).toBeNull();
    rerender(panel('statusDescription', 'usr_new', 'usr_other'));
    await screen.findByText(`${scope}.no_history`);
    expect(screen.queryByText('Another friend')).toBeNull();
    expect(query).toHaveBeenLastCalledWith({
        expectedOwnerUserId: 'usr_new',
        targetUserId: 'usr_other',
        fields: ['statusDescription'],
        cursor: null
    });
});

it('retries a failed read and refreshes just the selected field', async () => {
    query
        .mockRejectedValueOnce(new Error('Temporary failure'))
        .mockResolvedValueOnce({ entries: [], nextCursor: null })
        .mockResolvedValueOnce({ entries: [signature], nextCursor: null });
    renderHistory('statusDescription');
    await screen.findByRole('alert');
    fireEvent.click(screen.getByRole('button', { name: `${scope}.retry` }));
    await screen.findByText(`${scope}.no_history`);
    fireEvent.click(
        screen.getByRole('button', { name: 'common.actions.refresh' })
    );
    await screen.findByText('World hopping');
    expect(query.mock.calls.map(([input]) => input.fields)).toEqual(
        Array(3).fill(['statusDescription'])
    );
});
