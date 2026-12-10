import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { SettingsCard } from '@/components/layout/SettingsCard';
import {
    commands,
    type VoiceKeyUpdate,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { useNavigationCacheStore } from '@/state/navigationCacheStore';
import { Button } from '@/ui/shadcn/button';
import { Progress, ProgressValue } from '@/ui/shadcn/progress';
import { Switch } from '@/ui/shadcn/switch';

import { VoiceChatboxSettings, voiceErrorLabel } from './VoiceChatboxSettings';

const scope = 'view.tools.chatbox.voice';
const cardId = 'chatbox.voice';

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
    const [busy, setBusy] = useState(false);
    const [saveError, setSaveError] = useState<string | null>(null);
    const snapshot = state.data;

    if (state.isPending || (snapshot && !snapshot.supported)) {
        return null;
    }

    const preview = snapshot?.preview;
    const enabled = snapshot?.settings.enabled ?? false;
    const modelFailed =
        snapshot?.issue === 'model_download_failed' ||
        snapshot?.issue === 'model_unavailable';
    const errors = [
        sendError && sendError.id === preview?.id
            ? sendError.label
            : snapshot?.issue
              ? voiceErrorLabel(snapshot.issue)
              : null,
        saveError
    ].filter(
        (error, index, list): error is string =>
            error !== null && list.indexOf(error) === index
    );

    async function save(
        settings: VoiceSettings,
        key: VoiceKeyUpdate = { type: 'keep' }
    ) {
        if (
            settings.provider !== snapshot?.settings.provider ||
            (settings.enabled && !enabled)
        ) {
            useNavigationCacheStore
                .getState()
                .setSettingsCardOpen(cardId, true);
        }
        setBusy(true);
        setSaveError(null);
        try {
            await commands.appVoiceChatboxSave(settings, key);
            await state.refetch();
            return true;
        } catch (error) {
            setSaveError(voiceErrorLabel(error));
            return false;
        } finally {
            setBusy(false);
        }
    }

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
        <SettingsCard
            cardId={cardId}
            title={t(`${scope}.title`)}
            description={t(
                enabled
                    ? `${scope}.phase.${snapshot?.phase}`
                    : `${scope}.disabled`,
                { shortcut: snapshot?.settings.shortcut ?? 'Ctrl+Shift+F9' }
            )}
            defaultOpen={enabled || state.isError}
            bodyClassName="flex flex-col gap-3 py-3"
            action={
                <Switch
                    aria-label={t(`${scope}.enabled`)}
                    checked={enabled}
                    disabled={busy || !snapshot}
                    onCheckedChange={(next) => {
                        if (!snapshot) return;
                        void save({ ...snapshot.settings, enabled: next });
                    }}
                />
            }
        >
            {snapshot ? (
                <>
                    {errors.map((error) => (
                        <p
                            key={error}
                            role="status"
                            className="text-destructive text-sm"
                        >
                            {t(error)}
                        </p>
                    ))}
                    {snapshot.phase === 'preparing' ? (
                        <Progress
                            aria-label={t(`${scope}.phase.preparing`)}
                            value={snapshot.modelDownloadProgress}
                            className="gap-1"
                        >
                            <ProgressValue />
                        </Progress>
                    ) : null}
                    {modelFailed && enabled ? (
                        <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            className="self-start"
                            disabled={busy}
                            onClick={() => void save(snapshot.settings)}
                        >
                            {t('common.action.retry')}
                        </Button>
                    ) : null}
                    <VoiceChatboxSettings
                        settings={snapshot.settings}
                        hasApiKey={snapshot.hasApiKey}
                        busy={busy}
                        onSave={save}
                    />
                    {preview ? (
                        <div className="border-stroke-subtle flex flex-col gap-2 border-t pt-2.5">
                            {preview.translation ||
                            preview.transcript !== preview.sendText ? (
                                <p className="text-muted-foreground text-sm break-words whitespace-pre-wrap">
                                    {preview.transcript}
                                </p>
                            ) : null}
                            <p className="bg-muted/40 rounded-lg px-3 py-2 text-sm break-words whitespace-pre-wrap">
                                {preview.sendText}
                            </p>
                            <Button
                                type="button"
                                className="self-end"
                                disabled={sending || preview.sent}
                                onClick={() => void send(preview.id)}
                            >
                                {t(
                                    `${scope}.${preview.sent ? 'sent' : 'send'}`
                                )}
                            </Button>
                        </div>
                    ) : null}
                </>
            ) : (
                <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => void state.refetch()}
                >
                    {t('common.action.retry')}
                </Button>
            )}
        </SettingsCard>
    );
}
