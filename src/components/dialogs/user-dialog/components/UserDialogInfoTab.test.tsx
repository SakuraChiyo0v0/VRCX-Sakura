// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    within
} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/components/economy/useEconomyBalance', () => ({
    useEconomyBalance: () => ({ data: 2450, refetch: vi.fn() })
}));

vi.mock('@/services/translationService', () => ({
    getTranslationConfig: async () => ({ bioLanguage: 'zh-CN' }),
    translateTextDetailed: async () => ({
        text: '你好！\n第二行',
        detectedSourceLang: 'en'
    })
}));

import { useAssistantChatStore } from '@/state/assistantChatStore';

import {
    UserDialogActivitySummaryPanel,
    UserDialogBioPanel,
    UserDialogNotesPanel
} from './UserDialogInfoTab';

afterEach(cleanup);

describe('UserDialogActivitySummaryPanel', () => {
    it('shows the relationship timeline without navigating on click', async () => {
        const onOpenFeed = vi.fn();
        const onOpenInstanceHistory = vi.fn();
        const history = [
            {
                rowId: 3,
                type: 'Unfriend' as const,
                created_at: '2026-09-01T00:00:00Z'
            },
            {
                rowId: 2,
                type: 'Friend' as const,
                created_at: '2026-01-01T00:00:00Z'
            },
            {
                rowId: 1,
                type: 'Unfriend' as const,
                created_at: '2025-01-01T00:00:00Z'
            }
        ];
        render(
            <UserDialogActivitySummaryPanel
                friendedAt="2024-01-01T00:00:00Z"
                relationshipHistory={history}
                onOpenFeed={onOpenFeed}
                onOpenInstanceHistory={onOpenInstanceHistory}
                isCurrentUser={false}
                isFriend={false}
                lastSeen={undefined}
                presenceActivityAt={undefined}
                profile={{ id: 'usr_test' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );
        const trigger = screen.getByRole('button', {
            name: /dialog.user.info.unfriended/
        });
        expect(trigger.textContent).toContain('2026');
        expect(trigger.textContent).not.toContain('2024');
        fireEvent.click(trigger);
        const popup = await screen.findByRole('dialog', {
            name: 'dialog.user.info.relationship_history'
        });
        expect(
            within(popup)
                .getAllByRole('listitem')
                .map((row) => row.querySelector('time')?.dateTime)
        ).toEqual(history.map((row) => row.created_at));
        expect(
            within(popup).getAllByText('view.friend_log.filters.Unfriend')
        ).toHaveLength(2);
        expect(
            within(popup).getByText('view.friend_log.filters.Friend')
        ).toBeTruthy();
        expect(onOpenFeed).not.toHaveBeenCalled();
        expect(onOpenInstanceHistory).not.toHaveBeenCalled();
    });

    it('opens a single relationship event only after clicking', async () => {
        const user = userEvent.setup();
        render(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                relationshipHistory={[
                    {
                        rowId: 1,
                        type: 'Friend',
                        created_at: '2026-09-01T00:00:00Z'
                    }
                ]}
                isCurrentUser={false}
                isFriend
                lastSeen={undefined}
                presenceActivityAt={undefined}
                profile={{ id: 'usr_test' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );
        const trigger = screen.getByRole('button', {
            name: /dialog.user.info.friended/
        });
        await user.hover(trigger);
        await act(async () => {
            await new Promise((resolve) => setTimeout(resolve, 400));
        });
        expect(screen.queryByRole('dialog')).toBeNull();
        await user.click(trigger);
        const popup = await screen.findByRole('dialog', {
            name: 'dialog.user.info.relationship_history'
        });
        expect(within(popup).getAllByRole('listitem')).toHaveLength(1);
    });

    it('does not offer an empty relationship popup', () => {
        render(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                relationshipHistory={[]}
                isCurrentUser={false}
                isFriend={false}
                lastSeen={undefined}
                presenceActivityAt={undefined}
                profile={{ id: 'usr_test' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );
        expect(
            screen.queryByRole('button', { name: /dialog.user.info.friended/ })
        ).toBeNull();
    });

    it('opens instance history from join count but not time together', () => {
        const onOpenInstanceHistory = vi.fn();

        render(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                isCurrentUser={false}
                isFriend
                lastSeen={undefined}
                onOpenInstanceHistory={onOpenInstanceHistory}
                presenceActivityAt={undefined}
                profile={{ id: 'usr_test' }}
                userTimeSpent={3_600_000}
                userJoinCount={3}
            />
        );

        fireEvent.click(
            screen.getByRole('button', {
                name: /dialog\.user\.info\.join_count/
            })
        );
        expect(
            screen.queryByRole('button', {
                name: /dialog\.user\.info\.time_together/
            })
        ).toBeNull();
        expect(screen.getByText('dialog.user.info.time_together')).toBeTruthy();

        expect(onOpenInstanceHistory).toHaveBeenCalledOnce();
    });

    it('keeps encounter rows with placeholders when another user has no history', () => {
        render(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                isCurrentUser={false}
                isFriend={false}
                lastSeen={undefined}
                onOpenInstanceHistory={vi.fn()}
                presenceActivityAt={undefined}
                profile={{ id: 'usr_test' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );

        expect(
            screen
                .getAllByText(/^dialog\.user\.info\./)
                .map((element) => element.textContent)
        ).toEqual([
            'dialog.user.info.activity_summary',
            'dialog.user.info.last_seen',
            'dialog.user.info.join_count',
            'dialog.user.info.time_together'
        ]);
        expect(screen.getAllByText('—')).toHaveLength(3);
        expect(
            screen.queryByRole('button', {
                name: /dialog\.user\.info\.join_count/
            })
        ).toBeNull();
    });

    it('hides the friended date for the current user', () => {
        render(
            <UserDialogActivitySummaryPanel
                friendedAt="2026-08-12T00:00:00Z"
                isCurrentUser
                isFriend={false}
                lastSeen={undefined}
                presenceActivityAt="2026-08-12T00:00:00Z"
                profile={{ id: 'usr_self' }}
                userTimeSpent={3_600_000}
                userJoinCount={0}
            />
        );

        expect(screen.queryByText('dialog.user.info.friended')).toBeNull();
        expect(
            screen
                .getAllByText(/^dialog\.user\.info\./)
                .map((element) => element.textContent)
        ).toEqual([
            'dialog.user.info.activity_summary',
            'dialog.user.info.last_activity',
            'dialog.user.info.play_time',
            'dialog.user.info.vrc_credits'
        ]);
        expect(screen.getByText(`${(2450).toLocaleString()}V`)).toBeTruthy();
    });

    it('opens Feed from last activity only for friends', () => {
        const onOpenFeed = vi.fn();
        const { rerender } = render(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                isCurrentUser={false}
                isFriend={false}
                lastSeen={undefined}
                onOpenFeed={onOpenFeed}
                presenceActivityAt={'2026-08-12T00:00:00Z'}
                profile={{ id: 'usr_test' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );

        expect(
            screen.queryByRole('button', {
                name: /dialog\.user\.info\.last_activity/
            })
        ).toBeNull();

        rerender(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                isCurrentUser={false}
                isFriend
                lastSeen={undefined}
                onOpenFeed={onOpenFeed}
                presenceActivityAt={'2026-08-12T00:00:00Z'}
                profile={{ id: 'usr_test' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );

        fireEvent.click(
            screen.getByRole('button', {
                name: /dialog\.user\.info\.last_activity/
            })
        );
        expect(onOpenFeed).toHaveBeenCalledOnce();
    });

    it('starts an assistant chat about the person', () => {
        render(
            <UserDialogActivitySummaryPanel
                friendedAt={undefined}
                isCurrentUser={false}
                isFriend
                lastSeen={undefined}
                presenceActivityAt={undefined}
                profile={{ id: 'usr_test', displayName: 'Mika' }}
                userTimeSpent={0}
                userJoinCount={0}
            />
        );

        fireEvent.click(
            screen.getByRole('button', {
                name: 'assistant.title'
            })
        );
        expect(useAssistantChatStore.getState()).toMatchObject({
            open: true,
            assistantDraft: {
                topic: 'profile',
                target: { kind: 'user', id: 'usr_test', name: 'Mika' }
            }
        });
    });
});

describe('UserDialogNotesPanel', () => {
    it('copies only visible notes and keeps selection separate from editing', async () => {
        const user = userEvent.setup();
        const onEditMemo = vi.fn();
        const props = {
            profile: { id: 'usr_test', note: 'Online\nsecond line' },
            memo: 'Local only',
            hideUserNotes: false,
            hideUserMemos: false,
            onEditMemo
        };
        const { rerender } = render(<UserDialogNotesPanel {...props} />);
        const copy = { name: 'accessibility.copy_value' };
        const [online, local] = screen.getAllByRole('button', copy);
        await user.click(online!);
        expect(await navigator.clipboard.readText()).toBe(props.profile.note);
        await user.click(local!);
        expect(await navigator.clipboard.readText()).toBe(props.memo);
        const text = screen.getByText(props.memo);
        window.getSelection()?.selectAllChildren(text);
        fireEvent.click(text, { detail: 1 });
        expect(onEditMemo).not.toHaveBeenCalled();
        window.getSelection()?.removeAllRanges();
        await user.click(text);
        expect(onEditMemo).toHaveBeenCalledOnce();
        rerender(<UserDialogNotesPanel {...props} hideUserMemos />);
        await user.click(screen.getByRole('button', copy));
        expect(await navigator.clipboard.readText()).toBe(props.profile.note);
        rerender(
            <UserDialogNotesPanel {...props} hideUserNotes hideUserMemos />
        );
        expect(screen.queryByRole('button', copy)).toBeNull();
    });
});

describe('UserDialogBioPanel', () => {
    it('copies the displayed bio with its line breaks', async () => {
        const user = userEvent.setup();
        render(
            <UserDialogBioPanel
                profile={{ id: 'usr_test', bio: 'Helloǃ\n第二行' }}
            />
        );
        const copy = screen.getByRole('button', {
            name: 'accessibility.copy_value'
        });
        await user.click(copy);
        expect(await navigator.clipboard.readText()).toBe('Hello!\n第二行');
        await user.click(
            screen.getByRole('button', { name: 'translation.translate' })
        );
        await screen.findByText('你好！ 第二行');
        await user.click(copy);
        expect(await navigator.clipboard.readText()).toBe('你好！\n第二行');
    });

    it('can open old revisions after the current bio is cleared', () => {
        const openHistory = vi.fn();
        render(
            <UserDialogBioPanel
                profile={{ id: 'usr_test', bio: '' }}
                onOpenHistory={openHistory}
            />
        );
        fireEvent.click(
            screen.getByRole('button', {
                name: 'dialog.user.profile_history.title'
            })
        );
        expect(openHistory).toHaveBeenCalledOnce();
    });

    it('keeps an empty bio panel only when it can be edited', () => {
        const { rerender } = render(
            <UserDialogBioPanel profile={{ id: 'usr_test', bio: '  ' }} />
        );
        expect(screen.queryByText('dialog.user.info.bio')).toBeNull();

        rerender(
            <UserDialogBioPanel
                profile={{ id: 'usr_self', bio: '' }}
                onEditBio={vi.fn()}
            />
        );
        expect(screen.getByText('dialog.user.info.bio')).toBeTruthy();
        expect(
            screen.queryByRole('button', { name: 'accessibility.copy_value' })
        ).toBeNull();
    });

    it('offers bio editing only when an edit handler is provided', () => {
        const onEditBio = vi.fn();
        const { rerender } = render(
            <UserDialogBioPanel profile={{ id: 'usr_test', bio: 'hello' }} />
        );
        expect(
            screen.queryByRole('button', {
                name: 'dialog.user.actions.edit_profile'
            })
        ).toBeNull();

        rerender(
            <UserDialogBioPanel
                profile={{ id: 'usr_self', bio: 'hello' }}
                onEditBio={onEditBio}
            />
        );
        fireEvent.click(
            screen.getByRole('button', {
                name: 'dialog.user.actions.edit_profile'
            })
        );
        expect(onEditBio).toHaveBeenCalledOnce();
    });
});
