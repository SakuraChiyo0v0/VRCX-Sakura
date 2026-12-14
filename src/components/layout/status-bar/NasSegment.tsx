import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';

import { datasetSyncService } from '@/services/datasetSyncService';
import {
    collectorMessage,
    collectorTime,
    datasetStatusKey,
    useCollectorStatus
} from '@/services/useCollectorStatus';
import { useRuntimeStore } from '@/state/runtimeStore';

import { StatusSegment } from './StatusBarParts';

const scope = 'view.settings.integrations.dataset_sync.collector';

export function NasSegment() {
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    return owner ? <AccountNasStatus owner={owner} /> : null;
}

function AccountNasStatus({ owner }: { owner: string }) {
    const { t, i18n } = useTranslation();
    const status = useQuery({
        queryKey: datasetStatusKey,
        queryFn: datasetSyncService.status,
        retry: false,
        refetchInterval: 30_000
    });
    const target = status.data?.target;
    const syncReady = !status.isError && status.data?.phase === 'ready';
    const { query, info } = useCollectorStatus(
        target ?? null,
        owner,
        syncReady
    );
    if (!target || !info || (!info.device && !info.managed)) return null;

    const unavailable =
        !syncReady ||
        query.isError ||
        query.isStale ||
        Boolean(info.blocker && info.managed);
    const message = collectorMessage(info, unavailable);
    const mode = info.releasing
        ? 'releasing'
        : info.managed
          ? 'managed'
          : 'standalone';
    const offline = info.managed && message === 'offline';
    const warn =
        message === 'unavailable' ||
        info.releasing ||
        (info.managed && (message !== 'active' || info.pending > 0));
    const description = t(`${scope}.${message}`);
    return (
        <StatusSegment
            active={info.managed || info.releasing || unavailable}
            dimWhenInactive
            dotClassName={
                offline
                    ? 'bg-[var(--status-busy)]'
                    : warn
                      ? 'bg-[var(--status-active)]'
                      : undefined
            }
            label={
                <>
                    {t(`${scope}.managed`)}
                    <span className="sr-only">{description}</span>
                </>
            }
            tooltip={
                <div className="flex flex-col gap-1">
                    <strong>{t(`${scope}.${mode}`)}</strong>
                    <span>{description}</span>
                    <span>
                        {t(`${scope}.times`, {
                            heartbeat: collectorTime(
                                info.lastHeartbeatAt,
                                i18n?.language
                            ),
                            upload: collectorTime(
                                info.lastUploadAt,
                                i18n?.language
                            )
                        })}
                    </span>
                    {info.pending > 0 && (
                        <span>
                            {t(`${scope}.pending`, { count: info.pending })}
                        </span>
                    )}
                    {info.gap && (
                        <span>{t(`${scope}.gap`, { gap: info.gap })}</span>
                    )}
                </div>
            }
        />
    );
}
