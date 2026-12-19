import { useTranslation } from 'react-i18next';

import type { CollectorStatus } from '@/services/datasetSyncService';
import {
    collectorGap,
    collectorGapSeconds
} from '@/services/useCollectorStatus';
import { usePreferencesStore } from '@/state/preferencesStore';
import { useRuntimeStore } from '@/state/runtimeStore';

const scope = 'view.settings.integrations.dataset_sync.collector';

export function CollectorRecoveryInfo({
    info,
    unavailable
}: {
    info: CollectorStatus;
    unavailable: boolean;
}) {
    const { t, i18n } = useTranslation();
    const connected = useRuntimeStore(
        (state) => state.transport.websocketConnected
    );
    const disabled = usePreferencesStore(
        (state) => state.feedPersistenceDisabled
    );
    const seconds = collectorGapSeconds(info.gap);
    const waiting =
        unavailable || !info.ready || !info.online || info.releasing;
    return (
        <>
            {(info.localStandby || (info.localBuffered ?? 0) > 0) && (
                <>
                    <strong className="font-medium">
                        {t(`${scope}.buffered`, {
                            count: info.localBuffered ?? 0
                        })}
                    </strong>
                    {info.localStandby && !connected && (
                        <span>{t(`${scope}.local_offline`)}</span>
                    )}
                    {info.localStandby && disabled && (
                        <span>{t(`${scope}.local_disabled`)}</span>
                    )}
                    {waiting ? (
                        <span>{t(`${scope}.resume`)}</span>
                    ) : (info.localPending ?? 0) > 0 ? (
                        <span>
                            {t(`${scope}.checking`, {
                                count: info.localPending
                            })}
                        </span>
                    ) : null}
                </>
            )}
            {info.managed && info.localStandby === false && !info.releasing && (
                <span>{t(`${scope}.local_unavailable`)}</span>
            )}
            {(info.localRecovered ?? 0) > 0 && (
                <span>
                    {t(`${scope}.recovered`, { count: info.localRecovered })}
                </span>
            )}
            {(info.localIsolated ?? 0) > 0 && (
                <span>
                    {t(`${scope}.isolated`, { count: info.localIsolated })}
                </span>
            )}
            {info.gap && (
                <span>
                    {t(
                        seconds === null
                            ? `${scope}.gap`
                            : `${scope}.gap_closed`,
                        {
                            seconds,
                            gap: collectorGap(
                                info.gap,
                                i18n?.language,
                                t(`${scope}.ongoing`)
                            )
                        }
                    )}
                </span>
            )}
        </>
    );
}
