import { expect, it, vi } from 'vitest';

import configRepository from '@/repositories/configRepository';

import { applyAppLanguage } from './preferenceGenericSetters';
import { loadPreferenceSnapshot } from './preferenceSnapshotLoader';
import { refreshSyncedPreferences } from './syncedPreferences';

vi.mock('@/repositories/configRepository', () => ({
    default: {
        reload: vi.fn(),
        getRawValue: vi.fn().mockResolvedValue('zh-CN')
    }
}));
vi.mock('@/state/shellStore', () => ({
    useShellStore: { getState: () => ({ locale: 'en' }) }
}));
vi.mock('@/platform/tauri/bindings', () => ({ commands: {} }));
vi.mock('./preferenceGenericSetters', () => ({ applyAppLanguage: vi.fn() }));
vi.mock('./preferenceSnapshotLoader', () => ({
    loadPreferenceSnapshot: vi.fn()
}));

it('reloads the cache before applying synced preferences and language without writing back', async () => {
    await refreshSyncedPreferences();
    expect(configRepository.reload).toHaveBeenCalledBefore(
        vi.mocked(configRepository.getRawValue)
    );
    expect(loadPreferenceSnapshot).toHaveBeenCalledOnce();
    expect(applyAppLanguage).toHaveBeenCalledWith('zh-CN');
});
