import {
    DndContext,
    DragOverlay,
    PointerSensor,
    pointerWithin,
    useDndContext,
    useDraggable,
    useDroppable,
    useSensor,
    useSensors
} from '@dnd-kit/core';
import { snapCenterToCursor } from '@dnd-kit/modifiers';
import {
    ArrowRightLeftIcon,
    CheckIcon,
    CircleAlertIcon,
    StarIcon
} from 'lucide-react';
import {
    createContext,
    useContext,
    useId,
    useRef,
    type PropsWithChildren
} from 'react';
import { useTranslation } from 'react-i18next';

import {
    favoriteFriendFromRow,
    buildFavoriteTargetsForFriend,
    type FavoriteFriend
} from '@/domain/favorites/friendFavoriteTargets';
import type { FavoriteGroupView } from '@/domain/favorites/types';
import { cn } from '@/lib/utils';
import { quickAddFriendFavorite } from '@/services/quickFriendFavoriteService';
import { useFavoriteStore } from '@/state/favoriteStore';
import { useRuntimeStore } from '@/state/runtimeStore';

const CanDragFriend = createContext(false);

function FriendDragLayer({ children }: PropsWithChildren) {
    const { active, droppableContainers } = useDndContext();
    const friend: FavoriteFriend | undefined = active?.data.current?.friend;
    return (
        <CanDragFriend value={droppableContainers.getEnabled().length > 0}>
            {children}
            <DragOverlay
                modifiers={[snapCenterToCursor]}
                dropAnimation={null}
                className="pointer-events-none flex items-center justify-center"
            >
                {friend ? (
                    <div className="bg-popover text-popover-foreground flex max-w-full -translate-y-14 items-center gap-2 rounded-full border px-3 py-1.5 text-sm font-medium shadow-lg">
                        <StarIcon className="text-primary size-4 shrink-0" />
                        <span className="truncate">{friend.displayName}</span>
                    </div>
                ) : null}
            </DragOverlay>
        </CanDragFriend>
    );
}

// The sidebar and the content panel are siblings. Keep their pointer sensor
// separate from the nested contexts used to reorder groups and cards.
export function FriendFavoriteDragScope({ children }: PropsWithChildren) {
    const { t } = useTranslation();
    const sensors = useSensors(
        useSensor(PointerSensor, {
            activationConstraint: { distance: 6 }
        })
    );
    const origin = useRef<{
        owner: string | null;
        endpoint: string;
        friendId: string;
    } | null>(null);
    return (
        <DndContext
            sensors={sensors}
            autoScroll={false}
            collisionDetection={pointerWithin}
            onDragStart={({ active }) => {
                const { currentUserId, currentUserEndpoint } =
                    useRuntimeStore.getState().auth;
                origin.current = {
                    owner: currentUserId,
                    endpoint: currentUserEndpoint,
                    friendId: active.data.current?.friend?.id
                };
            }}
            onDragCancel={() => {
                origin.current = null;
            }}
            onDragEnd={({ active, over }) => {
                const start = origin.current;
                origin.current = null;
                const friend: FavoriteFriend | undefined =
                    active.data.current?.friend;
                const group: FavoriteGroupView | undefined =
                    over?.data.current?.group;
                const auth = useRuntimeStore.getState().auth;
                if (
                    friend &&
                    group &&
                    start?.friendId === friend.id &&
                    start.owner === auth.currentUserId &&
                    start.endpoint === auth.currentUserEndpoint
                ) {
                    void quickAddFriendFavorite(friend, group, t);
                }
            }}
        >
            <FriendDragLayer>{children}</FriendDragLayer>
        </DndContext>
    );
}

export function useFriendFavoriteDrag(
    row: Parameters<typeof favoriteFriendFromRow>[0],
    disabled: boolean
) {
    const enabled = useContext(CanDragFriend);
    const friend = favoriteFriendFromRow(row);
    // A friend can appear in several sections of the same virtualized list.
    return useDraggable({
        id: useId(),
        data: { friend },
        disabled: disabled || !enabled || !friend.id
    });
}

function DropHint({
    friend,
    group,
    isOver
}: {
    friend: FavoriteFriend;
    group: FavoriteGroupView;
    isOver: boolean;
}) {
    const { t } = useTranslation();
    const favorites = useFavoriteStore();
    const target = buildFavoriteTargetsForFriend(favorites, friend).find(
        ({ group: item }) =>
            item.source === group.source && item.key === group.key
    );
    const action = target?.action;
    const allowed = action === 'add' || action === 'move';
    const Icon =
        action === 'present'
            ? CheckIcon
            : action === 'move'
              ? ArrowRightLeftIcon
              : allowed
                ? StarIcon
                : CircleAlertIcon;
    const label =
        allowed && !isOver
            ? t('component.friend_favorite.drag_here')
            : action === 'add'
              ? t('component.friend_favorite.drop_add')
              : action === 'move'
                ? t('component.friend_favorite.drop_move')
                : action === 'present'
                  ? t('view.favorite.label.favorited')
                  : action === 'full'
                    ? t('component.friend_favorite.full')
                    : t('component.friend_favorite.unavailable');
    return (
        <div
            role="status"
            className={cn(
                'absolute inset-y-0 right-0 left-3 z-10 flex items-center justify-center rounded-xl border-2 border-dashed p-3',
                allowed
                    ? 'border-primary/35 bg-primary/5'
                    : 'border-muted-foreground/50 bg-muted/50 cursor-not-allowed',
                action === 'add' && 'cursor-copy',
                action === 'move' && 'cursor-move',
                isOver && allowed && 'border-primary/80 bg-primary/10'
            )}
        >
            <div className="bg-popover text-popover-foreground flex max-w-full items-center gap-3 rounded-xl border px-4 py-3 shadow-md">
                <Icon
                    className={cn('size-5 shrink-0', allowed && 'text-primary')}
                />
                <div className="min-w-0">
                    <div className="text-sm font-semibold">{label}</div>
                    <div className="text-muted-foreground truncate text-xs">
                        {group.source === 'remote'
                            ? t('dialog.favorite.vrchat_favorites')
                            : t('dialog.favorite.local_favorites')}
                        {' · '}
                        {group.label}
                    </div>
                </div>
            </div>
        </div>
    );
}

export function FriendFavoriteDropZone({
    group,
    children
}: PropsWithChildren<{ group: FavoriteGroupView | null }>) {
    const { active, isOver, setNodeRef } = useDroppable({
        id: useId(),
        data: { group },
        disabled: !group
    });
    const friend: FavoriteFriend | undefined = active?.data.current?.friend;
    return (
        <div
            ref={setNodeRef}
            data-dragging={friend && group ? true : undefined}
            className="group/friend-drop relative h-full min-h-0 min-w-0"
        >
            {children}
            {friend && group ? (
                <DropHint friend={friend} group={group} isOver={isOver} />
            ) : null}
        </div>
    );
}
