import { skipToken, useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';

import {
    commands,
    type CacheSnapshot,
    type WorldMapping
} from '@/platform/tauri/bindings';
import { datasetSyncService } from '@/services/datasetSyncService';
import { datasetStatusKey } from '@/services/useCollectorStatus';

export const LOCAL_STORE = '@local';

export function useResourceCatalog(owner: string, sharedOnly = false) {
    const client = useQueryClient();
    const [local, setLocal] = useState(false);
    const status = useQuery({
        queryKey: datasetStatusKey,
        queryFn: datasetSyncService.status,
        retry: false,
        refetchInterval: 30_000
    });
    const target = status.data?.target;
    const ready = Boolean(
        target && owner && status.data?.phase === 'ready' && !status.isError
    );
    const list = useQuery({
        queryKey: ['resource-stores', owner, target],
        queryFn: () => commands.appDatasetSyncCacheStores(owner),
        enabled: ready,
        refetchInterval: 60_000,
        staleTime: 20_000,
        retry: false,
        gcTime: 0
    });
    const workspace = list.data?.workspace ?? '';
    const storeKey = ['resource-store', owner, workspace];
    const selected = useQuery<string>({
        queryKey: storeKey,
        queryFn: skipToken,
        staleTime: Infinity
    });
    const stores = list.data?.stores ?? [];
    const useLocal = !sharedOnly && local;
    const id = useLocal ? LOCAL_STORE : (selected.data ?? stores[0]?.id ?? '');
    const store = stores.find((s) => s.id === id);
    const key = useLocal
        ? ['local-resources', owner]
        : ['shared-resources', owner, workspace, id];
    const snapshot = useQuery({
        queryKey: key,
        enabled:
            !useLocal && ready && !list.isError && Boolean(workspace && store),
        queryFn: async (): Promise<CacheSnapshot> => {
            if (!useLocal)
                return commands.appDatasetSyncCacheSnapshot(
                    owner,
                    workspace,
                    id
                );
            const inventory = await commands.assetBundleScanInventory();
            return {
                store: {
                    id: LOCAL_STORE,
                    label: '',
                    scannedAt: Math.floor(Date.now() / 1000),
                    online: true
                },
                inventory,
                mappings:
                    client.getQueryData<CacheSnapshot>(key)?.mappings ?? []
            };
        },
        retry: false,
        staleTime: 30_000,
        refetchInterval: useLocal ? false : 90_000,
        refetchOnWindowFocus: false,
        gcTime: useLocal ? 5 * 60_000 : 0
    });
    const data = useLocal || store ? snapshot.data : undefined;
    const unavailable =
        !useLocal &&
        (status.isError ||
            Boolean(target && (!ready || list.isError)) ||
            Boolean(id && !store));
    const stale = Boolean(
        data &&
        (unavailable ||
            snapshot.isError ||
            !data.store.online ||
            (!useLocal && !store?.online))
    );
    const loading =
        snapshot.isFetching ||
        (!useLocal && (status.isPending || list.isFetching));
    const failed = unavailable || snapshot.isError;
    function select(value: string) {
        setLocal(value === LOCAL_STORE);
        if (value !== LOCAL_STORE) client.setQueryData(storeKey, value);
    }

    async function refresh() {
        if (useLocal) {
            await snapshot.refetch();
            return;
        }
        const latest = await status.refetch();
        if (
            latest.isError ||
            latest.data?.phase !== 'ready' ||
            latest.data.target !== target ||
            !owner
        )
            return;
        const available = await list.refetch();
        if (
            !available.isError &&
            store &&
            available.data?.workspace === workspace &&
            available.data.stores.some((s) => s.id === id)
        )
            await snapshot.refetch();
    }

    async function remember(values: WorldMapping[]) {
        if (!values.length) return;
        if (!data || failed || stale) throw new Error('cache unavailable');
        if (useLocal) {
            client.setQueryData<CacheSnapshot>(key, (previous) => {
                if (!previous) return previous;
                const mappings = new Map(
                    previous.mappings.map((link) => [link.directory, link])
                );
                for (const link of values) {
                    const known = mappings.get(link.directory);
                    if (
                        !known ||
                        (known.worldId === link.worldId &&
                            known.checkedAt <= link.checkedAt)
                    )
                        mappings.set(link.directory, link);
                }
                return { ...previous, mappings: [...mappings.values()] };
            });
        } else {
            await commands.appDatasetSyncRememberCacheWorlds(
                owner,
                workspace,
                id,
                values
            );
            await snapshot.refetch({ throwOnError: true });
        }
    }
    return {
        owner,
        workspace,
        stores,
        id,
        useLocal,
        select,
        refresh,
        remember,
        data,
        stale,
        loading,
        failed,
        configured: Boolean(target)
    };
}

export type ResourceCatalog = ReturnType<typeof useResourceCatalog>;
