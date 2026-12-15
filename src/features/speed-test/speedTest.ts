import { windowsPackages } from '@/lib/windowsAsset';
import { commands, type SpeedTestReport } from '@/platform/tauri/bindings';
import { PlatformCommandError } from '@/platform/tauri/errors';
import { worldInput } from '@/services/resourceCatalog';
import { isRecord } from '@/shared/utils/record';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';

export type SpeedTestTargetKind = 'world' | 'avatar';

export type SpeedTestTarget = {
    kind: SpeedTestTargetKind;
    name: string;
    url: string;
};

export type SpeedTestProgressSample = {
    elapsedMs: number;
    bytes: number;
};

export type SpeedTestVerdictLevel =
    | 'excellent'
    | 'good'
    | 'fair'
    | 'poor'
    | 'bad'
    | 'unknown';

export type SpeedTestVerdict = {
    level: SpeedTestVerdictLevel;
    key: string;
};

/** 少于这个数据量时速度波动太大，不给出评估。 */
export const MIN_EVALUABLE_BYTES = 1024 * 1024;
/** 平均速度的评估门槛（字节/秒）。 */
export const VERDICT_THRESHOLDS: {
    level: SpeedTestVerdictLevel;
    minBps: number;
}[] = [
    { level: 'excellent', minBps: 10 * 1024 * 1024 },
    { level: 'good', minBps: 3 * 1024 * 1024 },
    { level: 'fair', minBps: 1024 * 1024 },
    { level: 'poor', minBps: 512 * 1024 }
];

const API_FILE_PATH =
    /^\/api\/1\/file\/file_[a-z0-9-]+\/[0-9]+(?:\/[0-9]+)?\/file$/i;
const SECURITY_FILE_PATH =
    /^\/api\/1\/file\/file_[a-z0-9-]+\/[0-9]+\/variant\/security$/i;
const S3_FILE_HOST =
    /^files\.vrchat\.cloud\.s3(?:\.[a-z0-9-]+)?\.amazonaws\.com$/;

export function resolveAssetDownloadUrl(assetUrl: string): string {
    const trimmed = assetUrl.trim();
    try {
        const url = new URL(trimmed);
        if (
            url.protocol !== 'https:' ||
            url.username ||
            url.password ||
            url.port
        ) {
            return '';
        }
        const host = url.hostname;
        if (host === 'api.vrchat.cloud') {
            if (API_FILE_PATH.test(url.pathname)) return trimmed;
            return SECURITY_FILE_PATH.test(url.pathname) &&
                /^\?v=[1-9]\d*$/.test(url.search) &&
                !url.hash
                ? trimmed
                : '';
        }
        const officialCdn =
            host.endsWith('.vrchat.cloud') ||
            host.endsWith('.vrchat.com') ||
            host === 'd348imysud55la.cloudfront.net' ||
            S3_FILE_HOST.test(host);
        return officialCdn && url.pathname !== '/' ? trimmed : '';
    } catch {
        return '';
    }
}

export function speedTestFailure(error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    const status =
        error instanceof PlatformCommandError ? error.statusCode : undefined;
    if (status === 401) return { key: 'requires_login' };
    if (status === 403) return { key: 'file_forbidden', tryNext: true };
    if (status === 404 || status === 410 || status === 416) {
        return { key: 'file_unavailable', tryNext: true };
    }
    if (status) return { key: 'http_error', status };
    if (message.includes('speed_test_invalid_response'))
        return { key: 'invalid_response', tryNext: true };
    if (message.includes('speed_test_redirect'))
        return { key: 'redirect_error', tryNext: true };
    if (/speed_test_connect_timeout|timed out/i.test(message))
        return { key: 'connection_timeout' };
    return { key: 'connection_failed' };
}

function requireSuccess(response: { status: number; data: string }) {
    if (response.status !== 200) {
        throw new PlatformCommandError({
            code: 'vrchat_api',
            statusCode: response.status,
            message: 'VRChat target discovery failed'
        });
    }
    return unwrapJson(response.data);
}

async function searchWorlds() {
    return requireSuccess(
        await commands.appVrchatSearchWorldsGet({
            params: {
                n: 20,
                sort: 'popularity',
                order: 'descending',
                releaseStatus: 'public',
                platform: 'standalonewindows'
            },
            option: null
        })
    );
}

function resolveWindowsAssetUrl(asset: Record<string, unknown>): string {
    const packages = windowsPackages(
        asset,
        String(useVrchatConfigStore.getState().snapshot?.sdkUnityVersion || '')
    );
    for (const pkg of packages) {
        const url = resolveAssetDownloadUrl(pickString(pkg.assetUrl));
        if (url) return url;
    }
    if (
        Array.isArray(asset.unityPackages) &&
        asset.unityPackages.length &&
        !packages.length
    )
        return '';
    return resolveAssetDownloadUrl(pickString(asset.assetUrl));
}

function unwrapJson(data: string): unknown {
    if (typeof data !== 'string' || data.length === 0) {
        return null;
    }
    try {
        return JSON.parse(data);
    } catch {
        return null;
    }
}

function pickString(value: unknown): string {
    return typeof value === 'string' ? value.trim() : '';
}

function collectRecords(
    json: unknown,
    listKey: string
): Record<string, unknown>[] {
    const source = Array.isArray(json)
        ? json
        : isRecord(json) && Array.isArray(json[listKey])
          ? json[listKey]
          : [];
    return source.filter(isRecord);
}

function uniqueByUrls(targets: SpeedTestTarget[]): SpeedTestTarget[] {
    const seen = new Set<string>();
    return targets
        .filter((target) => {
            if (seen.has(target.url)) {
                return false;
            }
            seen.add(target.url);
            return true;
        })
        .sort(
            (a, b) => Number(isVariantUrl(b.url)) - Number(isVariantUrl(a.url))
        );
}

export async function loadWorldSpeedTestTargets(): Promise<SpeedTestTarget[]> {
    const worlds = await searchWorlds().catch((error: unknown) => {
        if (speedTestFailure(error).key !== 'connection_failed') throw error;
        return searchWorlds();
    });
    const candidates = collectRecords(worlds, 'worlds')
        .slice(0, 5)
        .map((world) => ({
            worldId: pickString(world.id),
            name: pickString(world.name),
            url: resolveWindowsAssetUrl(world)
        }));
    // Search can return only the ordinary file. Check the default candidate
    // once, without expanding every complete search result into a detail request.
    const upgrade = candidates.some((item) => isVariantUrl(item.url))
        ? undefined
        : candidates.find((item) => item.worldId && item.url);
    const results = await Promise.allSettled(
        candidates.map(async (candidate) => {
            const { worldId, name } = candidate;
            if (!worldId) return null;
            let { url } = candidate;
            if (!url || candidate === upgrade) {
                try {
                    const detail = requireSuccess(
                        await commands.appWorldGet({
                            worldId,
                            force: false,
                            full: true
                        })
                    );
                    if (
                        isRecord(detail) &&
                        (!detail.id || detail.id === worldId)
                    ) {
                        url = resolveWindowsAssetUrl(detail) || url;
                    }
                } catch (error) {
                    if (
                        !url ||
                        speedTestFailure(error).key !== 'connection_failed'
                    )
                        throw error;
                }
            }
            return url ? { kind: 'world' as const, name, url } : null;
        })
    );
    const targets = results.flatMap((result) =>
        result.status === 'fulfilled' && result.value ? [result.value] : []
    );
    const failure = results.find((result) => result.status === 'rejected');
    if (!targets.length && failure) throw failure.reason;
    return uniqueByUrls(targets);
}

function avatarTarget(avatar: Record<string, unknown>): SpeedTestTarget | null {
    if (avatar.releaseStatus !== 'public') return null;
    const url = resolveWindowsAssetUrl(avatar);
    return url ? { kind: 'avatar', name: pickString(avatar.name), url } : null;
}

async function publicListTargets(items: Record<string, unknown>[]) {
    const targets = items.flatMap((item) => {
        const target = avatarTarget(item);
        return target ? [{ id: pickString(item.id), target }] : [];
    });
    const first = targets[0];
    if (
        first?.id.startsWith('avtr_') &&
        !targets.some(({ target }) => isVariantUrl(target.url))
    ) {
        try {
            const detail = await commands.appAvatarGet({
                avatarId: first.id,
                full: true,
                fresh: false
            });
            if (isRecord(detail) && detail.id === first.id) {
                if (detail.releaseStatus !== 'public') targets.shift();
                else first.target = avatarTarget(detail) ?? first.target;
            }
        } catch (error) {
            if (speedTestFailure(error).key !== 'connection_failed')
                throw error;
        }
    }
    return targets.map(({ target }) => target);
}

async function loadAvatarDetails(
    ids: readonly string[]
): Promise<SpeedTestTarget[]> {
    const unique = [
        ...new Set(ids.filter((id) => id.startsWith('avtr_')))
    ].slice(0, 5);
    const results = await Promise.allSettled(
        unique.map(async (avatarId) => {
            let avatar = await commands.appAvatarGet({
                avatarId,
                full: true,
                fresh: false
            });
            if (
                isRecord(avatar) &&
                avatar.releaseStatus === 'public' &&
                !avatarTarget(avatar)
            ) {
                avatar = await commands.appAvatarGet({
                    avatarId,
                    full: true,
                    fresh: true
                });
            }
            return isRecord(avatar) ? avatarTarget(avatar) : null;
        })
    );
    return results.flatMap((result) =>
        result.status === 'fulfilled' && result.value ? [result.value] : []
    );
}

export async function loadAvatarSpeedTestTargets(
    currentAvatarId = '',
    vrchatFavoriteAvatarIds: readonly string[] = []
): Promise<SpeedTestTarget[]> {
    const base = {
        n: 20,
        sort: 'updated',
        order: 'descending',
        releaseStatus: 'public'
    } as const;
    const [own, favorites] = await Promise.all([
        commands
            .appVrchatAvatarListByUserGet({ ...base, user: 'me', offset: 0 })
            .catch(() => null),
        commands.appFavoriteList('avatar').catch(() => [])
    ]);
    const owned =
        own?.status === 200
            ? collectRecords(unwrapJson(own.data), 'avatars')
            : [];
    const targets = await publicListTargets(owned);
    if (!targets.length) {
        targets.push(
            ...(await loadAvatarDetails([
                currentAvatarId,
                ...owned.map((avatar) => pickString(avatar.id)),
                ...vrchatFavoriteAvatarIds,
                ...favorites.map((favorite) => pickString(favorite.avatarId))
            ]))
        );
    }
    if (targets.length >= 2) return uniqueByUrls(targets);

    let featured: Record<string, unknown>[];
    try {
        featured = collectRecords(
            requireSuccess(
                await commands.appVrchatAvatarListByUserGet({
                    ...base,
                    featuredPc: true,
                    n: 12
                })
            ),
            'avatars'
        );
    } catch (error) {
        if (targets.length) return uniqueByUrls(targets);
        throw error;
    }
    const featuredTargets = await publicListTargets(featured);
    targets.push(...featuredTargets);
    if (!featuredTargets.length) {
        targets.push(
            ...(await loadAvatarDetails(
                featured.map((avatar) => pickString(avatar.id))
            ))
        );
    }
    return uniqueByUrls(targets);
}

export function overallSpeed(report: SpeedTestReport): number | null {
    const elapsed = report.timeToFirstByteMs + report.elapsedMs;
    return elapsed > 0 && report.bytes > 0
        ? (report.bytes * 1000) / elapsed
        : null;
}

export function isVariantUrl(url: string) {
    try {
        const parsed = new URL(url);
        return (
            parsed.hostname === 'file-variants.vrchat.cloud' ||
            SECURITY_FILE_PATH.test(parsed.pathname)
        );
    } catch {
        return false;
    }
}

export async function specificTarget(
    kind: SpeedTestTargetKind,
    input: string
): Promise<SpeedTestTarget | null> {
    if (kind === 'world') {
        const worldId = worldInput(input);
        if (!worldId) return null;
        const world = requireSuccess(
            await commands.appWorldGet({ worldId, full: true, force: true })
        );
        if (!isRecord(world) || world.id !== worldId) return null;
        const url = resolveWindowsAssetUrl(world);
        return url ? { kind, url, name: pickString(world.name) } : null;
    }
    const avatarId = input
        .trim()
        .replace(
            /^https:\/\/vrchat\.com\/home\/avatar\/([^/?#]+)\/?(?:[?#].*)?$/,
            '$1'
        );
    if (
        !/^avtr_[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/i.test(
            avatarId
        )
    )
        return null;
    const avatar = await commands.appAvatarGet({
        avatarId,
        full: true,
        fresh: true
    });
    return isRecord(avatar) && avatar.id === avatarId
        ? avatarTarget(avatar)
        : null;
}

export function evaluateSpeedTest(
    averageBytesPerSecond: number | null | undefined
): SpeedTestVerdict {
    if (
        averageBytesPerSecond === null ||
        averageBytesPerSecond === undefined ||
        !Number.isFinite(averageBytesPerSecond)
    ) {
        return {
            level: 'unknown',
            key: 'speed_test.verdict_unknown'
        };
    }
    const threshold = VERDICT_THRESHOLDS.find(
        (item) => averageBytesPerSecond >= item.minBps
    );
    const level = threshold?.level ?? 'bad';
    return { level, key: `speed_test.verdict_${level}` };
}

export function formatSpeed(bytesPerSecond: number | null | undefined): string {
    if (
        bytesPerSecond === null ||
        bytesPerSecond === undefined ||
        !Number.isFinite(bytesPerSecond) ||
        bytesPerSecond <= 0
    ) {
        return '0 MB/s';
    }
    const megabytes = bytesPerSecond / (1024 * 1024);
    if (megabytes < 0.01) {
        return '< 0.01 MB/s';
    }
    return `${megabytes.toFixed(2)} MB/s`;
}

/**
 * 把轮询得到的进度换算成每个时间点的速度，用于绘制实时速度曲线。
 */
export function speedTimeline(samples: SpeedTestProgressSample[]): number[] {
    const speeds: number[] = [];
    for (let index = 1; index < samples.length; index += 1) {
        const previous = samples[index - 1];
        const current = samples[index];
        const elapsed = current.elapsedMs - previous.elapsedMs;
        if (elapsed <= 0) {
            continue;
        }
        speeds.push(((current.bytes - previous.bytes) * 1000) / elapsed);
    }
    return speeds;
}
