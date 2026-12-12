import { expect, it } from 'vitest';

import languageCodes from './languageCodes.json';

it.each(languageCodes)(
    'has usable conflict actions and profile fields in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const memo = messages.view.settings.integrations.memo_sync;
        for (const name of [
            'latest_memo',
            'deleted',
            'keep_editing',
            'use_latest',
            'operation_failed',
            'stale_editor',
            'overwrite'
        ]) {
            expect(memo[name]).toMatch(/\S/);
        }
        expect(memo.keep_editing).not.toBe(memo.overwrite);
        expect(
            messages.view.settings.advanced.advanced_ui.usage_data
                .disabled_sakura
        ).toMatch(/\S/);
        for (const name of [
            'pronouns',
            'languages',
            'represented_group',
            'allow_avatar_copying'
        ]) {
            expect(messages.dialog.user.profile_history.fields[name]).toMatch(
                /\S/
            );
        }
        expect(messages.common.actions.refresh).toMatch(/\S/);
    }
);
