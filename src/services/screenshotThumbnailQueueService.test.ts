import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    ensureScreenshotThumbnail: vi.fn<(path: string) => Promise<unknown>>()
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appEnsureScreenshotThumbnail: mocks.ensureScreenshotThumbnail
    }
}));

import {
    MAX_ACTIVE_THUMBNAIL_REQUESTS,
    requestScreenshotThumbnail
} from './screenshotThumbnailQueueService';

function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise;
        reject = rejectPromise;
    });
    return { promise, reject, resolve };
}

describe('screenshotThumbnailQueue', () => {
    beforeEach(() => {
        mocks.ensureScreenshotThumbnail.mockReset();
    });

    it('limits active requests and starts queued work in FIFO order', async () => {
        const limit = MAX_ACTIVE_THUMBNAIL_REQUESTS;
        const tasks = Array.from({ length: limit + 1 }, () =>
            deferred<string>()
        );
        tasks.forEach((task) =>
            mocks.ensureScreenshotThumbnail.mockReturnValueOnce(task.promise)
        );

        const requests = tasks.map((_, index) =>
            requestScreenshotThumbnail(`photo-${index}.png`)
        );

        // Only the first `limit` requests may start; the rest stay queued.
        expect(mocks.ensureScreenshotThumbnail).toHaveBeenCalledTimes(limit);
        expect(mocks.ensureScreenshotThumbnail).toHaveBeenNthCalledWith(
            limit,
            `photo-${limit - 1}.png`
        );

        tasks[0].resolve('first');
        await requests[0].promise;
        await vi.waitFor(() => {
            expect(mocks.ensureScreenshotThumbnail).toHaveBeenNthCalledWith(
                limit + 1,
                `photo-${limit}.png`
            );
        });

        tasks
            .slice(1)
            .forEach((task, index) => task.resolve(`photo-${index + 1}`));
        await Promise.all(requests.slice(1).map((request) => request.promise));
    });

    it('starts visible work before earlier overscan rows and limits prefetches', async () => {
        const gate = deferred<string>();
        mocks.ensureScreenshotThumbnail.mockReturnValue(gate.promise);
        const background = ['a', 'b', 'c', 'd'].map((path) =>
            requestScreenshotThumbnail(path, 'v1', true)
        );
        const visible = requestScreenshotThumbnail('visible');
        await Promise.resolve();
        expect(mocks.ensureScreenshotThumbnail.mock.calls.flat()).toEqual([
            'visible',
            'a'
        ]);

        const promoted = requestScreenshotThumbnail('d', 'v1');
        expect(promoted.promise).toBe(background[3].promise);
        expect(mocks.ensureScreenshotThumbnail).toHaveBeenLastCalledWith('d');
        gate.resolve('done');
        await Promise.all([visible, ...background].map((item) => item.promise));
        expect(mocks.ensureScreenshotThumbnail.mock.calls.flat()).toEqual([
            'visible',
            'a',
            'd',
            'b',
            'c'
        ]);
    });

    it('drops stale prefetches and keeps shared work when a visible subscriber leaves', async () => {
        const gate = deferred<string>();
        mocks.ensureScreenshotThumbnail.mockReturnValue(gate.promise);
        const active = Array.from(
            { length: MAX_ACTIVE_THUMBNAIL_REQUESTS },
            (_, i) => requestScreenshotThumbnail(`running-${i}`)
        );
        const stale = requestScreenshotThumbnail('stale', 1, true);
        const cancellation = expect(stale.promise).rejects.toThrow('cancelled');
        stale.cancel();
        const background = requestScreenshotThumbnail('shared', 1, true);
        const leaving = requestScreenshotThumbnail('shared', 1);
        leaving.cancel();
        leaving.cancel();
        const next = requestScreenshotThumbnail('new viewport');
        await cancellation;
        gate.resolve('done');
        await Promise.all(
            [...active, next, background].map((item) => item.promise)
        );
        expect(
            mocks.ensureScreenshotThumbnail.mock.calls.slice(active.length)
        ).toEqual([['new viewport'], ['shared']]);
    });

    it('coalesces subscribers for the same path without cancelling started work', async () => {
        const task = deferred<string>();
        mocks.ensureScreenshotThumbnail.mockReturnValue(task.promise);

        const first = requestScreenshotThumbnail('shared.png');
        const second = requestScreenshotThumbnail('shared.png');

        expect(second.promise).toBe(first.promise);
        expect(mocks.ensureScreenshotThumbnail).toHaveBeenCalledTimes(1);

        first.cancel();
        second.cancel();
        task.resolve('thumbnail');

        await expect(first.promise).resolves.toBe('thumbnail');
        await expect(second.promise).resolves.toBe('thumbnail');
    });

    it('only shares requests for the same version of a file', async () => {
        mocks.ensureScreenshotThumbnail
            .mockResolvedValueOnce('before')
            .mockResolvedValueOnce('after');
        const first = requestScreenshotThumbnail('same.png', '10:100');
        const second = requestScreenshotThumbnail('same.png', '11:100');
        const shared = requestScreenshotThumbnail('same.png', '11:100');

        expect(second.promise).toBe(shared.promise);
        expect(mocks.ensureScreenshotThumbnail).toHaveBeenCalledTimes(2);
        await expect(first.promise).resolves.toBe('before');
        await expect(second.promise).resolves.toBe('after');
    });

    it('rejects queued work after its last subscriber cancels', async () => {
        const limit = MAX_ACTIVE_THUMBNAIL_REQUESTS;
        const active = Array.from({ length: limit }, () => deferred<string>());
        active.forEach((task) =>
            mocks.ensureScreenshotThumbnail.mockReturnValueOnce(task.promise)
        );

        const activeRequests = active.map((_, index) =>
            requestScreenshotThumbnail(`active-${index}.png`)
        );
        const cancelled = requestScreenshotThumbnail('cancelled.png');
        const cancellation = expect(cancelled.promise).rejects.toThrow(
            'Thumbnail request cancelled.'
        );

        cancelled.cancel();
        await cancellation;

        active.forEach((task) => task.resolve('done'));
        await Promise.all(activeRequests.map((request) => request.promise));
        expect(mocks.ensureScreenshotThumbnail).not.toHaveBeenCalledWith(
            'cancelled.png'
        );
    });

    it('releases a concurrency slot after an active request fails', async () => {
        const limit = MAX_ACTIVE_THUMBNAIL_REQUESTS;
        const tasks = Array.from({ length: limit + 1 }, () =>
            deferred<string>()
        );
        tasks.forEach((task) =>
            mocks.ensureScreenshotThumbnail.mockReturnValueOnce(task.promise)
        );

        const requests = tasks.map((_, index) =>
            requestScreenshotThumbnail(`photo-${index}.png`)
        );
        const failure = expect(requests[0].promise).rejects.toThrow('failed');

        tasks[0].reject(new Error('failed'));
        await failure;
        await vi.waitFor(() => {
            expect(mocks.ensureScreenshotThumbnail).toHaveBeenNthCalledWith(
                limit + 1,
                `photo-${limit}.png`
            );
        });

        tasks.slice(1).forEach((task) => task.resolve('ok'));
        await Promise.all(requests.slice(1).map((request) => request.promise));
    });

    it('rejects empty paths without calling the repository', async () => {
        const request = requestScreenshotThumbnail('');

        await expect(request.promise).rejects.toThrow(
            'Screenshot path is empty.'
        );
        expect(mocks.ensureScreenshotThumbnail).not.toHaveBeenCalled();
    });
});
