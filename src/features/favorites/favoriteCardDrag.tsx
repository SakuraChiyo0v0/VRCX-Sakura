import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useLayoutEffect,
    useMemo,
    useRef,
    useState,
    type PointerEvent as ReactPointerEvent,
    type ReactNode
} from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';

import type { FavoriteRecord } from '@/domain/favorites/types';

import type { FavoriteGroupView, FavoriteItem } from './favoritesTypes';
import {
    resolveFavoriteCardDropAction,
    type FavoriteCardDropAction
} from './favoriteTransfer';

type BeginFavoriteCardDrag = (
    item: FavoriteItem,
    event: ReactPointerEvent<HTMLElement>
) => void;

type FavoriteCardDragContextValue = {
    begin: BeginFavoriteCardDrag;
};

const FavoriteCardDragContext =
    createContext<FavoriteCardDragContextValue | null>(null);

type FavoriteDragTarget = {
    group: FavoriteGroupView;
    action: FavoriteCardDropAction;
    rect: Pick<DOMRect, 'left' | 'top' | 'right' | 'bottom'>;
};

type FavoriteCardDragSession = {
    item: FavoriteItem;
    pointerId: number;
    captureElement: HTMLElement;
    startX: number;
    startY: number;
    dragging: boolean;
    target: FavoriteGroupView | null;
};

function targetFromPoint(x: number, y: number) {
    const element = document
        .elementFromPoint(x, y)
        ?.closest<HTMLElement>('[data-favorite-transfer-group]');
    if (!element) {
        return null;
    }
    const source = element.dataset.favoriteTransferSource;
    const key = element.dataset.favoriteTransferGroup;
    if (!source || key === undefined) {
        return null;
    }
    return {
        element,
        group: {
            source: source as FavoriteGroupView['source'],
            key,
            label: element.dataset.favoriteTransferLabel || ''
        }
    };
}

function isInteractiveDragTarget(target: EventTarget | null) {
    return (
        target instanceof Element &&
        Boolean(
            target.closest(
                'button, input, select, textarea, a, [role="menu"], [data-favorite-card-no-drag]'
            )
        )
    );
}

function suppressFollowingClick() {
    const onClick = (event: MouseEvent) => {
        event.preventDefault();
        event.stopPropagation();
    };
    window.addEventListener('click', onClick, { capture: true, once: true });
    window.setTimeout(
        () => window.removeEventListener('click', onClick, { capture: true }),
        0
    );
}

function capturePointer(element: HTMLElement, pointerId: number) {
    try {
        element.setPointerCapture?.(pointerId);
    } catch {
        // Window listeners still receive pointerup if capture fails.
    }
}

export function FavoriteCardDragProvider({
    children,
    remoteGroups,
    localGroups,
    remoteFavoritesByObjectId,
    disabled,
    onMove
}: {
    children: ReactNode;
    remoteGroups: FavoriteGroupView[];
    localGroups: FavoriteGroupView[];
    remoteFavoritesByObjectId: Record<string, FavoriteRecord | undefined>;
    disabled: boolean;
    onMove(item: FavoriteItem, target: FavoriteGroupView): void | Promise<void>;
}) {
    const { t } = useTranslation();
    const [draggingItem, setDraggingItem] = useState<FavoriteItem | null>(null);
    const [pointer, setPointer] = useState({ x: 0, y: 0 });
    const [dragTarget, setDragTarget] = useState<FavoriteDragTarget | null>(
        null
    );
    const sessionRef = useRef<FavoriteCardDragSession | null>(null);
    const listenerCleanupRef = useRef<(() => void) | null>(null);
    const latestRef = useRef({
        disabled,
        localGroups,
        onMove,
        remoteFavoritesByObjectId,
        remoteGroups
    });
    useLayoutEffect(() => {
        latestRef.current = {
            disabled,
            localGroups,
            onMove,
            remoteFavoritesByObjectId,
            remoteGroups
        };
    });

    const clearDrag = useCallback(() => {
        const session = sessionRef.current;
        if (
            session?.dragging &&
            session.captureElement.hasPointerCapture?.(session.pointerId)
        ) {
            try {
                session.captureElement.releasePointerCapture?.(
                    session.pointerId
                );
            } catch {
                // Pointer capture may already have been released by the browser.
            }
        }
        listenerCleanupRef.current?.();
        listenerCleanupRef.current = null;
        sessionRef.current = null;
        setDraggingItem(null);
        setDragTarget(null);
    }, []);

    const updateTarget = useCallback((x: number, y: number) => {
        const session = sessionRef.current;
        if (!session) {
            return;
        }
        const found = targetFromPoint(x, y);
        if (!found) {
            session.target = null;
            setDragTarget(null);
            return;
        }
        const group =
            [
                ...latestRef.current.remoteGroups,
                ...latestRef.current.localGroups
            ].find(
                (candidate) =>
                    candidate.source === found.group.source &&
                    candidate.key === found.group.key
            ) ?? found.group;
        const action = resolveFavoriteCardDropAction({
            item: session.item,
            targetGroup: group,
            remoteGroups: latestRef.current.remoteGroups,
            localGroups: latestRef.current.localGroups,
            remoteFavoritesByObjectId:
                latestRef.current.remoteFavoritesByObjectId
        });
        session.target = action === 'move' ? group : null;
        const rect = found.element.getBoundingClientRect();
        setDragTarget({
            group,
            action,
            rect: {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom
            }
        });
    }, []);

    const begin = useCallback<BeginFavoriteCardDrag>(
        (item, event) => {
            if (
                latestRef.current.disabled ||
                item.source === 'history' ||
                event.button !== 0 ||
                !event.isPrimary ||
                event.pointerType === 'touch' ||
                isInteractiveDragTarget(event.target)
            ) {
                return;
            }
            if (latestRef.current.onMove === undefined) {
                return;
            }
            clearDrag();
            const session: FavoriteCardDragSession = {
                item,
                pointerId: event.pointerId,
                captureElement: event.currentTarget,
                startX: event.clientX,
                startY: event.clientY,
                dragging: false,
                target: null
            };
            sessionRef.current = session;
            const onPointerMove = (move: PointerEvent) => {
                if (
                    sessionRef.current !== session ||
                    move.pointerId !== session.pointerId
                ) {
                    return;
                }
                if (
                    !session.dragging &&
                    Math.hypot(
                        move.clientX - session.startX,
                        move.clientY - session.startY
                    ) < 6
                ) {
                    return;
                }
                if (!session.dragging) {
                    session.dragging = true;
                    capturePointer(session.captureElement, session.pointerId);
                    setDraggingItem(session.item);
                }
                move.preventDefault();
                setPointer({ x: move.clientX, y: move.clientY });
                updateTarget(move.clientX, move.clientY);
            };
            const onPointerUp = (up: PointerEvent) => {
                if (
                    sessionRef.current !== session ||
                    up.pointerId !== session.pointerId
                ) {
                    return;
                }
                updateTarget(up.clientX, up.clientY);
                const moved = session.dragging;
                clearDrag();
                if (!moved) {
                    return;
                }
                suppressFollowingClick();
                if (session.target) {
                    void latestRef.current.onMove?.(
                        session.item,
                        session.target
                    );
                }
            };
            const onPointerCancel = (cancel: PointerEvent) => {
                if (cancel.pointerId === session.pointerId) {
                    clearDrag();
                }
            };
            const onKeyDown = (key: KeyboardEvent) => {
                if (key.key === 'Escape') {
                    key.preventDefault();
                    clearDrag();
                }
            };
            const onBlur = () => clearDrag();
            window.addEventListener('pointermove', onPointerMove, {
                passive: false
            });
            window.addEventListener('pointerup', onPointerUp);
            window.addEventListener('pointercancel', onPointerCancel);
            window.addEventListener('keydown', onKeyDown);
            window.addEventListener('blur', onBlur);
            const cleanup = () => {
                window.removeEventListener('pointermove', onPointerMove);
                window.removeEventListener('pointerup', onPointerUp);
                window.removeEventListener('pointercancel', onPointerCancel);
                window.removeEventListener('keydown', onKeyDown);
                window.removeEventListener('blur', onBlur);
            };
            listenerCleanupRef.current = cleanup;
        },
        [clearDrag, updateTarget]
    );

    useEffect(() => {
        if (disabled && sessionRef.current) {
            clearDrag();
        }
    }, [clearDrag, disabled]);
    useEffect(() => clearDrag, [clearDrag]);

    const context = useMemo(() => ({ begin }), [begin]);
    return (
        <FavoriteCardDragContext value={context}>
            {children}
            {draggingItem
                ? createPortal(
                      <>
                          <div
                              role="status"
                              aria-live="polite"
                              className="bg-popover text-popover-foreground pointer-events-none fixed z-[1000] max-w-56 -translate-x-1/2 -translate-y-[calc(100%+12px)] rounded-full border px-3 py-1.5 text-xs font-medium shadow-lg"
                              style={{ left: pointer.x, top: pointer.y }}
                          >
                              <span className="block truncate">
                                  {draggingItem.title || draggingItem.id}
                              </span>
                              <span className="text-muted-foreground block truncate text-[11px] font-normal">
                                  {dragTarget
                                      ? `${t(
                                            dragTarget.action === 'move'
                                                ? 'component.favorite_drag.drop_move'
                                                : dragTarget.action ===
                                                    'present'
                                                  ? 'component.favorite_drag.present'
                                                  : dragTarget.action === 'full'
                                                    ? 'component.favorite_drag.full'
                                                    : 'component.favorite_drag.unavailable'
                                        )} · ${dragTarget.group.label}`
                                      : t('component.favorite_drag.moving')}
                              </span>
                          </div>
                          {dragTarget ? (
                              <div
                                  aria-hidden="true"
                                  className={
                                      dragTarget.action === 'move'
                                          ? 'border-primary/80 bg-primary/10 pointer-events-none fixed z-[999] rounded-md border-2 border-dashed'
                                          : 'border-muted-foreground/60 bg-muted/45 pointer-events-none fixed z-[999] rounded-md border-2 border-dashed'
                                  }
                                  style={{
                                      left: dragTarget.rect.left,
                                      top: dragTarget.rect.top,
                                      width:
                                          dragTarget.rect.right -
                                          dragTarget.rect.left,
                                      height:
                                          dragTarget.rect.bottom -
                                          dragTarget.rect.top
                                  }}
                              />
                          ) : null}
                      </>,
                      document.body
                  )
                : null}
        </FavoriteCardDragContext>
    );
}

export function useFavoriteCardDrag() {
    return useContext(FavoriteCardDragContext);
}
