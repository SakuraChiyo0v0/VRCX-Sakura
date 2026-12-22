// @vitest-environment jsdom

import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { PropsWithChildren, ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const quick = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@/platform/tauri/generatedInvoke', () => ({ invoke: quick.invoke }));
vi.mock('@/services/toastService', () => ({ toast: { add: vi.fn() } }));

vi.mock('@/components/user-hover-card/UserHoverCard', () => ({
    UserHoverCard: ({ children }: PropsWithChildren) => children
}));

vi.mock('./SidebarUserRowContent', () => ({
    SidebarUserRowContent: ({
        displayName,
        subline
    }: {
        displayName: string;
        subline?: ReactNode;
    }) => (
        <div>
            {displayName}
            {subline}
        </div>
    )
}));

vi.mock('@/services/launchService', () => ({
    launchVrchat: vi.fn()
}));

vi.mock('./AccountSwitcherPopover', () => ({
    AccountSwitcherPopover: () => <button type="button">Switch account</button>
}));

import {
    FriendFavoriteDragScope,
    FriendFavoriteDropZone
} from '@/components/favorites/FriendFavoriteDrag';
import { isSidebarAutoHideInteractionBlocked } from '@/services/sidebarAutoHideService';
import { useFavoriteStore } from '@/state/favoriteStore';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useShellStore } from '@/state/shellStore';

import { FriendRow } from './FriendsSidebarFriendRow';

const friend = {
    id: 'usr_friend',
    displayName: 'Friend',
    state: 'online',
    status: 'active',
    location: 'wrld_friends:1'
};

beforeEach(() => {
    useShellStore.setState({ windowDisplayMode: 'normal' });
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
});

afterEach(() => {
    cleanup();
    useShellStore.setState({ windowDisplayMode: 'normal' });
    vi.restoreAllMocks();
});

describe('FriendRow menus', () => {
    it.each([false, true])(
        'opens the profile on double click in sidebar mode (self: %s)',
        async (isCurrentUser) => {
            useShellStore.setState({ windowDisplayMode: 'sidebar' });
            const user = userEvent.setup();
            const onOpen = vi.fn();
            render(
                <FriendRow
                    friend={friend}
                    rowModel={{ isCurrentUser }}
                    rowCommands={{ onOpen }}
                />
            );
            await user.dblClick(
                screen.getByRole('button', { name: /^Friend/ })
            );
            expect(onOpen).toHaveBeenCalledOnce();
            await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
            expect(isSidebarAutoHideInteractionBlocked()).toBe(false);
            await user.click(screen.getByRole('button', { name: /^Friend/ }));
            expect(await screen.findAllByRole('menu')).toHaveLength(1);
            expect(onOpen).toHaveBeenCalledOnce();
        }
    );

    it('opens the profile directly on left click in normal mode', async () => {
        const user = userEvent.setup();
        const onOpen = vi.fn();
        render(<FriendRow friend={friend} rowCommands={{ onOpen }} />);

        const row = screen.getByRole('button', { name: /^Friend/ });
        expect(row.hasAttribute('aria-haspopup')).toBe(false);
        await user.click(row);

        expect(onOpen).toHaveBeenCalledOnce();
        expect(screen.queryByRole('menu')).toBeNull();
    });

    it.each([false, true])(
        'keeps sidebar mode on left click and opens the profile only from the menu (self: %s)',
        async (isCurrentUser) => {
            useShellStore.setState({ windowDisplayMode: 'sidebar' });
            const user = userEvent.setup();
            const onOpen = vi.fn();
            render(
                <FriendRow
                    friend={friend}
                    rowModel={{ isCurrentUser }}
                    rowCommands={{ onOpen }}
                />
            );

            const row = screen.getByRole('button', { name: /^Friend/ });
            expect(row.getAttribute('aria-haspopup')).toBe('menu');
            await user.click(row);

            expect(await screen.findAllByRole('menu')).toHaveLength(1);
            expect(onOpen).not.toHaveBeenCalled();
            expect(useShellStore.getState().windowDisplayMode).toBe('sidebar');
            expect(isSidebarAutoHideInteractionBlocked()).toBe(true);

            await user.click(
                screen.getByRole('menuitem', {
                    name: 'common.actions.view_profile'
                })
            );

            expect(onOpen).toHaveBeenCalledOnce();
            await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
            expect(isSidebarAutoHideInteractionBlocked()).toBe(false);
        }
    );

    it.each(['normal', 'sidebar'] as const)(
        'preserves right-click actions in %s mode',
        async (windowDisplayMode) => {
            useShellStore.setState({ windowDisplayMode });
            const user = userEvent.setup();
            const onOpen = vi.fn();
            const onBoop = vi.fn();
            render(
                <FriendRow
                    friend={friend}
                    rowModel={{ canBoop: true }}
                    rowCommands={{ onOpen, onBoop }}
                />
            );

            await user.pointer({
                keys: '[MouseRight]',
                target: screen.getByRole('button', { name: /^Friend/ })
            });

            expect(await screen.findAllByRole('menu')).toHaveLength(1);
            expect(onOpen).not.toHaveBeenCalled();
            expect(isSidebarAutoHideInteractionBlocked()).toBe(true);
            await user.click(
                screen.getByRole('menuitem', {
                    name: 'dialog.user.actions.send_boop'
                })
            );

            expect(onBoop).toHaveBeenCalledExactlyOnceWith(friend);
            expect(onOpen).not.toHaveBeenCalled();
            expect(useShellStore.getState().windowDisplayMode).toBe(
                windowDisplayMode
            );
        }
    );

    it('uses the same quick action on left click without opening the profile', async () => {
        useShellStore.setState({ windowDisplayMode: 'sidebar' });
        const user = userEvent.setup();
        const onOpen = vi.fn();
        const onBoop = vi.fn();
        render(
            <FriendRow
                friend={friend}
                rowModel={{ canBoop: true }}
                rowCommands={{ onOpen, onBoop }}
            />
        );

        await user.click(screen.getByRole('button', { name: /^Friend/ }));
        await user.click(
            await screen.findByRole('menuitem', {
                name: 'dialog.user.actions.send_boop'
            })
        );

        expect(onBoop).toHaveBeenCalledExactlyOnceWith(friend);
        expect(onOpen).not.toHaveBeenCalled();
        expect(useShellStore.getState().windowDisplayMode).toBe('sidebar');
    });

    it.each(['[Enter]', '[Space]'])(
        'opens with %s and returns focus to the row on Escape',
        async (key) => {
            useShellStore.setState({ windowDisplayMode: 'sidebar' });
            const user = userEvent.setup();
            const onOpen = vi.fn();
            render(<FriendRow friend={friend} rowCommands={{ onOpen }} />);

            const row = screen.getByRole('button', { name: /^Friend/ });
            await user.tab();
            expect(document.activeElement).toBe(row);
            await user.keyboard(key);
            expect(await screen.findAllByRole('menu')).toHaveLength(1);
            expect(onOpen).not.toHaveBeenCalled();

            await user.keyboard('[Escape]');
            await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
            expect(document.activeElement).toBe(row);
            expect(isSidebarAutoHideInteractionBlocked()).toBe(false);
        }
    );

    it('reuses the same menu after switching between left and right click', async () => {
        useShellStore.setState({ windowDisplayMode: 'sidebar' });
        const user = userEvent.setup();
        render(<FriendRow friend={friend} />);
        const row = screen.getByRole('button', { name: /^Friend/ });

        await user.click(row);
        const leftMenu = await screen.findByRole('menu');
        const actions = leftMenu.textContent;
        await user.keyboard('[Escape]');
        await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
        await user.pointer({ keys: '[MouseRight]', target: row });

        const rightMenu = await screen.findByRole('menu');
        expect(rightMenu.textContent).toBe(actions);
        expect(screen.getAllByRole('menu')).toHaveLength(1);
        await user.keyboard('[Escape]');
        await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
        await user.click(screen.getByRole('button', { name: /^Friend/ }));
        expect((await screen.findByRole('menu')).textContent).toBe(actions);
    });

    it('supports keyboard selection in the self submenu opened by left click', async () => {
        useShellStore.setState({ windowDisplayMode: 'sidebar' });
        const user = userEvent.setup();
        const onSetStatusDescription = vi.fn();
        const onOpen = vi.fn();
        render(
            <FriendRow
                friend={{ ...friend, statusHistory: ['Previous status'] }}
                rowModel={{ isCurrentUser: true }}
                rowCommands={{ onOpen, onSetStatusDescription }}
            />
        );

        await user.click(screen.getByRole('button', { name: /^Friend/ }));
        await user.click(
            await screen.findByRole('menuitem', {
                name: 'side_panel.status_menu.recently_used'
            })
        );
        await user.keyboard('[ArrowRight]');
        const previousStatus = await screen.findByRole('menuitemcheckbox', {
            name: 'Previous status'
        });
        await waitFor(() =>
            expect(document.activeElement).toBe(previousStatus)
        );
        await user.keyboard('[Enter]');

        expect(onSetStatusDescription).toHaveBeenCalledExactlyOnceWith(
            'Previous status'
        );
        expect(onOpen).not.toHaveBeenCalled();
        expect(useShellStore.getState().windowDisplayMode).toBe('sidebar');
        await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
        expect(isSidebarAutoHideInteractionBlocked()).toBe(false);
    });

    it('keeps the account switcher independent of the self action menu', async () => {
        useShellStore.setState({ windowDisplayMode: 'sidebar' });
        const user = userEvent.setup();
        const onOpen = vi.fn();
        render(
            <FriendRow
                friend={friend}
                rowModel={{ isCurrentUser: true }}
                rowCommands={{ onOpen }}
            />
        );

        await user.click(
            screen.getByRole('button', { name: 'Switch account' })
        );

        expect(screen.queryByRole('menu')).toBeNull();
        expect(onOpen).not.toHaveBeenCalled();
    });
});

describe('quick favorites from a sidebar friend', () => {
    const target = {
        key: 'friend:group_0',
        source: 'remote' as const,
        label: 'Games'
    };
    beforeEach(() => {
        quick.invoke.mockReset().mockResolvedValue({ status: 200, data: '{}' });
        useRuntimeStore.setState((state) => ({
            auth: { ...state.auth, currentUserId: 'usr_owner' }
        }));
        useFavoriteStore.getState().setFavoritesSnapshot({
            currentUserId: 'usr_owner',
            favoriteFriendGroups: [
                {
                    key: target.key,
                    name: 'group_0',
                    displayName: 'Games',
                    capacity: 150
                },
                {
                    key: 'friend:group_1',
                    name: 'group_1',
                    displayName: 'Full',
                    capacity: 1
                }
            ],
            groupedFavoriteFriendIdsByGroupKey: {
                'friend:group_1': ['usr_other']
            },
            localFriendFavoriteGroups: [
                { id: 5, kind: 'friend', name: 'Photos', shared: false },
                { id: 6, kind: 'friend', name: 'Music', shared: false }
            ],
            localFriendFavorites: { 5: [friend.id] }
        });
    });
    afterEach(() => {
        useFavoriteStore.getState().resetFavorites();
        useRuntimeStore.setState(useRuntimeStore.getInitialState());
    });

    it.each(['normal', 'sidebar'] as const)(
        'adds from the %s context menu without opening a profile',
        async (windowDisplayMode) => {
            useShellStore.setState({ windowDisplayMode });
            const user = userEvent.setup();
            const onOpen = vi.fn();
            render(<FriendRow friend={friend} rowCommands={{ onOpen }} />);
            await user.pointer({
                keys: '[MouseRight]',
                target: screen.getByRole('button', { name: /^Friend/ })
            });
            await user.click(
                await screen.findByRole('menuitem', {
                    name: 'component.friend_favorite.add_to'
                })
            );
            await user.keyboard('[ArrowRight]');
            const present = await screen.findByRole('menuitemcheckbox', {
                name: /Photos/
            });
            expect(present.getAttribute('aria-checked')).toBe('true');
            expect(present.getAttribute('aria-disabled')).toBe('true');
            expect(
                screen
                    .getByRole('menuitemcheckbox', { name: /Full/ })
                    .getAttribute('aria-disabled')
            ).toBe('true');
            const music = screen.getByRole('menuitemcheckbox', {
                name: /Music/
            });
            await user.keyboard('[End]');
            await waitFor(() => expect(document.activeElement).toBe(music));
            await user.keyboard('[Enter]');
            expect(quick.invoke).toHaveBeenCalledExactlyOnceWith(
                'app__local_favorite_add',
                {
                    input: { kind: 'friend', entityId: friend.id, groupId: 6 }
                },
                undefined
            );
            expect(onOpen).not.toHaveBeenCalled();
            await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
        }
    );

    it('has no quick favorite action on the account itself', async () => {
        const user = userEvent.setup();
        render(
            <FriendRow friend={friend} rowModel={{ isCurrentUser: true }} />
        );
        await user.pointer({
            keys: '[MouseRight]',
            target: screen.getByRole('button', { name: /^Friend/ })
        });
        await screen.findByRole('menu');
        expect(
            screen.queryByText('component.friend_favorite.add_to')
        ).toBeNull();
    });

    it.each([
        'drop',
        'escape',
        'outside',
        'no group',
        'changed endpoint'
    ] as const)('handles a real pointer drag: %s', async (mode) => {
        const onOpen = vi.fn();
        render(
            <FriendFavoriteDragScope>
                <FriendFavoriteDropZone
                    group={mode === 'no group' ? null : target}
                >
                    <div>Empty group</div>
                </FriendFavoriteDropZone>
                <FriendRow friend={friend} rowCommands={{ onOpen }} />
            </FriendFavoriteDragScope>
        );
        const row = screen.getByRole('button', { name: /^Friend/ });
        const content = screen.getByText('Empty group').parentElement;
        if (!content) throw new Error('Missing drop zone');
        vi.spyOn(content, 'getBoundingClientRect').mockReturnValue(
            new DOMRect(0, 0, 300, 300)
        );
        vi.spyOn(row, 'getBoundingClientRect').mockReturnValue(
            new DOMRect(400, 0, 200, 48)
        );
        const pointer = {
            clientY: 20,
            pointerId: 1,
            pointerType: 'mouse',
            isPrimary: true,
            button: 0,
            buttons: 1
        };
        fireEvent.pointerDown(row, { ...pointer, clientX: 450 });
        fireEvent.pointerMove(document, { ...pointer, clientX: 410 });
        const clientX = mode === 'outside' ? 350 : 100;
        fireEvent.pointerMove(document, { ...pointer, clientX });
        if (mode === 'drop' || mode === 'escape') {
            await screen.findByText('component.friend_favorite.drop_add');
        }
        if (mode === 'escape')
            fireEvent.keyDown(document, { code: 'Escape', key: 'Escape' });
        if (mode === 'changed endpoint') {
            useRuntimeStore.setState((state) => ({
                auth: { ...state.auth, currentUserEndpoint: 'other.example' }
            }));
        }
        fireEvent.pointerUp(document, { ...pointer, clientX, buttons: 0 });
        expect(onOpen).not.toHaveBeenCalled();
        if (mode === 'drop') {
            expect(quick.invoke).toHaveBeenCalledExactlyOnceWith(
                'app__vrchat_favorite_add',
                {
                    input: {
                        type: 'friend',
                        favoriteId: friend.id,
                        tags: 'group_0'
                    }
                },
                undefined
            );
        } else {
            expect(quick.invoke).not.toHaveBeenCalled();
        }
        expect(
            screen.queryByText('component.friend_favorite.drop_add')
        ).toBeNull();
    });
});
