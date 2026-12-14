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
