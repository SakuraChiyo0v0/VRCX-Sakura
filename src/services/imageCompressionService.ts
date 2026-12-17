import { commands } from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { MAX_IMAGE_UPLOAD_BYTES } from '@/shared/constants/imageUpload';
import {
    readFileAsBase64,
    validateImageUploadFile
} from '@/shared/utils/imageUpload';
import { useModalStore } from '@/state/modalStore';

import i18n from './i18nService';

// The desktop image processor emits PNG below 10 MB, at most 2000 px per side.
export const COMPRESSED_IMAGE_LIMIT = 10_000_000;

export async function confirmImageCompression(limit: number) {
    const result = await useModalStore.getState().confirm({
        title: i18n.t('image_compression.title'),
        description: i18n.t('image_compression.description', {
            limit: limit / 1_000_000
        }),
        confirmText: i18n.t('image_compression.confirm'),
        cancelText: i18n.t('common.actions.cancel')
    });
    return result.ok;
}

export function needsImageCompression(file: File) {
    return (
        file.size >= MAX_IMAGE_UPLOAD_BYTES &&
        validateImageUploadFile(file, { maxSize: Infinity }).ok
    );
}

export async function compressUploadImage(file: File): Promise<File | null> {
    if (!needsImageCompression(file)) return file;
    if (!(await confirmImageCompression(MAX_IMAGE_UPLOAD_BYTES))) return null;
    try {
        const data = await commands.appResizeImageToFitLimits(
            await readFileAsBase64(file)
        );
        const binary = atob(data);
        if (!binary.length || binary.length >= COMPRESSED_IMAGE_LIMIT) {
            throw new Error('Invalid resized image size');
        }
        const bytes = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
        return new File([bytes], file.name.replace(/\.[^.]+$/, '') + '.png', {
            type: 'image/png'
        });
    } catch {
        toast.add({ type: 'error', title: i18n.t('image_compression.failed') });
        return null;
    }
}
