import { useTranslation } from 'react-i18next';

import { FadeInImage } from '@/components/media/FadeInImage';
import { cn } from '@/lib/utils';
import { getLanguageName } from '@/localization';
import type { ProfileHistoryField } from '@/platform/tauri/bindings';
import {
    profileBackgroundAssetUrl,
    profileBackgroundFileList
} from '@/shared/constants/profileBackgrounds';
import { isRecord } from '@/shared/utils/record';

import {
    diffBioLines,
    profileHistoryFieldLabels as fieldLabels,
    profileHistoryScope as scope,
    type ProfileChange
} from '../profileHistoryDiff';
import { normalizeProfileAppearanceColor } from '../userDialogProfileAppearance';

function decode(value: string | null): unknown {
    if (value === null) return null;
    try {
        return JSON.parse(value) as unknown;
    } catch {
        return null;
    }
}

function isProfileImageUrl(value: string) {
    try {
        const { protocol, hostname, username, password } = new URL(value);
        return (
            protocol === 'https:' &&
            !username &&
            !password &&
            /^(?:[a-z0-9-]+\.)*vrchat\.(?:cloud|com)$/i.test(hostname)
        );
    } catch {
        return false;
    }
}

function HistoryValue({
    field,
    value
}: {
    field: ProfileHistoryField;
    value: unknown;
}) {
    const { t } = useTranslation();
    if (value === null || value === undefined)
        return (
            <span className="text-muted-foreground">
                {t(`${scope}.unknown`)}
            </span>
        );
    if (value === '' || (Array.isArray(value) && !value.length))
        return (
            <span className="text-muted-foreground">
                {t(`${scope}.empty_value`)}
            </span>
        );
    if (typeof value === 'boolean')
        return t(`${scope}.${value ? 'enabled' : 'disabled'}`);
    if (Array.isArray(value)) {
        return (
            <ol className="list-inside list-decimal space-y-1">
                {value
                    .filter((item): item is string => typeof item === 'string')
                    .map((item, index) => (
                        <li key={`${index}/${item}`}>
                            {field === 'languages'
                                ? getLanguageName(item)
                                : item}
                        </li>
                    ))}
            </ol>
        );
    }
    if (field === 'background' && isRecord(value)) {
        const top = normalizeProfileAppearanceColor(value.top);
        const bottom = normalizeProfileAppearanceColor(value.bottom);
        if (top && bottom) {
            return (
                <span
                    role="img"
                    aria-label={`${top} → ${bottom}`}
                    title={`${top} → ${bottom}`}
                    className="block h-12 rounded-md border"
                    style={{
                        backgroundImage: `linear-gradient(${top}, ${bottom})`
                    }}
                />
            );
        }
    }
    if (typeof value !== 'string') return t(`${scope}.unknown`);
    const background =
        field === 'background' ? profileBackgroundFileList[value] : undefined;
    const image = background
        ? `${profileBackgroundAssetUrl}${background}`
        : (field === 'avatar' || field === 'profilePicture') &&
            isProfileImageUrl(value)
          ? value
          : '';
    if (image) {
        return (
            <FadeInImage
                src={image}
                alt={t(`${scope}.fields.${fieldLabels[field]}`)}
                ugcThumbnail={{ key: `profile-history:${image}` }}
                loading="lazy"
                className="max-h-32 max-w-full rounded-md object-contain"
                referrerPolicy="no-referrer"
                fallback={
                    <span className="text-muted-foreground">
                        {t(`${scope}.image_unavailable`)}
                    </span>
                }
            />
        );
    }
    return value;
}

export function UserDialogProfileChangeDiff({
    change
}: {
    change: ProfileChange;
}) {
    const { t } = useTranslation();
    const before = decode(change.before);
    const after = decode(change.after);
    if (
        change.field === 'bio' &&
        typeof before === 'string' &&
        typeof after === 'string'
    ) {
        return (
            <div className="overflow-hidden rounded-md border text-sm">
                {diffBioLines(before, after).map(({ kind, text }, index) => (
                    <div
                        key={index}
                        className={cn(
                            'grid grid-cols-[2rem_minmax(0,1fr)] break-words whitespace-pre-wrap',
                            kind === 'removed' && 'bg-destructive/10',
                            kind === 'added' && 'bg-primary/10'
                        )}
                    >
                        <span
                            aria-label={
                                kind === 'context'
                                    ? undefined
                                    : t(`${scope}.${kind}`)
                            }
                            className="border-r py-1.5 text-center font-mono select-none"
                        >
                            {kind === 'removed'
                                ? '−'
                                : kind === 'added'
                                  ? '+'
                                  : ' '}
                        </span>
                        <span className="px-3 py-1.5">{text || '\u00a0'}</span>
                    </div>
                ))}
            </div>
        );
    }
    return (
        <dl className="bg-muted/40 divide-border grid min-w-0 grid-cols-1 divide-y rounded-lg text-sm @lg/history:grid-cols-2 @lg/history:divide-x @lg/history:divide-y-0">
            {(
                [
                    ['before', before],
                    ['after', after]
                ] as const
            ).map(([label, value]) => (
                <div
                    key={label}
                    className="min-w-0 px-4 py-3 break-words whitespace-pre-wrap"
                >
                    <dt className="text-muted-foreground mb-1 text-xs">
                        {t(`${scope}.${label}`)}
                    </dt>
                    <dd>
                        <HistoryValue field={change.field} value={value} />
                    </dd>
                </div>
            ))}
        </dl>
    );
}
