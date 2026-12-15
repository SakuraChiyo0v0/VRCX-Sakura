import { CheckIcon, HardDriveIcon, ServerIcon } from 'lucide-react';
import { useTranslation } from 'react-i18next';

import { cn } from '@/lib/utils';
import type { MatchState } from '@/services/resourceCatalog';
import {
    LOCAL_STORE,
    type ResourceCatalog
} from '@/services/useResourceCatalog';
import { Badge } from '@/ui/shadcn/badge';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';
export function StorePicker({
    catalog,
    sharedOnly = false
}: {
    catalog: ResourceCatalog;
    sharedOnly?: boolean;
}) {
    const { t } = useTranslation();
    const { id, stores, useLocal, select } = catalog;
    const options = stores.map((s) => ({ value: s.id, label: s.label }));
    if (!sharedOnly)
        options.push({ value: LOCAL_STORE, label: t('catalog.local') });
    const label = options.find((option) => option.value === id)?.label;
    return (
        <Select
            items={options}
            value={id || null}
            onValueChange={(value) => {
                if (value) select(value);
            }}
        >
            <SelectTrigger
                aria-label={t('catalog.store')}
                className="w-fit max-w-full min-w-40"
            >
                {useLocal ? <HardDriveIcon /> : <ServerIcon />}
                <SelectValue className="truncate">
                    {label ?? t('catalog.pick')}
                </SelectValue>
            </SelectTrigger>
            <SelectContent>
                {options.map((item) => (
                    <SelectItem value={item.value} key={item.value}>
                        {item.label}
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}

export function ResourceBadge({ state }: { state: MatchState }) {
    const { t } = useTranslation();
    return (
        <Badge
            variant={state === 'incomplete' ? 'destructive' : 'secondary'}
            className={cn(
                state === 'match' &&
                    'bg-emerald-500/10 text-emerald-700 dark:text-emerald-300',
                (state === 'fileChanged' || state === 'variantChanged') &&
                    'bg-amber-500/10 text-amber-800 dark:text-amber-300'
            )}
        >
            {state === 'match' ? <CheckIcon /> : null}
            {t('catalog.' + state)}
        </Badge>
    );
}
