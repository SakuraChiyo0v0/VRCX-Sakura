import { ScreenshotThumbnailCard } from '@/components/media/ScreenshotThumbnailCard';
import { useScreenshotGalleryGrid } from '@/components/media/useScreenshotGalleryGrid';
import type { ScreenshotLibraryImage } from '@/platform/tauri/bindings';

export function DialogScreenshotGrid({
    screenshots,
    resetKey,
    hideWorldTitle = false,
    onOpenScreenshot
}: {
    screenshots: ScreenshotLibraryImage[];
    resetKey: string;
    hideWorldTitle?: boolean;
    onOpenScreenshot: (path: string) => void;
}) {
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
                                    compact={hideWorldTitle}
                                    item={item}
                                    onOpen={onOpenScreenshot}
                                    hideWorldTitle={hideWorldTitle}
                                />
                            ))}
                        </div>
                    ))}
                </div>
            </div>
        </div>
    );
}
