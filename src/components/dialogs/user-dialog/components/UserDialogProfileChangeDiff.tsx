import { useTranslation } from 'react-i18next';

import { cn } from '@/lib/utils';
import type { ProfileHistoryEntry } from '@/platform/tauri/bindings';

import {
    diffBioLines,
    profileHistoryScope as scope,
    type ProfileTextField
} from '../profileHistoryDiff';

function decode(value: string | null): string | null {
    if (value === null) return null;
    try {
        const parsed: unknown = JSON.parse(value);
        return typeof parsed === 'string' ? parsed : null;
    } catch {
        return null;
    }
}

export function UserDialogProfileChangeDiff({
    field,
    change
}: {
    field: ProfileTextField;
    change: Pick<ProfileHistoryEntry, 'before' | 'after'>;
}) {
    const { t } = useTranslation();
    const before = decode(change.before);
    const after = decode(change.after);
    if (
        field === 'bio' &&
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
                        {value || (
                            <span className="text-muted-foreground">
                                {t(
                                    `${scope}.${value === null ? 'unknown' : 'empty_value'}`
                                )}
                            </span>
                        )}
                    </dd>
                </div>
            ))}
        </dl>
    );
}
