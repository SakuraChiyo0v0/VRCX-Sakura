import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import { formatBytes } from '@/services/resourceCatalog';
import { Button } from '@/ui/shadcn/button';
import { Progress } from '@/ui/shadcn/progress';

export function WorldDownload({
    owner,
    mapping,
    busy,
    notice = 'missing',
    onReset
}: {
    owner: string;
    mapping: WorldMapping;
    busy: boolean;
    notice?: 'missing' | 'unscanned';
    onReset: () => void;
}) {
    const { t } = useTranslation();
    const active = useRef('');
    const [phase, setPhase] = useState<string>(notice);
    const [path, setPath] = useState('');
    const [sample, setSample] = useState({ received: 0, total: 0, rate: 0 });
    const running = phase === 'receiving' || phase === 'stopping';
    useEffect(
        () => () => {
            const id = active.current;
            active.current = '';
            if (id)
                void commands
                    .assetBundleWorldTransferProgress(id, true)
                    .catch(() => {});
        },
        []
    );

    async function download() {
        if (active.current) return;
        const id = crypto.randomUUID();
        active.current = id;
        setPhase('receiving');
        setSample({ received: 0, total: 0, rate: 0 });
        const started = performance.now();
        let pending = false;
        const timer = window.setInterval(async () => {
            if (pending || active.current !== id) return;
            pending = true;
            try {
                const [received, total] =
                    await commands.assetBundleWorldTransferProgress(id, false);
                if (active.current === id && total > 0) {
                    setSample({
                        received,
                        total,
                        rate:
                            (received * 1000) /
                            Math.max(1, performance.now() - started)
                    });
                }
            } catch {
                return;
            } finally {
                pending = false;
            }
        }, 500);
        try {
            const [result, directory] =
                await commands.assetBundleDownloadTestWorld(owner, id, mapping);
            if (active.current !== id) return;
            if (result === 'done' && directory) {
                setPath(directory);
                setPhase('downloaded');
            } else {
                setPhase(
                    [
                        'busy',
                        'unavailable',
                        'cancelled',
                        'changed',
                        'storage'
                    ].includes(result)
                        ? result
                        : 'transferFailed'
                );
            }
        } catch {
            if (active.current === id) setPhase('transferFailed');
        } finally {
            window.clearInterval(timer);
            if (active.current === id) active.current = '';
        }
    }

    async function cancel() {
        const id = active.current;
        if (!id) return;
        setPhase('stopping');
        try {
            await commands.assetBundleWorldTransferProgress(id, true);
        } catch {
            if (active.current === id) setPhase('receiving');
        }
    }
    const percent = sample.total ? (100 * sample.received) / sample.total : 0;
    return (
        <div className="flex min-w-0 flex-1 flex-col gap-2">
            <span className="font-medium break-words">{mapping.name}</span>
            <p role="status">{t('catalog.stage.' + phase)}</p>
            {path && (
                <span className="font-mono break-all select-all">{path}</span>
            )}
            {running && sample.total > 0 && (
                <>
                    <Progress
                        aria-label={t('catalog.stage.receiving')}
                        value={percent}
                    />
                    <span className="tabular-nums">
                        {percent.toFixed(1)}% · {formatBytes(sample.received)} /{' '}
                        {formatBytes(sample.total)} · {formatBytes(sample.rate)}
                        /s
                    </span>
                </>
            )}
            <div className="flex flex-wrap gap-2">
                {running ? (
                    <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={phase === 'stopping'}
                        onClick={() => void cancel()}
                    >
                        {t('common.actions.cancel')}
                    </Button>
                ) : (
                    <>
                        {!path &&
                            phase !== 'changed' &&
                            phase !== 'unavailable' && (
                                <Button
                                    type="button"
                                    size="sm"
                                    disabled={busy}
                                    onClick={() => void download()}
                                >
                                    {t('catalog.stage.download')}
                                </Button>
                            )}
                        <Button
                            type="button"
                            size="sm"
                            variant="ghost"
                            onClick={onReset}
                        >
                            {t('catalog.stage.recheck')}
                        </Button>
                    </>
                )}
            </div>
        </div>
    );
}
