import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import type { DatasetDedupPreview } from '@/platform/tauri/bindings';
import { datasetSyncService } from '@/services/datasetSyncService';
import { toast } from '@/services/toastService';
import {
    AlertDialog,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle
} from '@/ui/shadcn/alert-dialog';
import { Button } from '@/ui/shadcn/button';
import { Checkbox } from '@/ui/shadcn/checkbox';

import { Field } from '../../SettingsField';
import type { RunDatasetSyncAction } from './DatasetSyncDialogs';

const scope = 'view.settings.integrations.dataset_sync.dedup';

const categories = ['regular', 'recovery', 'review'] as const;
const dateTime = new Intl.DateTimeFormat(undefined, {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    fractionalSecondDigits: 3,
    hourCycle: 'h23'
});
function timestamp(value: string) {
    const date = new Date(value);
    return Number.isNaN(date.getTime()) ? value : dateTime.format(date);
}

function DedupRow({
    item,
    checked,
    onChange
}: {
    item: DatasetDedupPreview['items'][number];
    checked: boolean;
    onChange: (checked: boolean) => void;
}) {
    const { t } = useTranslation();
    const { player, event, keep, remove, category } = item;
    const [open, setOpen] = useState(false);
    const label = t(`view.friend_log.filters.${event}`, {
        defaultValue: t(`view.feed.filters.${event}`, { defaultValue: event })
    });
    return (
        <div className="flex items-start gap-3 p-3 text-sm">
            <Checkbox
                className="mt-0.5"
                aria-label={player + ' ' + label + ' ' + remove.time}
                checked={checked}
                onCheckedChange={onChange}
            />
            <details
                className="min-w-0 flex-1"
                onToggle={(e) => setOpen(e.currentTarget.open)}
            >
                <summary className="cursor-pointer break-words">
                    {player && (
                        <>
                            <strong>{player}</strong> ·{' '}
                        </>
                    )}
                    {label}
                    <span className="text-muted-foreground mt-1 block text-xs tabular-nums">
                        {timestamp(keep.time)} ↔ {timestamp(remove.time)}
                    </span>
                </summary>
                {open &&
                    (['keep', 'remove'] as const).map((action) => {
                        const entry = item[action];
                        const sources = [
                            category !== 'regular' && action === 'keep'
                                ? 'NAS'
                                : '',
                            ...entry.sources,
                            entry.local ? t(`${scope}.local_copy`) : '',
                            entry.remote ? 'PostgreSQL' : ''
                        ].filter(Boolean);
                        return (
                            <div
                                key={action}
                                className="mt-2 border-t pt-2 text-xs"
                            >
                                <span
                                    className={
                                        action === 'remove'
                                            ? 'text-destructive font-semibold'
                                            : 'font-semibold'
                                    }
                                >
                                    {t(`${scope}.${action}`)}
                                </span>
                                {' · '}
                                {timestamp(entry.time)}
                                <div className="text-muted-foreground my-1 break-all">
                                    {sources.join(' · ')}
                                </div>
                                <div className="break-all whitespace-pre-wrap">
                                    {entry.detail}
                                </div>
                            </div>
                        );
                    })}
            </details>
        </div>
    );
}

export function DatasetSyncDedup({
    busy,
    run
}: {
    busy: boolean;
    run: RunDatasetSyncAction;
}) {
    const { t } = useTranslation();
    const [preview, setPreview] = useState<DatasetDedupPreview | null>(null);
    const [selected, setSelected] = useState<Set<number>>(new Set());
    const rows =
        preview?.items.map((item, index) => ({ ...item, index })) ?? [];
    const chosen = rows.filter((row) => selected.has(row.index));
    return (
        <Field
            settingId="integrations.dataset-sync.dedup"
            label={t(`${scope}.title`)}
            description={t(`${scope}.description`)}
        >
            <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() =>
                    run(datasetSyncService.previewDedup, (result) => {
                        if (result.total > 0) {
                            setSelected(
                                new Set(
                                    result.items.flatMap((item, index) =>
                                        !['regular', 'recovery'].includes(
                                            item.category
                                        )
                                            ? []
                                            : [index]
                                    )
                                )
                            );
                            setPreview(result);
                        } else {
                            toast.add({
                                type: 'info',
                                title: t(`${scope}.empty`)
                            });
                        }
                    })
                }
            >
                {t(`${scope}.scan`)}
            </Button>
            <AlertDialog
                open={preview !== null}
                onOpenChange={(open) => {
                    if (!open && !busy) setPreview(null);
                }}
            >
                <AlertDialogContent className="grid-rows-[auto_minmax(0,1fr)_auto] overflow-hidden data-[size=default]:max-w-[calc(100vw-2rem)] data-[size=default]:sm:max-w-2xl">
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t(`${scope}.preview`)}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {t(`${scope}.preview_counts`, {
                                count: chosen.length,
                                local: chosen.filter((row) => row.remove.local)
                                    .length,
                                remote: chosen.filter(
                                    (row) => row.remove.remote
                                ).length
                            })}{' '}
                            {t(`${scope}.confirm_description`)}
                            {preview?.hasMore ? ` ${t(`${scope}.more`)}` : null}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <div className="min-h-0 space-y-4 overflow-y-auto px-1 pb-1">
                        {categories.map((category) => {
                            const group = rows.filter(
                                (row) => row.category === category
                            );
                            if (!group.length) return null;
                            return (
                                <section key={category}>
                                    <h3 className="mb-2 flex items-center gap-2 text-sm font-semibold">
                                        {t(`${scope}.${category}`)}
                                        <span className="bg-muted rounded-full px-2 py-0.5 text-xs tabular-nums">
                                            {
                                                group.filter((row) =>
                                                    selected.has(row.index)
                                                ).length
                                            }{' '}
                                            / {group.length}
                                        </span>
                                    </h3>
                                    <div className="divide-y rounded-lg border">
                                        {group.map((row) => (
                                            <DedupRow
                                                key={row.index}
                                                item={row}
                                                checked={selected.has(
                                                    row.index
                                                )}
                                                onChange={(checked) =>
                                                    setSelected((previous) => {
                                                        const next = new Set(
                                                            previous
                                                        );
                                                        if (checked)
                                                            next.add(row.index);
                                                        else
                                                            next.delete(
                                                                row.index
                                                            );
                                                        return next;
                                                    })
                                                }
                                            />
                                        ))}
                                    </div>
                                </section>
                            );
                        })}
                    </div>
                    <AlertDialogFooter>
                        <Button
                            type="button"
                            variant="outline"
                            disabled={busy}
                            onClick={() => setPreview(null)}
                        >
                            {t('common.actions.cancel')}
                        </Button>
                        <Button
                            type="button"
                            variant="destructive"
                            disabled={busy || !preview || !chosen.length}
                            onClick={() => {
                                if (!preview || !chosen.length) return;
                                const token = preview.token;
                                setPreview(null);
                                run(
                                    () =>
                                        datasetSyncService.confirmDedup(
                                            token,
                                            chosen.map((row) => row.index)
                                        ),
                                    (result) => {
                                        toast.add({
                                            type: result.pendingLocal
                                                ? 'info'
                                                : 'success',
                                            title: t(
                                                `${scope}.${result.pendingLocal ? 'completed_pending' : 'completed'}`,
                                                { count: result.total }
                                            ),
                                            description: t(
                                                `${scope}.locations`,
                                                {
                                                    local: result.local,
                                                    remote: result.remote
                                                }
                                            )
                                        });
                                    }
                                );
                            }}
                        >
                            {t(`${scope}.confirm`)}
                        </Button>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </Field>
    );
}
