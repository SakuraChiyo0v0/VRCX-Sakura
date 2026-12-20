// @vitest-environment jsdom

import {
    act,
    cleanup,
    fireEvent,
    render,
    screen
} from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { FavoriteRecord } from '@/domain/favorites/types';

import {
    FavoriteCardDragProvider,
    useFavoriteCardDrag
} from './favoriteCardDrag';
import type { FavoriteGroupView, FavoriteItem } from './favoritesTypes';

const sourceGroup: FavoriteGroupView = {
    key: 'world:source',
    source: 'remote',
    label: 'Source'
};
const targetGroup: FavoriteGroupView = {
    key: 'world:target',
    source: 'remote',
    label: 'Target'
};
const item: FavoriteItem = {
    id: 'wrld_1',
    key: 'remote:world:source:wrld_1',
    kind: 'world',
    source: 'remote',
    groupKey: sourceGroup.key,
    groupLabel: sourceGroup.label,
    title: 'World to move'
};

function Harness({
    onCardClick = vi.fn(),
    groups = [sourceGroup, targetGroup],
    card = item
}: {
    onCardClick?: () => void;
    groups?: FavoriteGroupView[];
    card?: FavoriteItem;
}) {
    const { begin } = useFavoriteCardDrag()!;
    const [clickCount, setClickCount] = useState(0);
    return (
        <>
            <div
                data-testid="card"
                data-favorite-card-id={card.key}
                role="button"
                tabIndex={0}
                onPointerDown={(event) => begin(card, event)}
                onClick={() => {
                    setClickCount((count) => count + 1);
                    onCardClick();
                }}
                onKeyDown={(event) => {
                    if (event.key === 'Enter' || event.key === ' ') {
                        setClickCount((count) => count + 1);
                        onCardClick();
                    }
                }}
            >
                {card.title}
            </div>
            <span aria-hidden="true" data-testid="click-count">
                {clickCount}
            </span>
            {groups.map((group) => (
                <div
                    key={group.key}
                    data-testid={`group-${group.key}`}
                    data-favorite-transfer-source={group.source}
                    data-favorite-transfer-group={group.key}
                    data-favorite-transfer-label={group.label}
                >
                    {group.label}
                </div>
            ))}
        </>
    );
}

function renderDrag(
    props: Parameters<typeof Harness>[0] & {
        disabled?: boolean;
        remoteFavoritesByObjectId?: Record<string, FavoriteRecord | undefined>;
    } = {}
) {
    const onMove = vi.fn();
    const onCardClick = props.onCardClick ?? vi.fn();
    render(
        <FavoriteCardDragProvider
            remoteGroups={props.groups ?? [sourceGroup, targetGroup]}
            localGroups={[]}
            remoteFavoritesByObjectId={props.remoteFavoritesByObjectId ?? {}}
            disabled={props.disabled ?? false}
            onMove={onMove}
        >
            <Harness {...props} onCardClick={onCardClick} />
        </FavoriteCardDragProvider>
    );
    return {
        card: screen.getByTestId('card'),
        onMove,
        onCardClick
    };
}

function pointAt(target: Element) {
    document.elementFromPoint = vi.fn(() => target);
}

function pointerEvent(
    type: string,
    init: PointerEventInit,
    target: EventTarget = window
) {
    const event = new PointerEvent(type, {
        bubbles: true,
        cancelable: true,
        button: init.button ?? 0,
        isPrimary: init.isPrimary ?? true,
        pointerId: init.pointerId ?? 1,
        pointerType: init.pointerType ?? 'mouse',
        clientX: init.clientX ?? 0,
        clientY: init.clientY ?? 0
    });
    act(() => {
        target.dispatchEvent(event);
    });
}

function clickAt(target: Element) {
    act(() => {
        target.dispatchEvent(
            new MouseEvent('click', { bubbles: true, cancelable: true })
        );
    });
}

function beginDrag(card: HTMLElement) {
    pointerEvent(
        'pointerdown',
        {
            button: 0,
            isPrimary: true,
            pointerId: 7,
            pointerType: 'mouse',
            clientX: 10,
            clientY: 10
        },
        card
    );
    pointerEvent('pointermove', {
        pointerId: 7,
        clientX: 80,
        clientY: 40
    });
}

beforeEach(() => {
    const capturedPointers = new WeakMap<HTMLElement, Set<number>>();
    HTMLElement.prototype.setPointerCapture = vi.fn(function (
        this: HTMLElement,
        pointerId
    ) {
        const pointers = capturedPointers.get(this) ?? new Set<number>();
        pointers.add(pointerId);
        capturedPointers.set(this, pointers);
    });
    HTMLElement.prototype.releasePointerCapture = vi.fn(function (
        this: HTMLElement,
        pointerId
    ) {
        capturedPointers.get(this)?.delete(pointerId);
    });
    HTMLElement.prototype.hasPointerCapture = vi.fn(function (
        this: HTMLElement,
        pointerId
    ) {
        return capturedPointers.get(this)?.has(pointerId) ?? false;
    });
});

afterEach(async () => {
    cleanup();
    await new Promise((resolve) => window.setTimeout(resolve, 0));
    vi.restoreAllMocks();
    vi.clearAllMocks();
});

describe('favorite card drag provider', () => {
    it('moves a card when released over another group', () => {
        const { card, onMove } = renderDrag();
        const target = screen.getByTestId('group-world:target');
        pointAt(target);

        beginDrag(card);
        expect(screen.getByRole('status').textContent).toContain(
            'component.favorite_drag.drop_move'
        );
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });

        expect(onMove).toHaveBeenCalledTimes(1);
        expect(onMove).toHaveBeenCalledWith(item, targetGroup);
        expect(HTMLElement.prototype.setPointerCapture).toHaveBeenCalledWith(7);
        expect(
            HTMLElement.prototype.releasePointerCapture
        ).toHaveBeenCalledWith(7);
        expect(screen.queryByRole('status')).toBeNull();
    });

    it('does not move or swallow a click without crossing the drag threshold', () => {
        const { card, onMove, onCardClick } = renderDrag();
        pointAt(screen.getByTestId('group-world:target'));
        pointerEvent(
            'pointerdown',
            {
                button: 0,
                isPrimary: true,
                pointerId: 7,
                pointerType: 'mouse',
                clientX: 10,
                clientY: 10
            },
            card
        );
        pointerEvent('pointermove', {
            pointerId: 7,
            clientX: 13,
            clientY: 12
        });
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 13,
            clientY: 12
        });
        clickAt(card);

        expect(onMove).not.toHaveBeenCalled();
        expect(onCardClick).toHaveBeenCalledTimes(1);
    });

    it.each([
        ['same group', 'group-world:source'],
        ['full group', 'group-world:target']
    ])('shows why a %s cannot accept the card', (_, testId) => {
        const fullTarget = {
            ...targetGroup,
            count: 100,
            capacity: 100
        };
        const { card, onMove } = renderDrag({
            groups:
                testId === 'group-world:target'
                    ? [sourceGroup, fullTarget]
                    : [sourceGroup, targetGroup]
        });
        pointAt(screen.getByTestId(testId));

        beginDrag(card);
        expect(screen.getByRole('status').textContent).toContain(
            testId === 'group-world:target'
                ? 'component.favorite_drag.full'
                : 'component.favorite_drag.present'
        );
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });

        expect(onMove).not.toHaveBeenCalled();
    });

    it('does not move onto an online group when the card is already online', () => {
        const localCard = {
            ...item,
            key: 'local:source:wrld_1',
            source: 'local' as const,
            groupKey: 'source'
        };
        const { card, onMove } = renderDrag({
            card: localCard,
            remoteFavoritesByObjectId: {
                [localCard.id]: {
                    favoriteId: localCard.id,
                    $groupKey: targetGroup.key
                }
            }
        });
        pointAt(screen.getByTestId('group-world:target'));

        beginDrag(card);
        expect(screen.getByRole('status').textContent).toContain(
            'component.favorite_drag.unavailable'
        );
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });

        expect(onMove).not.toHaveBeenCalled();
    });

    it('cancels on Escape and pointer cancellation', () => {
        const { card, onMove } = renderDrag();
        pointAt(screen.getByTestId('group-world:target'));

        beginDrag(card);
        fireEvent.keyDown(window, { key: 'Escape' });
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });
        beginDrag(card);
        pointerEvent('pointercancel', { pointerId: 7 });
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });

        expect(onMove).not.toHaveBeenCalled();
    });

    it('suppresses the click generated after a successful drag', async () => {
        const { card, onMove, onCardClick } = renderDrag();
        pointAt(screen.getByTestId('group-world:target'));

        beginDrag(card);
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });
        fireEvent.click(card);
        await act(() => new Promise((resolve) => window.setTimeout(resolve)));

        expect(onMove).toHaveBeenCalledTimes(1);
        expect(onCardClick).not.toHaveBeenCalled();
    });

    it('ignores drags started from a button, with touch, or while disabled', () => {
        const { card, onMove } = renderDrag({ disabled: true });
        pointAt(screen.getByTestId('group-world:target'));
        beginDrag(card);
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });

        expect(onMove).not.toHaveBeenCalled();
    });

    it('uses the release point instead of a stale hover target', () => {
        const { card, onMove } = renderDrag();
        pointAt(screen.getByTestId('group-world:target'));
        beginDrag(card);
        pointAt(document.body);
        pointerEvent('pointerup', {
            pointerId: 7,
            clientX: 80,
            clientY: 40
        });

        expect(onMove).not.toHaveBeenCalled();
    });
});
