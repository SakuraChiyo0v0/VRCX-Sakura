import { useMutation, useQuery } from '@tanstack/react-query';
import { MicIcon, SendIcon } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { SettingsCard } from '@/components/layout/SettingsCard';
import {
    commands,
    type VoiceKeyUpdate,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { useNavigationCacheStore } from '@/state/navigationCacheStore';
import { Button } from '@/ui/shadcn/button';
import { Switch } from '@/ui/shadcn/switch';

import { VoiceChatboxSettings, voiceErrorLabel } from './VoiceChatboxSettings';

const scope = 'view.tools.chatbox.voice';
const cardId = 'chatbox.voice';

export function VoiceChatboxCard() {
    const { t } = useTranslation();
    const open = useNavigationCacheStore(
        (state) => state.settingsCards[cardId] ?? false
    );
    const setOpen = useNavigationCacheStore(
        (state) => state.setSettingsCardOpen
    );
    const state = useQuery({
        queryKey: ['voice-chatbox', 'snapshot'],
        queryFn: commands.appVoiceChatboxSnapshot,
        gcTime: 0,
        refetchInterval: (query) =>
            query.state.data?.settings.enabled ? 400 : false
    });
    const save = useMutation({
        mutationFn: ({
            settings,
            key
        }: {
            settings: VoiceSettings;
            key: VoiceKeyUpdate;
        }) => commands.appVoiceChatboxSave(settings, key),
        onSuccess: () => state.refetch()
    });
    const [enableRequested, setEnableRequested] = useState(false);
    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState<{
        id: number;
        label: string;
    } | null>(null);
    const snapshot = state.data;
    const preview = snapshot?.preview;
    const previewId = preview?.id;
    const runtimeIssue = snapshot?.issue;

    useEffect(() => {
        if (previewId !== undefined || runtimeIssue) {
            setOpen(cardId, true);
        }
    }, [previewId, runtimeIssue, setOpen]);

    if (state.isPending || (snapshot && !snapshot.supported)) {
        return null;
    }

    const active = snapshot?.settings.enabled ?? false;
    const issue = save.isError
        ? voiceErrorLabel(save.error)
        : sendError && sendError.id === preview?.id
          ? sendError.label
          : runtimeIssue
            ? voiceErrorLabel(runtimeIssue)
            : null;

    async function commit(settings: VoiceSettings, key: VoiceKeyUpdate) {
        try {
            await save.mutateAsync({ settings, key });
            setEnableRequested(false);
            return true;
        } catch (error) {
            if (error === 'missing_key' && settings.enabled) {
                setEnableRequested(true);
            }
            setOpen(cardId, true);
            return false;
        }
    }

    function toggle(enabled: boolean) {
        if (!snapshot) return;
        if (enabled && !snapshot.hasApiKey) {
            save.reset();
            setEnableRequested(true);
            setOpen(cardId, true);
            return;
        }
        void commit({ ...snapshot.settings, enabled }, { type: 'keep' });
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

    const status = enableRequested
        ? t(`${scope}.setup_required`)
        : !active
          ? t(`${scope}.disabled`)
          : t(`${scope}.phase.${snapshot?.phase}`, {
                shortcut: snapshot?.settings.shortcut
            });

    return (
        <SettingsCard
            cardId={cardId}
            title={
                <span className="flex items-center gap-2">
                    <MicIcon aria-hidden="true" className="size-4 shrink-0" />
                    {t(`${scope}.title`)}
                </span>
            }
            description={<span aria-live="polite">{status}</span>}
            defaultOpen={false}
            bodyClassName="flex flex-col gap-4 py-3"
            action={
                <label className="flex items-center gap-2 text-sm">
                    {t(`${scope}.${active ? 'turn_off' : 'turn_on'}`)}
                    <Switch
                        aria-label={t(
                            `${scope}.${active ? 'turn_off' : 'turn_on'}`
                        )}
                        checked={active}
                        disabled={!snapshot || save.isPending}
                        onCheckedChange={toggle}
                    />
                </label>
            }
        >
            {issue && (
                <p className="text-destructive text-sm" role="alert">
                    {t(issue, {
                        defaultValue: t(`${scope}.issue.request_failed`)
                    })}
                </p>
            )}
            {preview && (
                <div className="border-stroke-subtle flex flex-col gap-2 border-b pb-3">
                    {preview.transcript !== preview.sendText && (
                        <p className="text-muted-foreground text-sm break-words whitespace-pre-wrap">
                            {preview.transcript}
                        </p>
                    )}
                    <p className="bg-muted rounded-lg px-3 py-2 text-sm break-words whitespace-pre-wrap">
                        {preview.sendText}
                    </p>
                    <Button
                        type="button"
                        size="sm"
                        className="self-end"
                        disabled={sending || preview.sent}
                        onClick={() => void send(preview.id)}
                    >
                        <SendIcon aria-hidden="true" />
                        {t(`${scope}.${preview.sent ? 'sent' : 'send'}`)}
                    </Button>
                </div>
            )}
            {snapshot ? (
                <VoiceChatboxSettings
                    snapshot={snapshot}
                    open={open}
                    enableRequested={enableRequested}
                    busy={save.isPending}
                    onSave={commit}
                    onCancelEnable={() => setEnableRequested(false)}
                />
            ) : (
                <Button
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
