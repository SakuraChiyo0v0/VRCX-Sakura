import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';

import { CollectorRecoveryInfo } from '@/components/feed/CollectorRecoveryInfo';
import { datasetSyncService } from '@/services/datasetSyncService';
import {
    collectorMessage,
    collectorTime,
    datasetStatusKey,
    useCollectorStatus
} from '@/services/useCollectorStatus';
import { usePreferencesStore } from '@/state/preferencesStore';
import { useRuntimeStore } from '@/state/runtimeStore';

import { StatusSegment } from './StatusBarParts';

const scope = 'view.settings.integrations.dataset_sync.collector';

export function NasSegment() {
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    return owner ? <AccountNasStatus owner={owner} /> : null;
}

function AccountNasStatus({ owner }: { owner: string }) {
    const { t, i18n } = useTranslation();
    const connected = useRuntimeStore(
        (state) => state.transport.websocketConnected
    );
    const disabled = usePreferencesStore(
        (state) => state.feedPersistenceDisabled
    );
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
        syncReady || status.data?.phase === 'error'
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
    const needsBackup =
        info.managed && (unavailable || !info.online || !info.ready);
    const atRisk =
        needsBackup &&
        (info.localStandby === false ||
            (info.localStandby && (!connected || disabled)));
    const protectedLocally = info.localStandby && connected && !disabled;
    const buffering =
        (info.localStandby && needsBackup) || (info.localPending ?? 0) > 0;
    const warn =
        message === 'unavailable' ||
        info.releasing ||
        buffering ||
        // Held history survives recovery. Only an ongoing gap affects health.
        /\/\s*open\s*$/.test(info.gap ?? '') ||
        (info.managed && info.localStandby === false) ||
        (info.managed && (message !== 'active' || info.pending > 0));
    const description = t(`${scope}.${message}`);
    return (
        <StatusSegment
            active={info.managed || info.releasing || unavailable || buffering}
            dimWhenInactive
            dotClassName={
                atRisk || (offline && !protectedLocally)
                    ? 'bg-[var(--status-busy)]'
                    : warn
                      ? 'bg-[var(--status-active)]'
                      : undefined
            }
            alert={atRisk ? 'danger' : null}
            label={
                <>
                    {t(scope + (atRisk ? '.at_risk' : '.managed'))}
                    <span className="sr-only">{description}</span>
                </>
            }
            tooltip={
                <div className="flex flex-col gap-1 leading-relaxed">
                    <strong>{t(`${scope}.${mode}`)}</strong>
                    <span>{description}</span>
                    <CollectorRecoveryInfo
                        info={info}
                        unavailable={unavailable}
                    />
                    <span className="opacity-80">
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
                </div>
            }
        />
    );
}
