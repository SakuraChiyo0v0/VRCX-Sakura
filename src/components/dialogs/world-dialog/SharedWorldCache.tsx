import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    ResourceBadge,
    StorePicker
} from '@/components/resource-cache/ResourceStatus';
import {
    formatBytes,
    lookupWorld,
    resourceState
} from '@/services/resourceCatalog';
import { useResourceCatalog } from '@/services/useResourceCatalog';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';
import { Button } from '@/ui/shadcn/button';

export function SharedWorldCache({ worldId }: { worldId: string }) {
    const { t } = useTranslation();
    const [opened, setOpened] = useState(false);
    const owner = useRuntimeStore((s) => s.auth.currentUserId);
    if (!owner) return null;
    if (!opened)
        return (
            <Button
                size="sm"
                variant="outline"
                type="button"
                onClick={() => setOpened(true)}
            >
                {t('catalog.inspectShared')}
            </Button>
        );
    return <SharedMatch owner={owner} worldId={worldId} key={owner} />;
}

// Read only. Shared entries must never enable the local delete/open-folder actions.
function SharedMatch({ owner, worldId }: { owner: string; worldId: string }) {
    const { t } = useTranslation();
    const catalog = useResourceCatalog(owner, { sharedOnly: true });
    const { data, failed, loading, stale, stores, configured } = catalog;
    const sdk = useVrchatConfigStore((state) =>
        String(state.snapshot?.sdkUnityVersion || '')
    );
    const current = useQuery({
        queryKey: ['resource-version', owner, worldId, sdk],
        queryFn: () => lookupWorld(worldId, sdk),
        enabled: Boolean(data),
        retry: false,
        staleTime: 60_000,
        gcTime: 0,
        refetchOnWindowFocus: false
    });
    if (!data)
        return (
            <span className="text-muted-foreground text-xs">
                {t(
                    failed
                        ? 'catalog.sharedError'
                        : loading
                          ? 'catalog.loading'
                          : configured
                            ? 'catalog.noStores'
                            : 'catalog.unbound'
                )}
            </span>
        );
    const link = current.data;
    const entries = data.inventory.entries
        .filter((e) => e.kind === 'world' && e.directory === link?.directory)
        .sort((a, b) => b.modified - a.modified);
    const entry =
        entries.find((e) => e.version === link?.version) ?? entries[0];
    return (
        <div className="flex flex-wrap items-center gap-2 text-xs">
            {stores.length > 1 ? (
                <StorePicker catalog={catalog} sharedOnly />
            ) : (
                <span>{data.store.label}</span>
            )}
            {stale ? (
                <span className="text-destructive">{t('catalog.stale')}</span>
            ) : null}
            {current.isPending ? (
                t('catalog.loading')
            ) : current.isError ? (
                t('catalog.lookupFailed')
            ) : !link ? (
                t('catalog.noVersion')
            ) : entry ? (
                <>
                    <ResourceBadge state={resourceState(entry, link)} />
                    <span>{formatBytes(entry.bytes)}</span>
                </>
            ) : (
                t('catalog.notFound')
            )}
            <span className="text-muted-foreground">
                {new Date(data.store.scannedAt * 1000).toLocaleString()}
            </span>
        </div>
    );
}
