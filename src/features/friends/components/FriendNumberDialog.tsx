import { ArrowRightIcon, RotateCcwIcon } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    commands,
    type FriendNumberPreview,
    type FriendNumberSource
} from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import { Input } from '@/ui/shadcn/input';
import { Spinner } from '@/ui/shadcn/spinner';

const strings = 'view.friend_list.recover.';
const sources = ['vrcx', 'vrcx0', 'snapshot', 'backup'] as const;

export function FriendNumberDialog({ onClose }: { onClose: () => void }) {
    const { t } = useTranslation();
    const [source, setSource] = useState<FriendNumberSource>('vrcx');
    const [preview, setPreview] = useState<FriendNumberPreview | null>();
    const [query, setQuery] = useState('');
    const [busy, setBusy] = useState(false);
    const [failed, setFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);

    useEffect(() => {
        let active = true;
        commands.appFriendNumbersPreview(source).then(
            (plan) => {
                if (active) setPreview(plan);
            },
            () => {
                if (active) setFailed(true);
            }
        );
        return () => {
            active = false;
        };
    }, [source, attempt]);

    function reload(next: FriendNumberSource) {
        setPreview(undefined);
        setFailed(false);
        setQuery('');
        setSource(next);
        setAttempt((value) => value + 1);
    }

    const rows = preview?.rows ?? [];
    const changed = rows.filter(
        (row) => row.previousNumber !== row.number
    ).length;
    const term = query.trim().toLocaleLowerCase();
    const shown = term
        ? rows.filter(
              (row) =>
                  row.displayName.toLocaleLowerCase().includes(term) ||
                  String(row.previousNumber) === term ||
                  String(row.number) === term
          )
        : rows;
    const backup = source === 'backup';
    const snapshot = source === 'snapshot';
    async function saveSnapshot() {
        if (busy || !snapshot || preview !== null) return;
        setBusy(true);
        try {
            if (await commands.appFriendNumbersSave()) {
                reload('snapshot');
            } else {
                setFailed(true);
            }
        } catch {
            setFailed(true);
        } finally {
            setBusy(false);
        }
    }

    async function restore() {
        if (busy || failed || !preview || !changed) return;
        setBusy(true);
        try {
            await commands.appFriendNumbersRestore(source, preview.token);
            toast.add({
                type: 'success',
                title: t(strings + 'done', { total: changed })
            });
            onClose();
        } catch {
            setPreview(undefined);
            setFailed(true);
            setBusy(false);
        }
    }

    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && !busy) onClose();
            }}
        >
            <DialogContent
                className="flex flex-col gap-3 sm:max-w-xl sm:gap-4"
                showCloseButton={!busy}
            >
                <DialogHeader>
                    <DialogTitle className="pr-7">
                        {t(strings + 'title')}
                    </DialogTitle>
                    <DialogDescription>
                        {t(strings + 'description')}
                    </DialogDescription>
                </DialogHeader>
                <div className="flex flex-wrap gap-2">
                    {sources.map((id) => (
                        <Button
                            key={id}
                            type="button"
                            size="sm"
                            variant={id === source ? 'default' : 'outline'}
                            aria-pressed={id === source}
                            disabled={busy}
                            onClick={() => {
                                if (source !== id) reload(id);
                            }}
                        >
                            {id === 'backup' ? (
                                <>
                                    <RotateCcwIcon />
                                    {t(strings + 'backup')}
                                </>
                            ) : id === 'snapshot' ? (
                                t(strings + 'snapshot')
                            ) : id === 'vrcx' ? (
                                'VRCX'
                            ) : (
                                'VRCX-0'
                            )}
                        </Button>
                    ))}
                </div>
                {failed ? (
                    <div
                        className="flex flex-wrap items-center gap-2"
                        role="alert"
                    >
                        <span className="text-destructive">
                            {t(strings + 'failed')}
                        </span>
                        <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            onClick={() => reload(source)}
                        >
                            {t('common.action.retry')}
                        </Button>
                    </div>
                ) : preview === undefined ? (
                    <div className="flex justify-center py-6" role="status">
                        <Spinner />
                    </div>
                ) : !preview && snapshot ? (
                    <div className="space-y-3 py-3">
                        <p className="text-muted-foreground" role="status">
                            {t(strings + 'snapshot_hint')}
                        </p>
                        <Button
                            type="button"
                            disabled={busy}
                            onClick={() => void saveSnapshot()}
                        >
                            {busy ? <Spinner /> : null}
                            {t(strings + 'snapshot_save')}
                        </Button>
                    </div>
                ) : !preview ? (
                    <p className="text-muted-foreground py-3" role="status">
                        {t(strings + (backup ? 'no_backup' : 'missing'))}
                    </p>
                ) : (
                    <>
                        <div className="flex flex-wrap items-center justify-between gap-2">
                            <p role="status" className="font-medium">
                                {changed
                                    ? t(strings + 'summary', {
                                          total: rows.length,
                                          changed
                                      })
                                    : t(strings + 'same')}
                            </p>
                            <Input
                                type="search"
                                className="h-8 w-full sm:w-48"
                                value={query}
                                disabled={busy}
                                aria-label={t(strings + 'search')}
                                placeholder={t(strings + 'search')}
                                onChange={(e) => setQuery(e.target.value)}
                            />
                        </div>
                        <div
                            className="max-h-[40vh] min-h-24 overflow-auto rounded-lg border"
                            key={source}
                        >
                            <table className="w-full table-fixed text-left text-sm">
                                <thead className="bg-muted sticky top-0">
                                    <tr>
                                        <th className="px-3 py-2 font-medium">
                                            {t(
                                                'view.friend_list.search_filters.display_name'
                                            )}
                                        </th>
                                        <th className="w-24 py-2 text-center font-medium sm:w-32">
                                            {t('table.friendList.no')}
                                        </th>
                                        <th className="w-[30%] px-2 py-2 text-right font-medium wrap-anywhere">
                                            {t(strings + 'basis')}
                                        </th>
                                    </tr>
                                </thead>
                                <tbody className="divide-y">
                                    {shown.map((row) => (
                                        <tr key={row.userId}>
                                            <td
                                                className="truncate px-3 py-2"
                                                title={row.displayName}
                                            >
                                                {row.displayName || row.userId}
                                            </td>
                                            <td className="py-2 text-center tabular-nums">
                                                <span className="inline-flex items-center gap-1">
                                                    {row.previousNumber !==
                                                    row.number ? (
                                                        <>
                                                            <span className="text-muted-foreground">
                                                                {row.previousNumber ||
                                                                    '–'}
                                                            </span>
                                                            <ArrowRightIcon className="text-muted-foreground size-3" />
                                                        </>
                                                    ) : null}
                                                    <span className="font-medium">
                                                        {row.number || '–'}
                                                    </span>
                                                </span>
                                            </td>
                                            <td className="text-muted-foreground px-2 py-2 text-right text-xs wrap-anywhere">
                                                {t(
                                                    strings +
                                                        (backup
                                                            ? 'backup'
                                                            : snapshot &&
                                                                row.basis ===
                                                                    'original'
                                                              ? 'snapshot'
                                                              : row.basis)
                                                )}
                                            </td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                            {!shown.length ? (
                                <p className="text-muted-foreground p-3 text-center">
                                    {t('empty_state.search_no_results')}
                                </p>
                            ) : null}
                        </div>
                        {changed ? (
                            <p className="text-muted-foreground text-xs leading-relaxed">
                                {t(strings + 'note')}
                            </p>
                        ) : null}
                    </>
                )}
                <DialogFooter className="flex-row flex-wrap justify-end">
                    <Button
                        type="button"
                        variant="outline"
                        onClick={onClose}
                        disabled={busy}
                    >
                        {t('common.actions.cancel')}
                    </Button>
                    {changed > 0 ? (
                        <Button
                            type="button"
                            onClick={() => void restore()}
                            disabled={busy || failed}
                        >
                            {busy ? <Spinner /> : null}
                            {t(strings + 'apply', { total: changed })}
                        </Button>
                    ) : null}
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
