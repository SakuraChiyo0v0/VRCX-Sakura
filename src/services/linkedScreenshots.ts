import { commands } from '@/platform/tauri/bindings';

export function isSharedPhoto(path: string) {
    return path.startsWith('sakura-gallery:');
}

export async function sharedPhotoBlob(
    path: string,
    thumbnail: boolean,
    format = 'webp'
) {
    if (!isSharedPhoto(path)) throw new Error('Invalid shared photo');
    const ref: unknown = JSON.parse(path.slice('sakura-gallery:'.length));
    if (
        !Array.isArray(ref) ||
        ref.length !== 4 ||
        !ref.every((part) => typeof part === 'string' && part)
    )
        throw new Error('Invalid gallery reference');
    const [owner, workspace, library, sha] = ref;
    const bytes = await commands.appGalleryBytes(
        owner,
        workspace,
        library,
        sha,
        thumbnail
    );
    if (!(bytes instanceof ArrayBuffer))
        throw new Error('Invalid gallery response');
    return new Blob([bytes], {
        type: thumbnail
            ? 'image/webp'
            : format === 'jpg'
              ? 'image/jpeg'
              : 'image/' + format
    });
}

const favoriteEvents = new EventTarget();
export function refreshSharedFavorites() {
    favoriteEvents.dispatchEvent(new Event('refresh'));
}
export function subscribeSharedFavorites(listener: () => void) {
    favoriteEvents.addEventListener('refresh', listener);
    return () => favoriteEvents.removeEventListener('refresh', listener);
}
