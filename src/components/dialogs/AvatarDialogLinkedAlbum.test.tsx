// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import type { ComponentProps } from 'react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { hasOpenDialogOutside } from '@/components/keyboard/keyboardShortcutGuards';
import type { FullscreenImageViewer } from '@/components/media/FullscreenImageViewer';
import { handleScreenshotLibraryScanStatusEvent } from '@/services/screenshotLibraryScanService';
import { useRuntimeStore } from '@/state/runtimeStore';

import { AvatarDialogTabbedView } from './AvatarDialogTabbedView';
import type { DialogScreenshotGrid } from './DialogScreenshotGrid';

const mocks = vi.hoisted(() => ({
    query: vi.fn(),
    status: vi.fn(),
    scan: vi.fn(),
    t: (key: string) => key
}));
vi.mock('react-i18next', async (original) => ({
    ...(await original<typeof import('react-i18next')>()),
    useTranslation: () => ({ t: mocks.t, i18n: { language: 'en' } })
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appQueryScreenshots: mocks.query,
        appGetScreenshotLibraryStatus: mocks.status,
        appStartScreenshotLibraryScan: mocks.scan
    }
}));
vi.mock('@/platform/tauri/assets', () => ({
    convertFileSrc: (path: string) => path,
    isTauri: () => false
}));
vi.mock('./avatar-dialog/components/AvatarDialogHeaderActions', () => ({
    AvatarDialogHeaderActions: () => null
}));
vi.mock('./DialogScreenshotGrid', () => ({
    DialogScreenshotGrid: ({
        screenshots,
        onOpenScreenshot
    }: ComponentProps<typeof DialogScreenshotGrid>) => (
        <>
            {screenshots.map((image) => (
                <button
                    key={image.path}
                    onClick={() => onOpenScreenshot?.(image.path)}
                >
                    {image.path}
                </button>
            ))}
        </>
    )
}));
vi.mock('@/components/media/FullscreenImageViewer', () => ({
    FullscreenImageViewer: ({
        sourcePath,
        navigation,
        onClose
    }: ComponentProps<typeof FullscreenImageViewer>) => (
        <div role="dialog">
            {sourcePath}
            <button
                disabled={!navigation?.canNavigatePrev}
                onClick={navigation?.onNavigatePrev}
            >
                prev
            </button>
            <button
                disabled={!navigation?.canNavigateNext}
                onClick={navigation?.onNavigateNext}
            >
                next
            </button>
            <button onClick={onClose}>close</button>
        </div>
    )
}));

const id = 'avtr_12345678-1234-1234-1234-1234567890ab';
const initial = useRuntimeStore.getState();
const idle = {
    running: false,
    lastScanAt: '2026-12-10',
    scanned: 0,
    indexed: 0,
    changed: 0,
    skipped: 0,
    deleted: 0,
    error: null
};
const photos = (...paths: string[]) => ({
    images: paths.map((path) => ({
        path,
        fileName: path,
        modifiedAt: 1,
        sizeBytes: 5
    }))
});

function view(avatarId = id, activeTab = 'screenshots') {
    const props = {
        activeTab,
        avatar: {
            id: avatarId,
            tags: [],
            gallery: [],
            galleryImages: [],
            unityPackages: []
        },
        avatarView: {
            memo: '',
            actionStatus: 'idle',
            galleryStatus: 'ready',
            canManageAvatar: true
        },
        avatarControls: {},
        imageUrl: '',
        onActiveTabChange: vi.fn()
    } as unknown as ComponentProps<typeof AvatarDialogTabbedView>;
    return (
        <MemoryRouter>
            <AvatarDialogTabbedView {...props} />
        </MemoryRouter>
    );
}

function setAvailable(available: boolean) {
    useRuntimeStore.setState({
        hostCapabilities: {
            ...initial.hostCapabilities,
            screenshotCache: {
                ...initial.hostCapabilities.screenshotCache,
                available
            }
        }
    });
}
function newPhoto() {
    useRuntimeStore.setState((s) => ({
        gameState: {
            ...s.gameState,
            screenshotRevision: s.gameState.screenshotRevision + 1
        }
    }));
}

beforeEach(() => {
    setAvailable(true);
    mocks.status.mockResolvedValue(idle);
    mocks.scan.mockResolvedValue(idle);
    mocks.query.mockResolvedValue(photos());
});
afterEach(() => {
    cleanup();
    useRuntimeStore.setState(initial);
    vi.resetAllMocks();
    vi.restoreAllMocks();
});

it('keeps the online gallery independent and only queries a valid avatar on the local tab', async () => {
    setAvailable(false);
    const page = render(view(id, 'gallery'));
    const linked = () =>
        screen.queryByRole('tab', { name: 'dialog.avatar.info.linked_album' });
    expect(linked()).toBeNull();
    expect(screen.getByText('dialog.screenshot_metadata.upload')).toBeTruthy();
    act(() => setAvailable(true));
    page.rerender(view('avtr_partial', 'gallery'));
    expect(linked()).toBeNull();
    page.rerender(view(id, 'gallery'));
    expect(linked()).toBeTruthy();
    expect(mocks.query).not.toHaveBeenCalled();
    page.rerender(view(id.toUpperCase()));
    await screen.findByText('dialog.avatar.info.linked_album_empty');
    expect(mocks.query).toHaveBeenCalledExactlyOnceWith({ text: id });
    expect(mocks.scan).not.toHaveBeenCalled();
});

it('ignores a stale query completing after the initial scan', async () => {
    let resolveOld!: (value: ReturnType<typeof photos>) => void;
    mocks.status.mockResolvedValue({ ...idle, lastScanAt: null });
    mocks.scan.mockResolvedValue({ ...idle, running: true });
    mocks.query
        .mockReturnValueOnce(
            new Promise((resolve) => {
                resolveOld = resolve;
            })
        )
        .mockResolvedValue(photos('fresh'));
    render(view());
    await waitFor(() =>
        expect(mocks.scan).toHaveBeenCalledExactlyOnceWith(false)
    );
    act(() => handleScreenshotLibraryScanStatusEvent(idle));
    await screen.findByText('fresh');
    await act(async () => resolveOld(photos('stale')));
    expect(screen.queryByText('stale')).toBeNull();
});

it('discards late responses for a different model', async () => {
    let finish!: (value: ReturnType<typeof photos>) => void;
    mocks.query
        .mockReturnValueOnce(
            new Promise((resolve) => {
                finish = resolve;
            })
        )
        .mockResolvedValue(photos('second'));
    const page = render(view());
    page.rerender(view(id.replace('12345678', '88888888')));
    await screen.findByText('second');
    await act(async () => finish(photos('first')));
    expect(screen.queryByText('first')).toBeNull();
});

it('preserves the preview by path on insertion and limits navigation to this result', async () => {
    mocks.query.mockResolvedValue(photos('a', 'b'));
    render(view());
    fireEvent.click(await screen.findByText('a'));
    expect(screen.getByText('prev').hasAttribute('disabled')).toBe(true);
    fireEvent.click(screen.getByText('next'));
    expect(screen.getByText('next').hasAttribute('disabled')).toBe(true);
    mocks.query.mockResolvedValue(photos('new', 'a', 'b'));
    act(() => {
        newPhoto();
        newPhoto();
    });
    await screen.findByText('new');
    expect(mocks.query).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('dialog').textContent).toMatch(/^b/);
    fireEvent.click(screen.getByText('prev'));
    expect(screen.getByRole('dialog').textContent).toMatch(/^a/);
    fireEvent.click(screen.getByText('close'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByText('new')).toBeTruthy();
});

it('offers a retry on errors and retains photos when a rescan fails', async () => {
    mocks.query
        .mockRejectedValueOnce(Error('read'))
        .mockResolvedValue(photos('cached'));
    render(view());
    await screen.findByText('dialog.screenshot_metadata.gallery_load_failed');
    expect(
        screen.queryByText('dialog.avatar.info.linked_album_empty')
    ).toBeNull();
    mocks.scan.mockRejectedValueOnce(Error('scan'));
    const retry = () =>
        fireEvent.click(
            screen.getByRole('button', { name: 'common.actions.refresh' })
        );
    retry();
    await screen.findByText('dialog.screenshot_metadata.scan_failed');
    expect(screen.getByText('cached')).toBeTruthy();
    retry();
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
    expect(mocks.scan).toHaveBeenCalledTimes(2);
});

it('allows paging in a nested viewer but blocks it behind another modal', () => {
    const page = render(
        <>
            <div role="dialog" data-nested-dialog-open="" />
            <div role="dialog" data-nested="">
                <span>photo</span>
            </div>
        </>
    );
    vi.spyOn(Element.prototype, 'getClientRects').mockReturnValue([
        new DOMRect()
    ] as unknown as DOMRectList);
    const owner = screen.getByText('photo');
    expect(hasOpenDialogOutside(owner)).toBe(false);
    expect(hasOpenDialogOutside(null)).toBe(true);
    const overlay = document.createElement('div');
    overlay.setAttribute('role', 'alertdialog');
    page.container.appendChild(overlay);
    expect(hasOpenDialogOutside(owner)).toBe(true);
});
