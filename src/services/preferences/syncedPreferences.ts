import { normalizeLanguageCode } from '@/localization/locales';
import { commands } from '@/platform/tauri/bindings';
import configRepository from '@/repositories/configRepository';
import { useShellStore } from '@/state/shellStore';

import { applyAppLanguage } from './preferenceGenericSetters';
import { loadPreferenceSnapshot } from './preferenceSnapshotLoader';

let pending = Promise.resolve();

export function refreshSyncedPreferences() {
    pending = pending
        .then(async () => {
            await configRepository.reload();
            const language = await configRepository.getRawValue('appLanguage');
            const locale = normalizeLanguageCode(
                language ||
                    (await commands
                        .appSystemLanguage()
                        .catch(() => navigator.language))
            );
            await loadPreferenceSnapshot();
            if (locale !== useShellStore.getState().locale) {
                await applyAppLanguage(locale);
            }
        })
        .catch((error: unknown) => {
            console.warn('Failed to apply synchronized preferences', error);
        });
    return pending;
}
