import {
    commands,
    type CacheCleanupItem,
    type CacheSnapshot,
    type WorldMapping
} from '@/platform/tauri/bindings';
import { lookupWorld, versionNumbers } from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';
import { waitForNextWorld } from '@/services/worldIdentification';
import { useRuntimeStore } from '@/state/runtimeStore';

// The worker accepts up to 1024 items and rechecks the five-minute deadline.
// Leave time for reading the confirmation and obtaining the server receipt.
const MAX_CLEANUP_ITEMS = 1024;
export const VERIFICATION_SECONDS = 300;
const CONFIRMATION_MARGIN = 60;

export function cleanupKey(item: CacheCleanupItem) {
    return item.entry.directory + '/' + item.entry.version;
}

function older(before: string, after: string) {
    const a = versionNumbers(before);
    const b = versionNumbers(after);
    if (!a?.file || !a.variant || !b?.file || !b.variant) return false;
    return a.file < b.file || (a.file === b.file && a.variant < b.variant);
}

export function cleanupCandidates(data: CacheSnapshot): CacheCleanupItem[] {
    const known = new Map(data.mappings.map((m) => [m.directory, m]));
    const present = new Set(
        data.inventory.entries
            .filter((e) => e.kind === 'world' && e.complete)
            .map((e) => e.directory + '/' + e.version)
    );
    const unavailable = new Set(
        data.inventory.entries
            .filter(
                (e) =>
                    (e.locked || !e.complete || e.kind !== 'world') &&
                    known.get(e.directory)?.version === e.version
            )
            .map((e) => e.directory)
    );
    const items: CacheCleanupItem[] = [];
    for (const entry of data.inventory.entries) {
        if (
            entry.kind !== 'world' ||
            !entry.complete ||
            entry.locked ||
            !entry.touched
        )
            continue;
        const current = known.get(entry.directory);
        if (
            !current ||
            unavailable.has(entry.directory) ||
            !older(entry.version, current.version)
        )
            continue;
        items.push({
            entry,
            current,
            allowMissingCurrent: !present.has(
                current.directory + '/' + current.version
            )
        });
    }
    return items.sort(
        (a, b) =>
            Number(a.allowMissingCurrent) - Number(b.allowMissingCurrent) ||
            b.entry.bytes - a.entry.bytes
    );
}

export function stillSelected(
    before: CacheCleanupItem,
    latest?: CacheCleanupItem
) {
    return Boolean(
        latest &&
        cleanupKey(before) === cleanupKey(latest) &&
        before.current.worldId === latest.current.worldId &&
        before.current.version === latest.current.version &&
        before.entry.bytes === latest.entry.bytes &&
        before.entry.modified === latest.entry.modified &&
        before.entry.touched === latest.entry.touched &&
        before.allowMissingCurrent === latest.allowMissingCurrent
    );
}

function assertActive(catalog: ResourceCatalog, signal: AbortSignal) {
    const state = useRuntimeStore.getState();
    if (
        signal.aborted ||
        state.auth.currentUserId !== catalog.owner ||
        state.gameState.isGameRunning ||
        catalog.failed ||
        catalog.stale ||
        !catalog.data?.cleanupToken
    )
        throw new Error('Cache scope unavailable');
}

// Re-read the store and ask VRChat for fresh details. Never upgrade a
// duplicate-only selection to a deletion that may require a new download.
export async function verifyCleanup(
    catalog: ResourceCatalog,
    selected: CacheCleanupItem[],
    sdk: string,
    signal: AbortSignal,
    onProgress: (current: number) => void
) {
    assertActive(catalog, signal);
    const fresh = await catalog.refresh();
    assertActive(catalog, signal);
    if (
        !fresh?.store.online ||
        fresh.store.id !== catalog.id ||
        fresh.cleanupToken !== catalog.data?.cleanupToken
    )
        throw new Error('Cache changed');
    const latest = new Map(
        cleanupCandidates(fresh).map((item) => [cleanupKey(item), item])
    );
    const checked = new Map<string, WorldMapping | null>();
    const approved: CacheCleanupItem[] = [];
    for (const [index, candidate] of selected.entries()) {
        assertActive(catalog, signal);
        const oldest = approved[0]?.current.checkedAt;
        if (
            approved.length >= MAX_CLEANUP_ITEMS ||
            (oldest &&
                Date.now() / 1000 - oldest >=
                    VERIFICATION_SECONDS - CONFIRMATION_MARGIN)
        ) {
            return { approved, remaining: selected.slice(index) };
        }
        onProgress(index + 1);
        if (!stillSelected(candidate, latest.get(cleanupKey(candidate))))
            continue;
        const { worldId, directory, version } = candidate.current;
        if (!checked.has(worldId)) {
            if (checked.size) await waitForNextWorld(signal);
            assertActive(catalog, signal);
            checked.set(worldId, await lookupWorld(worldId, sdk));
        }
        assertActive(catalog, signal);
        const current = checked.get(worldId);
        if (
            current &&
            current.worldId === worldId &&
            current.directory === directory &&
            current.version === version
        )
            approved.push({ ...candidate, current });
    }
    return { approved, remaining: [] };
}

export async function cleanConfirmed(
    catalog: ResourceCatalog,
    token: string,
    approved: CacheCleanupItem[],
    signal: AbortSignal
) {
    assertActive(catalog, signal);
    const { owner, workspace, id, data, useLocal } = catalog;
    if (
        !token ||
        data?.cleanupToken !== token ||
        !approved.length ||
        approved.length > MAX_CLEANUP_ITEMS ||
        id !== data.store.id ||
        !data.store.online
    )
        throw new Error('Invalid cleanup');
    const latest = new Map(
        cleanupCandidates(data).map((item) => [cleanupKey(item), item])
    );
    const now = Math.floor(Date.now() / 1000);
    if (
        !approved.every(
            (item) =>
                stillSelected(item, latest.get(cleanupKey(item))) &&
                item.current.checkedAt >= now - VERIFICATION_SECONDS &&
                item.current.checkedAt <= now + 30
        )
    ) {
        throw new Error('Expired cleanup');
    }
    const result = useLocal
        ? await commands.assetBundleCleanOldVersions(owner, token, approved)
        : await commands.appDatasetSyncCleanCacheVersions(
              owner,
              workspace,
              id,
              token,
              approved
          );
    if (result.length !== approved.length)
        throw new Error('Missing cleanup receipt');
    return result;
}
