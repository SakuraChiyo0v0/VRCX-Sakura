const MAX_REMEMBERED_THUMBNAILS = 4000;

export function getScreenshotRevision(image: {
    modifiedAt: number;
    sizeBytes: number;
}) {
    return `${image.modifiedAt}:${image.sizeBytes}`;
}

const thumbnailUrlByPath = new Map<
    string,
    { url: string; revision: string | number }
>();

export function rememberScreenshotThumbnailUrl(
    path: string,
    url: string,
    revision: string | number = ''
) {
    if (!path || !url) {
        return;
    }
    thumbnailUrlByPath.delete(path);
    thumbnailUrlByPath.set(path, { url, revision });
    if (thumbnailUrlByPath.size > MAX_REMEMBERED_THUMBNAILS) {
        const oldest = thumbnailUrlByPath.keys().next().value;
        if (oldest !== undefined) {
            thumbnailUrlByPath.delete(oldest);
        }
    }
}

export function getRememberedScreenshotThumbnailUrl(
    path: string,
    revision?: string | number
) {
    const entry = thumbnailUrlByPath.get(path);
    if (!entry || (revision !== undefined && entry.revision !== revision)) {
        return '';
    }
    return entry.url;
}

export function forgetScreenshotThumbnailUrl(
    path: string,
    url: string,
    revision: string | number
) {
    if (url && getRememberedScreenshotThumbnailUrl(path, revision) === url) {
        thumbnailUrlByPath.delete(path);
    }
}
