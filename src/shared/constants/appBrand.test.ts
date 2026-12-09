import { describe, expect, it } from 'vitest';

import { brandAppText } from './appBrand';

describe('application branding', () => {
    it('changes visible product text without changing technical identifiers', () => {
        expect(brandAppText('Restart VRCX-0.', 'VRCX-Sakura')).toBe(
            'Restart VRCX-Sakura.'
        );
        expect(brandAppText('請重啟VRCX-0。', 'VRCX-Sakura')).toBe(
            '請重啟VRCX-Sakura。'
        );
        for (const original of [
            'https://github.com/Map1en/VRCX-0',
            'VRCX-0.sqlite3',
            'VRCX-0://user',
            'VRCX-0-backup.vrcx0backup'
        ]) {
            expect(brandAppText(original, 'VRCX-Sakura')).toBe(original);
        }
    });
});
