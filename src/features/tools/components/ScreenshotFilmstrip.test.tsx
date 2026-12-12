// @vitest-environment jsdom

import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import type { ScreenshotLibraryImage } from '@/platform/tauri/bindings';

import { ScreenshotFilmstrip } from './ScreenshotFilmstrip';

const mocks = vi.hoisted(() => ({
    request: vi.fn(() => ({
        promise: new Promise<string>(() => {}),
        cancel: vi.fn()
    }))
}));
vi.mock('@/services/screenshotThumbnailQueueService', () => ({
    requestScreenshotThumbnail: mocks.request
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({ t: (key: string) => key })
}));

const originalScroll = HTMLElement.prototype.scrollIntoView;

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    HTMLElement.prototype.scrollIntoView = originalScroll;
});

it('keeps a scrollable filmstrip but only queues the current and nearby items', () => {
    let notify!: IntersectionObserverCallback;
    const disconnect = vi.fn();
    vi.stubGlobal(
        'IntersectionObserver',
        class {
            constructor(callback: IntersectionObserverCallback) {
                notify = callback;
            }
            observe() {}
            disconnect = disconnect;
        }
    );
    const images: ScreenshotLibraryImage[] = Array.from(
        { length: 3000 },
        (_, index) => ({
            path: `${index}.png`,
            folderPath: '',
            fileName: `${index}.png`,
            sizeBytes: 32_000_000,
            modifiedAt: 1,
            createdAt: null,
            width: 7680,
            height: 4320,
            worldId: null,
            worldName: null,
            capturedAt: null,
            capturedAtMs: 0,
            metadata: null,
            error: null
        })
    );
    const onSelect = vi.fn();
    const scrollIntoView = vi.fn();
    HTMLElement.prototype.scrollIntoView = scrollIntoView;
    const { container, rerender, unmount } = render(
        <ScreenshotFilmstrip
            images={images}
            currentPath="500.png"
            onSelect={onSelect}
        />
    );
    expect(container.querySelectorAll('[data-path]')).toHaveLength(120);
    expect(scrollIntoView).toHaveBeenLastCalledWith(
        expect.objectContaining({ behavior: 'instant' })
    );
    expect(mocks.request).toHaveBeenCalledExactlyOnceWith(
        '500.png',
        '1:32000000'
    );

    const neighbor = container.querySelector('[data-path="501.png"]')!;
    const updateVisibility = (isIntersecting: boolean) =>
        act(() =>
            notify(
                [
                    {
                        isIntersecting,
                        target: neighbor
                    } as IntersectionObserverEntry
                ],
                {} as IntersectionObserver
            )
        );
    updateVisibility(true);
    expect(mocks.request).toHaveBeenCalledTimes(2);
    expect(mocks.request).toHaveBeenLastCalledWith('501.png', '1:32000000');
    fireEvent.click(neighbor);
    expect(onSelect).toHaveBeenCalledWith('501.png');

    updateVisibility(false);
    expect(mocks.request.mock.results[1].value.cancel).toHaveBeenCalledOnce();
    expect(mocks.request.mock.results[0].value.cancel).not.toHaveBeenCalled();
    rerender(
        <ScreenshotFilmstrip
            images={images}
            currentPath="501.png"
            onSelect={onSelect}
        />
    );
    expect(scrollIntoView).toHaveBeenLastCalledWith(
        expect.objectContaining({ behavior: 'smooth' })
    );
    unmount();
    expect(disconnect).toHaveBeenCalledOnce();
});
