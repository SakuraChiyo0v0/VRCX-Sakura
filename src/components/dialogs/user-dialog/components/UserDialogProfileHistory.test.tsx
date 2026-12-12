// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor,
    within
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { STORAGE_KEYS } from '@/lib/browserStorage';
import { commands, type ProfileHistoryEntry } from '@/platform/tauri/bindings';

import { UserDialogProfileHistory } from './UserDialogProfileHistory';

vi.mock('@/platform/tauri/bindings', async () =>
    (await import('@/test/mockCommands')).mockBindingsModule()
);

const scope = 'dialog.user.profile_history';
const query = vi.mocked(commands.appProfileHistoryQuery);
const entries: ProfileHistoryEntry[] = [
    {
        cursor: { observedAt: '2026-12-11T11:00:05Z', source: 4, rowId: '2' },
        field: 'bio',
        before: '"Previous"',
        after: '"Updated"',
        priorObservedAt: null
    },
    {
        cursor: { observedAt: '2026-12-11T11:00:01Z', source: 3, rowId: '1' },
        field: 'displayName',
        before: '"Old name"',
        after: '"New name"',
        priorObservedAt: null
    }
];

function renderHistory(targetUserId = 'usr_friend', onBack = vi.fn()) {
    const client = new QueryClient();
    return render(
        <QueryClientProvider client={client}>
            <UserDialogProfileHistory
                ownerId="usr_owner"
                targetUserId={targetUserId}
                onBack={onBack}
            />
        </QueryClientProvider>
    );
}

afterEach(() => {
    cleanup();
    localStorage.clear();
    vi.resetAllMocks();
});

it('shows each change in full with a plain date and time', async () => {
    query.mockResolvedValue({ entries, nextCursor: null });
    const onBack = vi.fn();
    const view = renderHistory('usr_friend', onBack);
    const rows = await screen.findAllByRole('listitem');

    expect(query).toHaveBeenCalledWith({
        expectedOwnerUserId: 'usr_owner',
        targetUserId: 'usr_friend',
        fields: [
            'bio',
            'bioLinks',
            'displayName',
            'status',
            'statusDescription',
            'avatar',
            'profilePicture',
            'background',
            'pronouns',
            'languages',
            'representedGroup',
            'allowAvatarCopying'
        ],
        cursor: null
    });
    expect(within(rows[0]).getByText('Previous')).toBeTruthy();
    expect(within(rows[0]).getByText('Updated')).toBeTruthy();
    expect(within(rows[1]).getByText('New name')).toBeTruthy();
    expect(rows[0].querySelector('time')?.dateTime).toBe(
        entries[0].cursor.observedAt
    );
    expect(rows[0].querySelector('time')?.textContent).toContain('2026');
    expect(rows[0].querySelector('time')?.textContent).not.toContain(
        'observed_at'
    );
    expect(view.container.querySelector('details')).toBeNull();
    expect(
        screen.queryByRole('button', { name: `${scope}.select_version` })
    ).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: `${scope}.back` }));
    expect(onBack).toHaveBeenCalledOnce();
});

it('remembers multiple selected categories when opening another profile', async () => {
    localStorage.setItem(
        STORAGE_KEYS.userDialogProfileHistoryFields,
        JSON.stringify([
            'bio',
            'pronouns',
            'languages',
            'representedGroup',
            'allowAvatarCopying'
        ])
    );
    query.mockImplementation(async ({ fields }) => ({
        entries: entries.filter((entry) => fields.includes(entry.field)),
        nextCursor: null
    }));

    const first = renderHistory();
    await screen.findByText('Updated');
    expect(screen.queryByText('New name')).toBeNull();
    expect(query).toHaveBeenLastCalledWith({
        expectedOwnerUserId: 'usr_owner',
        targetUserId: 'usr_friend',
        fields: [
            'bio',
            'pronouns',
            'languages',
            'representedGroup',
            'allowAvatarCopying'
        ],
        cursor: null
    });

    const labels = within(
        screen.getByRole('group', { name: `${scope}.filter_by_field` })
    );
    const nickname = labels.getByRole('button', {
        name: `${scope}.fields.display_name`
    });
    fireEvent.click(nickname);
    await screen.findByText('New name');
    expect(screen.getByText('Updated')).toBeTruthy();
    expect(nickname.getAttribute('aria-pressed')).toBe('true');
    expect(
        labels
            .getByRole('button', { name: `${scope}.fields.bio` })
            .getAttribute('aria-pressed')
    ).toBe('true');
    first.unmount();

    renderHistory('usr_other');
    await waitFor(() =>
        expect(query).toHaveBeenLastCalledWith({
            expectedOwnerUserId: 'usr_owner',
            targetUserId: 'usr_other',
            fields: [
                'bio',
                'displayName',
                'pronouns',
                'languages',
                'representedGroup',
                'allowAvatarCopying'
            ],
            cursor: null
        })
    );
});

it('remembers an empty selection and prompts for categories', () => {
    localStorage.setItem(STORAGE_KEYS.userDialogProfileHistoryFields, '[]');
    renderHistory();
    expect(screen.getByText(`${scope}.select_fields`)).toBeTruthy();
    expect(query).not.toHaveBeenCalled();
});
