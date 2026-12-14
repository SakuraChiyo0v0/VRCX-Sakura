import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    datasetSyncService,
    type CollectorStatus,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import {
    collectorMessage,
    collectorTime,
    useCollectorStatus
} from '@/services/useCollectorStatus';
import { useRuntimeStore } from '@/state/runtimeStore';
import {
    AlertDialog,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle
} from '@/ui/shadcn/alert-dialog';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';
import { Checkbox } from '@/ui/shadcn/checkbox';

import { Field } from '../../SettingsField';
import type { RunDatasetSyncAction } from './DatasetSyncDialogs';

const scope = 'view.settings.integrations.dataset_sync.collector';

function canSwitch(info: CollectorStatus) {
    return Boolean(
        info.device &&
        !info.releasing &&
        !info.blocker &&
        info.online &&
        (info.managed || (info.ready && info.pending === 0))
    );
}

function CollectorConfirmation({
    info,
    target,
    busy,
    onSwitch
}: {
    info: CollectorStatus;
    target: string;
    busy: boolean;
    onSwitch: (device: string) => void;
}) {
    const { t } = useTranslation();
    const [open, setOpen] = useState(false);
    const [checked, setChecked] = useState(false);
    const action = t(`${scope}.${info.managed ? 'disable' : 'enable'}`);
    const disabled = busy || !canSwitch(info);
    return (
        <>
            <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={disabled}
                onClick={() => {
                    setChecked(false);
                    setOpen(true);
                }}
            >
                {action}
            </Button>
            <AlertDialog
                open={open}
                onOpenChange={(next) => {
                    if (!busy) setOpen(next);
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{action}</AlertDialogTitle>
                        <AlertDialogDescription className="flex flex-col gap-2">
                            <span className="break-all">
                                {t(`${scope}.identity`, {
                                    owner: info.owner,
                                    device: info.device
                                })}
                            </span>
                            <span className="break-all">{target}</span>
                            <span>
                                {t(
                                    `${scope}.${info.managed ? 'return' : 'scope'}`
                                )}
                            </span>
                            {!info.managed && (
                                <>
                                    <span>
                                        {t(
                                            `${scope}.${info.profileHistory ? 'profiles_on' : 'profiles_off'}`
                                        )}
                                    </span>
                                    <span>{t(`${scope}.outage`)}</span>
                                </>
                            )}
                            <span>{t(`${scope}.desktop`)}</span>
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    {!info.managed && (
                        <label className="flex items-start gap-2 text-sm">
                            <Checkbox
                                className="mt-0.5"
                                checked={checked}
                                onCheckedChange={setChecked}
                                disabled={busy}
                            />
                            {t(`${scope}.confirm_devices`)}
                        </label>
                    )}
                    <AlertDialogFooter>
                        <Button
                            type="button"
                            variant="outline"
                            disabled={busy}
                            onClick={() => setOpen(false)}
                        >
                            {t('common.actions.cancel')}
                        </Button>
                        <Button
                            type="button"
                            disabled={disabled || (!info.managed && !checked)}
                            onClick={() => {
                                if (!info.device) return;
                                setOpen(false);
                                onSwitch(info.device);
                            }}
                        >
                            {action}
                        </Button>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}

export function DatasetCollector({
    status,
    busy,
    run
}: {
    status: DatasetSyncStatus;
    busy: boolean;
    run: RunDatasetSyncAction;
}) {
    const { t, i18n } = useTranslation();
    const client = useQueryClient();
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    const { queryKey, query, info } = useCollectorStatus(status.target, owner);
    const unavailable = query.isError || status.phase !== 'ready';
    const mode = info?.releasing
        ? 'releasing'
        : info?.managed
          ? 'managed'
          : 'standalone';

    function switchCollector(info: CollectorStatus, device: string) {
        run(
            async () => {
                await client.cancelQueries({ queryKey });
                return datasetSyncService.setCollector({
                    owner: info.owner,
                    workspace: info.workspace,
                    device,
                    generation: info.generation,
                    enabled: !info.managed
                });
            },
            (next) => {
                if (next.owner === owner) client.setQueryData(queryKey, next);
            }
        );
    }

    return (
        <Field
            settingId="integrations.dataset-sync.collector"
            label={
                <span className="flex flex-wrap items-center gap-2">
                    {t(`${scope}.title`)}
                    {info && (
                        <Badge variant="secondary" aria-live="polite">
                            {t(`${scope}.${mode}`)}
                        </Badge>
                    )}
                </span>
            }
            description={
                <span className="flex flex-col gap-1">
                    <span
                        className={
                            info?.managed && (!info.ready || unavailable)
                                ? 'text-destructive'
                                : undefined
                        }
                    >
                        {!owner
                            ? t(`${scope}.sign_in`)
                            : query.isPending
                              ? t(
                                    'view.settings.integrations.dataset_sync.status.loading'
                                )
                              : t(
                                    `${scope}.${collectorMessage(info, unavailable)}`
                                )}
                    </span>
                    {info?.device && (
                        <>
                            <span className="break-all">
                                {t(`${scope}.identity`, {
                                    owner,
                                    device: info.device
                                })}
                            </span>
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
                            <span>
                                {t(
                                    `${scope}.${info.profileHistory ? 'profiles_on' : 'profiles_off'}`
                                )}
                                {info.pending > 0 && (
                                    <span className="text-foreground">
                                        {' · '}
                                        {t(`${scope}.pending`, {
                                            count: info.pending
                                        })}
                                    </span>
                                )}
                            </span>
                        </>
                    )}
                    {info?.gap && (
                        <span className="text-destructive">
                            {t(`${scope}.gap`, { gap: info.gap })}
                        </span>
                    )}
                    {info?.blocker && (
                        <span className="text-destructive">{info.blocker}</span>
                    )}
                </span>
            }
        >
            <div className="flex flex-wrap justify-end gap-2">
                {owner && (!info?.device || !info.online || query.isError) && (
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy || query.isFetching}
                        onClick={() => void query.refetch()}
                    >
                        {t('common.actions.refresh')}
                    </Button>
                )}
                {info?.device && !info.releasing && !unavailable && (
                    <CollectorConfirmation
                        key={JSON.stringify([
                            owner,
                            info.workspace,
                            info.device,
                            info.generation,
                            info.managed,
                            info.profileHistory,
                            canSwitch(info)
                        ])}
                        info={info}
                        target={status.target ?? ''}
                        busy={busy}
                        onSwitch={(device) => switchCollector(info, device)}
                    />
                )}
            </div>
        </Field>
    );
}
