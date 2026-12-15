import { describe, expect, it } from 'vitest';

import { resolveAssetDownloadUrl } from '@/features/speed-test/speedTest';

import { windowsAssetArgs, windowsPackages } from './windowsAsset';

const url = 'https://api.vrchat.cloud/api/1/file/file_abcd-1234/19/';
const security = {
    platform: 'standalonewindows',
    variant: 'security',
    assetUrl: url + 'variant/security?v=1797270096',
    unitySortNumber: 20220322000
};
const standard = {
    platform: 'standalonewindows',
    assetUrl: url + 'file',
    unitySortNumber: 20220322000
};

describe('Windows resource selection', () => {
    it.each([
        [security, standard],
        [standard, security]
    ])('retains the security package in either order', (a, b) => {
        const asset = { unityPackages: [a, b] };
        expect(windowsPackages(asset)[0]).toBe(security);
        expect(windowsAssetArgs(asset, '2022.3.22f1')).toEqual({
            fileId: 'file_abcd-1234',
            fileVersion: 19,
            variant: 'security',
            variantVersion: 1797270096
        });
        expect(resolveAssetDownloadUrl(security.assetUrl)).toBe(
            security.assetUrl
        );
    });
    it('excludes other platforms and incompatible Unity versions', () => {
        expect(
            windowsAssetArgs({
                unityPackages: [{ ...security, platform: 'android' }],
                assetUrl: standard.assetUrl
            })
        ).toBeNull();
        expect(
            windowsPackages(
                {
                    unityPackages: [
                        standard,
                        { ...security, unitySortNumber: 20240322000 }
                    ]
                },
                '2022.3.22f1'
            )
        ).toEqual([standard]);
    });
    it.each([
        'https://other.example/api/1/file/file_abcd/2/file?v=3',
        'https://api.vrchat.cloud/other/file_abcd/2/file?v=3',
        'https://api.vrchat.cloud/api/1/file/file_abcd/2oops/file?v=3',
        'https://api.vrchat.cloud/api/1/file/file_abcd/2/variant/other?v=3',
        'https://api.vrchat.cloud/api/1/file/file_abcd/2/file?v=3&v=4',
        'https://api.vrchat.cloud/api/1/file/file_abcd/2/file?v=2147483648',
        'https://api.vrchat.cloud/api/1/user?next=/file_abcd/2/file&v=3'
    ])('does not derive a cache location from %s', (assetUrl) => {
        expect(windowsAssetArgs({ assetUrl })).toBeNull();
    });
    it('only permits a versioned security variant URL and never arbitrary API paths', () => {
        for (const path of [
            'variant/security',
            'variant/security?v=x',
            'variant/other?v=2',
            'variant/security?v=1&next=other',
            'variant/security?v=1#fragment'
        ]) {
            expect(resolveAssetDownloadUrl(url + path)).toBe('');
        }
    });
});
