import { commands } from '@/platform/tauri/bindings';

// Keeps the backend decode slots busy. Extra requests simply wait on the
// backend limiter, so a higher ceiling here never over-subscribes decoding.
export const MAX_ACTIVE_THUMBNAIL_REQUESTS = 6;

interface ThumbnailTask {
    key: string;
    path: string;
    resolve: ((value: string | PromiseLike<string>) => void) | null;
    reject: ((reason?: unknown) => void) | null;
    promise: Promise<string> | null;
    subscribers: number;
    started: boolean;
    cancelled: boolean;
}

let activeRequests = 0;
const queue: ThumbnailTask[] = [];
const inFlight = new Map<string, ThumbnailTask>();

function runNextThumbnailRequest() {
    while (activeRequests < MAX_ACTIVE_THUMBNAIL_REQUESTS && queue.length) {
        const task = queue.shift();
        if (!task) {
            continue;
        }
        task.started = true;
        activeRequests += 1;
        commands
            .appEnsureScreenshotThumbnail(task.path)
            .then(task.resolve, task.reject)
            .finally(() => {
                activeRequests -= 1;
                inFlight.delete(task.key);
                runNextThumbnailRequest();
            });
    }
}

export function requestScreenshotThumbnail(
    path: string,
    revision: string | number = ''
) {
    if (!path) {
        return {
            promise: Promise.reject(new Error('Screenshot path is empty.')),
            cancel: () => {}
        };
    }

    const key = JSON.stringify([path, revision]);
    const existing = inFlight.get(key);
    if (existing && existing.promise) {
        existing.subscribers += 1;
        return {
            promise: existing.promise,
            cancel: () => cancelThumbnailRequest(existing)
        };
    }

    const task: ThumbnailTask = {
        key,
        path,
        resolve: null,
        reject: null,
        promise: null,
        subscribers: 1,
        started: false,
        cancelled: false
    };
    const promise = new Promise<string>((resolve, reject) => {
        task.resolve = resolve;
        task.reject = reject;
        queue.push(task);
        runNextThumbnailRequest();
    });
    task.promise = promise;
    inFlight.set(key, task);
    return {
        promise,
        cancel: () => cancelThumbnailRequest(task)
    };
}

function cancelThumbnailRequest(task: ThumbnailTask) {
    if (!task || task.cancelled) {
        return;
    }
    task.subscribers -= 1;
    if (task.subscribers > 0 || task.started) {
        return;
    }
    task.cancelled = true;
    inFlight.delete(task.key);
    queue.splice(queue.indexOf(task), 1);
    if (typeof task.reject === 'function') {
        task.reject(new Error('Thumbnail request cancelled.'));
    }
}
