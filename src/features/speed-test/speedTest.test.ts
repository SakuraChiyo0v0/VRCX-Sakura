import { beforeEach, describe, expect, it, vi } from 'vitest';

import { commands } from '@/platform/tauri/bindings';
import { PlatformCommandError } from '@/platform/tauri/errors';

import {
    evaluateSpeedTest,
    formatSpeed,
    loadAvatarSpeedTestTargets,
    loadWorldSpeedTestTargets,
    resolveAssetDownloadUrl,
    speedTestFailure,
    speedTimeline
} from './speedTest';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appVrchatSearchWorldsGet: vi.fn(),
        appWorldGet: vi.fn(),
        appVrchatAvatarListByUserGet: vi.fn(),
        appFavoriteList: vi.fn(),
        appAvatarGet: vi.fn()
    }
}));

const FILE = 'https://api.vrchat.cloud/api/1/file';

beforeEach(() => vi.resetAllMocks());

describe('loadWorldSpeedTestTargets', () => {
    it('checks only the first ordinary result for a more representative variant', async () => {
        const base = FILE + '/file_abcd/4/';
        const candidates = ['wrld_1', 'wrld_2'].map((id, i) => ({
            id,
            name: id,
            assetUrl: FILE + '/file_abcd/' + (4 + i) + '/file'
        }));
        vi.mocked(commands.appVrchatSearchWorldsGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify(candidates)
        });
        vi.mocked(commands.appWorldGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify({
                id: 'wrld_1',
                unityPackages: [
                    {
                        platform: 'standalonewindows',
                        assetUrl: base + 'variant/security?v=10'
                    },
                    { platform: 'standalonewindows', assetUrl: base + 'file' }
                ]
            })
        });
        const result = await loadWorldSpeedTestTargets();
        expect(commands.appWorldGet).toHaveBeenCalledTimes(1);
        expect(result.map((x) => x.url)).toEqual([
            base + 'variant/security?v=10',
            candidates[1].assetUrl
        ]);
    });
    it('prefers an available variant without additional requests', async () => {
        const url = FILE + '/file_abcd/4/variant/security?v=10';
        vi.mocked(commands.appVrchatSearchWorldsGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify([
                { id: 'wrld_1', assetUrl: FILE + '/file_1234/4/file' },
                { id: 'wrld_2', assetUrl: url }
            ])
        });
        const result = await loadWorldSpeedTestTargets();
        expect(commands.appWorldGet).not.toHaveBeenCalled();
        expect(result[0].url).toBe(url);
    });
    it.each([401, 429])(
        'never retries a %i while upgrading an ordinary file',
        async (status) => {
            vi.mocked(commands.appVrchatSearchWorldsGet).mockResolvedValue({
                status: 200,
                data: JSON.stringify([
                    { id: 'wrld_1', assetUrl: FILE + '/file_1234/4/file' }
                ])
            });
            vi.mocked(commands.appWorldGet).mockResolvedValue({
                status,
                data: ''
            });
            await expect(loadWorldSpeedTestTargets()).rejects.toMatchObject({
                statusCode: status
            });
            expect(commands.appWorldGet).toHaveBeenCalledTimes(1);
        }
    );
    it('keeps usable targets when another world is unavailable', async () => {
        vi.mocked(commands.appVrchatSearchWorldsGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify([
                { id: 'wrld_gone' },
                { id: 'wrld_ready', name: 'Available' }
            ])
        });
        vi.mocked(commands.appWorldGet).mockImplementation(
            async ({ worldId }) =>
                worldId === 'wrld_gone'
                    ? { status: 404, data: '' }
                    : {
                          status: 200,
                          data: JSON.stringify({
                              unityPackages: [
                                  {
                                      platform: 'standalonewindows',
                                      assetUrl: FILE + '/file_abcd/4/file'
                                  }
                              ]
                          })
                      }
        );
        expect(await loadWorldSpeedTestTargets()).toEqual([
            {
                kind: 'world',
                name: 'Available',
                url: FILE + '/file_abcd/4/file'
            }
        ]);
    });

    it('fetches the full world to resolve asset urls missing from search results', async () => {
        vi.mocked(commands.appVrchatSearchWorldsGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify([
                {
                    id: 'wrld_aaaa',
                    name: 'World A',
                    unityPackages: [{ platform: 'standalonewindows' }]
                },
                { id: 'wrld_bbbb', name: 'World B' }
            ])
        });
        vi.mocked(commands.appWorldGet).mockImplementation(
            async ({ worldId }) => ({
                status: 200,
                data: JSON.stringify(
                    worldId === 'wrld_aaaa'
                        ? {
                              unityPackages: [
                                  {
                                      platform: 'standalonewindows',
                                      assetUrl: `${FILE}/file_aaaa-1/12/file?v=3`
                                  }
                              ]
                          }
                        : { unityPackages: [] }
                )
            })
        );
        expect(await loadWorldSpeedTestTargets()).toEqual([
            {
                kind: 'world',
                name: 'World A',
                url: `${FILE}/file_aaaa-1/12/file?v=3`
            }
        ]);
        expect(commands.appWorldGet).toHaveBeenCalledWith({
            worldId: 'wrld_aaaa',
            force: false,
            full: true
        });
    });
});

describe('loadAvatarSpeedTestTargets', () => {
    it('uses the security version from the first public model detail when omitted by the list', async () => {
        const avatar = {
            id: 'avtr_1',
            name: 'Av',
            releaseStatus: 'public',
            assetUrl: FILE + '/file_123/4/file'
        };
        const updated = {
            ...avatar,
            assetUrl: FILE + '/file_123/4/variant/security?v=11'
        };
        const list = [
            avatar,
            { ...avatar, id: 'avtr_2', assetUrl: FILE + '/file_234/3/file' }
        ];
        vi.mocked(commands.appVrchatAvatarListByUserGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify(list)
        });
        vi.mocked(commands.appFavoriteList).mockResolvedValue([]);
        vi.mocked(commands.appAvatarGet).mockResolvedValue(updated);
        const targets = await loadAvatarSpeedTestTargets();
        expect(commands.appAvatarGet).toHaveBeenCalledTimes(1);
        expect(targets.map((t) => t.url)).toEqual([
            updated.assetUrl,
            list[1].assetUrl
        ]);
    });
    it('uses a featured PC avatar when no user model or favorite is available', async () => {
        vi.mocked(commands.appFavoriteList).mockResolvedValue([]);
        vi.mocked(commands.appVrchatAvatarListByUserGet).mockImplementation(
            async ({ featuredPc }) => ({
                status: 200,
                data: JSON.stringify(
                    featuredPc
                        ? [{ id: 'avtr_featured', releaseStatus: 'public' }]
                        : []
                )
            })
        );
        const assetUrl =
            'https://file-variants.vrchat.cloud/vrchat-assets/model?version=2';
        vi.mocked(commands.appAvatarGet).mockResolvedValue({
            name: 'Featured',
            releaseStatus: 'public',
            unityPackages: [
                {
                    platform: 'android',
                    assetUrl: 'https://files.vrchat.cloud/android'
                },
                { platform: 'standalonewindows', assetUrl }
            ]
        });
        expect(await loadAvatarSpeedTestTargets()).toEqual([
            {
                kind: 'avatar',
                name: 'Featured',
                url: assetUrl
            }
        ]);
        expect(commands.appVrchatAvatarListByUserGet).toHaveBeenLastCalledWith(
            expect.objectContaining({ featuredPc: true })
        );
    });

    it.each([
        { source: 'local', vrchatIds: [] },
        { source: 'VRChat', vrchatIds: ['avtr_favorite'] }
    ])(
        'uses a public PC $source favorite when no uploaded avatar is available',
        async ({ vrchatIds }) => {
            vi.mocked(commands.appVrchatAvatarListByUserGet).mockResolvedValue({
                status: 200,
                data: '[]'
            });
            vi.mocked(commands.appFavoriteList).mockResolvedValue(
                vrchatIds.length
                    ? []
                    : [
                          {
                              avatarId: 'avtr_favorite',
                              groupId: 1,
                              groupName: 'avatars',
                              createdAt: ''
                          }
                      ]
            );
            vi.mocked(commands.appAvatarGet).mockImplementation(
                async ({ avatarId }) =>
                    avatarId === 'avtr_current'
                        ? { releaseStatus: 'private' }
                        : {
                              name: 'Favorite',
                              releaseStatus: 'public',
                              unityPackages: [
                                  {
                                      platform: 'standalonewindows',
                                      assetUrl:
                                          FILE + '/file_aaaa-1/12/file?v=3'
                                  }
                              ]
                          }
            );
            expect(
                await loadAvatarSpeedTestTargets('avtr_current', vrchatIds)
            ).toEqual([
                {
                    kind: 'avatar',
                    name: 'Favorite',
                    url: FILE + '/file_aaaa-1/12/file?v=3'
                }
            ]);
            expect(commands.appAvatarGet).toHaveBeenCalledWith({
                avatarId: 'avtr_favorite',
                full: true,
                fresh: false
            });
        }
    );
});

describe('resolveAssetDownloadUrl', () => {
    it('preserves the official CDN URL and its signature', () => {
        const url =
            'https://files.vrchat.cloud.s3.us-east-1.amazonaws.com/model?X-Amz-Signature=abc%2F123';
        expect(resolveAssetDownloadUrl(url)).toBe(url);
        const legacy = 'https://files.vrchat.cloud/file_1234-abcd/3/file?v=2';
        expect(resolveAssetDownloadUrl(legacy)).toBe(legacy);
        expect(
            resolveAssetDownloadUrl('https://example.com/file_1234/3/1/file')
        ).toBe('');
        expect(
            resolveAssetDownloadUrl('https://api.vrchat.cloud/api/1/auth/user')
        ).toBe('');
    });

    it('keeps api.vrchat.cloud file urls untouched', () => {
        const url =
            'https://api.vrchat.cloud/api/1/file/file_1234-abcd/3/1/file?v=2';
        expect(resolveAssetDownloadUrl(`  ${url}  `)).toBe(url);
    });

    it('returns an empty string when no file can be resolved', () => {
        expect(resolveAssetDownloadUrl('')).toBe('');
        expect(resolveAssetDownloadUrl('https://example.com/a')).toBe('');
    });
});

describe('speedTestFailure', () => {
    it('classifies a transport failure and only rotates inaccessible targets', () => {
        expect(
            speedTestFailure(
                new Error(
                    'app__vrchat_search_worlds_get: error sending request for url'
                )
            ).key
        ).toBe('connection_failed');
        const forbidden = new PlatformCommandError({
            code: 'vrchat_api',
            statusCode: 403,
            message: 'HTTP 403'
        });
        const loggedOut = new PlatformCommandError({
            code: 'vrchat_api',
            statusCode: 401,
            message: 'HTTP 401'
        });
        expect(speedTestFailure(forbidden)).toEqual({
            key: 'file_forbidden',
            tryNext: true
        });
        expect(speedTestFailure(loggedOut)).toEqual({ key: 'requires_login' });
    });
});

describe('evaluateSpeedTest', () => {
    it('maps average speed to a verdict level', () => {
        expect(evaluateSpeedTest(20 * 1024 * 1024).level).toBe('excellent');
        expect(evaluateSpeedTest(5 * 1024 * 1024)).toEqual({
            level: 'good',
            key: 'speed_test.verdict_good'
        });
        expect(evaluateSpeedTest(2 * 1024 * 1024).level).toBe('fair');
        expect(evaluateSpeedTest(0.6 * 1024 * 1024).level).toBe('poor');
        expect(evaluateSpeedTest(0.3 * 1024 * 1024).level).toBe('bad');
    });

    it('is unknown without a usable measurement', () => {
        expect(evaluateSpeedTest(null).level).toBe('unknown');
        expect(evaluateSpeedTest(Number.NaN).level).toBe('unknown');
    });
});

describe('formatSpeed', () => {
    it('formats in MB/s and marks very small speeds', () => {
        expect(formatSpeed(2.5 * 1024 * 1024)).toBe('2.50 MB/s');
        expect(formatSpeed(1000)).toBe('< 0.01 MB/s');
        expect(formatSpeed(undefined)).toBe('0 MB/s');
    });
});

describe('speedTimeline', () => {
    it('converts progress samples into instantaneous speeds', () => {
        expect(
            speedTimeline([
                { elapsedMs: 0, bytes: 0 },
                { elapsedMs: 1000, bytes: 2000 },
                { elapsedMs: 2000, bytes: 5000 }
            ])
        ).toEqual([2000, 3000]);
        expect(speedTimeline([])).toEqual([]);
    });
});
