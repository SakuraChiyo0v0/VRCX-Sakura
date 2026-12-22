import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import {
    getFeedRowId,
    filterAvatarRows,
    type AvatarVisibility,
    normalizeFeedId as normalizeId,
    resolveDisplayNameCandidate,
    resolveFeedUserId
} from '@/components/feed/feedRows';
import type {
    FeedFilterType,
    FeedLoadStatus,
    FeedRow
} from '@/components/feed/feedTypes';
import { useFeedGroupedFriendIds } from '@/components/feed/useFeedGroupedFriendIds';
import { useFeedHiddenUserFilters } from '@/components/feed/useFeedHiddenUserFilters';
import { toIsoRangeStart, toIsoRangeEnd } from '@/lib/dateRange';
import type { FeedCursor } from '@/repositories/feedPersistenceRepository';
import feedRepository from '@/repositories/feedRepository';
import friendLogRepository from '@/repositories/friendLogRepository';
import gameLogRepository from '@/repositories/gameLogRepository';
import type { FeedLiveMergeOptionsBuilder } from '@/services/feedLiveMergeService';
import {
    mergeFeedRowsWithLiveEntries,
    prepareFeedRowsForCommit
} from '@/services/feedLiveMergeService';
import { useFeedLiveStore } from '@/state/feedLiveStore';
import { useFriendLogStore } from '@/state/friendLogStore';
import { usePreferencesStore } from '@/state/preferencesStore';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useSessionStore } from '@/state/sessionStore';

import { subscribeFeedLiveMerge } from './feedLiveMergeScheduler';
import {
    appendUniqueFeedRows,
    FEED_PAGE_SIZE,
    retainFeedRowWindow,
    resolveLastFeedCursor
} from './feedPaging';
import { useFeedRevision } from './useFeedRevision';

type UseFeedRowsOptions = {
    avatarVisibility?: AvatarVisibility;
    activeFilters: FeedFilterType[];
    dateFrom: string;
    dateTo: string;
    deferredSearchQuery: string;
    favoritesOnly: boolean;
    scopedUserIds: readonly string[];
    preferencesReady: boolean;
    loadAllSearchResults: boolean;
};

export function useFeedRows({
    avatarVisibility = 'all',
    activeFilters,
    dateFrom,
    dateTo,
    deferredSearchQuery,
    favoritesOnly,
    scopedUserIds,
    preferencesReady,
    loadAllSearchResults
}: UseFeedRowsOptions) {
    const currentUserId = useRuntimeStore((state) => state.auth.currentUserId);
    const isFavoritesLoaded = useSessionStore(
        (state) => state.isFavoritesLoaded
    );
    const favoriteUserIds = useFeedGroupedFriendIds(favoritesOnly);
    const {
        excludedUserIds: hiddenExcludedUserIds,
        locationHiddenUserIds: hiddenUserIds
    } = useFeedHiddenUserFilters();
    const feedPersistenceDisabled = usePreferencesStore(
        (state) => state.feedPersistenceDisabled
    );
    const friendLogRevision = useFriendLogStore((state) => state.revision);
    const loadedKeyRef = useRef<string | null>(null);
    const [rows, setRows] = useState<FeedRow[]>([]);
    const [friendLogSeedNamesById, setFriendLogSeedNamesById] = useState<
        Record<string, string>
    >({});
    const [resolvedGameLogNamesById, setResolvedGameLogNamesById] = useState<
        Record<string, string>
    >({});
    const [loadStatus, setLoadStatus] = useState<FeedLoadStatus>('idle');
    const [hasMore, setHasMore] = useState(false);
    const [hasUnloadedLatest, setHasUnloadedLatest] = useState(false);
    const [newSinceLeftCount, setNewSinceLeftCount] = useState(0);
    const [latestReloadToken, setLatestReloadToken] = useState(0);
    const [loadingOlder, setLoadingOlder] = useState(false);
    const feedRevision = useFeedRevision(loadingOlder);
    const cursorRef = useRef<FeedCursor | null>(null);
    const requestIdRef = useRef(0);
    const lastLiveFeedSequenceRef = useRef(0);
    const managedRef = useRef(false);
    const rowsRef = useRef(rows);
    const liveMergeRequestIdRef = useRef(0);
    const unresolvedUserIdsRef = useRef<Set<string>>(new Set());
    const viewingLatestRef = useRef(true);
    const hasUnloadedLatestRef = useRef(false);

    const searchMode = Boolean(
        deferredSearchQuery.trim() || scopedUserIds.length || dateFrom || dateTo
    );
    const normalQueryKey = useMemo(
        () =>
            JSON.stringify({
                activeFilters,
                avatarVisibility,
                currentUserId,
                favoriteUserIds,
                feedPersistenceDisabled,
                hiddenExcludedUserIds,
                hiddenUserIds,
                latestReloadToken
            }),
        [
            activeFilters,
            avatarVisibility,
            currentUserId,
            favoriteUserIds,
            feedPersistenceDisabled,
            hiddenExcludedUserIds,
            hiddenUserIds,
            latestReloadToken
        ]
    );
    const requestKey = JSON.stringify([
        normalQueryKey,
        dateFrom,
        dateTo,
        deferredSearchQuery,
        scopedUserIds
    ]);
    const friendLogNamesById = useMemo(
        () => ({ ...friendLogSeedNamesById, ...resolvedGameLogNamesById }),
        [friendLogSeedNamesById, resolvedGameLogNamesById]
    );

    useEffect(() => {
        rowsRef.current = rows;
    }, [rows]);

    const clearNewSinceLeftCount = useCallback(() => {
        setNewSinceLeftCount((current) => (current === 0 ? current : 0));
    }, []);

    const updateHasUnloadedLatest = useCallback(
        (value: boolean) => {
            hasUnloadedLatestRef.current = value;
            setHasUnloadedLatest((current) =>
                current === value ? current : value
            );
            if (!value) {
                clearNewSinceLeftCount();
            }
        },
        [clearNewSinceLeftCount]
    );

    const setViewingLatest = useCallback(
        (value: boolean) => {
            viewingLatestRef.current = value && !hasUnloadedLatestRef.current;
            if (viewingLatestRef.current) {
                clearNewSinceLeftCount();
            }
        },
        [clearNewSinceLeftCount]
    );

    const reloadLatest = useCallback(() => {
        viewingLatestRef.current = true;
        updateHasUnloadedLatest(false);
        setLatestReloadToken((current) => current + 1);
    }, [updateHasUnloadedLatest]);

    const commitRowsToWindow = useCallback(
        (nextRows: FeedRow[], edge: 'latest' | 'oldest') => {
            const visibleRows = filterAvatarRows(nextRows, avatarVisibility);
            const retainedRows = retainFeedRowWindow(visibleRows, edge);
            if (retainedRows !== visibleRows) {
                if (edge === 'latest') {
                    cursorRef.current = resolveLastFeedCursor(retainedRows);
                    if (
                        (!feedPersistenceDisabled || managedRef.current) &&
                        cursorRef.current !== null
                    ) {
                        setHasMore(true);
                    }
                } else {
                    updateHasUnloadedLatest(true);
                }
            }
            rowsRef.current = retainedRows;
            setRows(retainedRows);
        },
        [avatarVisibility, feedPersistenceDisabled, updateHasUnloadedLatest]
    );

    useEffect(() => {
        rowsRef.current = [];
        cursorRef.current = null;
        viewingLatestRef.current = true;
        setRows([]);
        setHasMore(false);
        setLoadingOlder(false);
        updateHasUnloadedLatest(false);
    }, [feedPersistenceDisabled, updateHasUnloadedLatest]);

    const createMergeOptionsBuilder = useCallback(
        ({
            excludedUserIds,
            locationHiddenUserIds,
            favoriteUserIds
        }: {
            excludedUserIds: string[];
            locationHiddenUserIds: string[];
            favoriteUserIds: string[];
        }): FeedLiveMergeOptionsBuilder =>
            ({ liveEntries, rows }) => ({
                rows,
                userId: currentUserId || '',
                search: deferredSearchQuery,
                filters: activeFilters,
                excludedFavoriteUserIds: excludedUserIds,
                locationHiddenUserIds,
                favoriteUserIds,
                scopedUserIds,
                dateFrom: toIsoRangeStart(dateFrom),
                dateTo: toIsoRangeEnd(dateTo),
                favoritesOnly,
                maxRows: Math.max(
                    rows.length + liveEntries.length,
                    rows.length + FEED_PAGE_SIZE
                )
            }),
        [
            activeFilters,
            currentUserId,
            dateFrom,
            dateTo,
            deferredSearchQuery,
            favoritesOnly,
            scopedUserIds
        ]
    );

    useEffect(() => {
        lastLiveFeedSequenceRef.current = useFeedLiveStore.getState().version;
    }, [currentUserId, feedPersistenceDisabled]);

    useEffect(() => {
        let active = true;
        unresolvedUserIdsRef.current = new Set();
        setResolvedGameLogNamesById({});
        const normalizedCurrentUserId = normalizeId(currentUserId);
        if (!normalizedCurrentUserId) {
            setFriendLogSeedNamesById({});
            return () => {
                active = false;
            };
        }
        friendLogRepository
            .getFriendLogCurrent(normalizedCurrentUserId)
            .then((entries) => {
                if (!active) {
                    return;
                }
                const nextNamesById: Record<string, string> = {};
                for (const entry of entries) {
                    const userId = normalizeId(entry?.userId);
                    const displayName = resolveDisplayNameCandidate(
                        entry?.displayName,
                        userId
                    );
                    if (userId && displayName) {
                        nextNamesById[userId] = displayName;
                    }
                }
                setFriendLogSeedNamesById(nextNamesById);
            })
            .catch(() => {
                if (active) {
                    setFriendLogSeedNamesById({});
                }
            });
        return () => {
            active = false;
        };
    }, [currentUserId, friendLogRevision]);

    useEffect(() => {
        const missingUserIds: string[] = [];
        const seenUserIds = new Set<string>();
        for (const row of rows) {
            const userId = resolveFeedUserId(row);
            if (
                !userId ||
                friendLogNamesById[userId] ||
                seenUserIds.has(userId) ||
                unresolvedUserIdsRef.current.has(userId)
            ) {
                continue;
            }
            if (resolveDisplayNameCandidate(row?.displayName, userId)) {
                continue;
            }
            seenUserIds.add(userId);
            missingUserIds.push(userId);
            if (missingUserIds.length >= 100) {
                break;
            }
        }
        if (missingUserIds.length === 0) {
            return undefined;
        }
        let active = true;
        gameLogRepository
            .getAllUserStats({
                userIds: missingUserIds
            })
            .then((statsRows) => {
                if (!active) {
                    return;
                }
                const resolvedNamesById: Record<string, string> = {};
                for (const row of Array.isArray(statsRows) ? statsRows : []) {
                    const userId = normalizeId(row?.userId);
                    const displayName = resolveDisplayNameCandidate(
                        row?.displayName,
                        userId
                    );
                    if (userId && displayName) {
                        resolvedNamesById[userId] = displayName;
                    }
                }
                for (const userId of missingUserIds) {
                    if (!resolvedNamesById[userId]) {
                        unresolvedUserIdsRef.current.add(userId);
                    }
                }
                setResolvedGameLogNamesById((current) => {
                    let changed = false;
                    const nextNamesById = {
                        ...current
                    };
                    for (const [userId, displayName] of Object.entries(
                        resolvedNamesById
                    )) {
                        if (!nextNamesById[userId]) {
                            nextNamesById[userId] = displayName;
                            changed = true;
                        }
                    }
                    return changed ? nextNamesById : current;
                });
            })
            .catch(() => {});
        return () => {
            active = false;
        };
    }, [friendLogNamesById, rows]);

    useEffect(() => {
        const currentUserIds = new Set(
            rows.map(resolveFeedUserId).filter(Boolean)
        );
        unresolvedUserIdsRef.current = new Set(
            Array.from(unresolvedUserIdsRef.current).filter((userId) =>
                currentUserIds.has(userId)
            )
        );
        setResolvedGameLogNamesById((current) => {
            const retainedEntries = Object.entries(current).filter(([userId]) =>
                currentUserIds.has(userId)
            );
            return retainedEntries.length === Object.keys(current).length
                ? current
                : Object.fromEntries(retainedEntries);
        });
    }, [rows]);

    useEffect(() => {
        if (!preferencesReady) {
            return;
        }
        if (!currentUserId) {
            loadedKeyRef.current = null;
            requestIdRef.current += 1;
            viewingLatestRef.current = true;
            updateHasUnloadedLatest(false);
            setRows([]);
            setLoadStatus('idle');
            return;
        }
        if (favoritesOnly && !isFavoritesLoaded) {
            loadedKeyRef.current = null;
            requestIdRef.current += 1;
            viewingLatestRef.current = true;
            updateHasUnloadedLatest(false);
            setLoadStatus('idle');
            setRows([]);
            return;
        }
        // Refresh the loaded window in place. A view deep in history has
        // discarded its first pages and must not jump to the top on a write.
        const refresh = loadedKeyRef.current === requestKey;
        if (refresh && !searchMode && hasUnloadedLatestRef.current) return;
        const requestId = requestIdRef.current + 1;
        requestIdRef.current = requestId;
        liveMergeRequestIdRef.current += 1;
        if (!refresh) {
            loadedKeyRef.current = null;
            cursorRef.current = null;
            setHasMore(false);
        }
        setLoadingOlder(false);
        if (!searchMode && !refresh) {
            viewingLatestRef.current = true;
            updateHasUnloadedLatest(false);
        }
        const liveFeedSequenceAtRequestStart =
            useFeedLiveStore.getState().version;
        if (!refresh) setLoadStatus('running');
        if (searchMode) {
            feedRepository
                .queryFeedSearch({
                    userId: currentUserId,
                    search: deferredSearchQuery,
                    filters: activeFilters,
                    excludedFavoriteUserIds: hiddenExcludedUserIds,
                    locationHiddenUserIds: hiddenUserIds,
                    favoriteUserIds,
                    scopedUserIds,
                    dateFrom: toIsoRangeStart(dateFrom),
                    dateTo: toIsoRangeEnd(dateTo),
                    favoritesOnly,
                    maxRows: loadAllSearchResults ? undefined : FEED_PAGE_SIZE
                })
                .then((result) => {
                    if (requestIdRef.current !== requestId) {
                        return;
                    }
                    cursorRef.current = result.persistedCursor ?? null;
                    setHasMore(
                        !loadAllSearchResults &&
                            (!feedPersistenceDisabled ||
                                result.managed === true) &&
                            result.persistedHasMore === true &&
                            cursorRef.current !== null
                    );
                    loadedKeyRef.current = requestKey;
                    managedRef.current = result.managed === true;
                    rowsRef.current = filterAvatarRows(
                        result.rows,
                        avatarVisibility
                    );
                    setRows(rowsRef.current);
                    setLoadStatus('ready');
                })
                .catch((error: unknown) => {
                    if (requestIdRef.current !== requestId) {
                        return;
                    }
                    if (!refresh) {
                        setRows([]);
                        setLoadStatus('error');
                    }
                    console.error(error);
                });
            return;
        }
        feedRepository
            .queryFeedLatest({
                userId: currentUserId,
                filters: activeFilters,
                excludedFavoriteUserIds: hiddenExcludedUserIds,
                locationHiddenUserIds: hiddenUserIds,
                favoriteUserIds,
                scopedUserIds,
                favoritesOnly,
                maxRows: refresh
                    ? Math.max(FEED_PAGE_SIZE, rowsRef.current.length)
                    : FEED_PAGE_SIZE
            })
            .then(async (result) => {
                if (requestIdRef.current !== requestId) {
                    return;
                }
                const buildMergeOptions = createMergeOptionsBuilder({
                    excludedUserIds: hiddenExcludedUserIds,
                    locationHiddenUserIds: hiddenUserIds,
                    favoriteUserIds
                });
                cursorRef.current = result.persistedCursor ?? null;
                managedRef.current = result.managed === true;
                setHasMore(
                    (!feedPersistenceDisabled || managedRef.current) &&
                        result.persistedHasMore === true &&
                        cursorRef.current !== null
                );
                if (managedRef.current) {
                    liveMergeRequestIdRef.current += 1;
                    loadedKeyRef.current = requestKey;
                    commitRowsToWindow(result.rows, 'latest');
                    setLoadStatus('ready');
                    return;
                }
                const mergedResult = await mergeFeedRowsWithLiveEntries({
                    buildMergeOptions,
                    minLiveSequence: result.maxSequence,
                    requestIsCurrent: () => requestIdRef.current === requestId,
                    rows: result.rows
                });
                if (!mergedResult || requestIdRef.current !== requestId) {
                    return;
                }
                const commitResult = await prepareFeedRowsForCommit({
                    buildMergeOptions,
                    onMergeRound: () => {
                        liveMergeRequestIdRef.current += 1;
                    },
                    requestIsCurrent: () => requestIdRef.current === requestId,
                    result: mergedResult
                });
                if (!commitResult || requestIdRef.current !== requestId) {
                    return;
                }
                const maxSequence = Math.max(
                    commitResult.maxSequence,
                    liveFeedSequenceAtRequestStart
                );
                lastLiveFeedSequenceRef.current = maxSequence;
                commitRowsToWindow(commitResult.rows, 'latest');
                setLoadStatus('ready');
            })
            .catch((error: unknown) => {
                if (requestIdRef.current !== requestId) {
                    return;
                }
                if (!refresh) {
                    setRows([]);
                    setLoadStatus('error');
                }
                console.error(error);
            });
    }, [
        activeFilters,
        feedRevision,
        avatarVisibility,
        commitRowsToWindow,
        createMergeOptionsBuilder,
        currentUserId,
        dateFrom,
        dateTo,
        deferredSearchQuery,
        favoriteUserIds,
        favoritesOnly,
        feedPersistenceDisabled,
        hiddenExcludedUserIds,
        hiddenUserIds,
        isFavoritesLoaded,
        latestReloadToken,
        loadAllSearchResults,
        preferencesReady,
        requestKey,
        searchMode,
        scopedUserIds,
        updateHasUnloadedLatest
    ]);

    useEffect(() => {
        liveMergeRequestIdRef.current += 1;
        if (!preferencesReady || !currentUserId || searchMode) {
            return undefined;
        }
        return subscribeFeedLiveMerge(() => {
            if (managedRef.current) return;
            const mergeRequestId = liveMergeRequestIdRef.current + 1;
            liveMergeRequestIdRef.current = mergeRequestId;
            const minLiveSequence = lastLiveFeedSequenceRef.current;
            mergeFeedRowsWithLiveEntries({
                buildMergeOptions: createMergeOptionsBuilder({
                    excludedUserIds: hiddenExcludedUserIds,
                    locationHiddenUserIds: hiddenUserIds,
                    favoriteUserIds
                }),
                minLiveSequence,
                requestIsCurrent: () =>
                    liveMergeRequestIdRef.current === mergeRequestId,
                rows: rowsRef.current
            })
                .then((result) => {
                    if (!result) {
                        return;
                    }
                    if (liveMergeRequestIdRef.current !== mergeRequestId) {
                        return;
                    }
                    if (result.maxSequence > lastLiveFeedSequenceRef.current) {
                        lastLiveFeedSequenceRef.current = result.maxSequence;
                    }
                    if (!viewingLatestRef.current) {
                        const previousKeys = new Set(
                            rowsRef.current.map(getFeedRowId)
                        );
                        const added = filterAvatarRows(
                            result.rows,
                            avatarVisibility
                        ).reduce(
                            (count, row) =>
                                previousKeys.has(getFeedRowId(row))
                                    ? count
                                    : count + 1,
                            0
                        );
                        if (added > 0) {
                            setNewSinceLeftCount((current) => current + added);
                        }
                    }
                    commitRowsToWindow(
                        result.rows,
                        viewingLatestRef.current ? 'latest' : 'oldest'
                    );
                })
                .catch((error: unknown) => {
                    console.error(error);
                });
        });
    }, [
        avatarVisibility,
        commitRowsToWindow,
        createMergeOptionsBuilder,
        currentUserId,
        favoriteUserIds,
        hiddenExcludedUserIds,
        hiddenUserIds,
        preferencesReady,
        searchMode
    ]);

    useEffect(
        () => () => {
            requestIdRef.current += 1;
        },
        []
    );
    const loadOlder = useCallback(() => {
        const cursor = cursorRef.current;
        if (
            loadingOlder ||
            loadStatus !== 'ready' ||
            !hasMore ||
            (feedPersistenceDisabled && !managedRef.current) ||
            !cursor ||
            !currentUserId
        ) {
            return;
        }
        const requestId = requestIdRef.current;
        setLoadingOlder(true);
        const readUntilVisible = async (start: FeedCursor) => {
            let pageCursor = start;
            const visited = new Set<string>();
            while (requestIdRef.current === requestId) {
                visited.add(JSON.stringify(pageCursor));
                const pageRows = await feedRepository.queryFeedPage({
                    userId: currentUserId,
                    filters: activeFilters,
                    search: deferredSearchQuery,
                    scopedUserIds,
                    dateFrom: toIsoRangeStart(dateFrom),
                    dateTo: toIsoRangeEnd(dateTo),
                    excludedFavoriteUserIds: hiddenExcludedUserIds,
                    locationHiddenUserIds: hiddenUserIds,
                    favoriteUserIds,
                    favoritesOnly,
                    maxEntries: FEED_PAGE_SIZE,
                    cursor: pageCursor
                });
                if (requestIdRef.current !== requestId) return;
                const nextCursor = resolveLastFeedCursor(pageRows);
                cursorRef.current = nextCursor;
                const more =
                    nextCursor !== null &&
                    pageRows.length >= FEED_PAGE_SIZE &&
                    !visited.has(JSON.stringify(nextCursor));
                setHasMore(more);
                if (
                    !more ||
                    filterAvatarRows(pageRows, avatarVisibility).length
                ) {
                    if (searchMode) {
                        const rows = appendUniqueFeedRows(
                            rowsRef.current,
                            filterAvatarRows(pageRows, avatarVisibility)
                        );
                        rowsRef.current = rows;
                        setRows(rows);
                        return;
                    }
                    commitRowsToWindow(
                        appendUniqueFeedRows(rowsRef.current, pageRows),
                        'oldest'
                    );
                    return;
                }
                pageCursor = nextCursor;
            }
        };
        void readUntilVisible(cursor)
            .catch((error: unknown) => {
                if (requestIdRef.current === requestId) {
                    setHasMore(false);
                }
                console.error(error);
            })
            .finally(() => {
                if (requestIdRef.current === requestId) {
                    setLoadingOlder(false);
                }
            });
    }, [
        activeFilters,
        avatarVisibility,
        commitRowsToWindow,
        currentUserId,
        dateFrom,
        dateTo,
        deferredSearchQuery,
        favoriteUserIds,
        favoritesOnly,
        feedPersistenceDisabled,
        hasMore,
        hiddenExcludedUserIds,
        hiddenUserIds,
        loadingOlder,
        loadStatus,
        scopedUserIds,
        searchMode
    ]);

    return {
        friendLogNamesById,
        hasMore,
        hasUnloadedLatest,
        isFavoritesLoaded,
        loadOlder,
        loadStatus,
        loadingOlder,
        newSinceLeftCount,
        normalQueryKey,
        reloadLatest,
        searchMode,
        setViewingLatest,
        rows
    };
}
