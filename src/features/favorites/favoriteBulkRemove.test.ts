import { describe, expect, it } from 'vitest';

import {
    buildFavoriteBulkRemoveInput,
    favoriteCleanupCandidates,
    favoriteBulkRemoveSuccessfulKeys
} from './favoriteBulkRemove';

describe('favoriteBulkRemove', () => {
    it('limits cleanup to confirmed deleted worlds in the active remote group', () => {
        const selectedGroup = {
            key: 'g',
            label: 'Group',
            source: 'remote'
        } as const;
        const deleted = {
            kind: 'world',
            source: 'remote',
            key: 'remote:g:w',
            id: 'w',
            groupKey: 'g',
            isDeleted: true
        } as const;
        const uncached = {
            ...deleted,
            key: 'remote:g:w2',
            id: 'w2',
            isUnavailable: true
        };
        const view = {
            selectedGroup,
            isSearchActive: false,
            contentItems: [
                deleted,
                uncached,
                { ...deleted, isDeleted: false, isUnavailable: true },
                { ...deleted, isLoadingDetail: true },
                { ...deleted, isPrivate: true },
                { ...deleted, groupKey: 'other' },
                { ...deleted, source: 'local' as const },
                { ...deleted, kind: 'avatar' as const }
            ]
        };
        expect(favoriteCleanupCandidates('world', view)).toEqual([
            deleted,
            uncached
        ]);
        expect(
            favoriteCleanupCandidates('world', {
                ...view,
                isSearchActive: true
            })
        ).toEqual([]);
        expect(
            favoriteCleanupCandidates('world', { ...view, selectedGroup: null })
        ).toEqual([]);
        expect(
            favoriteCleanupCandidates('world', {
                ...view,
                selectedGroup: { ...selectedGroup, source: 'local' }
            })
        ).toEqual([]);
    });
    it('builds one mixed local and remote batch', () => {
        expect(
            buildFavoriteBulkRemoveInput({
                kind: 'world',
                items: [
                    {
                        key: 'local:Worlds:wrld_local',
                        id: 'wrld_local',
                        kind: 'world',
                        source: 'local',
                        groupKey: '12'
                    },
                    {
                        key: 'remote:world:group_0:wrld_remote',
                        id: 'wrld_remote',
                        kind: 'world',
                        source: 'remote',
                        groupKey: 'world:group_0'
                    }
                ]
            })
        ).toEqual({
            kind: 'world',
            items: [
                {
                    key: 'local:Worlds:wrld_local',
                    source: 'local',
                    entityId: 'wrld_local',
                    groupId: 12
                },
                {
                    key: 'remote:world:group_0:wrld_remote',
                    source: 'remote',
                    entityId: 'wrld_remote',
                    groupId: null
                }
            ]
        });
    });

    it('returns only terminally removed selection keys', () => {
        expect(
            Array.from(
                favoriteBulkRemoveSuccessfulKeys({
                    ownerUserId: 'usr_self',
                    kind: 'avatar',
                    total: 3,
                    succeeded: 1,
                    failed: 2,
                    localChanged: true,
                    remoteChanged: false,
                    items: [
                        {
                            key: 'removed',
                            source: 'local',
                            entityId: 'avtr_removed',
                            state: 'removed',
                            localAffected: 1,
                            message: ''
                        },
                        {
                            key: 'failed',
                            source: 'remote',
                            entityId: 'avtr_failed',
                            state: 'failed',
                            localAffected: 0,
                            message: 'denied'
                        },
                        {
                            key: 'pending',
                            source: 'remote',
                            entityId: 'avtr_pending',
                            state: 'notAttempted',
                            localAffected: 0,
                            message: 'scope changed'
                        }
                    ],
                    lastError: 'scope changed'
                })
            )
        ).toEqual(['removed']);
    });

    it('rejects history entries instead of treating them as remote favorites', () => {
        expect(() =>
            buildFavoriteBulkRemoveInput({
                kind: 'world',
                items: [
                    {
                        key: 'history:wrld_recent',
                        id: 'wrld_recent',
                        kind: 'world',
                        source: 'history'
                    }
                ]
            })
        ).toThrow('Favorite history entries cannot be removed as favorites.');
    });
});
