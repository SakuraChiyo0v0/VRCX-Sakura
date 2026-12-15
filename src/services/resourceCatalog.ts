import { windowsAssetArgs } from '@/lib/windowsAsset';
import {
    commands,
    type GameDownload,
    type Inventory,
    type WorldMapping
} from '@/platform/tauri/bindings';
import { isRecord } from '@/shared/utils/record';

export type ResourceEntry = Inventory['entries'][number];
export type CachedWorld = Pick<
    WorldMapping,
    'directory' | 'version' | 'worldId' | 'name'
>;
export type MatchState =
    | 'match'
    | 'fileChanged'
    | 'variantChanged'
    | 'unidentified'
    | 'other'
    | 'incomplete';

const worldPattern =
    /^wrld_[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
export function worldInput(value: string): string | null {
    const input = value.trim();
    if (worldPattern.test(input)) return input;
    try {
        const url = new URL(input);
        if (url.origin !== 'https://vrchat.com' || url.username || url.password)
            return null;
        const id =
            /^\/home\/world\/([^/]+)\/?$/.exec(url.pathname)?.[1] ??
            url.searchParams.get('worldId');
        return id && worldPattern.test(id) ? id : null;
    } catch {
        return null;
    }
}

function hex(bytes: Uint8Array) {
    return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

// A current version is only known when the API returned both numbers.
// The first and last words are little-endian. See asset-cache::asset_version.
export async function worldKey(
    value: unknown,
    sdk: string
): Promise<CachedWorld | null> {
    if (
        !isRecord(value) ||
        typeof value.id !== 'string' ||
        !worldPattern.test(value.id)
    )
        return null;
    const args = windowsAssetArgs(value, sdk, { requireSecurity: true });
    if (!args?.variantVersion) return null;
    const digest = await crypto.subtle.digest(
        'SHA-256',
        new TextEncoder().encode(args.fileId + args.variant)
    );
    const bytes = new Uint8Array(16);
    const view = new DataView(bytes.buffer);
    view.setUint32(0, args.variantVersion, true);
    view.setUint32(12, args.fileVersion, true);
    return {
        directory: hex(new Uint8Array(digest, 0, 8)).toUpperCase(),
        version: hex(bytes),
        worldId: value.id,
        name:
            typeof value.name === 'string' && value.name.trim()
                ? value.name.trim()
                : value.id
    };
}
export function versionNumbers(key: string) {
    if (!/^[0-9a-f]{8}0{16}[0-9a-f]{8}$/.test(key)) return null;
    const view = new DataView(
        Uint8Array.from(key.match(/../g) ?? [], (s) => Number.parseInt(s, 16))
            .buffer
    );
    return { file: view.getUint32(12, true), variant: view.getUint32(0, true) };
}
export function resourceState(
    entry: ResourceEntry,
    mapping?: CachedWorld
): MatchState {
    if (!entry.complete) return 'incomplete';
    if (entry.kind !== 'world')
        return entry.kind === 'other' ? 'other' : 'unidentified';
    if (!mapping || entry.directory !== mapping.directory)
        return 'unidentified';
    if (entry.version === mapping.version) return 'match';
    const before = versionNumbers(entry.version);
    const after = versionNumbers(mapping.version);
    if (!before || !after) return 'unidentified';
    return before.file === after.file ? 'variantChanged' : 'fileChanged';
}

export function formatBytes(size: number): string {
    const unit =
        size >= 1024 ** 3 ? 3 : size >= 1024 ** 2 ? 2 : size >= 1024 ? 1 : 0;
    return (
        (size / 1024 ** unit).toFixed(unit ? 2 : 0) +
        ' ' +
        ['B', 'KiB', 'MiB', 'GiB'][unit]
    );
}

export function gameRate(item: GameDownload) {
    return item.transferSeconds && item.megabytes !== null && item.megabytes > 0
        ? item.megabytes / item.transferSeconds
        : null;
}

export function gameMedian(items: GameDownload[]) {
    const speeds = items
        .map(gameRate)
        .filter((v) => v !== null)
        .sort((a, b) => a - b);
    if (!speeds.length) return null;
    const mid = Math.floor(speeds.length / 2);
    return speeds.length % 2
        ? speeds[mid]
        : (speeds[mid - 1] + speeds[mid]) / 2;
}

// Never submit locations, instance identifiers or access parameters to the catalog.
export function worldCandidates(locations: string[], known: WorldMapping[]) {
    const byCheck = new Map(
        known.map((link) => [link.worldId, link.checkedAt])
    );
    const ids = new Set([
        ...locations.map((location) => location.split(':', 1)[0]),
        ...byCheck.keys()
    ]);
    return [...ids]
        .filter((id) => worldPattern.test(id))
        .sort((a, b) => (byCheck.get(a) ?? 0) - (byCheck.get(b) ?? 0));
}

export async function lookupWorld(
    worldId: string,
    sdk: string
): Promise<WorldMapping | null> {
    const checkedAt = Math.floor(Date.now() / 1000);
    const result = await commands.appWorldGet({
        worldId,
        force: true,
        full: true
    });
    if (result.status === 404 || result.status === 403) return null;
    if (result.status !== 200) throw new Error('world lookup unavailable');
    const key = await worldKey(JSON.parse(result.data), sdk);
    return key && key.worldId === worldId ? { ...key, checkedAt } : null;
}

export function joinInventory(inventory: Inventory, mappings: WorldMapping[]) {
    const links = new Map(mappings.map((link) => [link.directory, link]));
    const rows = inventory.entries.map((entry) => {
        const link =
            entry.kind === 'world' ? links.get(entry.directory) : undefined;
        return { entry, link, state: resourceState(entry, link) };
    });
    return rows.sort(
        (a, b) =>
            Number(b.entry.kind === 'world') -
                Number(a.entry.kind === 'world') ||
            b.entry.modified - a.entry.modified
    );
}

export type ResourceRow = ReturnType<typeof joinInventory>[number];
