// @vitest-environment jsdom

import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { FeedRow } from '@/components/feed/feedTypes';

const mocks = vi.hoisted(() => ({
    confirm: vi.fn(),
    findAvatar: vi.fn(),
    appFileMetadataGet: vi.fn(),
    openImagePreview: vi.fn(),
    worldSummaries: vi.fn(() => new Map())
}));

vi.mock('@/services/toastService', () => ({
    toast: { add: vi.fn() }
}));

vi.mock('@/components/media/FadeInImage', () => ({
    FadeInImage: ({ alt }: { alt: string }) => <span>{alt}</span>
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appFileMetadataGet: mocks.appFileMetadataGet }
}));

vi.mock('@/services/dialogService', () => ({
    openAvatarDialog: vi.fn(),
    openUserDialog: vi.fn()
}));

vi.mock('@/repositories/avatarProfileRepository', () => ({
    default: {
        findAvatarByImageUrl: mocks.findAvatar,
        normalize: (value: unknown) => value
    }
}));
vi.mock('@/repositories/avatarSearchProviderRepository', () => ({
    default: { getConfig: async () => ({ enabled: false }) }
}));
vi.mock('@/state/modalStore', () => ({
    useModalStore: Object.assign(
        <T,>(
            selector: (state: {
                openImagePreview: typeof mocks.openImagePreview;
            }) => T
        ): T => selector({ openImagePreview: mocks.openImagePreview }),
        { getState: () => ({ confirm: mocks.confirm }) }
    )
}));

vi.mock('@/state/runtimeStore', () => ({
    useRuntimeStore: <T,>(
        selector: (state: {
            auth: {
                currentUserEndpoint: string;
                currentUserSnapshot: null;
            };
        }) => T
    ): T =>
        selector({
            auth: {
                currentUserEndpoint: 'https://api.example.test',
                currentUserSnapshot: null
            }
        })
}));

vi.mock('@/components/location/useResolvedLocation', () => ({
    useResolvedLocation: ({ location }: { location: string }) =>
        location === 'private'
            ? { text: 'Private', instanceName: '', groupName: '' }
            : {
                  text: 'Long World Name · Friends+',
                  instanceName: '12345',
                  groupName: 'Club'
              }
}));

vi.mock('@/lib/useWorldSummaries', () => ({
    useWorldSummaries: mocks.worldSummaries
}));

vi.mock('@/components/feed/FeedLocationLink', () => ({
    FeedLocationLink: () => null
}));

import { FeedDetailCell } from '@/components/feed/FeedDetailCell';
import { filterAvatarRows } from '@/components/feed/feedRows';
import { FeedExpandedRow } from '@/features/feed/components/FeedExpandedRow';
import { openUserDialog, openAvatarDialog } from '@/services/dialogService';

const avatarRow: FeedRow = {
    avatarName: '',
    currentAvatarImageUrl: 'https://api.example.test/file/file_avatar/1/file',
    ownerId: '',
    type: 'Avatar',
    userId: 'usr_feed'
};

describe('Feed avatar info loading', () => {
    afterEach(cleanup);

    beforeEach(() => {
        vi.clearAllMocks();
        mocks.findAvatar.mockResolvedValue(null);
        mocks.appFileMetadataGet.mockResolvedValue({
            id: 'file_avatar',
            name: 'Avatar - Resolved Avatar - Image - 1',
            ownerId: 'usr_owner',
            avatarName: 'Resolved Avatar'
        });
    });

    it('keeps unknown owners out of both inferred filters', () => {
        const locked = { ...avatarRow, ownerId: avatarRow.userId };
        const other = { ...avatarRow, ownerId: 'usr_other' };
        const rows = [avatarRow, locked, other];
        expect(filterAvatarRows(rows, 'all')).toBe(rows);
        expect(filterAvatarRows(rows, 'public')).toEqual([other]);
        expect(filterAvatarRows(rows, 'private')).toEqual([locked]);
    });
    it.each([true, false])(
        'opens a file owner only after explicit confirmation (%s)',
        async (ok) => {
            mocks.confirm.mockResolvedValue({ ok });
            render(<FeedDetailCell row={avatarRow} />);
            fireEvent.click(await screen.findByText('Resolved Avatar'));
            await waitFor(() => expect(mocks.confirm).toHaveBeenCalledOnce());
            expect(openUserDialog).toHaveBeenCalledTimes(ok ? 1 : 0);
            if (ok)
                expect(openUserDialog).toHaveBeenCalledWith({
                    userId: 'usr_owner'
                });
            expect(openAvatarDialog).not.toHaveBeenCalled();
        }
    );
    it('opens a short-named cached avatar directly', async () => {
        mocks.findAvatar.mockResolvedValue({ id: 'avtr_example', name: '猫' });
        render(
            <FeedDetailCell
                row={{ ...avatarRow, avatarName: '猫', ownerId: 'usr_other' }}
            />
        );
        fireEvent.click(screen.getByText('猫'));
        await waitFor(() =>
            expect(openAvatarDialog).toHaveBeenCalledWith(
                expect.objectContaining({ avatarId: 'avtr_example' })
            )
        );
        expect(mocks.confirm).not.toHaveBeenCalled();
        expect(openUserDialog).not.toHaveBeenCalled();
    });
    it('resolves avatar file metadata for the collapsed row', async () => {
        render(<FeedDetailCell row={avatarRow} />);

        await waitFor(() => {
            expect(mocks.appFileMetadataGet).toHaveBeenCalledOnce();
            expect(screen.getByText('Resolved Avatar')).toBeTruthy();
        });
    });

    it('resolves avatar file metadata for the expanded row', async () => {
        render(
            <FeedExpandedRow
                loadingHistoryKey=""
                onNewInstance={vi.fn()}
                onOpenPreviousInstances={vi.fn()}
                row={avatarRow}
            />
        );

        await waitFor(() => {
            expect(mocks.appFileMetadataGet).toHaveBeenCalledOnce();
            expect(screen.getByText('Resolved Avatar')).toBeTruthy();
        });
    });
});

describe('Feed bio display', () => {
    afterEach(cleanup);

    const bioRow: FeedRow = {
        type: 'Bio',
        userId: 'usr_feed',
        previousBio: 'Old˸ text',
        bio: 'Find me ＠ discord˸ maple'
    };

    it('restores the symbols VRChat swaps in bios', () => {
        render(<FeedDetailCell row={bioRow} />);
        expect(screen.getByText('Find me @ discord: maple')).toBeTruthy();

        cleanup();
        const { container } = render(
            <FeedExpandedRow
                loadingHistoryKey=""
                onNewInstance={vi.fn()}
                onOpenPreviousInstances={vi.fn()}
                row={bioRow}
            />
        );
        expect(container.textContent).toContain('discord: maple');
        expect(container.textContent).not.toContain('˸');
    });
});

describe('Feed status display', () => {
    afterEach(cleanup);

    it('names both statuses when only the status changed', () => {
        render(
            <FeedDetailCell
                row={{
                    type: 'Status',
                    userId: 'usr_feed',
                    previousStatus: 'active',
                    status: 'busy',
                    previousStatusDescription: 'same',
                    statusDescription: 'same'
                }}
            />
        );

        expect(screen.getByText('dialog.user.status.online')).toBeTruthy();
        expect(screen.getByText('dialog.user.status.busy')).toBeTruthy();
    });
});

describe('Feed location change expansion', () => {
    afterEach(cleanup);

    it('labels both locations and how long the previous one lasted', () => {
        render(
            <FeedExpandedRow
                loadingHistoryKey=""
                onNewInstance={vi.fn()}
                onOpenPreviousInstances={vi.fn()}
                row={{
                    type: 'GPS',
                    userId: 'usr_feed',
                    previousLocation: 'private',
                    location: 'wrld_next:12345~friends(usr_owner)',
                    time: 40_000
                }}
            />
        );

        expect(
            screen.getByText(/^view\.feed\.label\.previous_location · /)
        ).toBeTruthy();
        expect(
            screen.getByText('view.feed.label.current_location')
        ).toBeTruthy();
        expect(mocks.worldSummaries).toHaveBeenLastCalledWith(['wrld_next']);
    });

    it('shows the full location when hovering a location card', async () => {
        render(
            <FeedExpandedRow
                loadingHistoryKey=""
                onNewInstance={vi.fn()}
                onOpenPreviousInstances={vi.fn()}
                row={{
                    type: 'GPS',
                    userId: 'usr_feed',
                    previousLocation: 'private',
                    location: 'wrld_next:12345~friends(usr_owner)'
                }}
            />
        );
        const currentCard = screen.getByText(
            'view.feed.label.current_location'
        ).nextElementSibling;
        if (!currentCard) {
            throw new Error('missing current location card');
        }

        fireEvent.pointerEnter(currentCard);
        fireEvent.mouseEnter(currentCard);
        fireEvent.focus(currentCard);

        expect(
            await screen.findByText(
                'Long World Name · Friends+ · #12345 (Club)'
            )
        ).toBeTruthy();
    });
});
