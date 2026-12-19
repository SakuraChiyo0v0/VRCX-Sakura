import { useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { WorldDownload } from '@/components/world/WorldDownload';
import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import {
    formatBytes,
    lookupWorld,
    resourceState,
    type ResourceEntry,
    versionNumbers
} from '@/services/resourceCatalog';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';
import { Button } from '@/ui/shadcn/button';

type Result =
    | {
          phase: 'checking' | 'copying' | 'failed' | 'changed' | 'locked';
      }
    | { phase: 'ready'; key: WorldMapping; entry: ResourceEntry }
    | { phase: 'missing'; key: WorldMapping }
    | { phase: 'done'; path: string };

export function WorldStage({
    owner,
    token,
    worldId,
    entries,
    busy
}: {
    owner: string;
    token: string;
    worldId: string;
    entries: ResourceEntry[];
    busy: boolean;
}) {
    const { t } = useTranslation();
    const [result, setResult] = useState<Result | null>(null);

    const mounted = useRef(false);
    useLayoutEffect(() => {
        mounted.current = true;
        return () => {
            mounted.current = false;
        };
    }, []);

    async function check(preview?: Extract<Result, { phase: 'ready' }>) {
        setResult({ phase: preview ? 'copying' : 'checking' });
        try {
            const sdk = String(
                useVrchatConfigStore.getState().snapshot?.sdkUnityVersion || ''
            );
            const key = await lookupWorld(worldId, sdk);
            if (!mounted.current) return;
            if (
                !key ||
                useRuntimeStore.getState().auth.currentUserId !== owner
            ) {
                setResult({ phase: 'failed' });
                return;
            }
            if (
                preview &&
                (preview.key.directory !== key.directory ||
                    preview.key.version !== key.version)
            ) {
                setResult({ phase: 'changed' });
                return;
            }
            const entry = entries.find(
                (e) => resourceState(e, key) === 'match'
            );
            if (!entry || !entry.bytes) {
                setResult({ phase: 'missing', key });
                return;
            }
            if (entry.locked) {
                setResult({ phase: 'locked' });
                return;
            }
            if (
                !preview ||
                preview.entry.bytes !== entry.bytes ||
                preview.entry.modified !== entry.modified ||
                preview.entry.touched !== entry.touched
            ) {
                setResult({ phase: 'ready', key, entry });
                return;
            }
            const path = await commands.assetBundleStageWorld(
                owner,
                token,
                key,
                preview.entry
            );
            setResult({ phase: 'done', path });
        } catch {
            setResult({ phase: 'failed' });
        }
    }

    return (
        <div className="flex flex-wrap items-center gap-2 text-xs">
            {result?.phase === 'missing' ? (
                <WorldDownload
                    owner={owner}
                    mapping={result.key}
                    busy={busy}
                    onReset={() => setResult(null)}
                />
            ) : result?.phase === 'ready' ? (
                <>
                    <span className="min-w-0 break-words">
                        {result.key.name} ·{' '}
                        {t(
                            'catalog.fullVersion',
                            versionNumbers(result.key.version) ?? {}
                        )}{' '}
                        · {formatBytes(result.entry.bytes)}
                    </span>
                    <p className="text-muted-foreground w-full">
                        {t('catalog.stage.note')}
                    </p>
                    <Button
                        type="button"
                        size="sm"
                        disabled={busy}
                        onClick={() => void check(result)}
                    >
                        {t('catalog.stage.create')}
                    </Button>
                    <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        onClick={() => setResult(null)}
                    >
                        {t('common.actions.cancel')}
                    </Button>
                </>
            ) : result?.phase === 'done' ? (
                <p role="status">
                    {t('catalog.stage.done')}{' '}
                    <span className="font-mono break-all select-all">
                        {result.path}
                    </span>
                </p>
            ) : (
                <>
                    <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={
                            busy ||
                            result?.phase === 'checking' ||
                            result?.phase === 'copying'
                        }
                        onClick={() => void check()}
                    >
                        {t('catalog.stage.check')}
                    </Button>
                    {result ? (
                        <span role="status">
                            {t('catalog.stage.' + result.phase)}
                        </span>
                    ) : null}
                </>
            )}
        </div>
    );
}
