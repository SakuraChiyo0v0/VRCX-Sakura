import { InfoIcon } from 'lucide-react';
import { useTranslation } from 'react-i18next';

import type { WorldMapping } from '@/platform/tauri/bindings';
import { type ResourceEntry, versionNumbers } from '@/services/resourceCatalog';
import { Button } from '@/ui/shadcn/button';
import {
    Popover,
    PopoverContent,
    PopoverTitle,
    PopoverTrigger
} from '@/ui/shadcn/popover';

const shortTime = new Intl.DateTimeFormat(undefined, {
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit'
});

export function cacheTime(seconds: number | null, precise = false) {
    if (!seconds) return '—';
    const date = new Date(seconds * 1000);
    if (!Number.isFinite(date.getTime())) return '—';
    return precise ? date.toLocaleString() : shortTime.format(date);
}

// Older snapshots can carry the world ID as the fallback display name.
export function cacheWorldName(link: WorldMapping) {
    const name = link.name.trim();
    return name.toLowerCase() === link.worldId.toLowerCase() ? '' : name;
}

export function CacheEntryDetails({
    entry,
    link,
    compact = false
}: {
    entry: ResourceEntry;
    link?: WorldMapping;
    compact?: boolean;
}) {
    const { t } = useTranslation();
    const label = t('catalog.technicalDetails');
    function version(value: string) {
        const parsed = versionNumbers(value);
        return parsed ? t('catalog.fullVersion', parsed) : value;
    }
    return (
        <Popover>
            <PopoverTrigger
                render={
                    <Button
                        type="button"
                        size={compact ? 'icon-sm' : 'sm'}
                        variant="ghost"
                        className="text-muted-foreground shrink-0"
                        aria-label={label}
                        title={compact ? label : undefined}
                    />
                }
            >
                <InfoIcon aria-hidden="true" />
                {compact ? null : label}
            </PopoverTrigger>
            <PopoverContent
                align={compact ? 'end' : 'start'}
                className="max-h-[min(24rem,70vh)] w-80 max-w-[calc(100vw-2rem)] overflow-y-auto"
            >
                <PopoverTitle>{label}</PopoverTitle>
                <dl className="flex min-w-0 flex-col gap-2 text-xs">
                    {link ? (
                        <div>
                            <dt className="text-muted-foreground">
                                {t('dialog.world.info.id')}
                            </dt>
                            <dd className="font-mono break-all select-all">
                                {link.worldId}
                            </dd>
                        </div>
                    ) : null}
                    <div>
                        <dt className="text-muted-foreground">
                            {t('catalog.cacheDirectory')}
                        </dt>
                        <dd className="font-mono break-all select-all">
                            {entry.directory}/{entry.version}
                        </dd>
                    </div>
                    {link ? (
                        <>
                            <div>
                                <dt className="text-muted-foreground">
                                    {t('catalog.onDisk')}
                                </dt>
                                <dd className="break-all select-text">
                                    {version(entry.version)}
                                </dd>
                            </div>
                            {entry.version !== link.version ? (
                                <div>
                                    <dt className="text-muted-foreground">
                                        {t('catalog.onServer')}
                                    </dt>
                                    <dd className="break-all select-text">
                                        {version(link.version)}
                                    </dd>
                                </div>
                            ) : null}
                        </>
                    ) : null}
                    <div>
                        <dt className="text-muted-foreground">
                            {t('catalog.modified')}
                        </dt>
                        <dd className="tabular-nums select-text">
                            {cacheTime(entry.modified, true)}
                        </dd>
                    </div>
                    <div>
                        <dt className="text-muted-foreground">
                            {t('catalog.touched')}
                        </dt>
                        <dd className="tabular-nums select-text">
                            {cacheTime(entry.touched, true)}
                        </dd>
                    </div>
                </dl>
            </PopoverContent>
        </Popover>
    );
}
