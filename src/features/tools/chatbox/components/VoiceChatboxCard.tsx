import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands } from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/ui/shadcn/card';

import { VoiceChatboxSettings, voiceErrorLabel } from './VoiceChatboxSettings';

const scope = 'view.tools.chatbox.voice';

export function VoiceChatboxCard() {
    const { t } = useTranslation();
    const state = useQuery({
        queryKey: ['voice-chatbox', 'snapshot'],
        queryFn: commands.appVoiceChatboxSnapshot,
        gcTime: 0,
        refetchInterval: (query) =>
            query.state.data?.settings.enabled ? 400 : false
    });
    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState<{
        id: number;
        label: string;
    } | null>(null);
    const snapshot = state.data;

    if (state.isPending || (snapshot && !snapshot.supported)) {
        return null;
    }

    const preview = snapshot?.preview;
    const issue =
        sendError && sendError.id === preview?.id
            ? sendError.label
            : snapshot?.issue
              ? voiceErrorLabel(snapshot.issue)
              : null;

    async function send(id: number) {
        setSending(true);
        setSendError(null);
        try {
            await commands.appVoiceChatboxSend(id);
            await state.refetch();
        } catch (error) {
            setSendError({ id, label: voiceErrorLabel(error) });
        } finally {
            setSending(false);
        }
    }

    return (
        <Card>
            <CardHeader>
                <CardTitle>{t(`${scope}.title`)}</CardTitle>
            </CardHeader>
            <CardContent className="space-y-4">
                {snapshot ? (
                    <>
                        <VoiceChatboxSettings
                            snapshot={snapshot}
                            onSaved={async () => {
                                await state.refetch();
                            }}
                        />
                        <div aria-live="polite" className="space-y-2">
                            <p className="text-sm font-medium">
                                {t(
                                    snapshot.settings.enabled
                                        ? `${scope}.phase.${snapshot.phase}`
                                        : `${scope}.disabled`
                                )}
                            </p>
                            {issue && (
                                <p
                                    className="text-destructive text-sm"
                                    role="status"
                                >
                                    {t(issue)}
                                </p>
                            )}
                        </div>
                        {preview && (
                            <div className="space-y-2">
                                {(preview.translation ||
                                    preview.transcript !==
                                        preview.sendText) && (
                                    <p className="text-muted-foreground text-sm break-words whitespace-pre-wrap">
                                        {preview.transcript}
                                    </p>
                                )}
                                <p className="bg-muted rounded-md p-2 text-sm break-words whitespace-pre-wrap">
                                    {preview.sendText}
                                </p>
                                <Button
                                    type="button"
                                    size="sm"
                                    disabled={sending || preview.sent}
                                    onClick={() => void send(preview.id)}
                                >
                                    {t(
                                        `${scope}.${preview.sent ? 'sent' : 'send'}`
                                    )}
                                </Button>
                            </div>
                        )}
                    </>
                ) : (
                    <Button
                        variant="outline"
                        size="sm"
                        onClick={() => void state.refetch()}
                    >
                        {t('common.action.retry')}
                    </Button>
                )}
            </CardContent>
        </Card>
    );
}
