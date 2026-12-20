// @vitest-environment jsdom

import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    getFileList: vi.fn(),
    uploadGalleryImage: vi.fn(),
    uploadVrcPlusIcon: vi.fn(),
    readFileAsBase64: vi.fn(),
    cropConfirm: vi.fn()
}));
vi.mock('@/repositories/vrchatMediaRepository', () => ({
    default: {
        getFileList: mocks.getFileList,
        uploadGalleryImage: mocks.uploadGalleryImage,
        uploadVrcPlusIcon: mocks.uploadVrcPlusIcon
    }
}));
vi.mock('@/shared/utils/imageUpload', async (original) => ({
    ...(await original<typeof import('@/shared/utils/imageUpload')>()),
    readFileAsBase64: mocks.readFileAsBase64
}));
vi.mock('@/components/media/ImageCropDialog', () => ({
    ImageCropDialog: (props: {
        open: boolean;
        title: string;
        profilePreview: { kind: string };
        onConfirm: (blob: Blob) => Promise<void>;
    }) => {
        mocks.cropConfirm.mockImplementation(props.onConfirm);
        return props.open ? (
            <div data-testid="crop" data-preview={props.profilePreview.kind}>
                {props.title}
            </div>
        ) : null;
    }
}));

import { UserProfileMediaPicker } from './UserProfileMediaPicker';

function mediaFile(id: string, createdAt: string, tags: string[]) {
    return { id, tags, versions: [{ created_at: createdAt }] };
}

afterEach(cleanup);

describe('UserProfileMediaPicker', () => {
    it('uploads a banner from the profile editor and applies the new file', async () => {
        mocks.getFileList.mockResolvedValue({ json: [] });
        mocks.uploadGalleryImage.mockResolvedValue({
            json: { id: 'file_new' }
        });
        mocks.readFileAsBase64.mockResolvedValue('base64-body');
        const onSetFile = vi.fn().mockResolvedValue(undefined);
        const { container } = render(
            <UserProfileMediaPicker
                field="banner"
                profile={{ id: 'usr_self' }}
                isVrcPlus={false}
                busy={false}
                onSetFile={onSetFile}
                onSetBannerColor={vi.fn()}
            />
        );
        const input = container.querySelector('input[type="file"]');
        if (!(input instanceof HTMLInputElement))
            throw new Error('Missing input');
        const file = new File(['image'], 'banner.png', { type: 'image/png' });
        fireEvent.change(input, { target: { files: [file] } });
        expect(await screen.findByTestId('crop')).toBeTruthy();
        expect(screen.getByTestId('crop').getAttribute('data-preview')).toBe(
            'banner'
        );
        await mocks.cropConfirm(new Blob(['cropped'], { type: 'image/png' }));
        expect(mocks.uploadGalleryImage).toHaveBeenCalledWith('base64-body');
        expect(onSetFile).toHaveBeenCalledWith('banner', 'file_new');
    });

    it('blocks avatar uploads without VRC+ but allows banner uploads', async () => {
        mocks.getFileList.mockResolvedValue({ json: [] });
        const { container, unmount } = render(
            <UserProfileMediaPicker
                field="userIcon"
                profile={{ id: 'usr_self' }}
                isVrcPlus={false}
                busy={false}
                onSetFile={vi.fn()}
                onSetBannerColor={vi.fn()}
            />
        );
        const input = container.querySelector('input[type="file"]');
        expect(input).toHaveProperty('disabled', true);
        unmount();
        const banner = render(
            <UserProfileMediaPicker
                field="banner"
                profile={{ id: 'usr_self' }}
                isVrcPlus={false}
                busy={false}
                onSetFile={vi.fn()}
                onSetBannerColor={vi.fn()}
            />
        );
        expect(
            banner.container.querySelector('input[type="file"]')
        ).toHaveProperty('disabled', false);
    });
    it('keeps the crop open when applying the uploaded avatar fails', async () => {
        mocks.getFileList.mockResolvedValue({ json: [] });
        mocks.uploadVrcPlusIcon.mockResolvedValue({
            json: { id: 'file_new_icon' }
        });
        mocks.readFileAsBase64.mockResolvedValue('base64-body');
        const { container } = render(
            <UserProfileMediaPicker
                field="userIcon"
                profile={{ id: 'usr_self' }}
                isVrcPlus
                busy={false}
                onSetFile={vi.fn().mockResolvedValue(false)}
                onSetBannerColor={vi.fn()}
            />
        );
        const input = container.querySelector('input[type="file"]');
        if (!(input instanceof HTMLInputElement))
            throw new Error('Missing input');
        fireEvent.change(input, {
            target: {
                files: [
                    new File(['image'], 'avatar.png', { type: 'image/png' })
                ]
            }
        });
        expect(await screen.findByTestId('crop')).toBeTruthy();
        await mocks.cropConfirm(new Blob(['cropped'], { type: 'image/png' }));
        expect(screen.getByTestId('crop')).toBeTruthy();
        expect(mocks.uploadVrcPlusIcon).toHaveBeenCalledWith('base64-body');
    });
    it('locks uploaded icons without VRC+ but keeps camera icons usable', async () => {
        mocks.getFileList.mockResolvedValue({
            json: [
                mediaFile('file_upload', '2025-01-01T00:00:00Z', ['icon']),
                mediaFile('file_camera', '2026-10-20T00:00:00Z', [
                    'cameraIcon',
                    'icon'
                ])
            ]
        });
        const onSetFile = vi.fn().mockResolvedValue(undefined);
        render(
            <UserProfileMediaPicker
                field="userIcon"
                profile={{ id: 'usr_self', userIcon: '' }}
                isVrcPlus={false}
                busy={false}
                onSetFile={onSetFile}
                onSetBannerColor={vi.fn()}
            />
        );

        expect(
            await screen.findByText('dialog.gallery_icons.locked_title')
        ).toBeTruthy();
        fireEvent.click(
            screen.getByRole('button', {
                name: 'dialog.inventory.requires_vrc_plus'
            })
        );
        expect(onSetFile).not.toHaveBeenCalled();

        fireEvent.click(
            screen.getByRole('button', {
                name: 'dialog.gallery_icons.use_profile_icon'
            })
        );
        await waitFor(() =>
            expect(onSetFile).toHaveBeenCalledWith('userIcon', 'file_camera')
        );
    });

    it('switches a color banner to the avatar image or a new color', async () => {
        mocks.getFileList.mockResolvedValue({ json: [] });
        const onSetFile = vi.fn().mockResolvedValue(undefined);
        const onSetBannerColor = vi.fn().mockResolvedValue(undefined);
        const { container } = render(
            <UserProfileMediaPicker
                field="banner"
                profile={{
                    id: 'usr_self',
                    bannerType: 'color',
                    bannerColor: 'a9d96a',
                    bannerCustomUrl: ''
                }}
                isVrcPlus={false}
                busy={false}
                onSetFile={onSetFile}
                onSetBannerColor={onSetBannerColor}
            />
        );

        const colorInput = container.querySelector('input[type="color"]');
        if (!(colorInput instanceof HTMLInputElement)) {
            throw new Error('Expected the banner color input');
        }
        fireEvent.change(colorInput, { target: { value: '#891454' } });
        fireEvent.click(
            screen.getByRole('button', {
                name: 'dialog.user.profile_edit.apply_color'
            })
        );
        await waitFor(() =>
            expect(onSetBannerColor).toHaveBeenCalledWith('#891454')
        );

        fireEvent.click(
            screen.getByRole('button', {
                name: 'dialog.user.profile_edit.avatar_image'
            })
        );
        await waitFor(() =>
            expect(onSetFile).toHaveBeenCalledWith('banner', '')
        );
        expect(
            screen.queryByText('dialog.gallery_icons.locked_title')
        ).toBeNull();
    });
});
