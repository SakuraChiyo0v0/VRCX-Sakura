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

export function useResourceCatalog(
    currentUserId: string,
    {
        sharedOnly = false,
        active = true
    }: { sharedOnly?: boolean; active?: boolean } = {}
) {
    const client = useQueryClient();
    const [localOwner, setLocalOwner] = useState('');
    // A completed local scan lives only in this window. Keep it observed while
    // its owner is away, without retaining the shared snapshot or polling.
    const useLocal =
        !sharedOnly && Boolean(currentUserId) && currentUserId === localOwner;
    const owner = active || useLocal ? currentUserId : '';
    const status = useQuery({
        queryKey: datasetStatusKey,
        queryFn: datasetSyncService.status,
        enabled: active && Boolean(owner),
        retry: false,
        refetchInterval: 30_000
    });
    const target = active ? status.data?.target : undefined;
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
        staleTime: Infinity,
        // Remember just the chosen store ID after the inventory is released.
        gcTime: workspace ? Infinity : 0
    });
    const stores = list.data?.stores ?? [];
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
            const scan = await commands.assetBundleScanInventory();
            const previous = client.getQueryData<CacheSnapshot>(key);
            return {
                ...scan,
                mappings:
                    scan.localRoot && previous?.localRoot === scan.localRoot
                        ? (previous?.mappings ?? [])
                        : []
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
        setLocalOwner(value === LOCAL_STORE ? owner : '');
        if (value !== LOCAL_STORE) client.setQueryData(storeKey, value);
    }

    async function refresh() {
        if (useLocal) {
            const result = await snapshot.refetch();
            return result.isError ? undefined : result.data;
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
        ) {
            const result = await snapshot.refetch();
            return result.isError ? undefined : result.data;
        }
    }

    async function remember(values: WorldMapping[]) {
        if (!values.length) return;
        if (!data || failed || stale) throw new Error('cache unavailable');
        if (useLocal) {
            client.setQueryData<CacheSnapshot>(key, (previous) => {
                if (
                    !previous ||
                    !data.localRoot ||
                    previous.localRoot !== data.localRoot
                )
                    throw new Error('cache root changed');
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
