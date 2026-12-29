// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    waitFor
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import type { ScreenshotLibraryImage } from '@/platform/tauri/bindings';
import { MAX_ACTIVE_THUMBNAIL_REQUESTS } from '@/services/screenshotThumbnailQueueService';

import { ScreenshotSelectableImageGrid } from './ScreenshotSelectableImageGrid';

const ensure = vi.hoisted(() => vi.fn<(path: string) => Promise<string>>());
vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appEnsureScreenshotThumbnail: ensure }
}));
vi.mock('@/platform/tauri/assets', () => ({
    convertFileSrc: (file: string) => `thumb://${file}`,
    isTauri: () => false
}));
vi.mock('@/components/location/useLocationMetadata', () => ({
    useLocationMetadataBatch: () => new Map()
}));
vi.mock('react-i18next', async (original) => ({
    ...(await original<typeof import('react-i18next')>()),
    useTranslation: () => ({
        i18n: { language: 'en' },
        t: (key: string) => key
    })
}));

afterEach(cleanup);

it('loads the new viewport ahead of overscan after jumping through 176 results', async () => {
    const images: ScreenshotLibraryImage[] = Array.from(
        { length: 176 },
        (_, i) => ({
            path: `${i}.png`,
            fileName: `${i}.png`,
            folderPath: '',
            modifiedAt: 1,
            sizeBytes: 100,
            createdAt: null,
            width: null,
            height: null,
            worldId: null,
            worldName: 'Gallery',
            capturedAt: null,
            capturedAtMs: 1,
            metadata: null,
            error: null
        })
    );
    const gate = Promise.withResolvers<void>();
    ensure.mockImplementation(async (path) => {
        await gate.promise;
        return path + '.webp';
    });
    const { container } = render(
        <ScreenshotSelectableImageGrid
            images={images}
            density="standard"
            resetKey="test"
            initialScrollTop={0}
            hasSelection={false}
            selectedKeysSet={new Set()}
            onOpen={vi.fn()}
            onToggleSelect={vi.fn()}
        />
    );
    const grid = container.querySelector<HTMLElement>(
        '[tabindex="-1"].overflow-auto'
    )!;
    Object.defineProperties(grid, {
        clientWidth: { value: 744 },
        clientHeight: { value: 680 }
    });
    fireEvent.scroll(grid);
    expect(ensure).toHaveBeenCalledTimes(MAX_ACTIVE_THUMBNAIL_REQUESTS);
    // Three columns, four visible rows, with the upper row partly clipped.
    fireEvent.scroll(grid, { target: { scrollTop: 190 * 40 + 55 } });
    await act(async () => gate.resolve());
    const visible = images.slice(120, 132).map((image) => image.path);
    const calls = ensure.mock.calls.slice(MAX_ACTIVE_THUMBNAIL_REQUESTS).flat();
    expect(calls.slice(0, 12)).toEqual(visible);
    expect(calls).not.toContain('6.png');
    await waitFor(() => {
        for (const path of visible) {
            expect(
                container
                    .querySelector(`img[alt="${path}"]`)
                    ?.getAttribute('src')
            ).toBe(`thumb://${path}.webp`);
        }
    });
});
