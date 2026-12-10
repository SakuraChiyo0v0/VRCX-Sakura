import { useMutation, useQuery } from '@tanstack/react-query';
import { MicIcon, SquareIcon } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { PageBody, PageScaffold } from '@/components/layout/PageScaffold';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import { getLanguageName, languageCodes } from '@/localization/index';
import {
    commands,
    type VoiceLanguage,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent, CardHeader } from '@/ui/shadcn/card';
import { Field, FieldLabel } from '@/ui/shadcn/field';
import { Switch } from '@/ui/shadcn/switch';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/ui/shadcn/tabs';

import { VoiceDeviceField } from './VoiceDeviceField';
import { VoiceSelect } from './VoiceSelect';
import { VoiceTtsPanel } from './VoiceTtsPanel';

const scope = 'view.tools.chatbox.voice';
const modes = ['translate', 'transcribe', 'tts'] as const;
const sourceLanguages = ['chinese', 'japanese', 'english'] as const;
type Mode = (typeof modes)[number];

const issueLabels: Record<string, string> = {
    unsupported: scope + '.issue.unsupported',
    device_unavailable: scope + '.issue.device_unavailable',
    processing_overload: scope + '.issue.processing_overload',
    storage: scope + '.issue.storage',
    invalid_settings: scope + '.issue.invalid_settings',
    context_changed: 'voice_tool.result_changed',
    mic_permission: 'voice_tool.mic_permission',
    mic_busy: 'voice_tool.mic_busy',
    mic_format: 'voice_tool.mic_format',
    mic_open_failed: 'voice_tool.mic_open_failed',
    chatbox_isolated: 'voice_tool.chatbox_isolated',
    chatbox_unavailable: 'voice_tool.chatbox_send_failed',
    translation_failed: 'voice_tool.translation_failed',
    rate_limited: 'voice_tool.streaming_failed',
    timeout: 'voice_tool.streaming_failed',
    network_unavailable: 'voice_tool.streaming_failed',
    service_rejected: 'voice_tool.streaming_failed',
    invalid_response: 'voice_tool.streaming_failed',
    service_unavailable: 'voice_tool.streaming_failed'
};

function voiceErrorLabel(error: unknown) {
    const code = typeof error === 'string' ? error : null;
    return (code && issueLabels[code]) || scope + '.issue.request_failed';
}

export function VoiceTranscriptionPage() {
    const { t } = useTranslation();
    const id = useId();
    const label = (key: string) => t('voice_tool.' + key);
    const [mode, setMode] = useState<Mode>('translate');
    const [showResult, setShowResult] = useState(true);
    const ownsListener = useRef(false);

    const state = useQuery({
        queryKey: ['voice-chatbox', 'snapshot'],
        queryFn: commands.appVoiceChatboxSnapshot,
        gcTime: 0,
        retry: false,
        refetchInterval: (query) => (query.state.data?.listening ? 250 : false)
    });
    const snapshot = state.data;
    const listening = snapshot?.listening ?? false;
    const translating = mode === 'translate';
    const preview = showResult ? snapshot?.preview : null;

    const listeningAction = useMutation({
        mutationFn: async () => {
            if (listening) {
                await commands.appVoiceChatboxStop();
                ownsListener.current = false;
            } else {
                ownsListener.current = true;
                try {
                    await commands.appVoiceChatboxStart(
                        translating ? 'translation' : 'transcription'
                    );
                    setShowResult(true);
                } catch (error) {
                    ownsListener.current = false;
                    throw error;
                }
            }
            await state.refetch();
        }
    });

    const saveAction = useMutation({
        mutationFn: async (settings: VoiceSettings) => {
            await commands.appVoiceChatboxSave(settings);
            await state.refetch();
        }
    });

    const sendAction = useMutation({
        mutationFn: async (resultId: number) => {
            await commands.appVoiceChatboxSend(resultId);
            await state.refetch();
        }
    });

    useEffect(
        () => () => {
            if (ownsListener.current) {
                ownsListener.current = false;
                void commands.appVoiceChatboxStop().catch(() => {});
            }
        },
        []
    );

    function updateSettings(update: Partial<VoiceSettings>) {
        if (!snapshot) return;
        saveAction.mutate({ ...snapshot.settings, ...update });
    }

    const controlsBusy = listeningAction.isPending || saveAction.isPending;
    const phase = snapshot?.phase ?? 'idle';
    const issue = listeningAction.error ?? saveAction.error ?? snapshot?.issue;

    return (
        <PageScaffold>
            <ToolPageHeader toolKey="voice-transcription" />
            <PageBody>
                <Tabs
                    className="min-h-0 flex-1"
                    value={mode}
                    onValueChange={(next) => {
                        if (
                            next !== 'translate' &&
                            next !== 'transcribe' &&
                            next !== 'tts'
                        )
                            return;
                        setMode(next);
                        setShowResult(false);
                        listeningAction.reset();
                        sendAction.reset();
                    }}
                >
                    <TabsList className="shrink-0" aria-label={label('modes')}>
                        {modes.map((value) => (
                            <TabsTrigger
                                key={value}
                                value={value}
                                disabled={
                                    value !== mode &&
                                    (listening || controlsBusy)
                                }
                            >
                                {label(value)}
                            </TabsTrigger>
                        ))}
                    </TabsList>
                    {mode !== 'tts' && (
                        <TabsContent
                            value={mode}
                            className="flex min-h-0 flex-col gap-3 overflow-y-auto px-px pb-px"
                        >
                            <div
                                className={
                                    translating
                                        ? 'grid gap-3 sm:grid-cols-2'
                                        : 'grid gap-3'
                                }
                            >
                                <div className="flex min-w-0 flex-col gap-2">
                                    <VoiceResult
                                        title={label('source_result')}
                                        empty={label(
                                            listening
                                                ? 'phase.' + phase
                                                : 'waiting_for_speech'
                                        )}
                                    >
                                        {snapshot?.partial ??
                                            preview?.transcript}
                                    </VoiceResult>
                                    {snapshot?.supported && (
                                        <Field
                                            orientation="horizontal"
                                            className="min-w-0 flex-wrap items-center gap-2"
                                        >
                                            <FieldLabel
                                                htmlFor={id + '-source'}
                                            >
                                                {t(scope + '.source_language')}
                                            </FieldLabel>
                                            <div className="w-44 max-w-full">
                                                <VoiceSelect
                                                    id={id + '-source'}
                                                    value={
                                                        snapshot.settings
                                                            .sourceLanguage ??
                                                        'english'
                                                    }
                                                    disabled={
                                                        listening ||
                                                        controlsBusy
                                                    }
                                                    items={sourceLanguages.map(
                                                        (value) => ({
                                                            value,
                                                            label: t(
                                                                scope +
                                                                    '.language.' +
                                                                    value
                                                            )
                                                        })
                                                    )}
                                                    onChange={(value) =>
                                                        updateSettings({
                                                            sourceLanguage:
                                                                value as VoiceLanguage
                                                        })
                                                    }
                                                />
                                            </div>
                                        </Field>
                                    )}
                                </div>
                                {translating && (
                                    <div className="flex min-w-0 flex-col gap-2">
                                        <VoiceResult
                                            title={label('translation_result')}
                                            empty={label(
                                                phase === 'translating'
                                                    ? 'translating'
                                                    : 'waiting_for_translation'
                                            )}
                                        >
                                            {preview?.translation}
                                        </VoiceResult>
                                        {snapshot?.supported && (
                                            <Field
                                                orientation="horizontal"
                                                className="min-w-0 flex-wrap items-center gap-2"
                                            >
                                                <FieldLabel
                                                    htmlFor={id + '-target'}
                                                >
                                                    {t(
                                                        scope +
                                                            '.target_language'
                                                    )}
                                                </FieldLabel>
                                                <div className="w-64 max-w-full">
                                                    <VoiceSelect
                                                        id={id + '-target'}
                                                        value={
                                                            snapshot.settings
                                                                .targetLanguage ??
                                                            'en'
                                                        }
                                                        disabled={
                                                            listening ||
                                                            controlsBusy
                                                        }
                                                        items={languageCodes.map(
                                                            (value) => ({
                                                                value,
                                                                label: getLanguageName(
                                                                    value
                                                                )
                                                            })
                                                        )}
                                                        onChange={(
                                                            targetLanguage
                                                        ) =>
                                                            updateSettings({
                                                                targetLanguage
                                                            })
                                                        }
                                                    />
                                                </div>
                                            </Field>
                                        )}
                                    </div>
                                )}
                            </div>
                            {snapshot?.supported ? (
                                <>
                                    <div className="flex flex-wrap items-center gap-2">
                                        <Button
                                            type="button"
                                            size="sm"
                                            variant={
                                                listening
                                                    ? 'destructive'
                                                    : 'default'
                                            }
                                            disabled={controlsBusy}
                                            onClick={() =>
                                                listeningAction.mutate()
                                            }
                                        >
                                            {listening ? (
                                                <SquareIcon />
                                            ) : (
                                                <MicIcon />
                                            )}
                                            {label(
                                                listening
                                                    ? 'stop_listening'
                                                    : 'start_listening'
                                            )}
                                        </Button>
                                        <span
                                            role="status"
                                            className="text-muted-foreground text-sm"
                                        >
                                            {label('phase.' + phase)}
                                        </span>
                                        {preview?.sendText && (
                                            <Button
                                                type="button"
                                                size="sm"
                                                variant="outline"
                                                className="sm:ml-auto"
                                                disabled={
                                                    Boolean(snapshot.partial) ||
                                                    sendAction.isPending ||
                                                    preview.sent
                                                }
                                                onClick={() =>
                                                    sendAction.mutate(
                                                        preview.id
                                                    )
                                                }
                                            >
                                                {t(
                                                    scope +
                                                        (preview.sent
                                                            ? '.sent'
                                                            : '.send')
                                                )}
                                            </Button>
                                        )}
                                    </div>
                                    <div className="flex flex-wrap items-start gap-3">
                                        <VoiceDeviceField
                                            selected={
                                                snapshot.settings.deviceId
                                            }
                                            disabled={controlsBusy || listening}
                                            onChange={(deviceId) =>
                                                updateSettings({ deviceId })
                                            }
                                        />
                                        <Field
                                            orientation="horizontal"
                                            className="w-auto items-center gap-2"
                                        >
                                            <Switch
                                                id={id + '-auto-send'}
                                                checked={
                                                    snapshot.settings.autoSend
                                                }
                                                disabled={
                                                    controlsBusy || listening
                                                }
                                                onCheckedChange={(autoSend) =>
                                                    updateSettings({ autoSend })
                                                }
                                            />
                                            <FieldLabel
                                                htmlFor={id + '-auto-send'}
                                            >
                                                {label('auto_send_chatbox')}
                                            </FieldLabel>
                                        </Field>
                                    </div>
                                    <p className="text-muted-foreground text-xs">
                                        {label('kikitan_notice')}
                                    </p>
                                </>
                            ) : state.isError ? (
                                <Button
                                    type="button"
                                    variant="outline"
                                    size="sm"
                                    className="self-start"
                                    onClick={() => void state.refetch()}
                                >
                                    {t('common.action.retry')}
                                </Button>
                            ) : (
                                <p
                                    role="status"
                                    className="text-muted-foreground text-sm"
                                >
                                    {snapshot
                                        ? t(scope + '.issue.unsupported')
                                        : label('loading')}
                                </p>
                            )}
                            {issue && (
                                <p
                                    role="alert"
                                    className="text-destructive text-sm"
                                >
                                    {t(voiceErrorLabel(issue))}
                                </p>
                            )}
                            {sendAction.isError &&
                                sendAction.variables === preview?.id && (
                                    <p
                                        role="alert"
                                        className="text-destructive text-sm"
                                    >
                                        {t(voiceErrorLabel(sendAction.error))}
                                    </p>
                                )}
                        </TabsContent>
                    )}
                    <TabsContent
                        value="tts"
                        className="min-h-0 overflow-y-auto px-px pb-px"
                    >
                        {mode === 'tts' && <VoiceTtsPanel />}
                    </TabsContent>
                </Tabs>
            </PageBody>
        </PageScaffold>
    );
}

function VoiceResult({
    title,
    empty,
    children
}: {
    title: string;
    empty: string;
    children?: string | null;
}) {
    return (
        <Card
            size="sm"
            className="ring-stroke-subtle min-h-36 gap-2 shadow-none"
        >
            <CardHeader>
                <h2 className="text-sm font-medium">{title}</h2>
            </CardHeader>
            <CardContent
                aria-live="polite"
                className="break-words whitespace-pre-wrap"
            >
                {children ? (
                    <p>{children}</p>
                ) : (
                    <p className="text-muted-foreground">{empty}</p>
                )}
            </CardContent>
        </Card>
    );
}
