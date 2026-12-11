// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    openAvatarDialog: vi.fn()
}));

vi.mock('react-i18next', async (importOriginal) => ({
    ...(await importOriginal<typeof import('react-i18next')>()),
    useTranslation: () => ({
        i18n: { language: 'en' },
        t: (key: string) => key
    })
}));

vi.mock('@/components/Location', () => ({
    Location: () => null
}));

vi.mock('@/services/dialogService', () => ({
    openAvatarDialog: mocks.openAvatarDialog,
    openUserDialog: vi.fn()
}));

vi.mock('./ScreenshotMetadataParts', () => ({
    EmptyState: () => null,
    MetadataAuthorLink: () => null
}));

import { normalizeScreenshotMetadata } from '../screenshotMetadataValues';
import { ScreenshotMetadataDetailsCard } from './ScreenshotMetadataDetailsCard';

describe('ScreenshotMetadataDetailsCard', () => {
    const avatarId = 'avtr_12345678-1234-1234-1234-1234567890ab';

    afterEach(() => {
        cleanup();
        mocks.openAvatarDialog.mockReset();
    });

    it('opens the recorded avatar with its cached display name', () => {
        const metadata = normalizeScreenshotMetadata({
            author: { avatarId }
        });
        render(
            <ScreenshotMetadataDetailsCard
                metadata={metadata}
                metadataError=""
                capturedAvatarName="Sakura Avatar"
            />
        );

        fireEvent.click(screen.getByRole('button', { name: 'Sakura Avatar' }));
        expect(mocks.openAvatarDialog).toHaveBeenCalledWith({ avatarId });
    });

    it('uses the recorded ID when no display name is available', () => {
        const metadata = normalizeScreenshotMetadata({
            author: { avatarId }
        });
        render(
            <ScreenshotMetadataDetailsCard
                metadata={metadata}
                metadataError=""
            />
        );

        expect(screen.getByRole('button', { name: avatarId })).toBeTruthy();
    });

    it('does not use in-room players to infer the avatar on an older photo', () => {
        const metadata = normalizeScreenshotMetadata({
            players: [{ avatarId, displayName: 'Friend' }]
        });
        render(
            <ScreenshotMetadataDetailsCard
                metadata={metadata}
                metadataError=""
            />
        );

        expect(screen.getByText('Friend')).toBeTruthy();
        expect(
            screen.queryByText('dialog.screenshot_metadata.capture_avatar')
        ).toBeNull();
    });
});
