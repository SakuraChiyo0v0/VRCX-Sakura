import { useEffect, useRef, useState } from 'react';

import { decodeImage } from '@/components/media/imageDecodeCache';
import { convertFileSrc } from '@/platform/tauri/assets';
import { commands } from '@/platform/tauri/bindings';

const SETTLE_MS = 60;
const PREFETCH_MS = 300;
const MAX_ACTIVE = 2;
const MAX_RECENT = 24;
const REUSE_MS = 30_000;

type Target = { path: string; revision: string };

function createPreviewLoader() {
    const pending = new Map<string, Promise<string | undefined>>();
    const recent = new Map<string, { url: string; expires: number }>();

    async function load(path: string, key: string, remember: boolean) {
        try {
            const file = await commands.appEnsureScreenshotDetailPreview(path);
            if (!file) {
                return undefined;
            }
            const url = convertFileSrc(file, 'vrcx-0-thumb');
            await decodeImage(url);
            if (remember) {
                recent.set(key, { url, expires: Date.now() + REUSE_MS });
                const oldest = recent.keys().next().value;
                if (recent.size > MAX_RECENT && oldest !== undefined) {
                    recent.delete(oldest);
                }
            }
            return url;
        } catch {
            // An unavailable cache or a failed WebP must not block the original.
            return undefined;
        }
    }

    return async (target: Target, signal: AbortSignal, background = false) => {
        const { path, revision } = target;
        const key = JSON.stringify([path, revision]);
        const hit = recent.get(key);
        if (hit && hit.expires > Date.now()) {
            return hit.url;
        }
        if (background && pending.size) {
            return;
        }
        if (!background && !pending.has(key)) {
            await new Promise<void>((resolve) =>
                window.setTimeout(resolve, SETTLE_MS)
            );
        }
        // A native call already in progress cannot be cancelled. Only the
        // still-visible photo may take the next slot when one becomes free.
        while (
            !signal.aborted &&
            !pending.has(key) &&
            pending.size >= MAX_ACTIVE
        ) {
            await Promise.race(pending.values());
        }
        if (signal.aborted) {
            return;
        }
        const existing = pending.get(key);
        if (existing) {
            return existing;
        }
        const task = load(path, key, Boolean(revision)).finally(() =>
            pending.delete(key)
        );
        pending.set(key, task);
        return task;
    };
}

export function useScreenshotDetailPreview({
    path,
    revision,
    paused,
    previous,
    next
}: Target & { paused: boolean; previous?: Target; next?: Target }) {
    const [request] = useState(createPreviewLoader);
    const [result, setResult] = useState<(Target & { url?: string }) | null>(
        null
    );
    const lastPath = useRef('');
    const backwards = useRef(false);
    const previousPath = previous?.path;
    const nextPath = next?.path;
    const previousRevision = previous?.revision;
    const nextRevision = next?.revision;
    // A failed preview must not force an immediate original on a later visit.
    if (result && (result.path !== path || result.revision !== revision)) {
        setResult(null);
    }

    useEffect(() => {
        if (lastPath.current !== path) {
            backwards.current = Boolean(
                lastPath.current && lastPath.current === nextPath
            );
            lastPath.current = path;
        }
    }, [path, nextPath]);

    useEffect(() => {
        if (!path || paused) {
            return;
        }
        const controller = new AbortController();
        const target = { path, revision };
        void request(target, controller.signal).then((url) => {
            if (!controller.signal.aborted) {
                setResult({ ...target, url });
            }
        });
        return () => controller.abort();
    }, [path, paused, request, revision]);

    // Keep the pending state distinct from an actual failure (undefined).
    const url = result ? result.url : '';
    useEffect(() => {
        if (!url || paused) {
            return;
        }
        const neighbor = backwards.current ? previousPath : nextPath;
        const version = backwards.current ? previousRevision : nextRevision;
        if (!neighbor || neighbor === path || !version) {
            return;
        }
        const controller = new AbortController();
        const timer = window.setTimeout(() => {
            void request(
                { path: neighbor, revision: version },
                controller.signal,
                true
            );
        }, PREFETCH_MS);
        return () => {
            window.clearTimeout(timer);
            controller.abort();
        };
    }, [
        url,
        paused,
        path,
        previousPath,
        previousRevision,
        nextPath,
        nextRevision,
        request
    ]);

    return url;
}
