import { ImageIcon } from 'lucide-react';
import {
    useEffect,
    useLayoutEffect,
    useRef,
    useState,
    type ComponentProps,
    type ReactNode
} from 'react';

import { cn } from '@/lib/utils';

import {
    useUgcThumbnailSource,
    type UgcThumbnailOptions
} from './useUgcThumbnailSource';

type FadeInImageProps = Omit<ComponentProps<'img'>, 'alt'> & {
    alt: string;
    fade?: boolean;
    fallback?: ReactNode;
    loadingPlaceholder?: 'skeleton' | 'transparent';
    ugcThumbnail?: UgcThumbnailOptions;
};

function FadeInImage({
    alt,
    className,
    fade = true,
    fallback,
    loadingPlaceholder = 'skeleton',
    onLoad,
    onError,
    ugcThumbnail,
    src,
    ...props
}: FadeInImageProps) {
    const imgRef = useRef<HTMLImageElement | null>(null);
    const thumbnail = useUgcThumbnailSource(
        src ?? '',
        ugcThumbnail,
        props.loading === 'lazy',
        imgRef
    );
    const imageSrc = thumbnail.src || undefined;
    const [result, setResult] = useState<{
        src?: string;
        status: 'cached' | 'loaded' | 'failed';
    }>();
    const status = result?.src === imageSrc ? result?.status : undefined;

    useLayoutEffect(() => {
        const img = imgRef.current;
        setResult(
            img?.complete && img.naturalWidth > 0
                ? { src: imageSrc, status: 'cached' }
                : undefined
        );
    }, [imageSrc]);

    useEffect(() => {
        if (!thumbnail.direct || status || !imageSrc) return;
        // The desktop request has a deadline. Bound its browser fallback too.
        const timer = window.setTimeout(() => {
            setResult({ src: imageSrc, status: 'failed' });
        }, 15_000);
        return () => window.clearTimeout(timer);
    }, [imageSrc, status, thumbnail.direct]);

    if (
        status === 'failed' ||
        thumbnail.missing ||
        (!imageSrc && !thumbnail.managed && !props.srcSet)
    ) {
        if (fallback !== undefined) {
            return <>{fallback}</>;
        }
        return (
            <span
                role={alt ? 'img' : undefined}
                aria-label={alt || undefined}
                style={{
                    width: props.width,
                    height: props.height,
                    ...props.style
                }}
                className={cn(
                    'bg-muted text-muted-foreground grid place-items-center',
                    className
                )}
            >
                <ImageIcon
                    aria-hidden="true"
                    className="size-1/2 max-h-6 max-w-6"
                />
            </span>
        );
    }

    return (
        <img
            {...props}
            loading={
                thumbnail.direct || thumbnail.managed ? 'eager' : props.loading
            }
            key={imageSrc}
            src={imageSrc}
            alt={alt}
            ref={imgRef}
            aria-busy={!status || undefined}
            className={cn(
                !status &&
                    (loadingPlaceholder === 'transparent'
                        ? 'opacity-0'
                        : 'vrcx-0-image-loading'),
                !status &&
                    fade &&
                    loadingPlaceholder === 'skeleton' &&
                    !thumbnail.deferred &&
                    'motion-safe:animate-pulse',
                status && fade && !thumbnail.managed && 'opacity-100',
                status === 'loaded' &&
                    fade &&
                    !thumbnail.managed &&
                    'motion-safe:animate-in motion-safe:fade-in-0 duration-200 ease-out',
                className
            )}
            onLoad={(event) => {
                if (status !== 'cached') {
                    setResult({ src: imageSrc, status: 'loaded' });
                }
                onLoad?.(event);
            }}
            onError={(event) => {
                setResult({ src: imageSrc, status: 'failed' });
                onError?.(event);
            }}
        />
    );
}

export { FadeInImage };
