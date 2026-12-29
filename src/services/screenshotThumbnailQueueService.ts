import { commands } from '@/platform/tauri/bindings';

export const MAX_ACTIVE_THUMBNAIL_REQUESTS = 6;
// Reserve capacity for new visible rows when prefetches hit the NAS.
const PREFETCH_LIMIT = 2;

interface ThumbnailTask extends PromiseWithResolvers<string> {
    key: string;
    path: string;
    subscribers: number;
    visibleSubscribers: number;
    started: boolean;
}

let activeRequests = 0;
const queue: ThumbnailTask[] = [];
const inFlight = new Map<string, ThumbnailTask>();

function runNextThumbnailRequest(allowPrefetch = true) {
    while (activeRequests < MAX_ACTIVE_THUMBNAIL_REQUESTS && queue.length) {
        const visible = queue.findIndex((task) => task.visibleSubscribers > 0);
        if (
            visible < 0 &&
            (!allowPrefetch || activeRequests >= PREFETCH_LIMIT)
        ) {
            return;
        }
        const [task] = queue.splice(Math.max(0, visible), 1);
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
    revision: string | number = '',
    prefetch = false
) {
    if (!path) {
        return {
            promise: Promise.reject(new Error('Screenshot path is empty.')),
            cancel: () => {}
        };
    }

    const key = JSON.stringify([path, revision]);
    let task = inFlight.get(key);
    if (!task) {
        task = {
            key,
            path,
            ...Promise.withResolvers<string>(),
            subscribers: 0,
            visibleSubscribers: 0,
            started: false
        };
        queue.push(task);
        inFlight.set(key, task);
    }
    task.subscribers += 1;
    if (prefetch) {
        // Let visible cards from this render subscribe before starting prefetches.
        queueMicrotask(runNextThumbnailRequest);
    } else {
        task.visibleSubscribers += 1;
        runNextThumbnailRequest(false);
    }
    let cancelled = false;
    return {
        promise: task.promise,
        cancel: () => {
            if (cancelled) return;
            cancelled = true;
            if (!prefetch) task.visibleSubscribers -= 1;
            cancelThumbnailRequest(task);
        }
    };
}

function cancelThumbnailRequest(task: ThumbnailTask) {
    task.subscribers -= 1;
    if (task.subscribers > 0 || task.started) {
        return;
    }
    inFlight.delete(task.key);
    queue.splice(queue.indexOf(task), 1);
    task.reject(new Error('Thumbnail request cancelled.'));
}
