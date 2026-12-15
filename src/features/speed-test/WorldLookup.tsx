import { Globe2Icon, SearchIcon, SquareIcon } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import {
    lookupWorld,
    worldCandidates,
    worldInput
} from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';

const BATCH = 20;
const DELAY = 1500;

export function WorldLookup({ catalog }: { catalog: ResourceCatalog }) {
    const { t } = useTranslation();
    const { owner, data, remember, stale, failed, useLocal } = catalog;
    const sdk = useVrchatConfigStore((state) =>
        String(state.snapshot?.sdkUnityVersion || '')
    );
    const [value, setValue] = useState('');
    const [phase, setPhase] = useState<'idle' | 'checking' | 'saving'>('idle');
    const busy = phase !== 'idle';
    const [feedback, setFeedback] = useState('');
    const [queue, setQueue] = useState<string[]>([]);
    const operation = useRef(0);
    const disabled = !owner || !data || stale || failed;
    useEffect(
        () => () => {
            operation.current += 1;
        },
        [owner, stale, failed]
    );

    async function identify(manual: boolean) {
        if (disabled || busy) return;
        const id = worldInput(value);
        if (manual && !id) {
            setFeedback(t('catalog.invalidWorld'));
            return;
        }
        const token = ++operation.current;
        const active = () =>
            token === operation.current &&
            useRuntimeStore.getState().auth.currentUserId === owner;
        const directories = new Set(
            data.inventory.entries
                .filter((e) => e.kind === 'world')
                .map((e) => e.directory)
        );
        const found: WorldMapping[] = [];
        let checked = 0;
        setPhase('checking');
        setFeedback(t('catalog.loading'));
        try {
            let candidates = id && manual ? [id] : queue;
            if (!manual && !candidates.length) {
                const previous = await commands.appGameLogRecentWorldIds(owner);
                candidates = worldCandidates(previous, data.mappings);
            }
            if (!active()) return;
            if (!candidates.length) {
                setFeedback(t('catalog.noHistory'));
                return;
            }
            const batch = candidates.slice(0, BATCH);
            let failedLookup = false;
            for (const candidate of batch) {
                if (checked > 0)
                    await new Promise((resolve) =>
                        window.setTimeout(resolve, DELAY)
                    );
                if (!active()) return;
                setFeedback(
                    t('catalog.checking', {
                        current: checked + 1,
                        total: batch.length
                    })
                );
                try {
                    const link = await lookupWorld(candidate, sdk);
                    if (!active()) return;
                    if (link && directories.has(link.directory))
                        found.push(link);
                    checked++;
                } catch {
                    failedLookup = true;
                    break;
                }
            }
            if (!active()) return;
            if (found.length) {
                // An already submitted database transaction cannot be cancelled by the UI.
                setPhase('saving');
                await remember(found);
            }
            if (!active()) return;
            if (!manual) setQueue(candidates.slice(checked));
            setFeedback(
                failedLookup
                    ? t('catalog.lookupFailed')
                    : manual && !found.length
                      ? t('catalog.notFound')
                      : t('catalog.identified', {
                            checked,
                            found: found.length
                        })
            );
        } catch {
            if (active()) setFeedback(t('catalog.lookupFailed'));
        } finally {
            if (token === operation.current) setPhase('idle');
        }
    }
    return (
        <div className="bg-muted/35 flex flex-col gap-2 rounded-lg border p-3">
            <form
                className="flex flex-wrap items-center gap-2"
                onSubmit={(event) => {
                    event.preventDefault();
                    void identify(true);
                }}
            >
                <Globe2Icon className="text-muted-foreground size-4 shrink-0" />
                <Input
                    aria-label={t('catalog.worldInput')}
                    className="min-w-36 flex-1"
                    value={value}
                    onChange={(event) => setValue(event.target.value)}
                    placeholder={t('catalog.worldInput')}
                    disabled={busy}
                />
                <Button
                    type="submit"
                    variant="outline"
                    size="sm"
                    disabled={disabled || busy || !value.trim()}
                >
                    <SearchIcon />
                    {t('catalog.verify')}
                </Button>
                {phase === 'checking' ? (
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => {
                            operation.current++;
                            setPhase('idle');
                            setFeedback(t('catalog.stopped'));
                        }}
                    >
                        <SquareIcon />
                        {t('speed_test.stop')}
                    </Button>
                ) : (
                    <Button
                        type="button"
                        variant="secondary"
                        size="sm"
                        disabled={disabled || busy}
                        onClick={() => void identify(false)}
                    >
                        {queue.length
                            ? t('catalog.continue', { remaining: queue.length })
                            : t('catalog.recent')}
                    </Button>
                )}
            </form>
            <p className="text-muted-foreground text-xs">
                {t(useLocal ? 'catalog.privateLookup' : 'catalog.sharedLookup')}
            </p>
            {feedback ? (
                <p role="status" className="text-xs">
                    {feedback}
                </p>
            ) : null}
        </div>
    );
}
