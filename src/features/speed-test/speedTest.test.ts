import { describe, expect, it, vi } from 'vitest';

import { commands } from '@/platform/tauri/bindings';

import {
    evaluateSpeedTest,
    formatSpeed,
    loadWorldSpeedTestTargets,
    resolveAssetDownloadUrl,
    speedTimeline
} from './speedTest';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appVrchatSearchWorldsGet: vi.fn(),
        appWorldGet: vi.fn()
    }
}));

const FILE = 'https://api.vrchat.cloud/api/1/file';

describe('loadWorldSpeedTestTargets', () => {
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

describe('resolveAssetDownloadUrl', () => {
    it('builds the file endpoint used by the game', () => {
        expect(
            resolveAssetDownloadUrl(
                'https://files.vrchat.cloud/file_1234-abcd/3/file?v=2'
            )
        ).toBe('https://api.vrchat.cloud/api/1/file/file_1234-abcd/3/file?v=2');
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

describe('evaluateSpeedTest', () => {
    it('maps average speed to a verdict level', () => {
        expect(evaluateSpeedTest(20 * 1024 * 1024).level).toBe('excellent');
        expect(evaluateSpeedTest(5 * 1024 * 1024).level).toBe('good');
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
