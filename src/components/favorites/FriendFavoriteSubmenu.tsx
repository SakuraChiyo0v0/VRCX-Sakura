import {
    ArrowRightLeftIcon,
    CloudIcon,
    HardDriveIcon,
    StarIcon
} from 'lucide-react';
import { useTranslation } from 'react-i18next';

import {
    favoriteFriendFromRow,
    buildFavoriteTargetsForFriend,
    type FavoriteFriend,
    type FriendFavoriteTarget
} from '@/domain/favorites/friendFavoriteTargets';
import { quickAddFriendFavorite } from '@/services/quickFriendFavoriteService';
import { useFavoriteStore } from '@/state/favoriteStore';
import { useRuntimeStore } from '@/state/runtimeStore';
import {
    ContextMenuCheckboxItem,
    ContextMenuGroup,
    ContextMenuItem,
    ContextMenuLabel,
    ContextMenuSeparator,
    ContextMenuSub,
    ContextMenuSubContent,
    ContextMenuSubTrigger
} from '@/ui/shadcn/context-menu';

function FriendFavoriteGroups({ friend }: { friend: FavoriteFriend }) {
    const { t } = useTranslation();
    const favorites = useFavoriteStore();
    const targets = buildFavoriteTargetsForFriend(favorites, friend);
    const remote = targets.filter(({ group }) => group.source === 'remote');
    const local = targets.filter(({ group }) => group.source === 'local');

    function renderTarget({ group, action }: FriendFavoriteTarget) {
        return (
            <ContextMenuCheckboxItem
                key={group.key}
                checked={action === 'present'}
                className={
                    action === 'present'
                        ? 'data-disabled:opacity-85'
                        : undefined
                }
                disabled={action !== 'add' && action !== 'move'}
                closeOnClick
                onCheckedChange={() =>
                    void quickAddFriendFavorite(friend, group, t)
                }
            >
                <span className="min-w-0 flex-1 truncate" title={group.label}>
                    {group.label}
                </span>
                {action === 'move' ? (
                    <ArrowRightLeftIcon
                        className="size-3.5 opacity-70"
                        aria-label={t('view.favorite.action.move')}
                    />
                ) : null}
                <span className="shrink-0 text-xs tabular-nums opacity-75">
                    {group.capacity
                        ? `${group.count}/${group.capacity}`
                        : group.count}
                </span>
            </ContextMenuCheckboxItem>
        );
    }

    if (!targets.length) {
        return (
            <ContextMenuItem disabled>
                {favorites.loadStatus === 'running'
                    ? t('common.loading')
                    : t('view.favorite.empty.no_favorite_groups_loaded')}
            </ContextMenuItem>
        );
    }
    return (
        <>
            {remote.length ? (
                <ContextMenuGroup>
                    <ContextMenuLabel className="text-popover-foreground/80 flex items-center gap-1.5">
                        <CloudIcon className="size-3.5" />
                        {t('dialog.favorite.vrchat_favorites')}
                    </ContextMenuLabel>
                    {remote.map(renderTarget)}
                </ContextMenuGroup>
            ) : null}
            {remote.length && local.length ? <ContextMenuSeparator /> : null}
            {local.length ? (
                <ContextMenuGroup>
                    <ContextMenuLabel className="text-popover-foreground/80 flex items-center gap-1.5">
                        <HardDriveIcon className="size-3.5" />
                        {t('dialog.favorite.local_favorites')}
                    </ContextMenuLabel>
                    {local.map(renderTarget)}
                </ContextMenuGroup>
            ) : null}
        </>
    );
}

export function FriendFavoriteSubmenu({
    friend
}: {
    friend: Parameters<typeof favoriteFriendFromRow>[0];
}) {
    const { t } = useTranslation();
    const currentUserId = useRuntimeStore((state) => state.auth.currentUserId);
    const person = favoriteFriendFromRow(friend);
    if (!person.id || person.id === currentUserId) return null;

    return (
        <ContextMenuSub>
            <ContextMenuSubTrigger className="focus:text-popover-foreground data-popup-open:text-popover-foreground data-open:text-popover-foreground">
                <StarIcon />
                {t('component.friend_favorite.add_to')}
            </ContextMenuSubTrigger>
            <ContextMenuSubContent className="w-64 max-w-[calc(100vw-1rem)]">
                <FriendFavoriteGroups friend={person} />
            </ContextMenuSubContent>
        </ContextMenuSub>
    );
}
