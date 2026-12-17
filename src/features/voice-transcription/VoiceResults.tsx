import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { getLanguageName } from '@/localization/index';
import type { VoicePreview } from '@/platform/tauri/bindings';
import { Card, CardContent, CardHeader } from '@/ui/shadcn/card';

import { translationErrorLabel } from './voiceErrorLabel';

export function VoiceResults({
    preview,
    partial,
    translating,
    pending,
    originalControl
}: {
    preview?: VoicePreview | null;
    partial?: string | null;
    translating: boolean;
    pending: boolean;
    originalControl?: ReactNode;
}) {
    const { t } = useTranslation();
    const results = preview?.translations;
    return (
        <div
            className={translating ? 'grid gap-3 sm:grid-cols-2' : 'grid gap-3'}
        >
            <VoiceResult
                previewId={preview?.id}
                title={t('voice_tool.source_result')}
                empty={t('voice_tool.waiting_for_speech')}
                control={originalControl}
            >
                {partial ?? preview?.transcript}
            </VoiceResult>
            {translating && (
                <VoiceResult
                    previewId={preview?.id}
                    title={t('voice_tool.translation_result')}
                    empty={t(
                        pending
                            ? 'voice_tool.translating'
                            : 'voice_tool.waiting_for_translation'
                    )}
                >
                    {results && results.length > 0 && (
                        <dl className="grid grid-cols-[fit-content(35%)_minmax(0,1fr)] items-baseline gap-x-3 gap-y-2">
                            {results.map((result) => (
                                <div key={result.language} className="contents">
                                    <dt className="text-muted-foreground text-xs">
                                        {getLanguageName(result.language)}
                                    </dt>
                                    {result.status === 'translated' ? (
                                        <dd lang={result.language}>
                                            {result.text}
                                        </dd>
                                    ) : (
                                        <dd className="text-destructive text-sm">
                                            {t(
                                                translationErrorLabel(
                                                    result.issue
                                                )
                                            )}
                                        </dd>
                                    )}
                                </div>
                            ))}
                        </dl>
                    )}
                </VoiceResult>
            )}
        </div>
    );
}

function VoiceResult({
    previewId,
    title,
    empty,
    control,
    children
}: {
    previewId?: number;
    title: string;
    empty: string;
    control?: ReactNode;
    children: ReactNode;
}) {
    return (
        <Card
            size="sm"
            className="ring-stroke-subtle min-h-36 min-w-0 gap-2 shadow-none"
        >
            <CardHeader className="flex flex-wrap items-center justify-between gap-2">
                <h2 className="text-sm font-medium">{title}</h2>
                {control}
            </CardHeader>
            <CardContent
                key={previewId}
                aria-live="polite"
                className="max-h-[clamp(6rem,15vh,10rem)] min-w-0 overflow-y-auto break-words whitespace-pre-wrap sm:max-h-[clamp(7rem,26vh,13rem)]"
            >
                {children || <p className="text-muted-foreground">{empty}</p>}
            </CardContent>
        </Card>
    );
}
