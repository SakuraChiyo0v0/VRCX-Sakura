// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { MAX_IMAGE_UPLOAD_BYTES } from '@/shared/constants/imageUpload';
import { validateImageUploadFile } from '@/shared/utils/imageUpload';

import { compressUploadImage } from './imageCompressionService';

const mocks = vi.hoisted(() => ({
    confirm: vi.fn(),
    resize: vi.fn(),
    toast: vi.fn()
}));
vi.mock('@/state/modalStore', () => ({
    useModalStore: { getState: () => ({ confirm: mocks.confirm }) }
}));
vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appResizeImageToFitLimits: mocks.resize }
}));
vi.mock('@/services/toastService', () => ({ toast: { add: mocks.toast } }));
vi.mock('./i18nService', () => ({ default: { t: (key: string) => key } }));

function image(type = 'image/jpeg', size = MAX_IMAGE_UPLOAD_BYTES) {
    const file = new File(['input'], 'photo.jpg', { type });
    Object.defineProperty(file, 'size', { value: size });
    return file;
}

describe('upload compression', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        mocks.confirm.mockResolvedValue({ ok: true });
    });
    it('leaves small and unsupported inputs to the regular validator', async () => {
        const small = image('image/jpeg', MAX_IMAGE_UPLOAD_BYTES - 1);
        const unsafe = image('image/svg+xml');
        expect(await compressUploadImage(small)).toBe(small);
        expect(await compressUploadImage(unsafe)).toBe(unsafe);
        expect(validateImageUploadFile(unsafe).ok).toBe(false);
        expect(mocks.confirm).not.toHaveBeenCalled();
        expect(mocks.resize).not.toHaveBeenCalled();
    });
    it('cancels without resizing or returning an upload', async () => {
        mocks.confirm.mockResolvedValue({ ok: false });
        expect(await compressUploadImage(image())).toBeNull();
        expect(mocks.resize).not.toHaveBeenCalled();
    });
    it('returns a validated PNG copy at the exact size threshold', async () => {
        mocks.resize.mockResolvedValue(btoa('png'));
        const original = image();
        const copy = await compressUploadImage(original);
        expect(mocks.confirm).toHaveBeenCalledOnce();
        expect(mocks.resize).toHaveBeenCalledWith(btoa('input'));
        expect(copy).toMatchObject({
            name: 'photo.png',
            size: 3,
            type: 'image/png'
        });
        expect(validateImageUploadFile(copy).ok).toBe(true);
        expect(original.name).toBe('photo.jpg');
    });
    it('reports resize errors and never forwards the oversized original', async () => {
        mocks.resize.mockRejectedValue(new Error('invalid image'));
        expect(await compressUploadImage(image())).toBeNull();
        expect(mocks.toast).toHaveBeenCalledWith({
            type: 'error',
            title: 'image_compression.failed'
        });
    });
});
