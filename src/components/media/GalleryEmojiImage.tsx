import { useInsertionEffect } from 'react';

import { FadeInImage } from '@/components/media/FadeInImage';
import type { EmojiAnimation } from '@/domain/entities/boopEmoji';
import { cn } from '@/lib/utils';
import {
    buildEmojiKeyframes,
    getEmojiAnimationName,
    getEmojiFrameLayout
} from '@/shared/utils/gallery';

import { toFullSizeImageUrl } from './fullscreenImageViewerUtils';

function ensureEmojiKeyframes(frameCount: number, pingPong: boolean) {
    if (typeof document === 'undefined') {
        return;
    }
    const animationName = getEmojiAnimationName(frameCount, pingPong);
    const styleId = `vrcx-${animationName}`;
    if (document.getElementById(styleId)) {
        return;
    }
    const style = document.createElement('style');
    style.id = styleId;
    style.textContent = `@keyframes ${animationName}{${buildEmojiKeyframes(frameCount, pingPong)}}`;
    document.head.appendChild(style);
}

export function GalleryEmojiImage({
    file,
    fadeIn = true,
    imageUrl,
    ugcKey,
    alt,
    className
}: {
    file: EmojiAnimation | null;
    fadeIn?: boolean;
    imageUrl: string;
    ugcKey?: string;
    alt: string;
    className?: string;
}) {
    const frameCount = file?.frames ?? 0;
    const isAnimated =
        imageUrl && Number.isFinite(frameCount) && frameCount > 1;
    const pingPong = file?.loopStyle === 'pingpong';
    useInsertionEffect(() => {
        if (isAnimated) ensureEmojiKeyframes(frameCount, pingPong);
    }, [frameCount, isAnimated, pingPong]);

    if (!isAnimated) {
        return (
            <FadeInImage
                src={imageUrl}
                ugcThumbnail={ugcKey ? { key: ugcKey } : 'asset'}
                fade={fadeIn}
                alt={alt}
                loading="lazy"
                className={className}
            />
        );
    }

    const { frameCount: normalizedFrameCount, framesPerLine } =
        getEmojiFrameLayout(frameCount);
    const fps = Math.min(64, Math.max(1, file?.framesOverTime || 15));
    const length = pingPong
        ? normalizedFrameCount * 2 - 2
        : normalizedFrameCount;
    const animationName = getEmojiAnimationName(normalizedFrameCount, pingPong);
    // A thumbnail can be cropped or resized independently of the sheet grid.
    // Translate one decoded original, clipping only at the fixed cell boundary.
    return (
        <span
            className={cn('relative block overflow-hidden', className)}
            role="img"
            aria-label={alt}
        >
            <FadeInImage
                key={imageUrl}
                ugcThumbnail="asset"
                fade={false}
                loadingPlaceholder="transparent"
                fallback={null}
                alt=""
                draggable={false}
                loading="lazy"
                src={toFullSizeImageUrl(imageUrl)}
                className="absolute top-0 left-0 max-h-none max-w-none"
                style={{
                    width: `${framesPerLine * 100}%`,
                    height: `${framesPerLine * 100}%`,
                    animation: `${(1000 * length) / fps}ms steps(1,end) infinite ${animationName}`
                }}
            />
        </span>
    );
}
