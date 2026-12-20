import { expect, it } from 'vitest';

import languageCodes from './languageCodes.json';

it.each(['en', 'zh-CN', 'zh-TW'])(
    'describes cache details in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const { catalog } = messages;
        for (const key of [
            'technicalDetails',
            'cacheDirectory',
            'unnamedWorld',
            'olderBundle',
            'variantHint',
            'variantChanged'
        ]) {
            expect(catalog[key]).toMatch(/\S/);
        }
        expect(catalog.fullVersion).toContain('{file}');
        expect(catalog.fullVersion).toContain('{variant}');
        expect(catalog.variantChanged).not.toEqual(catalog.fileChanged);
    }
);

it.each(languageCodes)('explains photos together in %s', async (locale) => {
    const { default: messages } = await import(
        `../localization/${locale}.json`
    );
    const info = messages.dialog.user.info;
    expect(info.shared_photos).toMatch(/\S/);
    expect(info.shared_photo_count).toContain('{count}');
    expect(info.shared_photos_hint).toMatch(/\S/);
    expect(info.shared_photos_unavailable).toMatch(/\S/);
});

it.each(languageCodes)(
    'explains all friend number sources in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const recover = messages.view.friend_list.recover;
        expect(recover.summary).toContain('{total}');
        expect(recover.summary).toContain('{changed}');
        expect(recover.apply).toContain('{total}');
        expect(recover.done).toContain('{total}');
        for (const key of [
            'title',
            'description',
            'backup',
            'missing',
            'no_backup',
            'same',
            'search',
            'basis',
            'original',
            'added',
            'estimated',
            'note',
            'failed'
        ]) {
            expect(recover[key]).toMatch(/\S/);
        }
    }
);

it.each(languageCodes)(
    'explains input threshold controls in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const voice = messages.voice_tool;
        expect(voice.input_threshold).toMatch(/\S/);
        expect(voice.input_level).toMatch(/\S/);
        expect(voice.input_threshold_hint).toMatch(/\S/);
    }
);

it.each(languageCodes)(
    'describes multilingual captions and listener recovery in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const voice = messages.voice_tool;
        for (const key of [
            'include_original',
            'target_hint',
            'provider_microsoft',
            'microsoft_hint',
            'chatbox_preview',
            'rate_limited',
            'auto_retry',
            'unexpected_stop',
            'skipped_audio',
            'not_sent'
        ]) {
            expect(voice[key]).toMatch(/\S/);
        }
        expect(voice.skipped_captions).toContain('{count}');
        expect(voice.translation_notice).toContain('{provider}');
        const controls = messages.view.tools.chatbox.voice;
        expect(controls.target_language).toMatch(/\S/);
        expect(controls.issue.processing_overload).toMatch(/\S/);
    }
);

it.each(languageCodes)(
    'describes quick friend favorites in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const labels = messages.component.friend_favorite;
        for (const name of [
            'add_to',
            'drag_here',
            'drop_add',
            'drop_move',
            'full',
            'unavailable',
            'move_title',
            'changed'
        ]) {
            expect(labels[name]).toMatch(/\S/);
        }
        expect(labels.move_description).toContain('{friend}');
        expect(labels.move_description).toContain('{from}');
        expect(labels.move_description).toContain('{to}');
        expect(labels.added).toContain('{friend}');
        expect(labels.added).toContain('{group}');
        expect(messages.empty_state.favorite_friends_description).toMatch(/\S/);
    }
);

it.each(languageCodes)(
    'describes favorite card transfers in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const labels = messages.component.favorite_drag;
        for (const name of [
            'drag_here',
            'drop_move',
            'present',
            'full',
            'unavailable',
            'moving'
        ]) {
            expect(labels[name]).toMatch(/\S/);
        }
    }
);

it.each(languageCodes)(
    'has usable conflict actions and profile fields in %s',
    async (locale) => {
        const { default: messages } = await import(
            `../localization/${locale}.json`
        );
        const memo = messages.view.settings.integrations.memo_sync;
        const collector =
            messages.view.settings.integrations.dataset_sync.collector;
        expect(collector.title).toMatch(/\S/);
        expect(collector.identity).toContain('{owner}');
        expect(collector.identity).toContain('{device}');
        expect(collector.times).toContain('{heartbeat}');
        expect(collector.times).toContain('{upload}');
        expect(collector.clear_pending).toMatch(/\S/);
        expect(collector.enable).not.toBe(collector.disable);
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
        const history = messages.dialog.user.profile_history;
        expect(history.title).toMatch(/\S/);
        expect(history.signature_title).toMatch(/\S/);
        expect(history.signature_title).not.toBe(history.title);
        expect(history.empty_signature).toMatch(/\S/);
        expect(history.sync_description).toMatch(/\S/);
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
