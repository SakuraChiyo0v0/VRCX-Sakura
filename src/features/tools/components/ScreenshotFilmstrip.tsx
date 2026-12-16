import { ImageIcon } from 'lucide-react';
import { memo, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { FadeInImage } from '@/components/media/FadeInImage';
import { getScreenshotRevision } from '@/components/media/screenshotThumbnailUrlCache';
import { useScreenshotThumbnailUrl } from '@/components/media/useScreenshotThumbnailUrl';
import { cn } from '@/lib/utils';
import type { ScreenshotLibraryImage } from '@/platform/tauri/bindings';
import { Skeleton } from '@/ui/shadcn/skeleton';

const FILMSTRIP_CHUNK_SIZE = 40;

export function resolveFilmstripWindow(index: number, total: number) {
    const chunkStart =
        Math.floor(Math.max(0, index) / FILMSTRIP_CHUNK_SIZE) *
        FILMSTRIP_CHUNK_SIZE;
    return {
        start: Math.max(0, chunkStart - FILMSTRIP_CHUNK_SIZE),
        end: Math.min(total, chunkStart + FILMSTRIP_CHUNK_SIZE * 2)
    };
}

const FilmstripThumbnail = memo(function FilmstripThumbnail({
    image,
    current,
    nearby,
    onSelect
}: {
    image: ScreenshotLibraryImage;
    current: boolean;
    nearby: boolean;
    onSelect: (path: string) => void;
}) {
    const { thumbnailUrl, loadState, onThumbnailError } =
        useScreenshotThumbnailUrl(
            current || nearby ? image.path : '',
            getScreenshotRevision(image)
        );

    return (
        <button
            type="button"
            data-path={image.path}
            aria-current={current ? 'true' : undefined}
            aria-label={image.worldName || image.fileName}
            title={image.worldName || image.fileName}
            className={cn(
                'bg-muted relative aspect-video h-14 shrink-0 overflow-hidden rounded-md border-2 transition-opacity outline-none focus-visible:opacity-100',
                current
                    ? 'border-foreground/80 opacity-100'
                    : 'border-transparent opacity-50 hover:opacity-90'
            )}
            onClick={() => onSelect(image.path)}
        >
            {thumbnailUrl ? (
                <FadeInImage
                    src={thumbnailUrl}
                    fade={false}
                    onError={onThumbnailError}
                    alt=""
                    draggable={false}
                    className="size-full object-cover"
                />
            ) : loadState === 'error' ? (
                <ImageIcon
                    aria-hidden="true"
                    className="text-muted-foreground mx-auto size-5"
                />
            ) : loadState === 'loading' ? (
                <Skeleton className="size-full rounded-none motion-reduce:animate-none" />
            ) : null}
        </button>
    );
});

export function ScreenshotFilmstrip({
    images,
    currentPath,
    onSelect
}: {
    images: readonly ScreenshotLibraryImage[];
    currentPath: string;
    onSelect: (path: string) => void;
}) {
    const { t } = useTranslation();
    const viewportRef = useRef<HTMLDivElement | null>(null);
    const centeredWindowRef = useRef<number | null>(null);
    const index = images.findIndex((image) => image.path === currentPath);
    const { start, end } = resolveFilmstripWindow(index, images.length);
    const visibleImages = images.slice(start, end);
    const [nearbyPaths, setNearbyPaths] = useState(() => new Set<string>());
    const canObserve = typeof IntersectionObserver === 'function';
    const hasFilmstrip = images.length > 1 && index !== -1;

    // Keep scroll targets mounted without queuing an entire chunk of 8K files.
    useEffect(() => {
        const viewport = viewportRef.current;
        if (!viewport || !canObserve || !hasFilmstrip) {
            return;
        }
        let active = true;
        const nearby = new Set<string>();
        const observer = new IntersectionObserver(
            (entries) => {
                if (!active) {
                    return;
                }
                for (const entry of entries) {
                    const path = (entry.target as HTMLElement).dataset.path;
                    if (!path) {
                        continue;
                    }
                    if (entry.isIntersecting) {
                        nearby.add(path);
                    } else {
                        nearby.delete(path);
                    }
                }
                setNearbyPaths(new Set(nearby));
            },
            { root: viewport, rootMargin: '0px 200px' }
        );
        viewport.querySelectorAll('[data-path]').forEach((element) => {
            observer.observe(element);
        });
        return () => {
            active = false;
            observer.disconnect();
        };
    }, [canObserve, hasFilmstrip, images, start, end]);

    useEffect(() => {
        const viewport = viewportRef.current;
        if (!viewport || !currentPath) {
            centeredWindowRef.current = null;
            return;
        }
        const currentThumbnail = Array.from(
            viewport.querySelectorAll<HTMLElement>('[data-path]')
        ).find((element) => element.dataset.path === currentPath);
        // Jump straight to a new window instead of loading every image along the way.
        currentThumbnail?.scrollIntoView?.({
            behavior:
                centeredWindowRef.current === start ? 'smooth' : 'instant',
            block: 'nearest',
            inline: 'center'
        });
        centeredWindowRef.current = start;
    }, [currentPath, hasFilmstrip, start]);

    if (!hasFilmstrip) {
        return null;
    }

    return (
        <div
            ref={viewportRef}
            role="toolbar"
            aria-label={t('dialog.screenshot_metadata.filmstrip')}
            className="flex shrink-0 [scrollbar-width:none] gap-1.5 overflow-x-auto overflow-y-hidden px-3 py-2"
            onWheel={(event) => {
                if (Math.abs(event.deltaY) > Math.abs(event.deltaX)) {
                    event.currentTarget.scrollLeft += event.deltaY;
                }
            }}
        >
            {visibleImages.map((image) => (
                <FilmstripThumbnail
                    key={image.path}
                    image={image}
                    current={image.path === currentPath}
                    nearby={!canObserve || nearbyPaths.has(image.path)}
                    onSelect={onSelect}
                />
            ))}
        </div>
    );
}
