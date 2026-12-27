import { useEffect, useState } from 'react';

import { convertFileSrc } from '@/platform/tauri/assets';
import { commands } from '@/platform/tauri/bindings';
import { isSharedPhoto, sharedPhotoBlob } from '@/services/linkedScreenshots';
import { createConcurrencyLimiter } from '@/shared/utils/concurrency';

const prepared = new Map<string, Promise<string>>();
const oneAtATime = createConcurrencyLimiter(1);

export function recapPhotoUrl(path: string): Promise<string> {
    if (isSharedPhoto(path)) {
        // The recap owns these small thumbnails. Keep them out of the global file cache.
        return oneAtATime(async () => {
            const blob = await sharedPhotoBlob(path, true);
            return new Promise<string>((resolve, reject) => {
                const reader = new FileReader();
                reader.onload = () => resolve(String(reader.result));
                reader.onerror = () => reject(reader.error);
                reader.readAsDataURL(blob);
            });
        });
    }
    const existing = prepared.get(path);
    if (existing) {
        return existing;
    }
    const next = oneAtATime(() => commands.appAnnualRecapPhoto(path)).then(
        (file) => convertFileSrc(file, 'vrcx-0-thumb')
    );
    prepared.set(path, next);
    next.catch(() => {
        prepared.delete(path);
    });
    return next;
}

export function useRecapPhotoUrls(
    paths: string[],
    known: ReadonlyMap<string, string> = new Map()
): ReadonlyMap<string, string> {
    const [urls, setUrls] = useState<ReadonlyMap<string, string>>(known);
    const key = paths.join('\n');
    useEffect(() => {
        if (!key) {
            return undefined;
        }
        let active = true;
        for (const path of key.split('\n')) {
            recapPhotoUrl(path)
                .then((url) => {
                    if (active) {
                        setUrls((previous) =>
                            previous.get(path) === url
                                ? previous
                                : new Map(previous).set(path, url)
                        );
                    }
                })
                .catch(() => {});
        }
        return () => {
            active = false;
        };
    }, [key]);
    return urls;
}
