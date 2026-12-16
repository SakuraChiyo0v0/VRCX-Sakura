import { ArrowRightIcon, CircleAlertIcon, Trash2Icon } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { cn } from '@/lib/utils';
import type {
    CacheCleanupItem,
    CacheCleanupStatus
} from '@/platform/tauri/bindings';
import {
    cleanConfirmed,
    cleanupCandidates,
    cleanupKey,
    stillSelected,
    VERIFICATION_SECONDS,
    verifyCleanup
} from '@/services/cacheCleanup';
import { formatBytes, versionNumbers } from '@/services/resourceCatalog';
import type { ResourceCatalog } from '@/services/useResourceCatalog';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';
import { Button } from '@/ui/shadcn/button';
import { Checkbox } from '@/ui/shadcn/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import { Progress } from '@/ui/shadcn/progress';

import {
    CacheEntryDetails,
    cacheTime,
    cacheWorldName
} from './CacheEntryDetails';

type Phase =
    | 'select'
    | 'checking'
    | 'confirm'
    | 'cleaning'
    | 'done'
    | 'unknown';

function VersionRow({
    item,
    result,
    selected,
    disabled,
    toggle
}: {
    item: CacheCleanupItem;
    result?: CacheCleanupStatus;
    selected: boolean;
    disabled: boolean;
    toggle?: (item: CacheCleanupItem, checked: boolean) => void;
}) {
    const { t } = useTranslation();
    const name = cacheWorldName(item.current) || t('catalog.unnamedWorld');
    const stored = versionNumbers(item.entry.version)?.file;
    const current = versionNumbers(item.current.version)?.file;
    const modified = cacheTime(item.entry.modified);
    const status = result
        ? 'catalog.cleanupStatus_' + result
        : item.allowMissingCurrent
          ? 'catalog.cleanupOnlyOld'
          : 'catalog.cleanupKeep';
    const detail = (
        <span className="flex min-w-0 flex-1 flex-col gap-1">
            <span className="flex flex-wrap justify-between gap-x-2 gap-y-1">
                <span className="min-w-0 font-medium break-words">{name}</span>
                <span className="text-xs tabular-nums">
                    {formatBytes(item.entry.bytes)}
                </span>
            </span>
            <span className="text-muted-foreground flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
                {stored ? <span>v{stored}</span> : null}
                {current && stored && current !== stored ? (
                    <>
                        <ArrowRightIcon className="size-3" />
                        <span>v{current}</span>
                    </>
                ) : (
                    <span>{t('catalog.olderBundle')}</span>
                )}
                <span className="tabular-nums">
                    {t('catalog.modified')} {modified}
                </span>
                <span
                    className={cn(
                        'ml-auto',
                        result
                            ? result === 'removed'
                                ? 'text-emerald-700 dark:text-emerald-300'
                                : 'text-destructive'
                            : item.allowMissingCurrent &&
                                  'text-amber-800 dark:text-amber-300'
                    )}
                >
                    {t(status)}
                </span>
            </span>
        </span>
    );
    return (
        <li
            className={cn(
                'flex items-center pr-2',
                toggle && selected && 'bg-primary/5'
            )}
        >
            {toggle ? (
                <label
                    className={cn(
                        'flex min-w-0 flex-1 items-center gap-3 p-3',
                        !disabled && 'hover:bg-muted/60 cursor-pointer'
                    )}
                >
                    <Checkbox
                        checked={selected}
                        onCheckedChange={(v) => toggle(item, v)}
                        disabled={disabled}
                        aria-label={[
                            name,
                            stored ? `v${stored}` : '',
                            modified,
                            formatBytes(item.entry.bytes)
                        ].join(' ')}
                    />
                    {detail}
                </label>
            ) : (
                <div className="min-w-0 flex-1 p-3">{detail}</div>
            )}
            <CacheEntryDetails entry={item.entry} link={item.current} compact />
        </li>
    );
}

function Review({
    catalog,
    close
}: {
    catalog: ResourceCatalog;
    close: () => void;
}) {
    const { t } = useTranslation();
    const { data, useLocal, failed, stale } = catalog;
    const gameRunning = useRuntimeStore((s) => s.gameState.isGameRunning);
    const [token] = useState(data?.cleanupToken);
    const readOnly = !token || data?.cleanupToken !== token || failed || stale;
    const available = useMemo(
        () => (data ? cleanupCandidates(data) : []),
        [data]
    );
    const [initial, setInitial] = useState(available);
    const [remaining, setRemaining] = useState<CacheCleanupItem[]>([]);
    const [keys, setKeys] = useState<Set<string>>(new Set());
    const [approved, setApproved] = useState<CacheCleanupItem[]>([]);
    const [receipt, setReceipt] = useState<CacheCleanupStatus[]>([]);
    const [phase, setPhase] = useState<Phase>('select');
    const [error, setError] = useState('');
    const [closedGames, setClosedGames] = useState(false);
    const [current, setCurrent] = useState(0);
    const [expired, setExpired] = useState(false);
    const operation = useRef<AbortController | null>(null);
    const selected = initial.filter((item) => keys.has(cleanupKey(item)));
    const excluded = selected.length - approved.length - remaining.length;
    const choosing = phase === 'select' || phase === 'checking';
    const finished = phase === 'done' || phase === 'unknown';
    const browsing = choosing && readOnly;
    const preview = browsing ? initial : choosing ? selected : approved;
    const rows = choosing ? initial : approved;
    const size = preview.reduce((sum, item) => sum + item.entry.bytes, 0);
    const removed = approved.filter((_, i) => receipt[i] === 'removed');
    const mayDownload = preview.some((item) => item.allowMissingCurrent);
    const latest = useMemo(
        () => new Map(available.map((item) => [cleanupKey(item), item])),
        [available]
    );
    const changed = approved.some(
        (item) => !stillSelected(item, latest.get(cleanupKey(item)))
    );
    const store = useLocal ? t('catalog.local') : data?.store.label;
    const disabled = readOnly || Boolean(gameRunning);

    function warning() {
        if (!token)
            return useLocal
                ? 'catalog.cleanupNetwork'
                : 'catalog.cleanupReadOnly';
        if (readOnly || expired || (phase === 'confirm' && changed))
            return 'catalog.cleanupChanged';
        if (gameRunning) return 'catalog.cleanupGame';
        return mayDownload ? 'catalog.cleanupDownload' : '';
    }
    const notice = warning();

    useEffect(
        () => () => {
            operation.current?.abort();
            operation.current = null;
        },
        []
    );
    useEffect(() => {
        if (phase !== 'confirm') return;
        const due =
            Math.min(...approved.map((item) => item.current.checkedAt)) * 1000 +
            VERIFICATION_SECONDS * 1000;
        const timer = window.setTimeout(
            () => setExpired(true),
            Math.max(0, due - Date.now())
        );
        return () => window.clearTimeout(timer);
    }, [approved, phase]);

    function toggle(item: CacheCleanupItem, checked: boolean) {
        setError('');
        setKeys((previous) => {
            const next = new Set(previous);
            if (checked) next.add(cleanupKey(item));
            else next.delete(cleanupKey(item));
            return next;
        });
    }

    async function review(selection = selected) {
        if (!selection.length || disabled || operation.current) return;
        const request = new AbortController();
        operation.current = request;
        if (phase === 'done') {
            setInitial(selection);
            setKeys(new Set(selection.map(cleanupKey)));
            setApproved([]);
            setReceipt([]);
        }
        setRemaining([]);
        setPhase('checking');
        setCurrent(0);
        setError('');
        setClosedGames(false);
        setExpired(false);
        try {
            const sdk = String(
                useVrchatConfigStore.getState().snapshot?.sdkUnityVersion || ''
            );
            const ready = await verifyCleanup(
                catalog,
                selection,
                sdk,
                request.signal,
                setCurrent
            );
            if (request.signal.aborted) return;
            if (ready.approved.length) {
                setApproved(ready.approved);
                setRemaining(ready.remaining);
                setPhase('confirm');
            } else {
                setError('catalog.cleanupNoVerified');
                setPhase('select');
            }
        } catch {
            if (!request.signal.aborted) {
                setPhase('select');
                setError('catalog.cleanupCheckFailed');
            }
        } finally {
            if (operation.current === request) operation.current = null;
        }
    }

    async function confirm() {
        if (
            phase !== 'confirm' ||
            !token ||
            !closedGames ||
            expired ||
            disabled ||
            changed ||
            operation.current
        )
            return;
        const request = new AbortController();
        operation.current = request;
        setPhase('cleaning');
        try {
            const statuses = await cleanConfirmed(
                catalog,
                token,
                approved,
                request.signal
            );
            if (request.signal.aborted) return;
            setReceipt(statuses);
            setPhase('done');
        } catch {
            if (!request.signal.aborted) setPhase('unknown');
        } finally {
            if (operation.current === request) operation.current = null;
            if (!request.signal.aborted) await catalog.refresh();
        }
    }

    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && phase !== 'cleaning') close();
            }}
        >
            <DialogContent
                className="flex max-h-[min(85vh,44rem)] flex-col gap-3 overflow-hidden sm:max-w-2xl"
                showCloseButton={phase !== 'cleaning'}
            >
                <DialogHeader className="gap-2 pr-7">
                    <DialogTitle>
                        {t(
                            phase === 'confirm'
                                ? 'catalog.cleanupReview'
                                : 'catalog.cleanupTitle'
                        )}
                    </DialogTitle>
                    <DialogDescription className="text-xs">
                        {store} ·{' '}
                        {t(
                            finished
                                ? 'catalog.cleanupResult'
                                : choosing
                                  ? 'catalog.cleanupScope'
                                  : 'catalog.cleanupPermanent'
                        )}
                    </DialogDescription>
                </DialogHeader>
                {finished ? (
                    <p
                        role="status"
                        className={cn(
                            'text-sm font-medium',
                            phase === 'unknown' && 'text-destructive'
                        )}
                    >
                        {phase === 'unknown'
                            ? t('catalog.cleanupUnknown')
                            : t('catalog.cleanupSummary', {
                                  removed: removed.length,
                                  skipped: approved.length - removed.length,
                                  size: formatBytes(
                                      removed.reduce(
                                          (sum, item) => sum + item.entry.bytes,
                                          0
                                      )
                                  )
                              })}
                    </p>
                ) : (
                    <>
                        <div className="flex flex-wrap items-center justify-between gap-2 text-sm font-medium tabular-nums">
                            {t(
                                browsing
                                    ? 'catalog.cleanupPreview'
                                    : 'catalog.cleanupSelected',
                                {
                                    count: preview.length,
                                    size: formatBytes(size)
                                }
                            )}
                            {phase === 'select' &&
                            !disabled &&
                            initial.some(
                                (item) => !item.allowMissingCurrent
                            ) ? (
                                <Button
                                    type="button"
                                    variant="outline"
                                    size="xs"
                                    onClick={() => {
                                        setKeys(
                                            new Set(
                                                initial
                                                    .filter(
                                                        (item) =>
                                                            !item.allowMissingCurrent
                                                    )
                                                    .map(cleanupKey)
                                            )
                                        );
                                        setError('');
                                    }}
                                >
                                    {t('catalog.cleanupCopies')}
                                </Button>
                            ) : null}
                        </div>
                        {notice ? (
                            <div
                                role="alert"
                                className="flex items-start gap-2 rounded-md bg-amber-500/10 px-3 py-2 text-xs leading-5 text-amber-800 dark:text-amber-300"
                            >
                                <CircleAlertIcon className="mt-0.5 size-4 shrink-0" />
                                <span>{t(notice)}</span>
                            </div>
                        ) : null}
                        {phase === 'confirm' && excluded > 0 ? (
                            <p className="text-muted-foreground text-xs">
                                {t('catalog.cleanupExcluded', {
                                    count: excluded
                                })}
                            </p>
                        ) : null}
                    </>
                )}
                {phase === 'confirm' && remaining.length > 0 ? (
                    <p className="text-muted-foreground text-xs">
                        {t('catalog.cleanupRemaining', {
                            count: remaining.length
                        })}
                    </p>
                ) : null}
                {rows.length ? (
                    <ul className="min-h-0 divide-y overflow-y-auto rounded-lg border">
                        {rows.map((item, i) => (
                            <VersionRow
                                key={cleanupKey(item)}
                                item={item}
                                result={receipt[i]}
                                selected={keys.has(cleanupKey(item))}
                                disabled={disabled || phase !== 'select'}
                                toggle={
                                    choosing && !readOnly ? toggle : undefined
                                }
                            />
                        ))}
                    </ul>
                ) : (
                    <p className="text-muted-foreground rounded-lg border border-dashed p-6 text-center text-sm">
                        {t('catalog.cleanupEmpty')}
                    </p>
                )}
                {phase === 'confirm' && !disabled && !expired && !changed ? (
                    <label className="flex cursor-pointer items-center gap-2 text-xs">
                        <Checkbox
                            checked={closedGames}
                            onCheckedChange={setClosedGames}
                        />
                        {t('catalog.cleanupGamesClosed')}
                    </label>
                ) : null}
                {error && (
                    <p role="alert" className="text-destructive text-xs">
                        {t(error)}
                    </p>
                )}
                {phase === 'checking' ? (
                    <div role="status" className="flex flex-col gap-1 text-xs">
                        {current
                            ? t('catalog.checking', {
                                  current,
                                  total: selected.length
                              })
                            : t('catalog.loading')}
                        <Progress
                            aria-label={t('catalog.cleanupCheck')}
                            value={current}
                            max={selected.length}
                        />
                    </div>
                ) : null}
                <DialogFooter>
                    {phase === 'confirm' ? (
                        <Button
                            type="button"
                            variant="outline"
                            onClick={() => {
                                setPhase('select');
                                setApproved([]);
                                setExpired(false);
                            }}
                        >
                            {t('common.actions.back')}
                        </Button>
                    ) : (
                        <Button
                            type="button"
                            variant="outline"
                            disabled={phase === 'cleaning'}
                            onClick={close}
                        >
                            {t(
                                finished || readOnly || !initial.length
                                    ? 'common.actions.close'
                                    : 'common.actions.cancel'
                            )}
                        </Button>
                    )}
                    {phase === 'done' && remaining.length > 0 ? (
                        <Button
                            type="button"
                            disabled={disabled}
                            onClick={() => void review(remaining)}
                        >
                            {t('catalog.cleanupContinue', {
                                count: remaining.length
                            })}
                        </Button>
                    ) : null}
                    {phase === 'select' && !readOnly && initial.length > 0 ? (
                        <Button
                            type="button"
                            disabled={!selected.length || disabled}
                            onClick={() => void review()}
                        >
                            {t('catalog.cleanupCheck')}
                        </Button>
                    ) : null}
                    {phase === 'confirm' || phase === 'cleaning' ? (
                        <Button
                            type="button"
                            variant="destructive"
                            disabled={
                                !closedGames ||
                                disabled ||
                                expired ||
                                changed ||
                                phase === 'cleaning'
                            }
                            onClick={() => void confirm()}
                        >
                            <Trash2Icon />
                            {phase === 'cleaning'
                                ? t('catalog.cleaning')
                                : t('catalog.cleanupConfirm', {
                                      count: approved.length
                                  })}
                        </Button>
                    ) : null}
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}

export function CacheCleanup({
    catalog,
    busy
}: {
    catalog: ResourceCatalog;
    busy: boolean;
}) {
    const { t } = useTranslation();
    const [open, setOpen] = useState(false);
    return (
        <>
            <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={
                    busy || !catalog.data || catalog.failed || catalog.stale
                }
                onClick={() => setOpen(true)}
            >
                <Trash2Icon />
                {t('catalog.cleanupTitle')}
            </Button>
            {open ? (
                <Review catalog={catalog} close={() => setOpen(false)} />
            ) : null}
        </>
    );
}
