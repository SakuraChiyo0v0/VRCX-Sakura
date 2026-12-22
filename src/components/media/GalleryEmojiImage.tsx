import { useEffect, useRef } from 'react';

import { FadeInImage } from '@/components/media/FadeInImage';
import { useUgcThumbnailSource } from '@/components/media/useUgcThumbnailSource';
import { cn } from '@/lib/utils';
import type { MediaFileRecord } from '@/repositories/vrchatMediaRepository';
import {
    buildEmojiKeyframes,
    getEmojiAnimationName,
    getEmojiFrameLayout
} from '@/shared/utils/gallery';

function ensureEmojiKeyframes(frameCount: number) {
    if (typeof document === 'undefined') {
        return;
    }
    const animationName = getEmojiAnimationName(frameCount);
    const styleId = `vrcx-${animationName}`;
    if (document.getElementById(styleId)) {
        return;
    }
    const style = document.createElement('style');
    style.id = styleId;
    style.textContent = `@keyframes ${animationName}{${buildEmojiKeyframes(frameCount)}}`;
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
    file: Pick<
        MediaFileRecord,
        'frames' | 'framesOverTime' | 'loopStyle'
    > | null;
    fadeIn?: boolean;
    imageUrl: string;
    ugcKey?: string;
    alt: string;
    className?: string;
}) {
    const frameCount = file?.frames ?? 0;
    const isAnimated =
        imageUrl && Number.isFinite(frameCount) && frameCount > 1;
    const animationRef = useRef<HTMLDivElement>(null);
    const animationPreview = useUgcThumbnailSource(
        imageUrl,
        isAnimated && ugcKey ? { key: ugcKey } : undefined,
        true,
        animationRef
    );

    useEffect(() => {
        if (isAnimated) {
            ensureEmojiKeyframes(frameCount);
        }
    }, [frameCount, isAnimated]);

    if (!isAnimated) {
        return (
            <FadeInImage
                src={imageUrl}
                ugcThumbnail={ugcKey ? { key: ugcKey } : undefined}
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
    const durationMs = (1000 / fps) * normalizedFrameCount;
    const animationName = getEmojiAnimationName(normalizedFrameCount);
    const animationDirection =
        file?.loopStyle === 'pingpong' ? 'alternate' : 'normal';

    return (
        <div
            ref={animationRef}
            className={cn('bg-muted relative overflow-hidden', className)}
            role="img"
            aria-label={alt}
        >
            <div
                className="absolute inset-0 bg-no-repeat"
                style={{
                    animation: `${durationMs}ms steps(1) 0s infinite ${animationDirection} running ${animationName}`,
                    backgroundImage: animationPreview.src
                        ? `url(${JSON.stringify(animationPreview.src)})`
                        : undefined,
                    backgroundSize: `${framesPerLine * 100}% ${framesPerLine * 100}%`
                }}
            />
        </div>
    );
}
