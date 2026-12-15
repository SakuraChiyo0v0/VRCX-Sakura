import { beforeEach, describe, expect, it, vi } from 'vitest';

import { commands, type GameDownload } from '@/platform/tauri/bindings';
import {
    gameMedian,
    gameRate,
    joinInventory,
    lookupWorld,
    resourceState,
    versionNumbers,
    worldCandidates,
    worldInput,
    worldKey,
    type ResourceEntry
} from '@/services/resourceCatalog';

import { overallSpeed, specificTarget } from './speedTest';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appWorldGet: vi.fn(), appAvatarGet: vi.fn() }
}));
const worldId = 'wrld_00000000-0000-4000-8000-000000000001';
const another = 'wrld_00000000-0000-4000-8000-000000000002';
const url =
    'https://api.vrchat.cloud/api/1/file/file_sample-0/19/variant/security?v=1797270096';
const world = {
    id: worldId,
    name: '月见海岸',
    unityPackages: [
        { platform: 'standalonewindows', variant: 'security', assetUrl: url }
    ]
};
const key = {
    directory: 'B0AB5102509D4590',
    version: '502a206b000000000000000013000000',
    worldId,
    name: world.name
};
const entry: ResourceEntry = {
    directory: key.directory,
    version: key.version,
    kind: 'world',
    complete: true,
    locked: false,
    modified: 0,
    touched: null,
    bytes: 110
};
beforeEach(() => vi.resetAllMocks());

describe('resource catalog', () => {
    it('derives the full key and retains no URLs, locations or credentials', async () => {
        expect(await worldKey(world, '')).toEqual(key);
        expect(
            await worldKey(
                { ...world, unityPackages: [], assetUrl: url.split('?')[0] },
                ''
            )
        ).toBeNull();
        expect(versionNumbers(key.version)).toEqual({
            file: 19,
            variant: 1797270096
        });
        expect(resourceState(entry, key)).toBe('match');
        expect(
            resourceState(
                { ...entry, version: 'a355046b000000000000000013000000' },
                key
            )
        ).toBe('variantChanged');
        expect(
            resourceState(
                { ...entry, version: 'a355046b000000000000000012000000' },
                key
            )
        ).toBe('fileChanged');
        expect(resourceState({ ...entry, complete: false }, key)).toBe(
            'incomplete'
        );
        expect(
            resourceState({ ...entry, directory: '0000000000000000' }, key)
        ).toBe('unidentified');
        expect(
            resourceState(
                { ...entry, version: '0'.repeat(6) + 'f'.repeat(26) },
                key
            )
        ).toBe('unidentified');
        expect(resourceState({ ...entry, kind: 'other' }, key)).toBe('other');
        const rows = joinInventory(
            { entries: [entry, { ...entry, kind: 'unknown' }], skipped: 1 },
            [{ ...key, checkedAt: 5 }]
        );
        expect(rows[0].link?.name).toBe(world.name);
        expect(rows[1].link).toBeUndefined();
    });
    it('does not assign a generic file query to the security catalog', async () => {
        expect(
            await worldKey(
                {
                    id: worldId,
                    assetUrl: url.replace('variant/security', 'file')
                },
                ''
            )
        ).toBeNull();
    });
    it('deduplicates visited worlds and drops all instance parameters', () => {
        expect(
            worldCandidates(
                [
                    worldId + ':private-1',
                    another + ':2~hidden',
                    another + ':655',
                    'private',
                    'not-an-id'
                ],
                [{ ...key, checkedAt: 500 }]
            )
        ).toEqual([another, worldId]);
        expect(
            worldInput('https://vrchat.com/home/world/' + worldId + '?ref=1')
        ).toBe(worldId);
        expect(
            worldInput(
                'https://vrchat.com/home/launch?worldId=' +
                    worldId +
                    '&instanceId=42'
            )
        ).toBe(worldId);
        expect(
            worldInput('https://example.com/home/world/' + worldId)
        ).toBeNull();
        expect(
            worldInput('https://vrchat.com@other.example/?worldId=' + worldId)
        ).toBeNull();
    });
    it('requires fresh matching details and stops on rate limits', async () => {
        const get = vi.mocked(commands.appWorldGet);
        get.mockResolvedValue({ status: 200, data: JSON.stringify(world) });
        expect(await lookupWorld(worldId, '')).toEqual({
            ...key,
            checkedAt: expect.any(Number)
        });
        expect(get).toHaveBeenCalledWith({ worldId, force: true, full: true });
        expect(await lookupWorld(another, '')).toBeNull();
        get.mockResolvedValue({ status: 429, data: '' });
        await expect(lookupWorld(worldId, '')).rejects.toThrow();
    });
});

describe('download comparisons', () => {
    it('keeps queueing out of the estimate and excludes unmeasurable durations', () => {
        const item: GameDownload = {
            localTime: '',
            kind: 'avatar',
            queuedSeconds: 428,
            transferSeconds: 2,
            megabytes: 4.7
        };
        const zero = { ...item, transferSeconds: 0 };
        expect(gameRate(item)).toBe(2.35);
        expect(gameRate(zero)).toBeNull();
        expect(gameMedian([zero, { ...item, megabytes: null }])).toBeNull();
        expect(gameMedian([zero, item, { ...item, megabytes: 8 }])).toBeCloseTo(
            3.175
        );
        expect(
            overallSpeed({
                bytes: 10000,
                timeToFirstByteMs: 1500,
                elapsedMs: 500,
                end: 'exhausted',
                averageBytesPerSecond: 20000,
                peakBytesPerSecond: 20000
            })
        ).toBe(5000);
    });
    it('never runs a pasted URL and does not fall back to a different specific resource', async () => {
        expect(await specificTarget('world', url)).toBeNull();
        expect(commands.appWorldGet).not.toHaveBeenCalled();
        vi.mocked(commands.appWorldGet).mockResolvedValue({
            status: 200,
            data: JSON.stringify(world)
        });
        expect(await specificTarget('world', worldId)).toEqual({
            kind: 'world',
            name: world.name,
            url
        });
        expect(await specificTarget('world', another)).toBeNull();
        const avatarId = worldId.replace('wrld_', 'avtr_');
        vi.mocked(commands.appAvatarGet).mockResolvedValue({
            ...world,
            id: avatarId,
            releaseStatus: 'private'
        });
        expect(await specificTarget('avatar', avatarId)).toBeNull();
        vi.mocked(commands.appAvatarGet).mockResolvedValue({
            ...world,
            id: avatarId,
            releaseStatus: 'public'
        });
        expect(
            await specificTarget(
                'avatar',
                'https://vrchat.com/home/avatar/' + avatarId
            )
        ).toEqual({ kind: 'avatar', name: world.name, url });
    });
});
