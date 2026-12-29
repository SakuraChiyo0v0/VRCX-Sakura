import { useState, useEffect } from 'react';
import { useTranslation } from 'react-i18next';

import { FullscreenImageViewer } from '@/components/media/FullscreenImageViewer';
import { ScreenshotThumbnailCard } from '@/components/media/ScreenshotThumbnailCard';
import { useScreenshotGalleryGrid } from '@/components/media/useScreenshotGalleryGrid';
import { convertFileSrc } from '@/platform/tauri/assets';
import type { ScreenshotLibraryImage } from '@/platform/tauri/bindings';
import { isSharedPhoto, sharedPhotoBlob } from '@/services/linkedScreenshots';
import { Dialog, DialogContent, DialogTitle } from '@/ui/shadcn/dialog';

export function DialogScreenshotGrid({
    screenshots,
    resetKey,
    hideWorldTitle = false,
    onOpenScreenshot
}: {
    screenshots: ScreenshotLibraryImage[];
    resetKey: string;
    hideWorldTitle?: boolean;
    onOpenScreenshot?: (path: string) => void;
}) {
    const [preview, setPreview] = useState('');
    const index = screenshots.findIndex((item) => item.path === preview);
    const mixed = screenshots.some((item) => isSharedPhoto(item.path));
    const {
        gridColumnCount,
        gridGap,
        gridMinWidth,
        totalHeight,
        viewportRef,
        visibleRows
    } = useScreenshotGalleryGrid({
        density: hideWorldTitle ? 'compact' : 'standard',
        items: screenshots,
        resetKey
    });

    return (
        <div className="flex min-h-0 flex-1 flex-col gap-2">
            <div ref={viewportRef} className="min-h-0 flex-1 overflow-auto p-1">
                <div className="relative" style={{ height: totalHeight }}>
                    {visibleRows.map((row) => (
                        <div
                            key={row.key}
                            className="absolute right-0 left-0 grid"
                            style={{
                                top: row.top,
                                gridTemplateColumns: `repeat(${gridColumnCount}, minmax(${gridMinWidth}px, 1fr))`,
                                gap: gridGap
                            }}
                        >
                            {row.items.map((item: ScreenshotLibraryImage) => (
                                <ScreenshotThumbnailCard
                                    key={item.path}
                                    prefetch={row.prefetch}
                                    compact={hideWorldTitle}
                                    item={item}
                                    onOpen={
                                        mixed
                                            ? setPreview
                                            : (onOpenScreenshot ?? setPreview)
                                    }
                                    hideWorldTitle={hideWorldTitle}
                                />
                            ))}
                        </div>
                    ))}
                </div>
            </div>
            {index >= 0 && (
                <LinkedPreview
                    key={preview}
                    images={screenshots}
                    index={index}
                    select={setPreview}
                />
            )}
        </div>
    );
}

export function LinkedPreview({
    images,
    index,
    select
}: {
    images: ScreenshotLibraryImage[];
    index: number;
    select: (path: string) => void;
}) {
    const item = images[index];
    const shared = isSharedPhoto(item.path);
    const { t } = useTranslation();
    const [url, setUrl] = useState('');
    const [failed, setFailed] = useState(false);
    useEffect(() => {
        if (!shared) return;
        let active = true;
        let src = '';
        void sharedPhotoBlob(item.path, false, item.fileName.split('.').pop())
            .then((blob) => {
                if (!active) return;
                src = URL.createObjectURL(blob);
                setUrl(src);
            })
            .catch(() => {
                if (active) setFailed(true);
            });
        return () => {
            active = false;
            if (src) URL.revokeObjectURL(src);
        };
    }, [item.path, item.fileName, shared]);
    if (shared && !url)
        return (
            <Dialog
                open
                onOpenChange={(open) => {
                    if (!open) select('');
                }}
            >
                <DialogContent aria-describedby={undefined}>
                    <DialogTitle>
                        {t(
                            failed
                                ? 'dialog.screenshot_metadata.shared_gallery.offline'
                                : 'dialog.screenshot_metadata.shared_gallery.loading'
                        )}
                    </DialogTitle>
                </DialogContent>
            </Dialog>
        );
    return (
        <FullscreenImageViewer
            open
            url={shared ? url : convertFileSrc(item.path, 'vrcx-0-img')}
            sourcePath={shared ? undefined : item.path}
            fileName={item.fileName}
            title={item.worldName || item.fileName}
            originalResolution={
                item.width && item.height
                    ? item.width + 'x' + item.height
                    : undefined
            }
            navigation={{
                canNavigatePrev: index > 0,
                canNavigateNext: index + 1 < images.length,
                onNavigatePrev: () =>
                    select(images[index - 1]?.path ?? item.path),
                onNavigateNext: () =>
                    select(images[index + 1]?.path ?? item.path)
            }}
            onClose={() => select('')}
        />
    );
}
