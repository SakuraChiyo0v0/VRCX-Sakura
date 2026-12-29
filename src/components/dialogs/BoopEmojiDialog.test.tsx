// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { Children, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { queryClient } from '@/lib/queryClient';
import { isTauri } from '@/platform/tauri/assets';
import vrchatMediaRepository from '@/repositories/vrchatMediaRepository';
import { getRecentBoopEmojis } from '@/services/boopRecentService';
import * as thumbnails from '@/services/ugcThumbnailService';
import { useRuntimeStore } from '@/state/runtimeStore';

type CapturedButton = {
    label: string;
    disabled: boolean;
    onClick?: () => void;
};

const controls = vi.hoisted(() => ({
    buttons: [] as CapturedButton[]
}));

vi.mock('react-router', () => ({
    useNavigate: () => vi.fn()
}));

vi.mock('@/platform/tauri/assets', () => ({
    isTauri: vi.fn(() => false),
    convertFileSrc: (file: string, scheme: string) =>
        `http://${scheme}.localhost/${file}`
}));

vi.mock('@/repositories/vrchatMediaRepository', () => ({
    default: {
        getFileList: vi.fn(),
        collectInventoryItems: vi.fn()
    }
}));

vi.mock('@/services/boopRecentService', () => ({
    getRecentBoopEmojis: vi.fn()
}));

vi.mock('@/ui/shadcn/button', async () => {
    const React = await import('react');

    return {
        Button: ({
            'aria-label': ariaLabel,
            children,
            disabled = false,
            onClick
        }: {
            'aria-label'?: string;
            children?: ReactNode;
            disabled?: boolean;
            onClick?: () => void;
        }) => {
            controls.buttons.push({
                label: Children.toArray(children)
                    .filter((child) => typeof child === 'string')
                    .join(''),
                disabled,
                onClick
            });
            return React.createElement(
                'button',
                { 'aria-label': ariaLabel, disabled, onClick },
                children
            );
        }
    };
});

vi.mock('@/ui/shadcn/dialog', async () => {
    const React = await import('react');
    const Container = ({ children }: { children?: ReactNode }) =>
        React.createElement('div', null, children);

    return {
        Dialog: Container,
        DialogContent: Container,
        DialogDescription: Container,
        DialogFooter: Container,
        DialogHeader: Container,
        DialogTitle: Container
    };
});

import { BoopEmojiDialog } from './BoopEmojiDialog';

function findButton(label: string): CapturedButton {
    const button = controls.buttons.find(
        (candidate) => candidate.label === label
    );
    expect(button).toBeDefined();
    return button!;
}

describe('BoopEmojiDialog', () => {
    beforeEach(() => {
        controls.buttons.length = 0;
        vi.mocked(isTauri).mockReturnValue(false);
        vi.mocked(getRecentBoopEmojis).mockResolvedValue([]);
        vi.mocked(
            vrchatMediaRepository.collectInventoryItems
        ).mockResolvedValue({ items: [], truncated: false });
    });

    afterEach(() => {
        cleanup();
        queryClient.clear();
        vi.restoreAllMocks();
        vi.useRealTimers();
    });

    it('reuses collections across dialogs and lets the refresh button bypass freshness', async () => {
        const list = vi.mocked(vrchatMediaRepository.getFileList);
        const inventory = vi.mocked(
            vrchatMediaRepository.collectInventoryItems
        );
        list.mockClear().mockResolvedValue({
            json: [
                { id: 'file_static', imageUrl: 'https://example.com/still.png' }
            ]
        });
        inventory.mockClear();
        const dialog = (
            <BoopEmojiDialog
                open
                isLocalUserVrcPlusSupporter
                onOpenChange={vi.fn()}
                onSend={vi.fn()}
            />
        );
        const first = render(dialog);
        fireEvent.click(screen.getByText('dialog.inventory.custom'));
        await screen.findByRole('button', {
            name: 'dialog.gallery_icons.emoji'
        });
        first.unmount();
        render(dialog);
        fireEvent.click(screen.getByText('dialog.inventory.custom'));
        expect(
            screen.getByRole('button', { name: 'dialog.gallery_icons.emoji' })
        ).toBeDefined();
        expect(list).toHaveBeenCalledTimes(1);
        expect(inventory).toHaveBeenCalledTimes(1);
        fireEvent.click(
            screen.getByRole('button', { name: 'common.actions.refresh' })
        );
        await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
    });

    it('preloads the first custom previews before opening and stops queued work on logout', async () => {
        const auth = useRuntimeStore.getState().auth;
        vi.useFakeTimers();
        vi.mocked(isTauri).mockReturnValue(true);
        const list = vi.mocked(vrchatMediaRepository.getFileList);
        const url = 'https://api.vrchat.cloud/api/1/file/';
        list.mockClear().mockResolvedValue({
            json: [
                { id: 'file_c', imageUrl: url + 'file_c/1/file' },
                { id: 'file_b', imageUrl: url + 'file_b/2/file' },
                { id: 'file_a', imageUrl: url + 'file_a/3/file', frames: 4 }
            ]
        });
        let finish!: () => void;
        const paused = new Promise<void>((resolve) => {
            finish = resolve;
        });
        vi.spyOn(thumbnails, 'lookupUgcThumbnail').mockResolvedValue(undefined);
        const refresh = vi
            .spyOn(thumbnails, 'refreshUgcThumbnail')
            .mockImplementation(async () => {
                await paused;
                return { kind: 'missing' as const };
            });
        try {
            useRuntimeStore.setState({
                auth: {
                    ...auth,
                    currentUserId: 'usr_a',
                    currentUserEndpoint: 'https://api.vrchat.cloud/api/1'
                }
            });
            const host = render(
                <BoopEmojiDialog
                    open={false}
                    preloadCustom
                    onOpenChange={vi.fn()}
                    onSend={vi.fn()}
                />
            );
            await act(async () => {
                await vi.advanceTimersByTimeAsync(8100);
            });
            expect(list).not.toHaveBeenCalled();
            host.rerender(
                <BoopEmojiDialog
                    open={false}
                    preloadCustom
                    isLocalUserVrcPlusSupporter
                    onOpenChange={vi.fn()}
                    onSend={vi.fn()}
                />
            );
            expect(list).not.toHaveBeenCalled();
            await act(async () => {
                await vi.advanceTimersByTimeAsync(8100);
            });
            expect(list).toHaveBeenCalledTimes(1);
            expect(
                refresh.mock.calls.map(([request]) => request.source.url)
            ).toEqual([
                url + 'file_a/3/file',
                'https://api.vrchat.cloud/api/1/image/file_b/2/128'
            ]);
            act(() => useRuntimeStore.setState({ auth }));
            await act(async () => {
                finish();
                await vi.advanceTimersByTimeAsync(50);
            });
            expect(refresh).toHaveBeenCalledTimes(2);
        } finally {
            cleanup();
            useRuntimeStore.setState({ auth });
            finish();
        }
    });

    it('does not show a previous account’s cached custom images while a new account loads', async () => {
        const auth = useRuntimeStore.getState().auth;
        const list = vi.mocked(vrchatMediaRepository.getFileList);
        list.mockClear()
            .mockResolvedValueOnce({
                json: [
                    {
                        id: 'file_a',
                        imageUrl: 'https://example.com/account-a.png'
                    }
                ]
            })
            .mockResolvedValueOnce({ json: [] });
        try {
            useRuntimeStore.setState({
                auth: { ...auth, currentUserId: 'usr_a' }
            });
            render(
                <BoopEmojiDialog
                    open
                    isLocalUserVrcPlusSupporter
                    onOpenChange={vi.fn()}
                    onSend={vi.fn()}
                />
            );
            fireEvent.click(screen.getByText('dialog.inventory.custom'));
            await screen.findByRole('button', {
                name: 'dialog.gallery_icons.emoji'
            });
            act(() =>
                useRuntimeStore.setState({
                    auth: { ...auth, currentUserId: 'usr_b' }
                })
            );
            expect(
                screen.queryByRole('button', {
                    name: 'dialog.gallery_icons.emoji'
                })
            ).toBeNull();
            await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
        } finally {
            cleanup();
            useRuntimeStore.setState({ auth });
        }
    });

    it('plays custom sprite sheets while keeping static emoji and send IDs intact', async () => {
        const onSend = vi.fn();
        vi.mocked(vrchatMediaRepository.getFileList).mockResolvedValue({
            json: [
                {
                    id: 'file_anim',
                    imageUrl: 'https://example.com/anim.png',
                    frames: 16,
                    framesOverTime: 8,
                    loopStyle: 'pingpong'
                },
                { id: 'file_static', imageUrl: 'https://example.com/still.png' }
            ]
        });
        render(
            <BoopEmojiDialog
                open
                isLocalUserVrcPlusSupporter
                onOpenChange={vi.fn()}
                onSend={onSend}
            />
        );
        fireEvent.click(screen.getByText('dialog.inventory.custom'));
        const sprite = await screen.findByRole('img', {
            name: 'dialog.gallery_icons.emoji'
        });
        const layer = sprite.firstElementChild as HTMLElement;
        expect(layer.style.width).toBe('400%');
        expect(layer.style.height).toBe('400%');
        expect(layer.style.animation).toContain('3750ms');
        expect(layer.style.animation).toContain('animated-emoji-16-bounce');
        expect(document.querySelector('img[src*="still.png"]')).toBeTruthy();
        fireEvent.click(sprite);
        fireEvent.click(
            screen.getByRole('button', { name: 'dialog.boop_dialog.send' })
        );
        await waitFor(() =>
            expect(onSend).toHaveBeenCalledWith(
                expect.objectContaining({ id: 'file_anim', kind: 'file' })
            )
        );
    });

    it('hydrates legacy recent sheets and sends the refreshed animation', async () => {
        vi.mocked(getRecentBoopEmojis).mockResolvedValue([
            {
                id: 'file_anim',
                kind: 'file',
                name: '',
                imageUrl: 'https://example.test/old.png'
            }
        ]);
        vi.mocked(vrchatMediaRepository.getFileList).mockResolvedValue({
            json: [
                {
                    id: 'file_anim',
                    frames: 19,
                    framesOverTime: 10,
                    imageUrl: 'https://example.test/image/file_anim/1/128'
                }
            ]
        });
        const onSend = vi.fn();
        render(
            <BoopEmojiDialog
                open
                isLocalUserVrcPlusSupporter
                onSend={onSend}
                onOpenChange={vi.fn()}
            />
        );
        const sprite = await screen.findByRole('img', {
            name: 'dialog.gallery_icons.emoji'
        });
        const layer = sprite.firstElementChild as HTMLImageElement;
        expect(layer.src).toBe('https://example.test/file/file_anim/1/file');
        expect(layer.style.width).toBe('800%');
        expect(layer.style.animation).toContain('1900ms');
        fireEvent.click(sprite);
        fireEvent.click(
            screen.getByRole('button', { name: 'dialog.boop_dialog.send' })
        );
        await waitFor(() =>
            expect(onSend).toHaveBeenCalledWith(
                expect.objectContaining({
                    id: 'file_anim',
                    animation: expect.objectContaining({ frames: 19 })
                })
            )
        );
    });

    it('sends a boop without an emoji when nothing is selected', async () => {
        const onSend = vi.fn();
        const html = renderToStaticMarkup(
            <BoopEmojiDialog open onOpenChange={vi.fn()} onSend={onSend} />
        );

        expect(html).toMatch(
            /aria-label="dialog\.gallery_select\.none" aria-pressed="true"/
        );
        const send = findButton('dialog.boop_dialog.send');
        expect(send.disabled).toBe(false);

        send.onClick?.();
        await vi.waitFor(() => expect(onSend).toHaveBeenCalledWith(null));
    });

    it('keeps the Bats tile and sends the singular VRChat emoji ID once', async () => {
        vi.mocked(isTauri).mockReturnValue(true);
        const onSend = vi.fn();
        render(<BoopEmojiDialog open onOpenChange={vi.fn()} onSend={onSend} />);
        const tile = screen.getByRole('button', { name: 'Bats' });
        expect(tile.querySelector('img')?.getAttribute('src')).toBe(
            'http://vrcx-0-boop-img.localhost/Fall_Bat.webp'
        );
        fireEvent.click(tile);
        expect(tile.getAttribute('aria-pressed')).toBe('true');
        fireEvent.click(
            screen.getByRole('button', { name: 'dialog.boop_dialog.send' })
        );
        await waitFor(() =>
            expect(onSend).toHaveBeenCalledExactlyOnceWith({
                kind: 'default',
                id: 'default_bat',
                imageUrl: 'https://wiki-files.vrchat.com/Fall_Bat.webp',
                name: 'Bats'
            })
        );
    });

    it('loads default previews through the desktop cache and retries a failed preview', async () => {
        vi.mocked(isTauri).mockReturnValue(true);
        render(
            <BoopEmojiDialog open onOpenChange={vi.fn()} onSend={vi.fn()} />
        );
        const tile = screen.getByRole('button', { name: 'Angry' });
        const initial = tile.querySelector('img');
        expect(initial?.getAttribute('src')).toBe(
            'http://vrcx-0-boop-img.localhost/Angry.webp'
        );

        fireEvent.error(initial!);
        expect(tile.querySelector('img')).toBeNull();
        expect(tile.querySelector('svg')).not.toBeNull();
        fireEvent.click(
            screen.getByRole('button', { name: 'common.action.retry' })
        );
        await waitFor(() =>
            expect(tile.querySelector('img')?.getAttribute('src')).toBe(
                'http://vrcx-0-boop-img.localhost/Angry.webp?retry=1'
            )
        );
    });
});
