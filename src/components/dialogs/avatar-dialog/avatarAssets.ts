import { isWindowsAsset, windowsAssetArgs } from '@/lib/windowsAsset';
import type { AvatarGalleryFile } from '@/repositories/avatarProfileRepository';
import { isRecord } from '@/shared/utils/record';

import type { AvatarSideData } from './avatarDialogTypes';

export function defaultAvatarSideData(): AvatarSideData {
    return {
        galleryRows: [],
        galleryImages: [],
        fileAnalysis: {},
        cache: {
            inCache: false,
            cacheSize: '',
            cacheLocked: false,
            cachePath: ''
        }
    };
}

export function avatarGalleryImageUrl(file: unknown): string {
    if (!isRecord(file)) {
        return '';
    }
    const typedFile: AvatarGalleryFile = file;
    const versions = Array.isArray(typedFile.versions)
        ? typedFile.versions
        : [];
    const latestVersion = versions[versions.length - 1];
    return (
        latestVersion?.file?.url ||
        typedFile.url ||
        typedFile.fileUrl ||
        typedFile.imageUrl ||
        ''
    );
}

export const isCacheCandidatePackage = isWindowsAsset;
export const resolveAssetBundleArgs = windowsAssetArgs;
