// @vitest-environment jsdom

import {
    act,
    cleanup,
    render,
    screen,
    fireEvent,
    waitFor
} from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

const transform = vi.hoisted(() => ({
    resetTransform: vi.fn(),
    rotateClockwise: vi.fn(),
    zoomIn: vi.fn(),
    zoomOut: vi.fn()
}));

vi.mock('./useFullscreenImageTransform', () => ({
    useFullscreenImageTransform: () => ({
        viewerRef: { current: null },
        transformStyle: {},
        handleDoubleClick: vi.fn(),
        handlePointerDown: vi.fn(),
        handlePointerMove: vi.fn(),
        handlePointerUp: vi.fn(),
        handleWheel: vi.fn(),
        rotateCounterClockwise: vi.fn(),
        ...transform
    })
}));

import { commands } from '@/platform/tauri/bindings';

import * as download from './fullscreenImageDownload';
import { FullscreenImageViewer } from './FullscreenImageViewer';
import * as imageCache from './imageDecodeCache';

afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
    Object.values(transform).forEach((spy) => spy.mockReset());
});

function press(init: KeyboardEventInit) {
    const event = new KeyboardEvent('keydown', {
        bubbles: true,
        cancelable: true,
        ...init
    });
    act(() => {
        window.dispatchEvent(event);
    });
    return event;
}

describe('FullscreenImageViewer keyboard shortcuts', () => {
    it('handles bare zoom, rotate and reset keys', () => {
        render(
            <FullscreenImageViewer
                open
                url="https://example.test/image.png"
                onClose={() => {}}
            />
        );

        expect(press({ key: '=' }).defaultPrevented).toBe(true);
        press({ key: '+', shiftKey: true });
        press({ key: '-' });
        press({ key: 'r' });
        press({ key: '0' });

        expect(transform.zoomIn).toHaveBeenCalledTimes(2);
        expect(transform.zoomOut).toHaveBeenCalledOnce();
        expect(transform.rotateClockwise).toHaveBeenCalledOnce();
        expect(transform.resetTransform).toHaveBeenCalledOnce();
    });

    it('leaves Ctrl, Meta and Alt zoom and reset combinations and IME input to the browser', () => {
        render(
            <FullscreenImageViewer
                open
                url="https://example.test/image.png"
                onClose={() => {}}
            />
        );

        const ctrlZoom = press({ key: '=', ctrlKey: true });
        const ctrlZoomOut = press({ key: '-', ctrlKey: true });
        const metaReset = press({ key: '0', metaKey: true });
        const altZoom = press({ key: '=', altKey: true });
        press({ key: '=', isComposing: true });

        expect(ctrlZoom.defaultPrevented).toBe(false);
        expect(ctrlZoomOut.defaultPrevented).toBe(false);
        expect(metaReset.defaultPrevented).toBe(false);
        expect(altZoom.defaultPrevented).toBe(false);
        expect(transform.zoomIn).not.toHaveBeenCalled();
        expect(transform.zoomOut).not.toHaveBeenCalled();
        expect(transform.resetTransform).not.toHaveBeenCalled();
    });

    it('rotates on Ctrl+R and keeps the WebView reload accelerator from firing', () => {
        render(
            <FullscreenImageViewer
                open
                url="https://example.test/image.png"
                onClose={() => {}}
            />
        );

        const ctrlRotate = press({ key: 'r', ctrlKey: true });

        expect(ctrlRotate.defaultPrevented).toBe(true);
        expect(transform.rotateClockwise).toHaveBeenCalledOnce();
    });

    it('steps through images with the arrow keys only where a neighbour exists', () => {
        const onNavigatePrev = vi.fn();
        const onNavigateNext = vi.fn();
        render(
            <FullscreenImageViewer
                open
                url="https://example.test/image.png"
                navigation={{
                    canNavigatePrev: false,
                    canNavigateNext: true,
                    onNavigatePrev,
                    onNavigateNext
                }}
                onClose={() => {}}
            />
        );

        const left = press({ key: 'ArrowLeft' });
        const right = press({ key: 'ArrowRight' });
        press({ key: 'ArrowRight', shiftKey: true });

        expect(left.defaultPrevented).toBe(false);
        expect(right.defaultPrevented).toBe(true);
        expect(onNavigatePrev).not.toHaveBeenCalled();
        expect(onNavigateNext).toHaveBeenCalledOnce();
    });

    it('handles arrows before a dialog stops bubbling while respecting text entry and modifiers', () => {
        const next = vi.fn();
        render(
            <div role="dialog">
                <button onKeyDown={(event) => event.stopPropagation()}>
                    photo
                </button>
                <input />
                <FullscreenImageViewer
                    open
                    url="https://example.test/image.png"
                    navigation={{
                        canNavigatePrev: false,
                        canNavigateNext: true,
                        onNavigatePrev: vi.fn(),
                        onNavigateNext: next
                    }}
                    onClose={() => {}}
                />
            </div>
        );
        const arrow = (target: Element, options: KeyboardEventInit = {}) => {
            target.dispatchEvent(
                new KeyboardEvent('keydown', {
                    key: 'ArrowRight',
                    bubbles: true,
                    cancelable: true,
                    ...options
                })
            );
        };
        const button = screen.getByText('photo');
        arrow(button);
        expect(next).toHaveBeenCalledOnce();
        arrow(button, { ctrlKey: true });
        arrow(button, { isComposing: true });
        arrow(screen.getByRole('textbox', { hidden: true }));
        expect(next).toHaveBeenCalledOnce();
    });

    it('leaves the arrow keys alone without navigation', () => {
        render(
            <FullscreenImageViewer
                open
                url="https://example.test/image.png"
                onClose={() => {}}
            />
        );

        expect(press({ key: 'ArrowRight' }).defaultPrevented).toBe(false);
    });
});

it('opens immediately, skips intermediate originals during rapid paging and cancels on close', async () => {
    vi.useFakeTimers();
    const decode = vi
        .spyOn(imageCache, 'decodeImage')
        .mockResolvedValueOnce(undefined)
        .mockImplementation(() => new Promise(() => {}));
    const viewer = (open: boolean, url: string) => (
        <FullscreenImageViewer
            open={open}
            url={url}
            placeholderUrl={url + '.preview'}
            title="Photo"
            navigation={{
                canNavigatePrev: true,
                canNavigateNext: true,
                onNavigatePrev: vi.fn(),
                onNavigateNext: vi.fn()
            }}
            onClose={vi.fn()}
        />
    );
    const view = render(viewer(false, 'a.png'));
    expect(decode).not.toHaveBeenCalled();
    await act(async () => view.rerender(viewer(true, 'a.png')));
    expect(screen.getByAltText('Photo').getAttribute('src')).toBe('a.png');

    view.rerender(viewer(true, 'b.png'));
    expect(screen.getByAltText('Photo').getAttribute('src')).toBe(
        'b.png.preview'
    );
    act(() => {
        vi.advanceTimersByTime(60);
    });
    view.rerender(viewer(true, 'c.png'));
    expect(screen.getByAltText('Photo').getAttribute('src')).toBe(
        'c.png.preview'
    );
    act(() => {
        vi.advanceTimersByTime(60);
    });
    expect(decode.mock.calls).toEqual([['a.png']]);
    act(() => {
        vi.advanceTimersByTime(40);
    });
    expect(decode.mock.calls).toEqual([['a.png'], ['c.png']]);

    view.rerender(viewer(true, 'd.png'));
    view.rerender(viewer(false, 'd.png'));
    act(() => {
        vi.advanceTimersByTime(200);
    });
    expect(decode.mock.calls).toEqual([['a.png'], ['c.png']]);
});

it('exports an animated emoji alongside the original download', async () => {
    const read = vi
        .spyOn(download, 'getDownloadImageBase64')
        .mockResolvedValue('sheet');
    const encode = vi
        .spyOn(commands, 'appEmojiSpritesheetToGif')
        .mockResolvedValue('encoded');
    const save = vi
        .spyOn(commands, 'appSaveImageFile')
        .mockResolvedValue('emoji.gif');
    const props = {
        open: true,
        url: 'https://example.test/image/file_anim/1/128',
        onClose: vi.fn()
    };
    const { rerender } = render(<FullscreenImageViewer {...props} />);
    expect(screen.queryByLabelText('message.image.export_gif')).toBeNull();
    rerender(
        <FullscreenImageViewer
            {...props}
            emojiAnimation={{
                frames: 19,
                framesOverTime: 12,
                loopStyle: 'pingpong'
            }}
        />
    );
    fireEvent.click(screen.getByLabelText('message.image.export_gif'));
    await waitFor(() =>
        expect(save).toHaveBeenCalledWith('file_anim.gif', 'encoded')
    );
    expect(read).toHaveBeenCalledWith(
        expect.objectContaining({
            url: 'https://example.test/file/file_anim/1/file'
        })
    );
    expect(encode).toHaveBeenCalledWith('sheet', 19, 12, true);
    fireEvent.click(screen.getByLabelText('message.image.download'));
    await waitFor(() =>
        expect(save).toHaveBeenCalledWith('file_anim.png', 'sheet')
    );
    expect(encode).toHaveBeenCalledTimes(1);
});
