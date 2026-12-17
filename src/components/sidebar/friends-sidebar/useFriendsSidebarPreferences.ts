import { useEffect, useState } from 'react';

import { normalizeSocialStatusPreset } from '@/components/dialogs/user-dialog/userProfileFields';
import configRepository from '@/repositories/configRepository';

import type { StatusPreset } from './FriendsSidebarActionItems';

type StaticGroupKey =
    | 'favorites'
    | 'online'
    | 'active'
    | 'offline'
    | 'sameInstance';

export type FriendsSidebarGroupKey = StaticGroupKey | `favorite:${string}`;
export type FriendsSidebarOpenGroups = Record<StaticGroupKey, boolean> &
    Record<`favorite:${string}`, boolean>;

const groupToggleKeys: Record<StaticGroupKey, string> = {
    favorites: 'isFriendsGroupFavorites',
    online: 'isFriendsGroupOnline',
    active: 'isFriendsGroupActive',
    offline: 'isFriendsGroupOffline',
    sameInstance: 'sidebarGroupByInstanceCollapsed'
};

export function isFriendsSidebarGroupKey(
    value: string
): value is FriendsSidebarGroupKey {
    return (
        value.startsWith('favorite:') ||
        Object.prototype.hasOwnProperty.call(groupToggleKeys, value)
    );
}

const defaultGroupState: FriendsSidebarOpenGroups = {
    favorites: true,
    online: true,
    active: false,
    offline: true,
    sameInstance: true
};

export function useFriendsSidebarPreferences() {
    const [openGroups, setOpenGroups] = useState(defaultGroupState);
    const [statusPresets, setStatusPresets] = useState<StatusPreset[]>([]);

    useEffect(() => {
        let active = true;
        Promise.all([
            configRepository.getBool(groupToggleKeys.favorites, true),
            configRepository.getBool(groupToggleKeys.online, true),
            configRepository.getBool(groupToggleKeys.active, false),
            configRepository.getBool(groupToggleKeys.offline, true),
            configRepository.getBool(groupToggleKeys.sameInstance, false)
        ])
            .then(
                ([
                    favorites,
                    online,
                    activeFriends,
                    offline,
                    sameInstanceCollapsed
                ]: boolean[]) => {
                    if (!active) {
                        return;
                    }
                    setOpenGroups({
                        favorites: Boolean(favorites),
                        online: Boolean(online),
                        active: Boolean(activeFriends),
                        offline: Boolean(offline),
                        sameInstance: !sameInstanceCollapsed
                    });
                }
            )
            .catch(() => {});
        return () => {
            active = false;
        };
    }, []);

    useEffect(() => {
        let active = true;
        configRepository
            .getArray<unknown>('VRCX_statusPresets', [])
            .then((nextPresets) => {
                if (active) {
                    setStatusPresets(
                        (nextPresets ?? []).map(normalizeSocialStatusPreset)
                    );
                }
            })
            .catch(() => {
                if (active) {
                    setStatusPresets([]);
                }
            });
        return () => {
            active = false;
        };
    }, []);

    function toggleSection(id: FriendsSidebarGroupKey) {
        setOpenGroups((current) => {
            const next: FriendsSidebarOpenGroups = {
                ...current,
                [id]: !(current[id] ?? true)
            };
            const configKey = id.startsWith('favorite:')
                ? undefined
                : groupToggleKeys[id as StaticGroupKey];
            if (configKey) {
                configRepository.setBool(
                    configKey,
                    id === 'sameInstance' ? !next[id] : next[id]
                );
            }
            return next;
        });
    }

    return { openGroups, statusPresets, toggleSection };
}
