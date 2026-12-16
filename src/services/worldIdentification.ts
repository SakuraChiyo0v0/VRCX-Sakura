import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import { lookupWorld, worldCandidates } from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';

const SAVE_EVERY = 20;
const INTERVAL = 1500;

export type Identification = {
    phase: 'running' | 'stopped' | 'failed' | 'done';
    checked: number;
    total: number;
    found: number;
    manual: boolean;
    remaining: string[];
};

export function initialIdentification(manual: boolean): Identification {
    return {
        phase: 'running',
        checked: 0,
        total: 0,
        found: 0,
        manual,
        remaining: []
    };
}

export function waitForNextWorld(signal: AbortSignal) {
    return new Promise<void>((resolve) => {
        const timer = window.setTimeout(finish, INTERVAL);
        function finish() {
            signal.removeEventListener('abort', finish);
            window.clearTimeout(timer);
            resolve();
        }
        signal.addEventListener('abort', finish, { once: true });
    });
}

// Only the window owns the run. A disconnected catalog revokes write access;
// a user stop still permits saving matches completed before the stop.
export async function identifyWorlds({
    source,
    sdk,
    manualId,
    resume,
    signal,
    progress
}: {
    source: () => ResourceCatalog | null;
    sdk: string;
    manualId?: string;
    resume?: Identification;
    signal: AbortSignal;
    progress: (value: Identification) => void;
}) {
    const catalog = source();
    if (!catalog?.data) return;
    const start = resume ?? initialIdentification(Boolean(manualId));
    let pending = start.remaining;
    let checked = start.checked;
    let found = start.found;
    let total = start.total;
    let saved = checked;
    const report = (phase: Identification['phase']) => {
        if (!source()) return;
        progress({
            phase,
            checked,
            found,
            total,
            manual: start.manual,
            remaining:
                phase === 'failed' || phase === 'stopped'
                    ? pending.slice(checked - start.checked)
                    : []
        });
    };

    try {
        if (manualId) pending = [manualId];
        else if (!pending.length) {
            const history = await commands.appGameLogRecentWorldIds(
                catalog.owner
            );
            if (!source()) return;
            pending = worldCandidates(history, catalog.data.mappings);
        }
        total = start.checked + pending.length;
        const batch: WorldMapping[] = [];
        let failed = false;
        report('running');

        async function save() {
            const current = source();
            if (!current?.data) return;
            if (batch.length) {
                const directories = new Set(
                    current.data.inventory.entries
                        .filter((e) => e.kind === 'world')
                        .map((e) => e.directory)
                );
                const matches = batch.filter((item) =>
                    directories.has(item.directory)
                );
                if (matches.length) await current.remember(matches);
                found += matches.length;
                batch.length = 0;
            }
            saved = checked;
        }

        for (const candidate of pending) {
            if (signal.aborted || !source()) break;
            if (checked > start.checked) await waitForNextWorld(signal);
            if (signal.aborted || !source()) break;
            try {
                const result = await lookupWorld(candidate, sdk);
                if (!source() || signal.aborted) break;
                if (result) batch.push(result);
                checked++;
            } catch {
                failed = !signal.aborted;
                break;
            }
            if (checked - saved === SAVE_EVERY) await save();
            report('running');
        }
        if (!source()) return;
        await save();
        report(failed ? 'failed' : signal.aborted ? 'stopped' : 'done');
    } catch {
        // Retry an uncommitted batch, never lose its matches on write failure.
        checked = saved;
        report('failed');
    }
}
