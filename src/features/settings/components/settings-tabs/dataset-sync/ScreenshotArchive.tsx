import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    datasetSyncService,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import { useRuntimeStore } from '@/state/runtimeStore';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';
import { Checkbox } from '@/ui/shadcn/checkbox';

import { Field } from '../../SettingsField';
import type { RunDatasetSyncAction } from './DatasetSyncDialogs';

const scope = 'view.settings.integrations.dataset_sync.archive';
type Props = {
    status: DatasetSyncStatus;
    busy: boolean;
    run: RunDatasetSyncAction;
};

export function ScreenshotArchive(props: Props) {
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    return owner ? (
        <ArchiveOptions key={owner} {...props} owner={owner} />
    ) : null;
}

function ArchiveOptions({
    owner,
    status,
    busy,
    run
}: Props & { owner: string }) {
    const { t } = useTranslation();
    const client = useQueryClient();
    const key = ['screenshot-archive', status.target, owner];
    const query = useQuery({
        queryKey: key,
        queryFn: () => datasetSyncService.archiveStatus(owner),
        refetchInterval: 10000,
        retry: false
    });
    const info = query.data;
    const [players, setPlayers] = useState(false);
    const [room, setRoom] = useState(false);
    const enabled = Boolean(info?.root);
    const paused = status.phase === 'paused';
    const label = paused && enabled ? 'paused' : enabled ? 'on' : 'off';
    if (!info) {
        return query.isError ? (
            <span role="alert" className="text-destructive text-sm">
                {t(`${scope}.unavailable`)}
            </span>
        ) : null;
    }
    if (info.inPlace) {
        return (
            <Field
                settingId="integrations.dataset-sync.archive"
                label={
                    <span className="flex flex-wrap items-center gap-2">
                        {t(`${scope}.index_title`)}
                        <Badge variant="secondary">
                            {paused
                                ? t(`${scope}.paused`)
                                : info.verified
                                  ? t(`${scope}.indexed`, {
                                        total: info.verified
                                    })
                                  : t(`${scope}.not_indexed`)}
                        </Badge>
                    </span>
                }
                description={
                    <span className="flex max-w-xl flex-col gap-1">
                        <span>{t(`${scope}.index_description`)}</span>
                        <span className="break-all">{info.root}</span>
                    </span>
                }
                error={query.isError ? t(`${scope}.unavailable`) : info.failure}
            >
                <Button
                    variant="outline"
                    size="sm"
                    disabled={paused || busy || query.isFetching}
                    onClick={() => void query.refetch()}
                >
                    {t(`${scope}.index_refresh`)}
                </Button>
            </Field>
        );
    }
    return (
        <Field
            settingId="integrations.dataset-sync.archive"
            label={
                <span className="flex flex-wrap items-center gap-2">
                    {t(`${scope}.title`)}
                    {info && (
                        <Badge variant="secondary">
                            {t(`${scope}.${label}`)}
                        </Badge>
                    )}
                </span>
            }
            description={
                <span className="flex max-w-xl flex-col gap-1">
                    <span>{t(`${scope}.description`)}</span>
                    <span>{t(`${scope}.privacy`)}</span>
                    {info?.root && (
                        <span className="break-all">
                            {info.root} ·{' '}
                            {t(`${scope}.verified`, { total: info.verified })}
                        </span>
                    )}
                </span>
            }
            error={query.isError ? t(`${scope}.unavailable`) : info?.failure}
        >
            <div className="flex flex-col items-start gap-2 text-sm">
                <label className="flex items-center gap-2">
                    <Checkbox
                        disabled={busy || enabled || paused}
                        checked={enabled ? info?.players : players}
                        onCheckedChange={setPlayers}
                    />
                    {t(`${scope}.players`)}
                </label>
                <label className="flex items-center gap-2">
                    <Checkbox
                        disabled={busy || enabled || paused}
                        checked={enabled ? info?.room : room}
                        onCheckedChange={setRoom}
                    />
                    {t(`${scope}.room`)}
                </label>
                <Button
                    size="sm"
                    variant="outline"
                    disabled={
                        busy ||
                        !info ||
                        (!enabled &&
                            (status.phase !== 'ready' || query.isError))
                    }
                    onClick={() => {
                        if (!info) return;
                        run(
                            async () => {
                                await client.cancelQueries({ queryKey: key });
                                return datasetSyncService.setArchive(
                                    owner,
                                    info.workspace,
                                    !enabled,
                                    players,
                                    room
                                );
                            },
                            (next) => {
                                if (next) client.setQueryData(key, next);
                            }
                        );
                    }}
                >
                    {t(`${scope}.${enabled ? 'disable' : 'enable'}`)}
                </Button>
            </div>
        </Field>
    );
}
