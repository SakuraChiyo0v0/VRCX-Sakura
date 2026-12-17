import { useQuery } from '@tanstack/react-query';

import {
    datasetSyncService,
    type CollectorStatus
} from '@/services/datasetSyncService';
import { formatDateTimeWithPreferences } from '@/shared/utils/dateTime';

export const datasetStatusKey = ['dataset-sync', 'status'] as const;
export const datasetCollectorKey = ['dataset-sync', 'collector'] as const;

export function useCollectorStatus(
    target: string | null,
    owner: string | null | undefined,
    enabled = true
) {
    const queryKey = [...datasetCollectorKey, target, owner] as const;
    const query = useQuery({
        queryKey,
        queryFn: () => datasetSyncService.collectorStatus(owner ?? ''),
        enabled: enabled && Boolean(owner && target),
        retry: false,
        gcTime: 0,
        staleTime: 90_000,
        refetchOnMount: 'always',
        refetchInterval: ({ state: { data } }) => {
            if (data?.releasing) return 4_000;
            return data && !data.device && !data.managed ? 60_000 : 15_000;
        }
    });
    const info = owner && query.data?.owner === owner ? query.data : null;
    return { queryKey, query, info };
}

export function collectorMessage(
    info: CollectorStatus | null,
    unavailable: boolean
) {
    if (!info || unavailable || (!info.online && info.blocker))
        return 'unavailable';
    if (!info.device) return 'setup';
    if (!info.online) return 'offline';
    if (info.releasing) return 'return';
    if (!info.managed && info.pending > 0) return 'clear_pending';
    if (!info.ready) return 'attention';
    return info.managed ? 'active' : 'ready';
}

export function collectorTime(value: string | null, language: string) {
    if (!value) return '—';
    return formatDateTimeWithPreferences(
        value,
        {
            month: 'short',
            day: 'numeric',
            hour: '2-digit',
            minute: '2-digit'
        },
        { appLocale: language }
    );
}

/** Collector health uses "RFC3339 / RFC3339" or "RFC3339 / open". */
export function collectorGap(value: string, language: string, ongoing: string) {
    const parts = value.split('/').map((part) => part.trim());
    if (parts.length !== 2) return '—';
    const [from, to] = parts;
    const start = new Date(from);
    if (!Number.isFinite(start.getTime())) return '—';
    const label = collectorTime(from, language);
    if (to === 'open') return `${label} – ${ongoing}`;
    const end = new Date(to);
    if (!Number.isFinite(end.getTime()) || end < start) return '—';
    const until =
        start.toDateString() === end.toDateString()
            ? formatDateTimeWithPreferences(
                  to,
                  { hour: '2-digit', minute: '2-digit' },
                  { appLocale: language }
              )
            : collectorTime(to, language);
    return `${label} – ${until}`;
}
