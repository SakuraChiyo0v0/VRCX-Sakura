// @vitest-environment jsdom
import { it, expect, vi } from 'vitest';

import { recapPhotoUrl } from '@/features/annual-recap/annualRecapPhotos';
import { commands } from '@/platform/tauri/bindings';
import { sharedPhotoBlob } from '@/services/linkedScreenshots';
vi.mock('@/platform/tauri/bindings', async () =>
    (await import('@/test/mockCommands')).mockBindingsModule()
);
const path = 'sakura-gallery:["owner","workspace","library","sha"]';
it('fetches recap thumbnails through the active mount on each request', async () => {
    const read = vi.mocked(commands.appGalleryBytes);
    read.mockResolvedValueOnce(new ArrayBuffer(3)).mockRejectedValueOnce(
        new Error('paused')
    );
    expect(await recapPhotoUrl(path)).toMatch(/^data:image\/webp/);
    expect(read).toHaveBeenCalledWith(
        'owner',
        'workspace',
        'library',
        'sha',
        true
    );
    await expect(recapPhotoUrl(path)).rejects.toThrow('paused');
    expect(commands.appAnnualRecapPhoto).not.toHaveBeenCalled();
});
it('rejects malformed paths and non-binary responses', async () => {
    await expect(sharedPhotoBlob('C:/local', false)).rejects.toThrow();
    await expect(sharedPhotoBlob('sakura-gallery:[]', false)).rejects.toThrow();
    vi.mocked(commands.appGalleryBytes).mockResolvedValueOnce(null);
    await expect(sharedPhotoBlob(path, false)).rejects.toThrow(
        'Invalid gallery response'
    );
});
