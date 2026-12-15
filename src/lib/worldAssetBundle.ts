import { windowsAssetArgs } from '@/lib/windowsAsset';
import { commands } from '@/platform/tauri/bindings';

type WorldRecord = Record<string, unknown> & {
    assetUrl?: string;
    unityPackages?: unknown;
};

type WorldAssetBundleArgs = {
    fileId: string;
    fileVersion: number;
    variant: string;
    variantVersion: number;
};

type WorldCacheInfo = {
    inCache: boolean;
    cacheSize: string;
    cacheLocked: boolean;
    cachePath: string;
};

export function defaultWorldCacheInfo(): WorldCacheInfo {
    return {
        inCache: false,
        cacheSize: '',
        cacheLocked: false,
        cachePath: ''
    };
}

export function resolveWorldAssetBundleArgs(
    world: WorldRecord | null | undefined,
    sdkUnityVersion = ''
): WorldAssetBundleArgs | null {
    return windowsAssetArgs(world, sdkUnityVersion);
}

export async function readWorldCacheInfo(
    world: WorldRecord | null | undefined,
    sdkUnityVersion: string
): Promise<WorldCacheInfo> {
    const args = resolveWorldAssetBundleArgs(world, sdkUnityVersion);
    // A legacy partial directory lookup cannot prove that the current world is cached.
    if (!args?.variantVersion) {
        return defaultWorldCacheInfo();
    }
    const cacheInfo = await commands.assetBundleCheckVrchatCache(
        args.fileId,
        args.fileVersion,
        args.variant,
        args.variantVersion
    );
    const size = cacheInfo.Item1;
    const cacheLocked = cacheInfo.Item2;
    const cachePath = cacheInfo.Item3;
    return {
        inCache: size > 0,
        cacheSize: size > 0 ? `${(size / 1048576).toFixed(2)} MB` : '',
        cacheLocked,
        cachePath
    };
}
