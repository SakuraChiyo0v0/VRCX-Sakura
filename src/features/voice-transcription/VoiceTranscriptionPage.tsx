import {
    onlineManager,
    useMutation,
    useQuery,
    useQueryClient
} from '@tanstack/react-query';
import { LoaderCircleIcon, MicIcon, PauseIcon } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { PageBody, PageScaffold } from '@/components/layout/PageScaffold';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import {
    commands,
    type VoiceBaiduCredentials,
    type VoiceLanguage,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';
import { Button } from '@/ui/shadcn/button';
import { Checkbox } from '@/ui/shadcn/checkbox';
import { FieldLabel } from '@/ui/shadcn/field';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/ui/shadcn/tabs';

import { VoiceDeviceField } from './VoiceDeviceField';
import { voiceErrorLabel } from './voiceErrorLabel';
import { VoiceInputThreshold } from './VoiceInputThreshold';
import { VoiceResults } from './VoiceResults';
import { VoiceSelect } from './VoiceSelect';
import { VoiceTargetLanguages } from './VoiceTargetLanguages';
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

export function VoiceTranscriptionPage() {
    const { t } = useTranslation();
    const id = useId();
    const label = (key: string) => t('voice_tool.' + key);
    const [selectedMode, setSelectedMode] = useState<Mode | null>(null);
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    const client = useQueryClient();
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
            // The user may already be on another page by the time start/stop resolves.
            void client.invalidateQueries({
                queryKey: ['voice-chatbox', 'listener-status', owner]
            });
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

    const settings = saveAction.isPending
        ? saveAction.variables
        : snapshot?.settings;

    function updateSettings(update: Partial<VoiceSettings>) {
        if (!snapshot || saveAction.isPending) return;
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
    const reconnecting = listening && phase === 'reconnecting';
    const stopped = !listening && !!snapshot?.mode && !!snapshot.issue;
    const failedTranslation =
        preview?.translations.some((result) => result.status === 'failed') &&
        !preview.sendText;
    const issue =
        listeningAction.error ??
        baiduError ??
        saveAction.error ??
        (reconnecting || failedTranslation || stopped ? null : snapshot?.issue);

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
                {stopped && !state.isError && (
                    <p role="alert" className="text-destructive text-sm">
                        {label('unexpected_stop')}{' '}
                        {t(voiceErrorLabel(snapshot.issue))}
                    </p>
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
                            <VoiceResults
                                preview={preview}
                                partial={partial}
                                translating={translating}
                                pending={phase === 'translating'}
                                originalControl={
                                    translating &&
                                    snapshot?.supported && (
                                        <FieldLabel
                                            htmlFor={id + '-original'}
                                            className="rounded-sm text-xs"
                                        >
                                            <Checkbox
                                                id={id + '-original'}
                                                checked={
                                                    settings?.includeOriginal ??
                                                    false
                                                }
                                                disabled={controlsBusy}
                                                onCheckedChange={(
                                                    includeOriginal
                                                ) =>
                                                    updateSettings({
                                                        includeOriginal
                                                    })
                                                }
                                            />
                                            {label('include_original')}
                                        </FieldLabel>
                                    )
                                }
                            />
                            {snapshot?.supported && settings && (
                                <>
                                    <div className="flex flex-col gap-3 sm:flex-row sm:items-center">
                                        <div className="flex min-w-0 items-center gap-2 sm:max-w-xs">
                                            <FieldLabel
                                                htmlFor={id + '-source'}
                                                className="shrink-0"
                                            >
                                                {t(scope + '.source_language')}
                                            </FieldLabel>
                                            <div className="min-w-0 flex-1 sm:w-40">
                                                <VoiceSelect
                                                    id={id + '-source'}
                                                    value={
                                                        settings.sourceLanguage ??
                                                        'english'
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
                                            </div>
                                        </div>
                                        {translating && (
                                            <VoiceTargetLanguages
                                                id={id + '-target'}
                                                settings={settings}
                                                disabled={controlsBusy}
                                                onChange={updateSettings}
                                            />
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
                                        settings={settings}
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
                                        className="text-muted-foreground flex flex-wrap items-center gap-x-2 gap-y-1 text-sm"
                                    >
                                        {canStop && !state.isError && (
                                            <span className="text-foreground inline-flex items-center gap-1.5 font-medium">
                                                {reconnecting ||
                                                phase === 'connecting' ? (
                                                    <LoaderCircleIcon
                                                        aria-hidden
                                                        className="size-4 shrink-0 motion-safe:animate-spin"
                                                    />
                                                ) : (
                                                    <span
                                                        className="size-2 shrink-0 rounded-full bg-emerald-500"
                                                        aria-hidden
                                                    />
                                                )}
                                                {label('phase.' + phase)}
                                            </span>
                                        )}
                                        <span>
                                            {reconnecting
                                                ? label('auto_retry')
                                                : preview?.sent
                                                  ? label('chatbox_sent')
                                                  : failedTranslation
                                                    ? label('not_sent')
                                                    : label(
                                                          'send_on_phrase_end'
                                                      )}
                                        </span>
                                        {reconnecting &&
                                            snapshot.issue &&
                                            [
                                                'device_unavailable',
                                                'mic_busy',
                                                'mic_open_failed',
                                                'rate_limited'
                                            ].includes(snapshot.issue) && (
                                                <span>
                                                    {t(
                                                        voiceErrorLabel(
                                                            snapshot.issue
                                                        )
                                                    )}
                                                </span>
                                            )}
                                    </p>
                                    {listening &&
                                        (snapshot.skippedCaptions > 0 ||
                                            snapshot.droppedAudioFrames >
                                                0) && (
                                            <p
                                                role="status"
                                                className="text-muted-foreground text-sm"
                                            >
                                                {snapshot.skippedCaptions > 0 &&
                                                    t(
                                                        'voice_tool.skipped_captions',
                                                        {
                                                            count: snapshot.skippedCaptions
                                                        }
                                                    )}{' '}
                                                {snapshot.droppedAudioFrames >
                                                    0 && label('skipped_audio')}
                                            </p>
                                        )}
                                    {preview?.sendText && preview.truncated && (
                                        <div className="text-sm">
                                            <p>{label('truncated')}</p>
                                            <p className="break-words whitespace-pre-wrap">
                                                {preview.sendText}
                                            </p>
                                        </div>
                                    )}
                                    {preview?.sendText &&
                                        !preview.truncated &&
                                        preview.sendText.includes('\n') && (
                                            <details className="text-sm">
                                                <summary className="text-muted-foreground cursor-pointer">
                                                    {label('chatbox_preview')}
                                                </summary>
                                                <p className="mt-1 break-words whitespace-pre-wrap">
                                                    {preview.sendText}
                                                </p>
                                            </details>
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
                                                {provider === 'microsoft' &&
                                                    ' ' +
                                                        label('microsoft_hint')}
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
