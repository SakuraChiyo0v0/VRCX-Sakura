import { arrayMove } from '@dnd-kit/sortable';
import { GripVerticalIcon } from 'lucide-react';
import { useMemo, useState, useEffect } from 'react';
import { useTranslation } from 'react-i18next';

import { cn } from '@/lib/utils';

import type { SidebarVirtualRow } from './friendsSidebarVirtualRowBuilder';

export function useSectionDrag(
    rows: SidebarVirtualRow[],
    order: string[],
    collection: boolean,
    save?: (keys: string[]) => void
) {
    const { t } = useTranslation();
    const [source, setSource] = useState('');
    const [target, setTarget] = useState('');
    // Every visible friend is also a drop target for its parent section.
    const { keys, visible } = useMemo(() => {
        const visible: string[] = [];
        let key: string | undefined;
        const keys = rows.map((row) => {
            if (row.type === 'section') {
                const id = row.id || '';
                const candidate = collection
                    ? id
                    : id.startsWith('favorite:')
                      ? id.slice(9)
                      : '';
                key = order.includes(candidate) ? candidate : undefined;
                if (key) visible.push(key);
            } else if (row.type === 'footer' || row.type === 'message')
                key = undefined;
            return key;
        });
        return { keys, visible };
    }, [rows, order, collection]);
    useEffect(() => {
        if (!source) return;
        function cancel(e: KeyboardEvent) {
            if (e.key === 'Escape') setSource('');
        }
        window.addEventListener('keydown', cancel);
        return () => window.removeEventListener('keydown', cancel);
    }, [source]);
    function move(from: string, to?: string) {
        if (
            to &&
            from !== to &&
            visible.includes(from) &&
            visible.includes(to)
        ) {
            save?.(arrayMove(order, order.indexOf(from), order.indexOf(to)));
        }
    }
    function enabled(i: number) {
        return (
            save && visible.length > 1 && keys[i] && rows[i].type === 'section'
        );
    }
    return {
        keys,
        keepMountedKey: source
            ? 'section:' + (collection ? '' : 'favorite:') + source
            : null,
        rowClass(i: number) {
            return cn(
                'absolute top-0 left-0 w-full',
                enabled(i) && 'group/grip focus-within:pl-5 hover:pl-5',
                source &&
                    keys[i] === target &&
                    target !== source &&
                    'bg-primary/10',
                source && keys[i] === source && 'opacity-60'
            );
        },
        handle(i: number) {
            const row = rows[i],
                key = keys[i];
            if (!enabled(i) || !key || row.type !== 'section') return null;
            return (
                <button
                    type="button"
                    aria-label={t(
                        'side_panel.settings.custom_tabs.dynamic.drag_value',
                        { value: row.title }
                    )}
                    className="text-muted-foreground hover:text-foreground absolute bottom-0 left-0 flex h-7 w-5 cursor-grab touch-none items-center justify-center opacity-0 group-focus-within/grip:opacity-100 group-hover/grip:opacity-100 active:cursor-grabbing"
                    onKeyDown={(e) => {
                        if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')
                            return;
                        e.preventDefault();
                        e.stopPropagation();
                        move(
                            key,
                            visible[
                                visible.indexOf(key) +
                                    (e.key === 'ArrowUp' ? -1 : 1)
                            ]
                        );
                    }}
                    onPointerDown={(e) => {
                        if (!e.isPrimary || e.button !== 0) return;
                        e.currentTarget.setPointerCapture(e.pointerId);
                        setSource(key);
                        setTarget(key);
                    }}
                    onPointerMove={(e) => {
                        if (
                            source !== key ||
                            !e.currentTarget.hasPointerCapture(e.pointerId)
                        )
                            return;
                        const viewport = e.currentTarget.closest(
                            '[data-section-viewport]'
                        );
                        if (!viewport) return;
                        const bounds = viewport.getBoundingClientRect();
                        if (e.clientY < bounds.top + 24)
                            viewport.scrollTop -= 14;
                        if (e.clientY > bounds.bottom - 24)
                            viewport.scrollTop += 14;
                        setTarget(
                            dropKey(e.currentTarget, e.clientX, e.clientY)
                        );
                    }}
                    onPointerUp={(e) => {
                        if (
                            source === key &&
                            e.currentTarget.hasPointerCapture(e.pointerId)
                        )
                            move(
                                key,
                                dropKey(e.currentTarget, e.clientX, e.clientY)
                            );
                        setSource('');
                    }}
                    onLostPointerCapture={() => setSource('')}
                >
                    <GripVerticalIcon className="size-4" />
                </button>
            );
        }
    };
}
function dropKey(handle: HTMLElement, x: number, y: number) {
    const row = document
        .elementFromPoint(x, y)
        ?.closest<HTMLElement>('[data-section-key]');
    return row && handle.closest('[data-section-viewport]')?.contains(row)
        ? row.dataset.sectionKey || ''
        : '';
}
