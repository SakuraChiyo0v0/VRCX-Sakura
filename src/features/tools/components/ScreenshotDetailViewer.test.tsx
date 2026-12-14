// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { decodeImage } from '@/components/media/imageDecodeCache';

import { normalizeScreenshotMetadata } from '../screenshotMetadataValues';
import { ScreenshotDetailViewer } from './ScreenshotDetailViewer';

vi.mock('@/components/media/imageDecodeCache', () => ({
    decodeImage: vi.fn(),
    isImageDecoded: () => false
}));
vi.mock('./ScreenshotMetadataDetailsCard', () => ({
    ScreenshotMetadataDetailsCard: () => null
}));
vi.mock('./ScreenshotFilmstrip', () => ({ ScreenshotFilmstrip: () => null }));

afterEach(() => {
    cleanup();
    vi.mocked(decodeImage).mockReset();
});

function detail(imageUrl: string, previewUrl?: string) {
    const noop = () => {};
    return (
        <ScreenshotDetailViewer
            offline={false}
            readOnly={false}
            metadata={normalizeScreenshotMetadata(
                {},
                { filePath: imageUrl, resolution: '7680x4320' }
            )}
            metadataError=""
            imageUrl={imageUrl}
            previewUrl={previewUrl}
            placeholderUrl={imageUrl + '.thumb'}
            isMetadataLoading={false}
            filmstripImages={[]}
            positionLabel=""
            canNavigatePrev
            canNavigateNext
            isDetailsVisible={false}
            isFavorite={false}
            isVrcPlusSupporter={false}
            isUploadingScreenshot={false}
            isDeletingMetadata={false}
            isDeletingFile={false}
            backLabel=""
            onBack={noop}
            onNavigatePrev={noop}
            onNavigateNext={noop}
            onSelectPath={noop}
            onToggleDetails={noop}
            onToggleFavorite={noop}
            onCopyImage={noop}
            onOpenPrint={noop}
            onOpenFolder={noop}
            onOpenFullscreen={noop}
            onUpload={noop}
            onDeleteMetadata={noop}
            onDeleteFile={noop}
        />
    );
}

describe('ScreenshotDetailViewer preview loading', () => {
    it('waits for the preview and keeps it at the original pixel scale until the 8K file is ready', async () => {
        let finishOriginal!: () => void;
        vi.mocked(decodeImage)
            .mockResolvedValueOnce(undefined)
            .mockImplementationOnce(
                () =>
                    new Promise((resolve) => {
                        finishOriginal = resolve;
                    })
            );
        const view = render(detail('a.png', ''));
        const photo = screen.getByAltText('a.png');
        expect(photo.getAttribute('src')).toBe('a.png.thumb');
        expect(decodeImage).not.toHaveBeenCalled();

        await act(async () => view.rerender(detail('a.png', 'preview.webp')));
        expect(photo.getAttribute('src')).toBe('preview.webp');
        expect(decodeImage).toHaveBeenCalledExactlyOnceWith('preview.webp');

        Object.defineProperties(photo, {
            naturalWidth: { value: 1920 },
            naturalHeight: { value: 1080 },
            offsetWidth: { value: 1280 },
            offsetHeight: { value: 720 }
        });
        fireEvent.doubleClick(photo);
        expect(decodeImage).toHaveBeenLastCalledWith('a.png');
        expect(photo.getAttribute('src')).toBe('preview.webp');
        expect(photo.style.transform).toContain('scale(6)');
        await act(async () => finishOriginal());
        expect(photo.getAttribute('src')).toBe('a.png');
        expect(photo.style.transform).toContain('scale(6)');

        fireEvent.doubleClick(photo);
        expect(photo.style.transform).toContain('scale(1)');
        expect(photo.getAttribute('src')).toBe('preview.webp');
    });

    it('discards zoom and late original decodes when paging to another photo', async () => {
        let finishOriginal!: () => void;
        vi.mocked(decodeImage).mockImplementation(
            () =>
                new Promise((resolve) => {
                    finishOriginal = resolve;
                })
        );
        const view = render(detail('a.png', ''));
        fireEvent.wheel(screen.getByAltText('a.png'), { deltaY: -100 });
        view.rerender(detail('b.png', ''));
        const photo = screen.getByAltText('b.png');
        expect(photo.getAttribute('src')).toBe('b.png.thumb');
        await act(async () => finishOriginal());
        expect(photo.getAttribute('src')).toBe('b.png.thumb');
        expect(photo.style.transform).toContain('scale(1)');
        expect(decodeImage).toHaveBeenCalledExactlyOnceWith('a.png');
    });

    it('ignores a stale thumbnail, then stops after one failed original fallback', async () => {
        vi.mocked(decodeImage).mockResolvedValue(undefined);
        const view = render(detail('a.png', ''));
        fireEvent.error(screen.getByAltText('a.png'));
        expect(screen.queryByAltText('a.png')).toBeNull();
        expect(decodeImage).not.toHaveBeenCalled();

        await act(async () => view.rerender(detail('a.png', 'preview.webp')));
        await act(async () => {
            fireEvent.error(screen.getByAltText('a.png'));
        });
        const original = screen.getByAltText('a.png');
        expect(original.getAttribute('src')).toBe('a.png');
        fireEvent.error(original);
        expect(screen.queryByAltText('a.png')).toBeNull();
        expect(vi.mocked(decodeImage).mock.calls).toEqual([
            ['preview.webp'],
            ['a.png']
        ]);
    });

    it('falls back once when the preview fails, and loads the original directly without a preview', async () => {
        vi.mocked(decodeImage)
            .mockRejectedValueOnce(new Error('invalid preview'))
            .mockResolvedValue(undefined);
        const view = render(detail('a.png', 'broken.webp'));
        await waitFor(() =>
            expect(screen.getByAltText('a.png').getAttribute('src')).toBe(
                'a.png'
            )
        );
        await act(async () => view.rerender(detail('b.png')));
        expect(screen.getByAltText('b.png').getAttribute('src')).toBe('b.png');
        expect(vi.mocked(decodeImage).mock.calls).toEqual([
            ['broken.webp'],
            ['a.png'],
            ['b.png']
        ]);
    });
});
