import { DownloadIcon } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands, type WorldMapping } from '@/platform/tauri/bindings';
import { lookupWorld, resourceState } from '@/services/resourceCatalog';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';
import { Button } from '@/ui/shadcn/button';

import { WorldDownload } from './WorldDownload';

type Result =
    | 'checking'
    | 'cached'
    | 'unavailable'
    | 'lookupFailed'
    | { mapping: WorldMapping; notice: 'missing' | 'unscanned' };

export function WorldPreload({
    worldId,
    releaseStatus
}: {
    worldId: string;
    releaseStatus: string;
}) {
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    if (!owner) return null;
    return (
        <PreloadCheck
            key={JSON.stringify([owner, worldId, releaseStatus])}
            owner={owner}
            worldId={worldId}
            isPrivate={releaseStatus === 'private'}
        />
    );
}

function PreloadCheck({
    owner,
    worldId,
    isPrivate
}: {
    owner: string;
    worldId: string;
    isPrivate: boolean;
}) {
    const { t } = useTranslation();
    const [result, setResult] = useState<Result | null>(null);

    async function check() {
        if (isPrivate) {
            setResult('unavailable');
            return;
        }
        setResult('checking');
        try {
            const sdk = String(
                useVrchatConfigStore.getState().snapshot?.sdkUnityVersion || ''
            );
            const mapping = await lookupWorld(worldId, sdk);
            if (
                !mapping ||
                useRuntimeStore.getState().auth.currentUserId !== owner
            ) {
                setResult('unavailable');
                return;
            }
            // A missing cache directory must not prevent an isolated download.
            const scan = await commands
                .assetBundleScanInventory()
                .catch(() => null);
            if (
                scan?.inventory.entries.some(
                    (entry) =>
                        entry.bytes > 0 &&
                        resourceState(entry, mapping) === 'match'
                )
            ) {
                setResult('cached');
                return;
            }
            setResult({ mapping, notice: scan ? 'missing' : 'unscanned' });
        } catch {
            setResult('lookupFailed');
        }
    }

    return (
        <div className="flex min-w-0 flex-col gap-2 text-xs leading-relaxed">
            {result && typeof result === 'object' ? (
                <WorldDownload
                    owner={owner}
                    mapping={result.mapping}
                    notice={result.notice}
                    busy={false}
                    onReset={() => setResult(null)}
                />
            ) : (
                <>
                    <Button
                        type="button"
                        variant="outline"
                        disabled={result === 'checking'}
                        onClick={() => void check()}
                    >
                        <DownloadIcon data-icon="inline-start" />
                        {t('catalog.stage.preload')}
                    </Button>
                    {result && (
                        <p role="status" className="text-muted-foreground">
                            {t('catalog.stage.' + result)}
                        </p>
                    )}
                </>
            )}
        </div>
    );
}
