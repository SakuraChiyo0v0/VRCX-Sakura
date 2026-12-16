// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { FadeInImage } from './FadeInImage';

afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
});

describe('FadeInImage', () => {
    it('keeps the same lazy image while waiting for the browser and forwards load', () => {
        const onLoad = vi.fn();
        render(
            <FadeInImage
                alt="Cover"
                src="cover.webp"
                loading="lazy"
                className="size-6 rounded-full"
                onLoad={onLoad}
            />
        );
        const image = screen.getByAltText('Cover');
        expect(image.getAttribute('loading')).toBe('lazy');
        expect(image.getAttribute('aria-busy')).toBe('true');
        expect(image.classList.contains('vrcx-0-image-loading')).toBe(true);
        expect(image.classList.contains('motion-safe:animate-pulse')).toBe(
            true
        );
        expect(image.classList.contains('size-6')).toBe(true);
        fireEvent.load(image);
        expect(screen.getByAltText('Cover')).toBe(image);
        expect(image.hasAttribute('aria-busy')).toBe(false);
        expect(image.classList.contains('vrcx-0-image-loading')).toBe(false);
        expect(onLoad).toHaveBeenCalledOnce();
    });

    it('uses a static placeholder without fading and keeps decorative layers transparent', () => {
        const { rerender } = render(
            <FadeInImage alt="" src="thumb.webp" fade={false} />
        );
        expect(screen.getByAltText('').className).toContain(
            'vrcx-0-image-loading'
        );
        expect(screen.getByAltText('').className).not.toContain('animate-');
        rerender(
            <FadeInImage
                alt=""
                src="frame.webp"
                loadingPlaceholder="transparent"
                fallback={null}
            />
        );
        const frame = screen.getByAltText('');
        expect(frame.classList.contains('opacity-0')).toBe(true);
        expect(frame.classList.contains('vrcx-0-image-loading')).toBe(false);
        fireEvent.error(frame);
        expect(screen.queryByAltText('')).toBeNull();
        expect(document.querySelector('svg')).toBeNull();
    });

    it('skips loading and entry animations for already decoded images', () => {
        vi.spyOn(HTMLImageElement.prototype, 'complete', 'get').mockReturnValue(
            true
        );
        vi.spyOn(
            HTMLImageElement.prototype,
            'naturalWidth',
            'get'
        ).mockReturnValue(128);
        render(<FadeInImage alt="Cached" src="cached.webp" />);
        const image = screen.getByAltText('Cached');
        expect(image.hasAttribute('aria-busy')).toBe(false);
        fireEvent.load(image);
        expect(image.className).not.toContain('animate-');
    });

    it('preserves the accessible name if a direct image fails and resets on source change', () => {
        const onError = vi.fn();
        const { rerender } = render(
            <FadeInImage
                alt="Map"
                src="first.webp"
                className="size-10"
                onError={onError}
            />
        );
        fireEvent.error(screen.getByAltText('Map'));
        expect(onError).toHaveBeenCalledOnce();
        const fallback = screen.getByRole('img', { name: 'Map' });
        expect(fallback.classList.contains('size-10')).toBe(true);
        expect(fallback.querySelector('svg')).not.toBeNull();
        expect(screen.queryByAltText('Map')).toBeNull();

        rerender(<FadeInImage alt="Map" src="second.webp" />);
        const previous = screen.getByAltText('Map');
        rerender(<FadeInImage alt="Map" src="third.webp" />);
        fireEvent.load(previous);
        fireEvent.error(previous);
        const current = screen.getByAltText('Map');
        expect(current.getAttribute('src')).toBe('third.webp');
        expect(current.getAttribute('aria-busy')).toBe('true');
        fireEvent.load(current);
        expect(current.hasAttribute('aria-busy')).toBe(false);
    });
});
