import { describe, expect, it } from 'vitest';

import type { ProfileHistoryEntry } from '@/platform/tauri/bindings';

import {
    compareProfileHistory,
    diffBioLines,
    groupProfileHistory
} from './profileHistoryDiff';

function entry(
    rowId: number,
    before: string,
    after: string
): ProfileHistoryEntry {
    return {
        field: 'bio',
        cursor: {
            observedAt: `2026-12-11T11:05:0${rowId}Z`,
            source: 4,
            rowId: String(rowId)
        },
        before: JSON.stringify(before),
        after: JSON.stringify(after),
        priorObservedAt: null
    };
}

describe('profile history comparisons', () => {
    it('shows a readable line diff for a multiline edit, including a cleared bio', () => {
        expect(diffBioLines('Hello\r\nA', 'Hello\nB')).toEqual([
            { kind: 'context', text: 'Hello' },
            { kind: 'removed', text: 'A' },
            { kind: 'added', text: 'B' }
        ]);
        expect(diffBioLines('A', '')).toEqual([{ kind: 'removed', text: 'A' }]);
    });

    it('keeps rollback events visible and compares the values at the selected endpoints', () => {
        const groups = groupProfileHistory([
            entry(3, 'B', 'A'),
            entry(2, 'A', 'B'),
            entry(1, 'before', 'A')
        ]);
        expect(groups).toHaveLength(3);
        expect(
            compareProfileHistory(groups, [groups[0].id, groups[2].id])?.changes
        ).toEqual([]);
        expect(
            compareProfileHistory(groups, [groups[1].id, groups[2].id])?.changes
        ).toEqual([{ field: 'bio', before: '"A"', after: '"B"' }]);
    });
});
