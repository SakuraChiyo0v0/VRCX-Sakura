// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { useRuntimeStore } from '@/state/runtimeStore';

import { SharedGalleryDialog } from './SharedGalleryDialog';

const api = vi.hoisted(() => ({
    appGalleryLibraries: vi.fn(),
    appGalleryPage: vi.fn(),
    appGalleryMount: vi.fn(),
    appGalleryBytes: vi.fn()
}));
vi.mock('@/platform/tauri/bindings', async (importOriginal) => ({
    ...(await importOriginal<typeof import('@/platform/tauri/bindings')>()),
    commands: api
}));
const scope = 'dialog.screenshot_metadata.shared_gallery.';
const library = {
    id: 'library',
    workspace: 'space',
    count: 25,
    mounted: false
};
const rows = Array.from({ length: 25 }, (_, i) => ({
    sha: 'hash' + i,
    worldName: 'World ' + i,
    worldId: 'wrld_abcdef',
    players: [],
    capturedMs: '1000',
    format: 'png',
    width: 800,
    height: 600
}));
function open() {
    useRuntimeStore
        .getState()
        .setAuthBootstrap({ currentUserId: 'usr_reader' });
    render(
        <QueryClientProvider client={new QueryClient()}>
            <SharedGalleryDialog onClose={vi.fn()} />
        </QueryClientProvider>
    );
}
afterEach(() => {
    cleanup();
    useRuntimeStore.getState().resetRuntimeState();
    vi.resetAllMocks();
});
it('pages by time and hash without requesting files before a mount is selected', async () => {
    api.appGalleryLibraries.mockResolvedValue([library]);
    api.appGalleryPage
        .mockResolvedValueOnce(rows)
        .mockResolvedValueOnce(rows.slice(24));
    open();
    await screen.findByText('World 0');
    expect(screen.queryByText('World 24')).toBeNull();
    fireEvent.click(screen.getByText(scope + 'next'));
    await screen.findByText('World 24');
    expect(api.appGalleryPage).toHaveBeenLastCalledWith(
        'usr_reader',
        expect.objectContaining({ before: ['1000', 'hash23'] })
    );
    expect(api.appGalleryBytes).not.toHaveBeenCalled();
});
it('retains metadata if files are offline and requests originals only on selection', async () => {
    api.appGalleryLibraries.mockResolvedValue([{ ...library, mounted: true }]);
    api.appGalleryPage.mockResolvedValue(rows.slice(0, 1));
    api.appGalleryBytes.mockRejectedValue(new Error('offline'));
    open();
    await screen.findByText(scope + 'offline');
    expect(api.appGalleryBytes).toHaveBeenCalledWith(
        'usr_reader',
        'space',
        'library',
        'hash0',
        true
    );
    fireEvent.click(screen.getByText('World 0'));
    await waitFor(() =>
        expect(api.appGalleryBytes).toHaveBeenLastCalledWith(
            'usr_reader',
            'space',
            'library',
            'hash0',
            false
        )
    );
    fireEvent.click(screen.getByText(scope + 'world'));
    await waitFor(() =>
        expect(api.appGalleryPage).toHaveBeenLastCalledWith(
            'usr_reader',
            expect.objectContaining({ world: 'wrld_abcdef', before: null })
        )
    );
});
