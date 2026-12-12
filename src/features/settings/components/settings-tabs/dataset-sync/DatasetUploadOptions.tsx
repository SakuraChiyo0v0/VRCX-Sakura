import { useTranslation } from 'react-i18next';

import type {
    DatasetSyncPreview,
    DatasetUploads
} from '@/services/datasetSyncService';
import { Checkbox } from '@/ui/shadcn/checkbox';

const scope = 'view.settings.integrations.dataset_sync.uploads';

export function DatasetUploadOptions({
    uploads,
    busy,
    onChange,
    preview = false
}: {
    uploads: DatasetUploads;
    busy: boolean;
    onChange: (uploads: DatasetUploads) => void;
    preview?: boolean;
}) {
    const { t } = useTranslation();
    return (
        <div className="flex min-w-0 flex-col gap-2 text-sm">
            {(['assistant', 'memos', 'profileHistory'] as const).map((key) =>
                key === 'profileHistory' && !preview ? null : (
                    <label key={key} className="flex items-center gap-2">
                        <Checkbox
                            disabled={busy}
                            checked={uploads[key]}
                            onCheckedChange={(checked) =>
                                onChange({ ...uploads, [key]: checked })
                            }
                        />
                        {key === 'profileHistory'
                            ? t('dialog.user.profile_history.sync_title')
                            : t(`${scope}.${key}`)}
                    </label>
                )
            )}
            {preview && uploads.profileHistory && (
                <p className="text-muted-foreground">
                    {t('dialog.user.profile_history.sync_confirm')}
                </p>
            )}
        </div>
    );
}

const categoryKeys = [
    'sessions',
    'messages',
    'memos',
    'profileHistory',
    'browsing',
    'logs',
    'other'
] as const;

export function DatasetPreviewCounts({
    preview
}: {
    preview: DatasetSyncPreview;
}) {
    const { t } = useTranslation();
    const { accounts, uploads } = preview;
    const enabled = {
        sessions: uploads.assistant,
        messages: uploads.assistant,
        memos: uploads.memos,
        profileHistory: uploads.profileHistory,
        browsing: true,
        logs: true,
        other: true
    };
    const totals = accounts.map((account) =>
        categoryKeys.reduce(
            (sum, key) => (enabled[key] ? sum + account[key] : sum),
            0
        )
    );
    return (
        <>
            <p aria-live="polite" className="font-medium">
                {t('view.settings.integrations.dataset_sync.preview_records', {
                    count: totals.reduce((sum, n) => sum + n, 0)
                })}
            </p>
            <ul className="divide-y text-sm">
                {accounts.map((account, index) => (
                    <li key={account.account ?? ''} className="space-y-1 py-2">
                        <p className="flex justify-between gap-2 font-medium">
                            <span className="min-w-0 break-all">
                                {account.account ?? t(`${scope}.shared`)}
                            </span>
                            <span className="tabular-nums">
                                {totals[index]}
                            </span>
                        </p>
                        <div className="text-muted-foreground flex flex-wrap gap-x-3 gap-y-1 text-xs">
                            {categoryKeys.map(
                                (key) =>
                                    account[key] > 0 && (
                                        <span key={key}>
                                            {key === 'profileHistory'
                                                ? t(
                                                      'dialog.user.profile_history.sync_title'
                                                  )
                                                : t(`${scope}.${key}`)}{' '}
                                            {enabled[key] ? (
                                                account[key]
                                            ) : (
                                                <s>{account[key]}</s>
                                            )}
                                        </span>
                                    )
                            )}
                        </div>
                    </li>
                ))}
            </ul>
        </>
    );
}
