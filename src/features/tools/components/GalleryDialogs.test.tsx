import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

vi.mock('@/components/media/ImageCropDialog', () => ({
    ImageCropDialog: (props: { profilePreview?: { kind: string } }) =>
        React.createElement('div', {
            'data-preview': props.profilePreview?.kind ?? 'none'
        })
}));

import { GalleryDialogs } from './GalleryDialogs';

function renderPreview(tab: 'gallery' | 'icons' | 'prints') {
    return renderToStaticMarkup(
        <GalleryDialogs
            cropRequest={{
                tab,
                file: new File(['image'], 'image.png', { type: 'image/png' }),
                aspectRatio: 1,
                authTarget: {
                    userId: 'usr_self',
                    endpoint: 'https://api.vrchat.cloud'
                },
                settings: {
                    isAnimated: false,
                    animationStyle: 'Stop',
                    fps: 15,
                    frames: 4,
                    loopPingPong: false
                }
            }}
            onClearCropRequest={vi.fn()}
            onConfirmCrop={vi.fn()}
        />
    );
}

describe('GalleryDialogs profile preview', () => {
    it.each([
        ['gallery', 'banner'],
        ['icons', 'avatar'],
        ['prints', 'none']
    ] as const)(
        'uses the right profile preview for %s uploads',
        (tab, preview) => {
            expect(renderPreview(tab)).toContain(`data-preview="${preview}"`);
        }
    );
});
