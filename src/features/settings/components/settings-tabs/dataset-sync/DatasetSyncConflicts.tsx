import { useQuery } from '@tanstack/react-query';
import { ChevronRightIcon } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { userFacingErrorMessage } from '@/lib/errorDisplay';
import {
    datasetSyncService,
    type DatasetSyncConflict,
    type DatasetSyncStatus
} from '@/services/datasetSyncService';
import { Button } from '@/ui/shadcn/button';
import {
    Collapsible,
    CollapsibleContent,
    CollapsibleTrigger
} from '@/ui/shadcn/collapsible';

import type { RunDatasetSyncAction } from './DatasetSyncDialogs';

const scope = 'view.settings.integrations.dataset_sync';
export const datasetSyncConflictsKey = ['dataset-sync', 'conflicts'] as const;

const preferences: Record<string, string[]> = {
    autodeleteprintsfavoriteids: [
        'dialog.gallery_icons.prints',
        'nav_tooltip.favorites'
    ],
    autodeleteprintsfavoriteidsbyuser: [
        'dialog.gallery_icons.prints',
        'nav_tooltip.favorites',
        'side_panel.friends'
    ],
    browsehistoryretentiondays: ['browse_history.retention.label'],
    applanguage: ['view.settings.appearance.appearance.language'],
    activityselfperioddays: [
        'dialog.user.activity.header',
        'browse_history.date_range'
    ],
    booprecentemojis: [
        'view.notification.filters.boop',
        'dialog.boop_dialog.recent'
    ],
    customnavmenulayoutlist: [
        'view.settings.interface.navigation.header',
        'common.actions.view_options'
    ],
    feedhiddenusers: ['view.settings.social.hidden_feed.header'],
    feedhiddenusershideall: ['view.settings.social.hidden_feed.hide_all'],
    feedhiddenusershidenotifications: [
        'view.settings.social.hidden_feed.hide_notifications'
    ],
    feedtablefilters: ['view.dashboard.label.feed_filters'],
    feedtablevipfilter: ['nav_tooltip.feed', 'view.feed.label.favorites_only'],
    friendlogtablefilters: ['nav_tooltip.friend_log', 'common.filter.label'],
    gamelogsessionsfilters: [
        'nav_tooltip.game_log',
        'view.game_log.label.sessions',
        'common.filter.label'
    ],
    gamelogtablefilters: ['view.dashboard.label.game_log_filters'],
    mutualgraphmaxinactivedays: [
        'view.charts.mutual_friend.tab_label',
        'browse_history.date_range'
    ],
    myavatarsviewmode: [
        'nav_tooltip.my_avatars',
        'common.actions.view_options'
    ],
    naviscollapsed: ['nav_tooltip.collapse_nav'],
    notificationquickfilter: [
        'nav_tooltip.notification',
        'common.filter.label'
    ],
    notificationtablefilters: [
        'nav_tooltip.notification',
        'view.game_log.label.table',
        'common.filter.label'
    ],
    playermoderationtablefilters: [
        'nav_tooltip.moderation',
        'common.filter.label'
    ],
    randomusercolours: [
        'view.settings.appearance.user_colors.random_colors_from_user_id'
    ],
    randomusercolourstyle: [
        'view.settings.appearance.user_colors.random_color_style'
    ],
    tabledensity: ['view.settings.appearance.appearance.table_density'],
    tablepagesize: ['table.pagination.rows_per_page'],
    weekstartson: ['view.settings.appearance.timedate.week_starts_on'],
    isfriendsgroupfavorites: [
        'accessibility.sidebar',
        'side_panel.settings.favorites_section'
    ],
    isfriendsgrouponline: ['accessibility.sidebar', 'side_panel.online'],
    isfriendsgroupactive: ['accessibility.sidebar', 'side_panel.active'],
    isfriendsgroupoffline: ['accessibility.sidebar', 'side_panel.offline'],
    ishidefriendsinsameinstance: [
        'accessibility.sidebar',
        'side_panel.same_instance'
    ],
    issidebardividebyfriendgroup: [
        'side_panel.settings.split_favorite_friends'
    ],
    showfriendslocationspeopleavatarframe: [
        'view.friends_locations.view_people',
        'dialog.inventory.icon_frame'
    ],
    showfriendslocationspeoplenameplate: [
        'view.friends_locations.view_people',
        'dialog.inventory.nameplate_effect'
    ],
    showfriendslocationsworldsavatarframe: [
        'view.friends_locations.view_worlds',
        'dialog.inventory.icon_frame'
    ],
    showfriendslocationsworldsnameplate: [
        'view.friends_locations.view_worlds',
        'dialog.inventory.nameplate_effect'
    ],
    friendlocationshowfavoritesinonline: [
        'view.friends_locations.show_favorites_in_online'
    ],
    friendlocationshowsameinstance: [
        'view.friends_locations.show_same_instance_in_online'
    ]
};
const pageSize = 20;

function ConflictText({
    conflict,
    choice
}: {
    conflict: DatasetSyncConflict;
    choice: 'local' | 'remote';
}) {
    const { t } = useTranslation();
    const source =
        choice === 'local' ? conflict.localPreview : conflict.remotePreview;
    const other =
        choice === 'local' ? conflict.remotePreview : conflict.localPreview;
    if (source === null) return t(`${scope}.deleted`);
    if (other === null || source === other) return source;
    let start = 0;
    while (start < source.length && source[start] === other[start]) start++;
    // Keep the differing part visible even for notes with long shared prefixes.
    const prefix = source.slice(0, start);
    return (
        <>
            {start > 120 ? (
                <details>
                    <summary>{t('common.actions.view_details')}</summary>
                    {prefix.slice(0, -60)}
                </details>
            ) : null}
            {start > 120 ? prefix.slice(-60) : prefix}
            <mark>{source.slice(start, start + 60)}</mark>
            {source.slice(start + 60)}
        </>
    );
}

export function DatasetSyncConflicts({
    busy,
    count,
    onStatus,
    run
}: {
    busy: boolean;
    count: number;
    onStatus: (status: DatasetSyncStatus) => void;
    run: RunDatasetSyncAction;
}) {
    const { t } = useTranslation();
    const [open, setOpen] = useState(false);
    const [page, setPage] = useState(0);
    const offset =
        Math.min(page, Math.floor((count - 1) / pageSize)) * pageSize;
    const { data, isPending, isError, error, refetch, isFetching } = useQuery({
        queryKey: [...datasetSyncConflictsKey, count, offset],
        queryFn: () => datasetSyncService.conflicts(offset),
        enabled: open,
        retry: false,
        refetchOnWindowFocus: false,
        gcTime: 0
    });

    function label(conflict: DatasetSyncConflict) {
        if (conflict.dataset === 'configs' && conflict.label) {
            const key = conflict.label.replace(/^config:vrcx_/, '');
            const names = Object.hasOwn(preferences, key)
                ? preferences[key]
                : null;
            return names ? names.map((name) => t(name)).join(' · ') : key;
        }
        return `${conflict.dataset} · ${conflict.label ?? conflict.key.slice(0, 12)}`;
    }

    return (
        <section
            className="flex w-full min-w-0 flex-col gap-2"
            aria-label={t(`${scope}.conflicts_title`)}
        >
            <div className="flex flex-wrap items-center gap-2">
                <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    aria-expanded={open}
                    onClick={() => setOpen(!open)}
                >
                    <ChevronRightIcon
                        aria-hidden
                        className={open ? 'rotate-90' : ''}
                    />
                    {t(`${scope}.conflicts_title`)}
                </Button>
                {open && (
                    <>
                        <Button
                            type="button"
                            size="sm"
                            variant="ghost"
                            disabled={busy || isFetching}
                            onClick={() => void refetch()}
                        >
                            {t('common.actions.refresh')}
                        </Button>
                        {count > pageSize && (
                            <>
                                <Button
                                    type="button"
                                    size="sm"
                                    variant="outline"
                                    disabled={!offset}
                                    onClick={() =>
                                        setPage(offset / pageSize - 1)
                                    }
                                >
                                    {t('table.pagination.previous')}
                                </Button>
                                <span>
                                    {offset + 1}–
                                    {Math.min(offset + pageSize, count)} /{' '}
                                    {count}
                                </span>
                                <Button
                                    type="button"
                                    size="sm"
                                    variant="outline"
                                    disabled={offset + pageSize >= count}
                                    onClick={() =>
                                        setPage(offset / pageSize + 1)
                                    }
                                >
                                    {t('table.pagination.next')}
                                </Button>
                            </>
                        )}
                    </>
                )}
            </div>
            {open && (
                <>
                    {isPending ? (
                        <p
                            className="text-muted-foreground text-sm"
                            role="status"
                        >
                            {t(`${scope}.loading`)}
                        </p>
                    ) : null}
                    {isError ? (
                        <p className="text-destructive text-sm" role="alert">
                            {userFacingErrorMessage(
                                error,
                                t(`${scope}.operation_failed`)
                            )}
                        </p>
                    ) : null}
                    <div className="flex max-h-96 flex-col gap-2 overflow-auto">
                        {data?.map((conflict) => (
                            <Collapsible
                                key={JSON.stringify([
                                    conflict.dataset,
                                    conflict.key
                                ])}
                                className="border-stroke-subtle rounded-lg border"
                            >
                                <CollapsibleTrigger className="focus-visible:ring-ring flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left transition-colors duration-(--motion-fast) ease-(--ease-out-ui) outline-none hover:bg-(--state-hover-surface) focus-visible:ring-2 aria-expanded:bg-(--state-pressed-surface) motion-reduce:transition-none">
                                    <ChevronRightIcon
                                        aria-hidden="true"
                                        className="text-muted-foreground size-4 shrink-0 transition-transform duration-(--motion-fast) ease-(--ease-out-ui) aria-expanded:rotate-90 motion-reduce:transition-none"
                                    />
                                    <span className="min-w-0 flex-1 text-sm font-medium break-all">
                                        {label(conflict)}
                                    </span>
                                </CollapsibleTrigger>
                                <CollapsibleContent>
                                    <div className="border-stroke-subtle flex flex-col gap-3 border-t p-3 sm:flex-row">
                                        {(['local', 'remote'] as const).map(
                                            (choice) => (
                                                <div
                                                    key={choice}
                                                    className="bg-muted/40 flex min-w-0 flex-1 flex-col gap-2 rounded-lg p-2.5"
                                                >
                                                    <p className="text-muted-foreground text-xs font-medium">
                                                        {t(
                                                            `${scope}.${choice}_version`
                                                        )}
                                                    </p>
                                                    <div className="max-h-40 flex-1 overflow-auto text-sm break-all whitespace-pre-wrap">
                                                        <ConflictText
                                                            conflict={conflict}
                                                            choice={choice}
                                                        />
                                                    </div>
                                                    {choice === 'local' &&
                                                        !conflict.allowLocal && (
                                                            <p className="text-muted-foreground text-xs">
                                                                {t(
                                                                    `${scope}.uploads.stopped`
                                                                )}
                                                            </p>
                                                        )}
                                                    <Button
                                                        type="button"
                                                        variant="outline"
                                                        size="sm"
                                                        className="self-start"
                                                        disabled={
                                                            busy ||
                                                            isFetching ||
                                                            (choice ===
                                                                'local' &&
                                                                !conflict.allowLocal)
                                                        }
                                                        onClick={() =>
                                                            run(
                                                                () =>
                                                                    datasetSyncService.resolve(
                                                                        conflict,
                                                                        choice
                                                                    ),
                                                                onStatus
                                                            )
                                                        }
                                                    >
                                                        {t(
                                                            `${scope}.choose_${choice}`
                                                        )}
                                                    </Button>
                                                </div>
                                            )
                                        )}
                                    </div>
                                </CollapsibleContent>
                            </Collapsible>
                        ))}
                    </div>
                </>
            )}
        </section>
    );
}
