// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import type { ComponentProps } from 'react';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { useRuntimeStore } from '@/state/runtimeStore';

import type { ScreenshotDetailViewer } from './components/ScreenshotDetailViewer';
import type { ScreenshotGalleryView } from './components/ScreenshotGalleryView';
import type { ScreenshotSearchControls } from './components/ScreenshotMetadataSections';
import type { ScreenshotSearchResultsView } from './components/ScreenshotSearchResultsView';
import { ScreenshotMetadataPage } from './ScreenshotMetadataPage';

const mocks = vi.hoisted(() => ({
    avatars: vi.fn(),
    query: vi.fn(),
    confirm: vi.fn(),
    exportZip: vi.fn(),
    getFile: vi.fn(),
    translate: (key: string) => key
}));

vi.mock('react-i18next', async (importOriginal) => ({
    ...(await importOriginal<typeof import('react-i18next')>()),
    useTranslation: () => ({ t: mocks.translate, i18n: { language: 'en' } })
}));
vi.mock('@/repositories/configRepository', () => ({
    default: { getString: async () => '', setString: async () => {} }
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appGetFileBase64: mocks.getFile,
        appEnsureScreenshotDetailPreview: async (path: string) =>
            path + '.webp',
        appGetScreenshotAvatars: mocks.avatars,
        appGetScreenshotPeople: async () => [],
        appGetScreenshotWorlds: async () => [],
        appQueryScreenshots: mocks.query,
        appGetFavoriteScreenshots: async () => ({ images: [], paths: [] }),
        appGetScreenshotFolderTree: async () => ({ rootPath: '', folders: [] }),
        appGetScreenshotFolderImages: async () => []
    }
}));
vi.mock('@/services/screenshotLibraryScanService', () => ({
    getCurrentScreenshotLibraryScanStatus: async () => ({ running: true }),
    subscribeScreenshotLibraryScanStatus: () => () => {}
}));
vi.mock('@/state/modalStore', () => ({ useModalStore: () => mocks.confirm }));
vi.mock('@/components/file-drop/useFileDropTarget', () => ({
    useFileDropTarget: () => false
}));
vi.mock('@/components/media/FullscreenImageViewer', () => ({
    FullscreenImageViewer: () => null
}));
vi.mock('@/components/layout/ToolPageHeader', () => ({
    ToolPageHeader: ({ actions }: { actions: import('react').ReactNode }) =>
        actions
}));
vi.mock('./useScreenshotZipExport', () => ({
    useScreenshotZipExport: () => ({ exportScreenshots: mocks.exportZip })
}));
vi.mock('@/platform/tauri/assets', () => ({
    convertFileSrc: (path: string) => path,
    isTauri: () => false
}));
vi.mock('@/repositories/mediaFileRepository', () => ({
    default: {
        getScreenshotMetadata: async (path: string) => ({ sourceFile: path }),
        getExtraScreenshotData: async (path: string) => ({
            filePath: path,
            fileSizeBytes: 123
        })
    }
}));
vi.mock('./components/ScreenshotDetailViewer', () => ({
    ScreenshotDetailViewer: ({
        metadata,
        onUpload
    }: ComponentProps<typeof ScreenshotDetailViewer>) =>
        metadata && <button onClick={onUpload}>Upload</button>
}));
vi.mock('./components/ScreenshotGalleryView', () => ({
    ScreenshotGalleryView: ({
        albums,
        onExportSelection
    }: ComponentProps<typeof ScreenshotGalleryView>) => (
        <>
            {albums.avatars.map((avatar) => (
                <button
                    key={avatar.id}
                    onClick={() => albums.onOpen('avatar', avatar)}
                >
                    {avatar.id}
                </button>
            ))}
            <button onClick={() => onExportSelection(['one.png'], false)}>
                Export
            </button>
        </>
    )
}));
vi.mock('./components/ScreenshotMetadataSections', () => ({
    ScreenshotSearchResultBar: () => null,
    ScreenshotSearchControls: ({
        scope,
        draft,
        onDraftChange,
        onScopeChange
    }: ComponentProps<typeof ScreenshotSearchControls>) => (
        <>
            <span>{scope.personLabel?.name}</span>
            <input
                value={draft}
                onChange={(event) => onDraftChange(event.target.value)}
            />
            <button onClick={() => onScopeChange([], ['wrld_one'])}>
                Select world
            </button>
        </>
    )
}));
vi.mock('./components/ScreenshotSearchResultsView', () => ({
    ScreenshotSearchResultsView: ({
        rows
    }: ComponentProps<typeof ScreenshotSearchResultsView>) => (
        <output>{rows.map((row) => row.filePath).join(',')}</output>
    )
}));

function showGallery(client = new QueryClient(), route = '/') {
    return render(
        <QueryClientProvider client={client}>
            <MemoryRouter initialEntries={[route]}>
                <ScreenshotMetadataPage />
            </MemoryRouter>
        </QueryClientProvider>
    );
}

beforeEach(() => {
    vi.clearAllMocks();
    useRuntimeStore.setState((state) => ({
        auth: { ...state.auth, currentUserSnapshot: { $isVRCPlus: true } },
        hostCapabilities: {
            ...state.hostCapabilities,
            screenshotCache: { supported: true, enabled: true, available: true }
        }
    }));
    mocks.avatars.mockResolvedValue([{ id: 'avtr_first' }]);
    mocks.query.mockResolvedValue({ images: [{ path: 'one.png' }] });
});

afterEach(cleanup);

it('replaces previous filters with one profile and consumes the link without a duplicate history entry', async () => {
    const router = createMemoryRouter([
        { path: '/', element: <div>Source</div> },
        { path: '/photos', element: <ScreenshotMetadataPage /> }
    ]);
    render(
        <QueryClientProvider client={new QueryClient()}>
            <RouterProvider router={router} />
        </QueryClientProvider>
    );
    await act(() => router.navigate('/photos'));
    fireEvent.click(await screen.findByText('avtr_first'));
    await screen.findByText('one.png');
    fireEvent.click(screen.getByText('Select world'));
    fireEvent.change(screen.getByRole('textbox'), {
        target: { value: 'old draft' }
    });
    mocks.query.mockResolvedValue({ images: [{ path: 'profile.png' }] });
    const filter = JSON.stringify({ people: ['usr_alex'] });
    await act(() =>
        router.navigate('/photos?' + new URLSearchParams({ filter }), {
            state: { screenshotPersonName: 'Alex' }
        })
    );
    await screen.findByText('profile.png');
    expect(screen.getByText('Alex')).toBeTruthy();
    expect(screen.getByDisplayValue('')).toBeTruthy();
    expect(mocks.query).toHaveBeenLastCalledWith({
        people: ['usr_alex'],
        peopleMatch: 'all',
        worldIds: [],
        fromMs: null,
        toMs: null,
        text: ''
    });
    expect(router.state.location.search).toBe('');
    await act(() => router.navigate(-1));
    expect(router.state.location.search).toBe('');
    await act(() => router.navigate(-1));
    expect(screen.getByText('Source')).toBeTruthy();
});

it('refreshes the committed album after a burst and drops its text when selecting a world', async () => {
    showGallery();
    fireEvent.click(await screen.findByText('avtr_first'));
    await screen.findByText('one.png');
    fireEvent.change(screen.getByRole('textbox'), {
        target: { value: 'new world' }
    });
    mocks.query.mockResolvedValue({
        images: [{ path: 'one.png' }, { path: 'two.png' }]
    });
    act(() => {
        const runtime = useRuntimeStore.getState();
        const revision = runtime.gameState.screenshotRevision;
        runtime.setGameState({ screenshotRevision: revision + 1 });
        runtime.setGameState({ screenshotRevision: revision + 2 });
    });
    await screen.findByText('one.png,two.png');
    expect(mocks.query).toHaveBeenLastCalledWith(
        expect.objectContaining({ text: 'avtr_first' })
    );
    expect(screen.getByDisplayValue('new world')).toBeTruthy();
    fireEvent.click(screen.getByText('Select world'));
    expect(mocks.query).toHaveBeenLastCalledWith(
        expect.objectContaining({ text: '', worldIds: ['wrld_one'] })
    );
    await waitFor(() => expect(screen.getByDisplayValue('')).toBeTruthy());
});

it('reloads albums on immediate remount with the same query client', async () => {
    const client = new QueryClient();
    const page = showGallery(client);
    await screen.findByText('avtr_first');
    page.unmount();
    mocks.avatars.mockResolvedValue([{ id: 'avtr_second' }]);
    showGallery(client);
    await screen.findByText('avtr_second');
});

it('does not export original files when the metadata warning is declined', async () => {
    mocks.confirm.mockResolvedValue({ ok: false });
    showGallery();
    await screen.findByText('avtr_first');
    await act(async () => {
        fireEvent.click(screen.getByText('Export'));
    });
    expect(mocks.confirm).toHaveBeenCalledWith(
        expect.objectContaining({
            description: 'dialog.screenshot_metadata.original_metadata_warning'
        })
    );
    expect(mocks.exportZip).not.toHaveBeenCalled();
});

it('does not read the original for upload before the user accepts the warning', async () => {
    mocks.confirm.mockResolvedValue({ ok: false });
    showGallery(undefined, '/?path=one.png');
    const upload = await screen.findByText('Upload');
    await act(async () => {
        fireEvent.click(upload);
    });
    expect(mocks.confirm).toHaveBeenCalledWith(
        expect.objectContaining({
            description: 'dialog.screenshot_metadata.original_metadata_warning'
        })
    );
    expect(mocks.getFile).not.toHaveBeenCalled();
});
