import { useQuery } from '@tanstack/react-query';
import { UserIcon } from 'lucide-react';
import { useEffect, useMemo, useRef, type ReactElement } from 'react';
import type { Area } from 'react-easy-crop';
import { useTranslation } from 'react-i18next';

import { UserDialogProfileDecorationImage } from '@/components/dialogs/user-dialog/components/UserDialogProfileDecorationImage';
import {
    resolveUserDialogBannerColor,
    resolveUserDialogBannerUrl
} from '@/components/dialogs/user-dialog/userDialogProfileAppearance';
import type { UserDialogProfileRecord } from '@/components/dialogs/user-dialog/userDialogProfileTypes';
import { useUserDialogProfileAppearance } from '@/components/dialogs/user-dialog/useUserDialogProfileAppearance';
import { queryKeys } from '@/lib/entityQueryCache';
import { cn } from '@/lib/utils';
import userProfileRepository from '@/repositories/userProfileRepository';
import { convertFileUrlToImageUrl } from '@/shared/utils/entityMedia';
import { extractFileId } from '@/shared/utils/fileUtils';
import { useRuntimeStore } from '@/state/runtimeStore';

import { FadeInImage } from './FadeInImage';
import {
    applyTransforms,
    computeCropRect,
    normalizeRotation,
    renderCropPreview
} from './imageCropUtils';

const PREVIEW_MAX_SIZE = 512;

interface CroppedCoverCanvasProps {
    className?: string;
    croppedAreaPixels: Area | null;
    flipH: boolean;
    flipV: boolean;
    originalImg: HTMLImageElement | null;
    previewScale: number;
    rotation: number;
}

function CroppedCoverCanvas({
    className,
    croppedAreaPixels,
    flipH,
    flipV,
    originalImg,
    previewScale,
    rotation
}: CroppedCoverCanvasProps): ReactElement {
    const canvasRef = useRef<HTMLCanvasElement | null>(null);
    const source = useMemo(() => {
        if (!originalImg) return null;
        const angle = normalizeRotation(rotation);
        if (angle === 0 && !flipH && !flipV) return originalImg;
        return applyTransforms(originalImg, angle, flipH, flipV);
    }, [flipH, flipV, originalImg, rotation]);

    useEffect(() => {
        const canvas = canvasRef.current;
        if (!canvas || !source || !originalImg) return;
        renderCropPreview(
            canvas,
            source,
            croppedAreaPixels
                ? computeCropRect(croppedAreaPixels, previewScale)
                : {
                      x: 0,
                      y: 0,
                      width: originalImg.width,
                      height: originalImg.height
                  },
            PREVIEW_MAX_SIZE
        );
    }, [croppedAreaPixels, originalImg, previewScale, source]);

    return <canvas ref={canvasRef} className={className} />;
}

export type ImageCropProfilePreviewTarget =
    | { kind: 'avatarCover'; avatarId: string }
    | { kind: 'avatar' }
    | { kind: 'banner' };

export interface ImageCropProfilePreviewProps {
    target: ImageCropProfilePreviewTarget;
    croppedAreaPixels: Area | null;
    flipH: boolean;
    flipV: boolean;
    originalImg: HTMLImageElement | null;
    previewScale: number;
    rotation: number;
}

export function ImageCropProfilePreview({
    target,
    croppedAreaPixels,
    flipH,
    flipV,
    originalImg,
    previewScale,
    rotation
}: ImageCropProfilePreviewProps): ReactElement {
    const { t } = useTranslation();
    const currentUserId = useRuntimeStore((state) => state.auth.currentUserId);
    const currentEndpoint = useRuntimeStore(
        (state) => state.auth.currentUserEndpoint
    );
    const currentAvatarId = useRuntimeStore(
        (state) => state.auth.currentUserSnapshot?.currentAvatar
    );

    const profileQuery = useQuery({
        queryKey: [
            ...queryKeys.userAppearanceProfile(
                currentUserId || '',
                currentEndpoint
            ),
            'self'
        ],
        queryFn: () =>
            userProfileRepository.getUserAppearanceProfile({
                userId: currentUserId || '',
                asSelf: true
            }),
        enabled: Boolean(currentUserId),
        staleTime: 0,
        gcTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });
    const profile = (profileQuery.data ??
        null) as UserDialogProfileRecord | null;
    const appearance = useUserDialogProfileAppearance({
        profile,
        visibility: {
            avatarFrame: true,
            profileEffect: false,
            nameplateEffect: false
        }
    });

    const avatarId = target.kind === 'avatarCover' ? target.avatarId : '';
    const isCurrentAvatar = Boolean(avatarId) && avatarId === currentAvatarId;
    const bannerColor = profile ? resolveUserDialogBannerColor(profile) : '';
    const bannerFollowsAvatar =
        isCurrentAvatar &&
        !bannerColor &&
        String(profile?.bannerType ?? '').trim() === 'avatarBanner';
    const previewAvatar = target.kind === 'avatar';
    const previewBanner = target.kind === 'banner';
    const iconFollowsAvatar =
        previewAvatar ||
        (isCurrentAvatar && !extractFileId(String(profile?.userIcon ?? '')));
    const usePreviewForBanner = previewBanner || bannerFollowsAvatar;
    const bannerUrl = convertFileUrlToImageUrl(
        profile ? resolveUserDialogBannerUrl(profile) : '',
        1024,
        currentEndpoint
    );
    const bannerFallbackUrl = convertFileUrlToImageUrl(
        profile?.iconUrl,
        1024,
        currentEndpoint
    );
    const iconUrl = convertFileUrlToImageUrl(
        profile?.iconUrl,
        512,
        currentEndpoint
    );
    const previewLabel =
        target.kind === 'avatar'
            ? t('dialog.image_crop.profile_preview_avatar')
            : target.kind === 'banner'
              ? t('dialog.image_crop.profile_preview_banner')
              : t('dialog.image_crop.profile_preview');

    return (
        <aside className="flex w-full shrink-0 flex-col gap-2 lg:w-72">
            <span className="text-muted-foreground text-xs">
                {previewLabel}
            </span>
            <div className="relative">
                <div className="bg-muted aspect-[4/3] h-auto w-full overflow-hidden rounded-lg border">
                    {usePreviewForBanner ? (
                        <CroppedCoverCanvas
                            className="size-full object-cover"
                            croppedAreaPixels={croppedAreaPixels}
                            flipH={flipH}
                            flipV={flipV}
                            originalImg={originalImg}
                            previewScale={previewScale}
                            rotation={rotation}
                        />
                    ) : bannerColor ? (
                        <span
                            className="size-full"
                            style={{ backgroundColor: bannerColor }}
                        />
                    ) : bannerUrl || bannerFallbackUrl ? (
                        <FadeInImage
                            src={bannerUrl || bannerFallbackUrl}
                            alt=""
                            className="size-full object-cover"
                            fallback={null}
                        />
                    ) : null}
                </div>
                <div className="absolute bottom-[5%] left-[3.75%] z-30 aspect-square w-[20%]">
                    <span
                        className={cn(
                            'bg-background/90 relative z-0 block size-full overflow-hidden rounded-full shadow-md',
                            appearance.iconFrame
                                ? 'border-0'
                                : 'border-2 border-white'
                        )}
                    >
                        {iconFollowsAvatar ? (
                            <CroppedCoverCanvas
                                className="size-full object-cover"
                                croppedAreaPixels={croppedAreaPixels}
                                flipH={flipH}
                                flipV={flipV}
                                originalImg={originalImg}
                                previewScale={previewScale}
                                rotation={rotation}
                            />
                        ) : iconUrl ? (
                            <FadeInImage
                                src={iconUrl}
                                alt=""
                                className="size-full object-cover"
                                fallback={null}
                            />
                        ) : (
                            <span className="bg-muted text-muted-foreground flex size-full items-center justify-center rounded-full">
                                <UserIcon className="size-1/2" />
                            </span>
                        )}
                    </span>
                    {appearance.iconFrame ? (
                        <UserDialogProfileDecorationImage
                            item={appearance.iconFrame}
                            animated
                            className="absolute -inset-3 z-10"
                            imageClassName="object-contain"
                        />
                    ) : null}
                </div>
            </div>
        </aside>
    );
}
