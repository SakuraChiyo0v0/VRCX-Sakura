import { expect, it } from 'vitest';

import { diffBioLines } from './profileHistoryDiff';

it('shows a readable line diff for a multiline edit, including a cleared bio', () => {
    expect(diffBioLines('Hello\r\nA', 'Hello\nB')).toEqual([
        { kind: 'context', text: 'Hello' },
        { kind: 'removed', text: 'A' },
        { kind: 'added', text: 'B' }
    ]);
    expect(diffBioLines('A', '')).toEqual([{ kind: 'removed', text: 'A' }]);
});
