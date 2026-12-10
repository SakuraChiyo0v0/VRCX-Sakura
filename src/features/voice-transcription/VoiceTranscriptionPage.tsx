import { useMutation, useQuery } from '@tanstack/react-query';
import { MicIcon, SquareIcon } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { PageBody, PageScaffold } from '@/components/layout/PageScaffold';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import { getLanguageName, languageCodes } from '@/localization/index';
import {
    commands,
    type VoiceKeyUpdate,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import {
    getTranslationConfig,
    translateTextDetailed
} from '@/services/translationService';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent } from '@/ui/shadcn/card';
import { Field, FieldLabel } from '@/ui/shadcn/field';
import { Progress, ProgressValue } from '@/ui/shadcn/progress';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/ui/shadcn/tabs';
import { Textarea } from '@/ui/shadcn/textarea';

import { VoiceInputSettings } from './VoiceInputSettings';
import { VoiceSelect } from './VoiceSelect';
import { VoiceTtsPanel } from './VoiceTtsPanel';

const scope = 'view.tools.chatbox.voice';
const modes = ['transcribe', 'translate', 'tts'] as const;
type Mode = (typeof modes)[number];
const localEnglish = 'local-en';
const voiceIssues = new Set([
    'unsupported',
    'device_unavailable',
    'processing_overload',
    'no_speech',
    'missing_key',
    'invalid_key',
    'rate_limited',
    'timeout',
    'network_unavailable',
    'service_rejected',
    'invalid_response',
    'service_unavailable',
    'model_download_failed',
    'model_unavailable',
    'storage',
    'invalid_settings',
    'context_changed',
    'chatbox_unavailable'
]);

function voiceErrorLabel(error: unknown) {
    return (
        scope +
        '.issue.' +
        (typeof error === 'string' && voiceIssues.has(error)
            ? error
            : 'request_failed')
    );
}

export function VoiceTranscriptionPage() {
    const { t } = useTranslation();
    const id = useId();
    const label = (key: string) => t('voice_tool.' + key);
    const [mode, setMode] = useState<Mode>('transcribe');
    const [target, setTarget] = useState(localEnglish);
    const [manualText, setManualText] = useState('');
    const [manualRequest, setManualRequest] = useState('');
    const [voiceTranslationEnabled, setVoiceTranslationEnabled] =
        useState(false);
    const [setupError, setSetupError] = useState<string | null>(null);
    const ownsListener = useRef(false);

    const state = useQuery({
        queryKey: ['voice-chatbox', 'snapshot'],
        queryFn: commands.appVoiceChatboxSnapshot,
        gcTime: 0,
        retry: false,
        refetchInterval: (query) => (query.state.data?.listening ? 350 : false)
    });
    const snapshot = state.data;
    const preview = snapshot?.preview;
    const supported = snapshot?.supported ?? false;
    const listening = snapshot?.listening ?? false;
    const useLocalEnglish =
        target === localEnglish && snapshot?.settings.provider === 'local';
    const outputLanguage = target === localEnglish ? 'en' : target;

    const translationConfig = useQuery({
        queryKey: ['voice-tool', 'translation-config'],
        queryFn: getTranslationConfig,
        enabled: mode === 'translate',
        staleTime: 0,
        retry: false,
        refetchOnWindowFocus: true
    });
    const translationReady = translationConfig.data?.enabled ?? false;
    const speechText = voiceTranslationEnabled
        ? preview?.transcript
        : undefined;
    const translation = useQuery({
        queryKey: [
            'voice-tool',
            'speech-translation',
            preview?.id,
            speechText,
            outputLanguage
        ],
        queryFn: () => translateTextDetailed(speechText ?? '', outputLanguage),
        enabled:
            mode === 'translate' &&
            !useLocalEnglish &&
            translationReady &&
            Boolean(speechText),
        gcTime: 0,
        staleTime: Infinity,
        retry: false
    });
    const typedTranslation = useQuery({
        queryKey: [
            'voice-tool',
            'typed-translation',
            manualRequest,
            outputLanguage
        ],
        queryFn: () => translateTextDetailed(manualRequest, outputLanguage),
        enabled:
            mode === 'translate' && translationReady && manualRequest !== '',
        gcTime: 0,
        staleTime: Infinity,
        retry: false
    });

    const listeningAction = useMutation({
        mutationFn: async () => {
            if (listening) {
                await commands.appVoiceChatboxStop();
                ownsListener.current = false;
            } else {
                ownsListener.current = true;
                try {
                    await commands.appVoiceChatboxStart(
                        mode === 'transcribe'
                            ? 'transcription'
                            : useLocalEnglish
                              ? 'offline_english'
                              : 'translation'
                    );
                    await state.refetch();
                } catch (error) {
                    ownsListener.current = false;
                    throw error;
                }
                setVoiceTranslationEnabled(mode === 'translate');
                return;
            }
            await state.refetch();
        }
    });
    const saveAction = useMutation({
        mutationFn: async ({
            settings,
            key
        }: {
            settings: VoiceSettings;
            key: VoiceKeyUpdate;
        }) => {
            await commands.appVoiceChatboxSave(settings, key);
            await state.refetch();
        }
    });
    const sendAction = useMutation({
        mutationFn: async ({
            id,
            text
        }: {
            id: number;
            text: string | null;
        }) => {
            await commands.appVoiceChatboxSend(id, text);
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

    async function save(
        settings: VoiceSettings,
        key: VoiceKeyUpdate = { type: 'keep' }
    ) {
        setSetupError(null);
        try {
            await saveAction.mutateAsync({ settings, key });
            return true;
        } catch (error) {
            setSetupError(voiceErrorLabel(error));
            return false;
        }
    }

    const busy = listeningAction.isPending || saveAction.isPending;
    const result =
        mode === 'translate'
            ? useLocalEnglish && voiceTranslationEnabled
                ? (preview?.translation ??
                  (snapshot?.settings.sourceLanguage === 'english'
                      ? preview?.transcript
                      : undefined))
                : translation.data?.text
            : preview?.sendText;
    const issue = listeningAction.error ?? snapshot?.issue;
    const translationOptions = languageCodes.map((value) => ({
        value,
        label: getLanguageName(value)
    }));

    return (
        <PageScaffold>
            <ToolPageHeader
                toolKey="voice-transcription"
                actions={
                    mode !== 'tts' && supported ? (
                        <Button
                            type="button"
                            size="sm"
                            variant={listening ? 'destructive' : 'default'}
                            disabled={
                                busy ||
                                (!listening &&
                                    mode === 'translate' &&
                                    !useLocalEnglish &&
                                    !translationReady)
                            }
                            onClick={() => listeningAction.mutate()}
                        >
                            {listening ? <SquareIcon /> : <MicIcon />}
                            {label(
                                listening ? 'stop_listening' : 'start_listening'
                            )}
                        </Button>
                    ) : null
                }
            />
            <PageBody>
                <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
                    <Tabs
                        value={mode}
                        onValueChange={(next) => {
                            if (
                                next === 'transcribe' ||
                                next === 'translate' ||
                                next === 'tts'
                            ) {
                                setMode(next);
                                setVoiceTranslationEnabled(false);
                                listeningAction.reset();
                            }
                        }}
                    >
                        <TabsList aria-label={label('modes')}>
                            {modes.map((value) => (
                                <TabsTrigger
                                    key={value}
                                    value={value}
                                    disabled={
                                        value !== mode && (listening || busy)
                                    }
                                >
                                    {label(value)}
                                </TabsTrigger>
                            ))}
                        </TabsList>
                        {(mode === 'transcribe' || mode === 'translate') && (
                            <TabsContent
                                value={mode}
                                className="flex flex-col gap-3"
                            >
                                {mode === 'translate' && (
                                    <Card>
                                        <CardContent className="flex flex-col gap-3">
                                            <Field className="max-w-96 gap-1.5">
                                                <FieldLabel
                                                    htmlFor={id + '-target'}
                                                >
                                                    {t(
                                                        scope +
                                                            '.target_language'
                                                    )}
                                                </FieldLabel>
                                                <VoiceSelect
                                                    id={id + '-target'}
                                                    value={
                                                        useLocalEnglish
                                                            ? localEnglish
                                                            : outputLanguage
                                                    }
                                                    disabled={listening || busy}
                                                    items={
                                                        snapshot?.settings
                                                            .provider ===
                                                        'local'
                                                            ? [
                                                                  {
                                                                      value: localEnglish,
                                                                      label: label(
                                                                          'offline_english'
                                                                      )
                                                                  },
                                                                  ...translationOptions
                                                              ]
                                                            : translationOptions
                                                    }
                                                    onChange={(value) => {
                                                        setTarget(value);
                                                        setVoiceTranslationEnabled(
                                                            false
                                                        );
                                                    }}
                                                />
                                            </Field>
                                            <p className="text-muted-foreground text-xs">
                                                {translationReady
                                                    ? label('text_usage')
                                                    : label(
                                                          'translation_setup'
                                                      )}
                                            </p>
                                            <Field className="gap-1.5">
                                                <FieldLabel
                                                    htmlFor={id + '-manual'}
                                                >
                                                    {label('manual_text')}
                                                </FieldLabel>
                                                <Textarea
                                                    id={id + '-manual'}
                                                    value={manualText}
                                                    maxLength={2000}
                                                    onChange={(event) => {
                                                        setManualText(
                                                            event.currentTarget
                                                                .value
                                                        );
                                                        setManualRequest('');
                                                    }}
                                                />
                                            </Field>
                                            <Button
                                                type="button"
                                                size="sm"
                                                className="self-start"
                                                disabled={
                                                    !translationReady ||
                                                    !manualText.trim() ||
                                                    typedTranslation.isFetching
                                                }
                                                onClick={() =>
                                                    manualRequest ===
                                                    manualText.trim()
                                                        ? void typedTranslation.refetch()
                                                        : setManualRequest(
                                                              manualText.trim()
                                                          )
                                                }
                                            >
                                                {label('translate_text')}
                                            </Button>
                                            {typedTranslation.isFetching && (
                                                <p
                                                    role="status"
                                                    className="text-muted-foreground text-xs"
                                                >
                                                    {label('translating')}
                                                </p>
                                            )}
                                            {typedTranslation.isError && (
                                                <p
                                                    role="alert"
                                                    className="text-destructive text-sm"
                                                >
                                                    {label(
                                                        'translation_failed'
                                                    )}
                                                </p>
                                            )}
                                            {typedTranslation.data && (
                                                <p className="bg-muted/40 rounded-lg px-3 py-2 text-sm break-words whitespace-pre-wrap">
                                                    {typedTranslation.data.text}
                                                </p>
                                            )}
                                        </CardContent>
                                    </Card>
                                )}
                                <Card>
                                    <CardContent className="flex flex-col gap-3">
                                        {snapshot && supported ? (
                                            <>
                                                <VoiceInputSettings
                                                    settings={snapshot.settings}
                                                    hasApiKey={
                                                        snapshot.hasApiKey
                                                    }
                                                    disabled={busy || listening}
                                                    listening={listening}
                                                    showAutoSend={
                                                        mode === 'transcribe'
                                                    }
                                                    onSave={save}
                                                />
                                                <div className="flex flex-wrap items-center gap-3">
                                                    <span
                                                        role="status"
                                                        className="text-muted-foreground text-sm"
                                                    >
                                                        {listening
                                                            ? label(
                                                                  'phase.' +
                                                                      snapshot.phase
                                                              )
                                                            : label(
                                                                  'phase.idle'
                                                              )}
                                                    </span>
                                                </div>
                                                {snapshot.phase ===
                                                    'preparing' && (
                                                    <Progress
                                                        aria-label={label(
                                                            'phase.preparing'
                                                        )}
                                                        value={
                                                            snapshot.modelDownloadProgress
                                                        }
                                                    >
                                                        <ProgressValue />
                                                    </Progress>
                                                )}
                                                {preview &&
                                                    (mode === 'transcribe' ||
                                                        voiceTranslationEnabled) && (
                                                        <div className="border-stroke-subtle flex flex-col gap-2 border-t pt-3">
                                                            <p className="text-sm break-words whitespace-pre-wrap">
                                                                {
                                                                    preview.transcript
                                                                }
                                                            </p>
                                                            {mode ===
                                                                'translate' &&
                                                                result &&
                                                                result !==
                                                                    preview.transcript && (
                                                                    <p className="bg-muted/40 rounded-lg px-3 py-2 text-sm break-words whitespace-pre-wrap">
                                                                        {result}
                                                                    </p>
                                                                )}
                                                            {translation.isFetching && (
                                                                <p
                                                                    role="status"
                                                                    className="text-muted-foreground text-xs"
                                                                >
                                                                    {label(
                                                                        'translating'
                                                                    )}
                                                                </p>
                                                            )}
                                                            {translation.isError && (
                                                                <p
                                                                    role="alert"
                                                                    className="text-destructive text-sm"
                                                                >
                                                                    {label(
                                                                        'translation_failed'
                                                                    )}
                                                                </p>
                                                            )}
                                                            <Button
                                                                type="button"
                                                                size="sm"
                                                                variant="outline"
                                                                className="self-start"
                                                                disabled={
                                                                    !result ||
                                                                    sendAction.isPending ||
                                                                    preview.sent
                                                                }
                                                                onClick={() =>
                                                                    sendAction.mutate(
                                                                        {
                                                                            id: preview.id,
                                                                            text:
                                                                                mode ===
                                                                                'translate'
                                                                                    ? (result ??
                                                                                      null)
                                                                                    : null
                                                                        }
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
                                                            {sendAction.isError &&
                                                                sendAction
                                                                    .variables
                                                                    ?.id ===
                                                                    preview.id && (
                                                                    <p
                                                                        role="alert"
                                                                        className="text-destructive text-sm"
                                                                    >
                                                                        {t(
                                                                            voiceErrorLabel(
                                                                                sendAction.error
                                                                            )
                                                                        )}
                                                                    </p>
                                                                )}
                                                        </div>
                                                    )}
                                            </>
                                        ) : state.isError ? (
                                            <Button
                                                type="button"
                                                variant="outline"
                                                size="sm"
                                                className="self-start"
                                                onClick={() =>
                                                    void state.refetch()
                                                }
                                            >
                                                {t('common.action.retry')}
                                            </Button>
                                        ) : (
                                            <p
                                                role="status"
                                                className="text-muted-foreground text-sm"
                                            >
                                                {snapshot
                                                    ? t(
                                                          scope +
                                                              '.issue.unsupported'
                                                      )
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
                                        {setupError && (
                                            <p
                                                role="alert"
                                                className="text-destructive text-sm"
                                            >
                                                {t(setupError)}
                                            </p>
                                        )}
                                    </CardContent>
                                </Card>
                            </TabsContent>
                        )}
                        <TabsContent value="tts">
                            {mode === 'tts' && <VoiceTtsPanel />}
                        </TabsContent>
                    </Tabs>
                </div>
            </PageBody>
        </PageScaffold>
    );
}
