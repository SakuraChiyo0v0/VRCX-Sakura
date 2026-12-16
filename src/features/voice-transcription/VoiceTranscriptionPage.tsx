import { onlineManager, useMutation, useQuery } from '@tanstack/react-query';
import { MicIcon, PauseIcon } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { PageBody, PageScaffold } from '@/components/layout/PageScaffold';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import { getLanguageName, languageCodes } from '@/localization/index';
import {
    commands,
    type VoiceBaiduCredentials,
    type VoiceLanguage,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent, CardHeader } from '@/ui/shadcn/card';
import { FieldLabel } from '@/ui/shadcn/field';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/ui/shadcn/tabs';

import { VoiceDeviceField } from './VoiceDeviceField';
import { VoiceInputThreshold } from './VoiceInputThreshold';
import { VoiceSelect } from './VoiceSelect';
import { VoiceTranslationField } from './VoiceTranslationField';
import { VoiceTtsPanel } from './VoiceTtsPanel';

const scope = 'view.tools.chatbox.voice';
const modes = ['translate', 'transcribe', 'tts'] as const;
const sourceLanguages = ['chinese', 'japanese', 'english'] as const;
type Mode = (typeof modes)[number];
type ListeningTab = Exclude<Mode, 'tts'>;

function listeningMode(tab: ListeningTab) {
    return tab === 'translate' ? 'translation' : 'transcription';
}

const issueLabels: Record<string, string> = {
    unsupported: scope + '.issue.unsupported',
    device_unavailable: scope + '.issue.device_unavailable',
    processing_overload: scope + '.issue.processing_overload',
    storage: scope + '.issue.storage',
    invalid_settings: scope + '.issue.invalid_settings',
    offline: 'voice_tool.offline',
    context_changed: 'voice_tool.result_changed',
    mic_permission: 'voice_tool.mic_permission',
    mic_busy: 'voice_tool.mic_busy',
    mic_format: 'voice_tool.mic_format',
    mic_open_failed: 'voice_tool.mic_open_failed',
    chatbox_isolated: 'voice_tool.chatbox_isolated',
    chatbox_unavailable: 'voice_tool.chatbox_send_failed',
    translation_failed: 'voice_tool.translation_failed',
    baidu_credentials_required: 'voice_tool.baidu_credentials_required',
    invalid_baidu_credentials: 'voice_tool.invalid_baidu_credentials',
    rate_limited: 'voice_tool.streaming_failed',
    timeout: 'voice_tool.streaming_failed',
    network_unavailable: 'voice_tool.streaming_failed',
    service_rejected: 'voice_tool.streaming_failed',
    invalid_response: 'voice_tool.streaming_failed',
    service_unavailable: 'voice_tool.streaming_failed'
};

function voiceErrorLabel(error: unknown) {
    const message = error instanceof Error ? error.message : error;
    const code =
        typeof message === 'string' ? message.split(': ').at(-1) : null;
    return (code && issueLabels[code]) || scope + '.issue.request_failed';
}

export function VoiceTranscriptionPage() {
    const { t } = useTranslation();
    const id = useId();
    const label = (key: string) => t('voice_tool.' + key);
    const [selectedMode, setSelectedMode] = useState<Mode | null>(null);
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    const stopRequested = useRef(false);
    const [savingBaidu, setSavingBaidu] = useState(false);
    const [baiduError, setBaiduError] = useState<unknown>(null);

    const state = useQuery({
        queryKey: ['voice-chatbox', 'snapshot', owner],
        queryFn: commands.appVoiceChatboxSnapshot,
        networkMode: 'always',
        gcTime: 0,
        retry: false,
        refetchInterval: (query) =>
            query.state.status === 'error'
                ? 1000
                : query.state.data?.listening
                  ? 250
                  : false
    });
    const snapshot = state.data;
    const listening = snapshot?.listening ?? false;
    const activeMode =
        snapshot?.mode === 'transcription' ? 'transcribe' : 'translate';
    const mode =
        listening && selectedMode !== 'tts'
            ? activeMode
            : (selectedMode ?? activeMode);
    const translating = mode === 'translate';
    const provider = snapshot?.settings.translationProvider ?? 'google';
    const partial = listening ? snapshot?.partial : null;
    const preview = mode === activeMode && !partial ? snapshot?.preview : null;
    const shortened =
        preview?.sendText &&
        preview.sendText !== (preview.translation ?? preview.transcript);

    const listeningAction = useMutation({
        networkMode: 'always',
        mutationFn: async (next: ListeningTab | null) => {
            if (next === null) {
                stopRequested.current = true;
                await commands.appVoiceChatboxStop();
            } else {
                if (!onlineManager.isOnline() || !navigator.onLine)
                    throw new Error('offline');
                stopRequested.current = false;
                await commands.appVoiceChatboxStart(listeningMode(next));
                if (useRuntimeStore.getState().auth.currentUserId !== owner)
                    return;
                // A stop can reach the desktop before a pending start completes.
                if (stopRequested.current) {
                    await commands.appVoiceChatboxStop();
                } else {
                    setSelectedMode(null);
                }
            }
            await state.refetch();
        }
    });

    const saveAction = useMutation({
        networkMode: 'always',
        mutationFn: async (settings: VoiceSettings) => {
            await commands.appVoiceChatboxSave(settings, null);
            await state.refetch();
        }
    });

    function updateSettings(update: Partial<VoiceSettings>) {
        if (!snapshot) return;
        setBaiduError(null);
        saveAction.mutate({ ...snapshot.settings, ...update });
    }

    async function saveBaidu(credentials: VoiceBaiduCredentials) {
        if (!snapshot) return false;
        setSavingBaidu(true);
        setBaiduError(null);
        saveAction.reset();
        try {
            await commands.appVoiceChatboxSave(
                { ...snapshot.settings, translationProvider: 'baidu' },
                credentials
            );
            await state.refetch();
            return true;
        } catch (error) {
            setBaiduError(error);
            return false;
        } finally {
            setSavingBaidu(false);
        }
    }

    const controlsBusy =
        !snapshot ||
        state.isError ||
        listeningAction.isPending ||
        saveAction.isPending ||
        savingBaidu;
    const starting =
        listeningAction.isPending && listeningAction.variables !== null;
    const canStop = listening || starting;
    const phase =
        starting && !listening ? 'connecting' : (snapshot?.phase ?? 'idle');
    const issue =
        listeningAction.error ??
        baiduError ??
        saveAction.error ??
        snapshot?.issue;

    function changeMode(next: Mode) {
        if (controlsBusy) return;
        listeningAction.reset();
        setBaiduError(null);
        if (next !== 'tts' && listening && next !== activeMode) {
            listeningAction.mutate(next);
        } else {
            setSelectedMode(next);
        }
    }

    return (
        <PageScaffold>
            <ToolPageHeader toolKey="voice-transcription" />
            <PageBody>
                {state.isError && (
                    <div
                        className="flex flex-wrap items-center gap-2 text-sm"
                        role="alert"
                    >
                        {label('status_unknown')}
                        <Button
                            type="button"
                            size="sm"
                            variant="destructive"
                            onClick={() => listeningAction.mutate(null)}
                        >
                            {label('force_stop')}
                        </Button>
                        <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            onClick={() => void state.refetch()}
                        >
                            {t('common.action.retry')}
                        </Button>
                    </div>
                )}
                {mode === 'tts' && listening && !state.isError && (
                    <div className="flex flex-wrap items-center gap-2 text-sm">
                        {label(activeMode)} · {label('phase.' + phase)}
                        <Button
                            type="button"
                            size="sm"
                            variant="secondary"
                            onClick={() => listeningAction.mutate(null)}
                        >
                            {label('stop_listening')}
                        </Button>
                    </div>
                )}
                <Tabs
                    className="min-h-0 flex-1"
                    value={mode}
                    onValueChange={(value) => {
                        const next = modes.find(
                            (candidate) => candidate === value
                        );
                        if (next && next !== mode) changeMode(next);
                    }}
                >
                    <TabsList className="shrink-0" aria-label={label('modes')}>
                        {modes.map((value) => (
                            <TabsTrigger
                                key={value}
                                value={value}
                                disabled={controlsBusy && value !== mode}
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
                                <VoiceResult
                                    title={label('source_result')}
                                    empty={label('waiting_for_speech')}
                                >
                                    {partial ?? preview?.transcript}
                                </VoiceResult>
                                {translating && (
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
                                )}
                            </div>
                            {snapshot?.supported && (
                                <>
                                    <div
                                        className={
                                            translating
                                                ? 'grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center justify-items-center gap-3 [&>[data-slot=select-trigger]]:max-w-44'
                                                : 'flex max-w-xs items-center gap-2'
                                        }
                                    >
                                        <FieldLabel
                                            htmlFor={id + '-source'}
                                            className={
                                                translating
                                                    ? 'sr-only'
                                                    : 'shrink-0'
                                            }
                                        >
                                            {t(scope + '.source_language')}
                                        </FieldLabel>
                                        <VoiceSelect
                                            id={id + '-source'}
                                            value={
                                                snapshot.settings
                                                    .sourceLanguage ?? 'english'
                                            }
                                            disabled={controlsBusy}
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
                                        {translating && (
                                            <>
                                                <FieldLabel
                                                    htmlFor={id + '-target'}
                                                    className="text-center"
                                                >
                                                    {t(
                                                        scope +
                                                            '.target_language'
                                                    )}
                                                </FieldLabel>
                                                <VoiceSelect
                                                    id={id + '-target'}
                                                    value={
                                                        snapshot.settings
                                                            .targetLanguage ??
                                                        'en'
                                                    }
                                                    disabled={controlsBusy}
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
                                            </>
                                        )}
                                    </div>
                                    <div className="flex flex-wrap items-start gap-x-4 gap-y-2">
                                        <VoiceDeviceField
                                            selected={
                                                snapshot.settings.deviceId
                                            }
                                            disabled={controlsBusy}
                                            onChange={(deviceId) =>
                                                updateSettings({ deviceId })
                                            }
                                        />
                                        <Button
                                            type="button"
                                            size="sm"
                                            variant={
                                                canStop
                                                    ? 'secondary'
                                                    : 'default'
                                            }
                                            disabled={
                                                canStop
                                                    ? listeningAction.isPending &&
                                                      !starting
                                                    : controlsBusy
                                            }
                                            onClick={() =>
                                                listeningAction.mutate(
                                                    canStop ? null : mode
                                                )
                                            }
                                        >
                                            {canStop ? (
                                                <PauseIcon />
                                            ) : (
                                                <MicIcon />
                                            )}
                                            {label(
                                                canStop
                                                    ? 'stop_listening'
                                                    : 'start_listening'
                                            )}
                                        </Button>
                                        {translating && (
                                            <VoiceTranslationField
                                                provider={provider}
                                                baiduConfigured={
                                                    snapshot.baiduConfigured
                                                }
                                                disabled={controlsBusy}
                                                onChange={(
                                                    translationProvider
                                                ) =>
                                                    updateSettings({
                                                        translationProvider
                                                    })
                                                }
                                                onSaveBaidu={saveBaidu}
                                            />
                                        )}
                                    </div>
                                    <VoiceInputThreshold
                                        settings={
                                            saveAction.isPending
                                                ? saveAction.variables
                                                : snapshot.settings
                                        }
                                        level={
                                            listening && !state.isError
                                                ? snapshot.inputLevelDb
                                                : null
                                        }
                                        disabled={controlsBusy}
                                        onChange={updateSettings}
                                    />
                                    <p
                                        role="status"
                                        className="text-muted-foreground text-sm"
                                    >
                                        {canStop && !state.isError && (
                                            <>
                                                <span>
                                                    {label('phase.' + phase)}
                                                </span>{' '}
                                                ·{' '}
                                            </>
                                        )}
                                        <span>
                                            {preview?.sent
                                                ? label('chatbox_sent')
                                                : label('send_on_phrase_end')}
                                        </span>
                                    </p>
                                    {shortened && (
                                        <div className="text-sm">
                                            <p>{label('truncated')}</p>
                                            <p className="break-words whitespace-pre-wrap">
                                                {preview.sendText}
                                            </p>
                                        </div>
                                    )}
                                    <p className="text-muted-foreground text-xs">
                                        {label('kikitan_notice')}
                                        {translating && (
                                            <>
                                                {' '}
                                                {t(
                                                    'voice_tool.translation_notice',
                                                    {
                                                        provider: label(
                                                            'provider_' +
                                                                provider
                                                        )
                                                    }
                                                )}
                                            </>
                                        )}
                                    </p>
                                </>
                            )}
                            {!snapshot?.supported && !state.isError && (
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
