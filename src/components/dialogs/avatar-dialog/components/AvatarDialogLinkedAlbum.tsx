import { ImagesIcon } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    DialogScreenshotGrid,
    LinkedPreview
} from '@/components/dialogs/DialogScreenshotGrid';
import { EmptyState, LoadingState } from '@/components/layout/PageScaffold';
import {
    ToolbarRefreshButton,
    ToolbarStatus
} from '@/components/layout/ToolbarControls';
import { FullscreenImageViewer } from '@/components/media/FullscreenImageViewer';
import {
    getRememberedScreenshotThumbnailUrl,
    getScreenshotRevision
} from '@/components/media/screenshotThumbnailUrlCache';
import { convertFileSrc } from '@/platform/tauri/assets';
import { isSharedPhoto } from '@/services/linkedScreenshots';

import { useAvatarScreenshots } from '../useAvatarScreenshots';

export function AvatarDialogLinkedAlbum({
    avatarId,
    avatarName
}: {
    avatarId: string;
    avatarName: string;
}) {
    const { t } = useTranslation();
    const { images, loading, scanning, queryFailed, scanFailed, refresh } =
        useAvatarScreenshots(avatarId);
    const [previewPath, setPreviewPath] = useState<string | null>(null);
    const index = previewPath
        ? images.findIndex((image) => image.path === previewPath)
        : -1;
    const current = images[index];
    if (previewPath && !current) {
        setPreviewPath(null);
    }
    const revision = current && getScreenshotRevision(current);
    const error = queryFailed
        ? t('dialog.screenshot_metadata.gallery_load_failed')
        : scanFailed
          ? t('dialog.screenshot_metadata.scan_failed')
          : '';
    const busy = loading || scanning;

    return (
        <>
            <div className="flex shrink-0 items-center gap-2">
                <ToolbarStatus className="mr-auto flex flex-wrap items-center gap-x-3 tabular-nums">
                    <span className="text-foreground max-w-full truncate font-medium min-[880px]:hidden">
                        {avatarName}
                    </span>
                    {t('dialog.avatar.info.linked_album_description')}
                    {images.length > 0 && (
                        <span>
                            {t('dialog.screenshot_metadata.image_count', {
                                count: images.length
                            })}
                        </span>
                    )}
                </ToolbarStatus>
                <ToolbarRefreshButton
                    loading={busy}
                    disabled={busy}
                    onRefresh={refresh}
                />
            </div>
            {error && (
                <div
                    role="alert"
                    className="border-destructive/30 bg-destructive/5 text-destructive rounded-md border px-3 py-2 text-xs"
                >
                    {error}
                </div>
            )}
            {images.length ? (
                <DialogScreenshotGrid
                    screenshots={images}
                    resetKey={avatarId}
                    onOpenScreenshot={setPreviewPath}
                />
            ) : busy ? (
                <LoadingState
                    variant="panel"
                    label={
                        scanning
                            ? t('dialog.screenshot_metadata.scanning')
                            : t('dialog.screenshot_metadata.loading_gallery')
                    }
                />
            ) : (
                !error && (
                    <EmptyState
                        variant="panel"
                        icon={ImagesIcon}
                        title={t('dialog.avatar.info.linked_album_empty')}
                        description={t('dialog.avatar.info.linked_album_hint')}
                    />
                )
            )}
            {current && images.some((image) => isSharedPhoto(image.path)) ? (
                <LinkedPreview
                    key={current.path}
                    images={images}
                    index={index}
                    select={setPreviewPath}
                />
            ) : (
                current && (
                    <FullscreenImageViewer
                        open
                        url={`${convertFileSrc(current.path, 'vrcx-0-img')}?v=${revision}`}
                        placeholderUrl={getRememberedScreenshotThumbnailUrl(
                            current.path,
                            revision
                        )}
                        sourcePath={current.path}
                        fileName={current.fileName}
                        title={current.fileName}
                        originalResolution={
                            current.width && current.height
                                ? `${current.width}x${current.height}`
                                : undefined
                        }
                        navigation={{
                            canNavigatePrev: index > 0,
                            canNavigateNext: index < images.length - 1,
                            onNavigatePrev: () =>
                                setPreviewPath(
                                    images[index - 1]?.path ?? current.path
                                ),
                            onNavigateNext: () =>
                                setPreviewPath(
                                    images[index + 1]?.path ?? current.path
                                )
                        }}
                        onClose={() => setPreviewPath(null)}
                    />
                )
            )}
        </>
    );
}
