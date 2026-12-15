import { compareUnityVersion } from '@/shared/utils/avatar';
import { isRecord } from '@/shared/utils/record';

export function isWindowsAsset(
    pkg: unknown,
    sdkUnityVersion = ''
): pkg is Record<string, unknown> {
    return (
        isRecord(pkg) &&
        pkg.platform === 'standalonewindows' &&
        (!pkg.variant ||
            pkg.variant === 'standard' ||
            pkg.variant === 'security') &&
        (!sdkUnityVersion ||
            !pkg.unitySortNumber ||
            compareUnityVersion(String(pkg.unitySortNumber), sdkUnityVersion))
    );
}

export function securityPackage(pkg: Record<string, unknown>): boolean {
    return (
        pkg.variant === 'security' ||
        (typeof pkg.assetUrl === 'string' &&
            /\/variant\/security(?:\?|$)/.test(pkg.assetUrl))
    );
}

/** The last package can be the ordinary file paired with an earlier security URL. */
export function windowsPackages(
    asset: unknown,
    sdkUnityVersion = ''
): Record<string, unknown>[] {
    const source = isRecord(asset) ? asset : {};
    const all: unknown[] = Array.isArray(source.unityPackages)
        ? source.unityPackages
        : [];
    const candidates = all.filter((pkg) =>
        isWindowsAsset(pkg, sdkUnityVersion)
    );
    if (!candidates.length && sdkUnityVersion) return windowsPackages(asset);
    return candidates
        .reverse()
        .sort(
            (a, b) =>
                Number(b.unitySortNumber || 0) -
                    Number(a.unitySortNumber || 0) ||
                Number(securityPackage(b)) - Number(securityPackage(a))
        );
}

// Only a file reference in a VRChat resource path may identify a cache entry.
// In particular, never pick up a file ID or version from an unrelated query.
function cacheReference(raw: string) {
    let url: URL;
    try {
        url = new URL(raw);
    } catch {
        return null;
    }
    if (
        url.protocol !== 'https:' ||
        url.username ||
        url.password ||
        url.port ||
        url.hash
    )
        return null;
    let pathName = url.pathname;
    if (
        url.hostname === 'api.vrchat.cloud' &&
        pathName.startsWith('/api/1/file/')
    ) {
        pathName = pathName.slice('/api/1/file'.length);
    } else if (
        !['files.vrchat.cloud', 'file-variants.vrchat.cloud'].includes(
            url.hostname
        )
    ) {
        return null;
    }
    const path =
        /^\/(file_[\da-zA-Z-]+)\/(\d+)\/(?:\d+\/)?(?:file|variant\/security)$/.exec(
            pathName
        );
    if (!path || (url.search && !/^\?v=\d+$/.test(url.search))) return null;
    const fileVersion = Number(path[2]);
    const variantVersion = Number(url.searchParams.get('v') ?? 0);
    if (
        fileVersion < 1 ||
        fileVersion > 0x7fffffff ||
        variantVersion > 0x7fffffff
    )
        return null;
    return {
        fileId: path[1],
        fileVersion,
        variant: 'security',
        variantVersion
    };
}

export function windowsAssetArgs(
    asset: unknown,
    sdkUnityVersion = '',
    { requireSecurity = false } = {}
) {
    if (!isRecord(asset)) return null;
    const candidates = windowsPackages(asset, sdkUnityVersion);
    if (
        Array.isArray(asset.unityPackages) &&
        asset.unityPackages.length &&
        !candidates.length
    )
        return null;
    for (const pkg of [...candidates, { assetUrl: asset.assetUrl }]) {
        if (typeof pkg.assetUrl !== 'string') continue;
        // Local legacy lookups also accept /file?v=... . Only confirmed security
        // packages can establish a new association in a shared catalog.
        if (requireSecurity && !securityPackage(pkg)) continue;
        const args = cacheReference(pkg.assetUrl);
        if (args) return args;
    }
    return null;
}
