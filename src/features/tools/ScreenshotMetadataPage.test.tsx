// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, expect, it, vi } from 'vitest';

import { clearDecodedImagesForTest } from '@/components/media/imageDecodeCache';
import { commands } from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';

import { ScreenshotMetadataPage } from './ScreenshotMetadataPage';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appCopyImageToClipboard: vi.fn(),
        appGetScreenshotExternalDirectories: async () => [],
        appGetFavoriteScreenshots: async () => ({
            images: [],
            paths: [],
            missingCount: 0
        }),
        appEnsureScreenshotDetailPreview: async (path: string) =>
            path + '.webp',
        appGetScreenshotMetadata: vi.fn(async (sourceFile: string) =>
            JSON.stringify({ sourceFile })
        ),
        appGetExtraScreenshotData: vi.fn(async (filePath: string) =>
            JSON.stringify({
                filePath,
                previousFilePath: '/other/e.png',
                previousFolderPath: '/other'
            })
        )
    }
}));
vi.mock('@/platform/tauri/assets', () => ({
    convertFileSrc: (path: string, scheme: string) => scheme + ':' + path
}));
vi.mock('@/repositories/configRepository', () => ({
    default: { getString: async () => 'grid' }
}));
vi.mock('@/services/toastService', () => ({ toast: { add: vi.fn() } }));
vi.mock('@/components/file-drop/useFileDropTarget', () => ({
    useFileDropTarget: () => false
}));
vi.mock('./components/ScreenshotFilmstrip', () => ({
    ScreenshotFilmstrip: () => null
}));
vi.mock('./components/ScreenshotMetadataSections', () => ({
    ScreenshotSearchResultBar: () => null,
    ScreenshotSearchControls: () => null
}));
vi.mock('./useScreenshotSearchFacets', () => ({
    useScreenshotSearchFacets: () => ({
        peopleFacets: [],
        worldFacets: [],
        avatars: {}
    })
}));
vi.mock('./useScreenshotGalleryController', () => {
    const visibleGalleryImages = ['a', 'b', 'c', 'd'].map((name, i) => ({
        path: '/photos/' + name + '.png',
        fileName: name + '.png',
        width: 7680,
        height: 4320,
        modifiedAt: 100 - i,
        sizeBytes: 32_000_000,
        metadata: { world: { name: 'Indexed ' + name } }
    }));
    return {
        useScreenshotGalleryController: ({
            routeFolder
        }: {
            routeFolder: string;
        }) => ({
            visibleGalleryImages,
            selectedGalleryFolder: routeFolder
        })
    };
});

function openPhoto(name: string) {
    useRuntimeStore.setState(({ hostCapabilities }) => ({
        hostCapabilities: {
            ...hostCapabilities,
            screenshotCache: { supported: true, enabled: true, available: true }
        }
    }));
    const decoded = vi.fn();
    Object.defineProperty(HTMLImageElement.prototype, 'decode', {
        configurable: true,
        async value(this: HTMLImageElement) {
            decoded(this.getAttribute('src'));
        }
    });
    render(
        <MemoryRouter
            initialEntries={['/?folder=/photos&path=/photos/' + name + '.png']}
        >
            <ScreenshotMetadataPage />
        </MemoryRouter>
    );
    return decoded;
}

afterEach(() => {
    cleanup();
    useRuntimeStore.setState(useRuntimeStore.getInitialState());
    Reflect.deleteProperty(HTMLImageElement.prototype, 'decode');
    clearDecodedImagesForTest();
    vi.clearAllMocks();
});

it('uses indexed metadata and only decodes previews when paging within a folder', async () => {
    const decoded = openPhoto('b');
    expect(screen.getByText('Indexed b')).toBeTruthy();
    expect(screen.getByText(/7680x4320/)).toBeTruthy();
    expect((await screen.findByAltText('b.png')).getAttribute('src')).toBe(
        'vrcx-0-thumb:/photos/b.png.webp'
    );

    fireEvent.keyDown(window, { key: 'ArrowRight' });
    expect(await screen.findByText('Indexed c')).toBeTruthy();
    expect((await screen.findByAltText('c.png')).getAttribute('src')).toBe(
        'vrcx-0-thumb:/photos/c.png.webp'
    );
    expect(commands.appGetScreenshotMetadata).not.toHaveBeenCalled();
    expect(commands.appGetExtraScreenshotData).not.toHaveBeenCalled();
    expect(decoded).toHaveBeenCalledWith('vrcx-0-thumb:/photos/c.png.webp');
    for (const [url] of decoded.mock.calls) {
        expect(url).toMatch(/^vrcx-0-thumb:/);
    }
});

it('uses backend neighbors at the folder boundary and never copies stale metadata while paging', async () => {
    openPhoto('d');
    await screen.findByAltText('d.png');
    expect(commands.appGetExtraScreenshotData).toHaveBeenCalledExactlyOnceWith(
        '/photos/d.png',
        true
    );
    const next = Promise.withResolvers<string>();
    vi.mocked(commands.appGetScreenshotMetadata).mockReturnValueOnce(
        next.promise
    );
    fireEvent.keyDown(window, { key: 'ArrowRight' });
    await waitFor(() =>
        expect(commands.appGetScreenshotMetadata).toHaveBeenLastCalledWith(
            '/other/e.png'
        )
    );
    fireEvent.keyDown(window, { key: 'c', ctrlKey: true });
    expect(commands.appCopyImageToClipboard).not.toHaveBeenCalled();

    await act(async () =>
        next.resolve(JSON.stringify({ sourceFile: '/other/e.png' }))
    );
    await screen.findByAltText('e.png');
    fireEvent.keyDown(window, { key: 'c', ctrlKey: true });
    expect(commands.appCopyImageToClipboard).toHaveBeenCalledExactlyOnceWith(
        '/other/e.png'
    );
});

it('ignores a late boundary lookup after navigating back to an indexed photo', async () => {
    const old = Promise.withResolvers<string>();
    vi.mocked(commands.appGetScreenshotMetadata).mockReturnValueOnce(
        old.promise
    );
    openPhoto('d');
    expect(commands.appGetScreenshotMetadata).toHaveBeenCalledWith(
        '/photos/d.png'
    );
    fireEvent.keyDown(window, { key: 'ArrowLeft' });
    await screen.findByText('Indexed c');
    await act(async () =>
        old.resolve(JSON.stringify({ sourceFile: '/photos/d.png' }))
    );

    expect(commands.appGetExtraScreenshotData).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: 'c', ctrlKey: true });
    expect(commands.appCopyImageToClipboard).toHaveBeenCalledExactlyOnceWith(
        '/photos/c.png'
    );
});
