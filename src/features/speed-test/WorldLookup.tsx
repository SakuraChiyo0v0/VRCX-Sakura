import { Globe2Icon, SearchIcon, SquareIcon } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { worldInput } from '@/services/resourceCatalog';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';
import { Progress } from '@/ui/shadcn/progress';

import { useWorldLookup } from './WorldLookupProvider';
import { WorldStage } from './WorldStage';

export function WorldLookup() {
    const { t } = useTranslation();
    const { catalog, busy, status, start, stop, stopping } = useWorldLookup();
    const { owner, data, stale, failed, useLocal } = catalog;
    const [value, setValue] = useState('');
    const [invalid, setInvalid] = useState(false);
    const worldId = worldInput(value);
    const disabled = !owner || !data || stale || failed;
    const remaining = status && !status.manual ? status.remaining.length : 0;

    function feedback() {
        if (invalid) return t('catalog.invalidWorld');
        if (!status) return '';
        const { checked, found, total, phase, manual } = status;
        if (phase === 'failed') return t('catalog.lookupFailed');
        if (phase === 'stopped') return t('catalog.stopped');
        if (stopping) return t('catalog.stopping');
        if (phase === 'running')
            return total
                ? t('catalog.checking', {
                      current: Math.min(checked + 1, total),
                      total
                  })
                : t('catalog.loading');
        if (!total) return t('catalog.noHistory');
        if (manual && !found) return t('catalog.notFound');
        return t('catalog.identified', { checked, found });
    }

    return (
        <div className="bg-muted/35 flex flex-col gap-2 rounded-lg border p-3">
            <form
                className="flex flex-wrap items-center gap-2"
                onSubmit={(event) => {
                    event.preventDefault();
                    const id = worldInput(value);
                    setInvalid(!id);
                    if (id) start(id);
                }}
            >
                <Globe2Icon className="text-muted-foreground size-4 shrink-0" />
                <Input
                    aria-label={t('catalog.worldInput')}
                    className="min-w-36 flex-1"
                    value={value}
                    onChange={(event) => {
                        setInvalid(false);
                        setValue(event.target.value);
                    }}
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
                {busy ? (
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={stopping}
                        onClick={stop}
                    >
                        <SquareIcon />
                        {t('speed_test.stop')}
                    </Button>
                ) : (
                    <Button
                        type="button"
                        variant="secondary"
                        size="sm"
                        disabled={disabled}
                        onClick={() => {
                            setInvalid(false);
                            start();
                        }}
                    >
                        {remaining
                            ? t('catalog.continue', { remaining })
                            : t('catalog.recent')}
                    </Button>
                )}
            </form>
            {useLocal && worldId && !disabled && data?.cleanupToken && (
                <WorldStage
                    key={JSON.stringify([owner, data.cleanupToken, worldId])}
                    owner={owner}
                    token={data.cleanupToken}
                    worldId={worldId}
                    entries={data.inventory.entries}
                    busy={busy}
                />
            )}
            <p className="text-muted-foreground text-xs">
                {t(useLocal ? 'catalog.privateLookup' : 'catalog.sharedLookup')}
            </p>
            {status || invalid ? (
                <div className="flex flex-col gap-2 text-xs tabular-nums">
                    <div className="flex flex-wrap items-center justify-between gap-1">
                        <span role="status">{feedback()}</span>
                        {status &&
                        !status.manual &&
                        status.total > 0 &&
                        status.phase !== 'done' ? (
                            <span className="text-muted-foreground">
                                {t('catalog.savedMatches', {
                                    found: status.found
                                })}
                            </span>
                        ) : null}
                    </div>
                    {status && busy && !status.manual && status.total > 0 ? (
                        <Progress
                            aria-label={t('catalog.recent')}
                            value={status.checked}
                            max={status.total}
                        />
                    ) : null}
                </div>
            ) : null}
        </div>
    );
}
