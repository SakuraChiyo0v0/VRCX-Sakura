import {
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
    ugcThumbnail?: UgcThumbnailOptions;
};

function FadeInImage({
    alt,
    className,
    fade = true,
    fallback,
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
    const [loaded, setLoaded] = useState(false);
    const [instant, setInstant] = useState(false);
    const [failed, setFailed] = useState(false);

    useLayoutEffect(() => {
        const img = imgRef.current;
        const cached = Boolean(img && img.complete && img.naturalWidth > 0);
        setInstant(cached);
        setLoaded(cached);
        setFailed(false);
    }, [imageSrc]);

    if ((failed || thumbnail.missing) && fallback !== undefined) {
        return <>{fallback}</>;
    }

    return (
        <img
            {...props}
            src={imageSrc}
            alt={alt}
            ref={imgRef}
            className={cn(
                fade &&
                    !thumbnail.managed &&
                    (loaded ? 'opacity-100' : 'opacity-0'),
                fade &&
                    !thumbnail.managed &&
                    !instant &&
                    'transition-opacity duration-200 ease-out',
                className
            )}
            onLoad={(event) => {
                setLoaded(true);
                onLoad?.(event);
            }}
            onError={(event) => {
                setLoaded(true);
                setFailed(true);
                onError?.(event);
            }}
        />
    );
}

export { FadeInImage };
