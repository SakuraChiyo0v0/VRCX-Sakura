import { commands } from '@/platform/tauri/bindings';
import {
    extractFileId,
    extractFileVersion,
    extractVariantVersion
} from '@/shared/utils/fileUtils';
import { isRecord } from '@/shared/utils/record';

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

const FILE_ENDPOINT = 'https://api.vrchat.cloud/api/1/file';

/**
 * 游戏下载世界和模型资源包时使用的地址：世界与模型共用同一个接口，区别只在文件。
 */
const VRCHAT_FILE_URL =
    /^https:\/\/api\.vrchat\.cloud\/api\/1\/file\/file_[0-9A-Za-z-]+\/[0-9]+(?:\/[0-9]+)?\/file(?:\?.*)?$/;

/**
 * 解析资源下载地址。
 */
export function resolveAssetDownloadUrl(assetUrl: string): string {
    const trimmed = assetUrl.trim();
    // 接口给出的地址就是游戏实际使用的地址，保持原样，避免重新拼接时丢掉路径里的变体段。
    if (VRCHAT_FILE_URL.test(trimmed)) {
        return trimmed;
    }
    const fileId = extractFileId(trimmed);
    const version = Number.parseInt(extractFileVersion(trimmed), 10);
    if (!fileId || !Number.isFinite(version)) {
        return '';
    }
    const variantVersion =
        Number.parseInt(extractVariantVersion(trimmed), 10) || 0;
    return `${FILE_ENDPOINT}/${fileId}/${version}/file?v=${variantVersion}`;
}

/**
 * 取世界或模型在 PC 平台上的资源下载地址，优先使用接口给出的原始地址。
 */
function resolveWindowsAssetUrl(asset: Record<string, unknown>): string {
    const packages = Array.isArray(asset.unityPackages)
        ? asset.unityPackages
        : [];
    for (let index = packages.length - 1; index >= 0; index -= 1) {
        const unityPackage = packages[index];
        if (
            !isRecord(unityPackage) ||
            unityPackage.platform !== 'standalonewindows'
        ) {
            continue;
        }
        const url = resolveAssetDownloadUrl(pickString(unityPackage.assetUrl));
        if (url) {
            return url;
        }
    }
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
    return targets.filter((target) => {
        if (seen.has(target.url)) {
            return false;
        }
        seen.add(target.url);
        return true;
    });
}

export async function loadWorldSpeedTestTargets(): Promise<SpeedTestTarget[]> {
    const response = await commands.appVrchatSearchWorldsGet({
        params: {
            n: 20,
            sort: 'popularity',
            order: 'descending',
            releaseStatus: 'public',
            platform: 'standalonewindows'
        },
        option: null
    });
    if (response.status !== 200) {
        throw new Error(
            `VRChat worlds request failed with HTTP ${response.status}`
        );
    }
    const targets: SpeedTestTarget[] = [];
    // 搜索结果里的 unityPackages 不带 assetUrl，需要取完整世界对象才能得到下载地址。
    for (const world of collectRecords(
        unwrapJson(response.data),
        'worlds'
    ).slice(0, 5)) {
        const worldId = pickString(world.id);
        if (!worldId) {
            continue;
        }
        const detail = await commands.appWorldGet({
            worldId,
            force: false,
            full: true
        });
        if (detail.status !== 200) {
            throw new Error(
                `VRChat world request failed with HTTP ${detail.status}`
            );
        }
        const worldJson = unwrapJson(detail.data);
        const url = isRecord(worldJson)
            ? resolveWindowsAssetUrl(worldJson)
            : '';
        if (!url) {
            continue;
        }
        targets.push({
            kind: 'world',
            name: pickString(world.name),
            url
        });
    }
    return uniqueByUrls(targets);
}

export async function loadAvatarSpeedTestTargets(
    currentAvatarId = '',
    vrchatFavoriteAvatarIds: readonly string[] = []
): Promise<SpeedTestTarget[]> {
    const response = await commands
        .appVrchatAvatarListByUserGet({
            user: 'me',
            n: 20,
            offset: 0,
            sort: 'updated',
            order: 'descending',
            releaseStatus: 'public'
        })
        .catch(() => null);
    const listed =
        response?.status === 200
            ? collectRecords(unwrapJson(response.data), 'avatars')
            : [];
    const targets: SpeedTestTarget[] = [];
    const addTarget = (avatar: Record<string, unknown>) => {
        if (avatar.releaseStatus && avatar.releaseStatus !== 'public') {
            return false;
        }
        if (
            Array.isArray(avatar.unityPackages) &&
            avatar.unityPackages.length &&
            !avatar.unityPackages.some(
                (item) =>
                    isRecord(item) && item.platform === 'standalonewindows'
            )
        ) {
            return false;
        }
        const url = resolveWindowsAssetUrl(avatar);
        if (url) {
            targets.push({
                kind: 'avatar',
                name: pickString(avatar.name),
                url
            });
        }
        return Boolean(url);
    };
    const missingDetails = listed.filter((avatar) => !addTarget(avatar));
    if (targets.length > 0) {
        return uniqueByUrls(targets);
    }
    const favorites = await commands.appFavoriteList('avatar').catch(() => []);
    const avatarIds = new Set(
        [
            currentAvatarId,
            ...vrchatFavoriteAvatarIds,
            ...favorites.map((favorite) => pickString(favorite.avatarId)),
            ...missingDetails.map((avatar) => pickString(avatar.id))
        ].filter((id) => id.startsWith('avtr_'))
    );

    for (const avatarId of [...avatarIds].slice(0, 5)) {
        const detail = await commands
            .appAvatarGet({ avatarId, full: true, fresh: false })
            .catch(() => null);
        if (isRecord(detail) && detail.releaseStatus === 'public') {
            addTarget(detail);
        }
    }
    return uniqueByUrls(targets);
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
