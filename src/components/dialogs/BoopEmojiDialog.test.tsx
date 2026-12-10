// @vitest-environment jsdom

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Children, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { isTauri } from '@/platform/tauri/assets';
import vrchatMediaRepository from '@/repositories/vrchatMediaRepository';
import { getRecentBoopEmojis } from '@/services/boopRecentService';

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

    it('loads default previews through the desktop cache and retries a failed preview', async () => {
        vi.mocked(isTauri).mockReturnValue(true);
        vi.mocked(getRecentBoopEmojis).mockResolvedValue([]);
        vi.mocked(
            vrchatMediaRepository.collectInventoryItems
        ).mockResolvedValue({ items: [], truncated: false });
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
