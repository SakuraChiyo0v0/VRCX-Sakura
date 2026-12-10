import { useMutation, useQuery } from '@tanstack/react-query';
import { MicIcon, SquareIcon } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { PageBody, PageScaffold } from '@/components/layout/PageScaffold';
import { SettingsCard } from '@/components/layout/SettingsCard';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import { getLanguageName, languageCodes } from '@/localization/index';
import {
    commands,
    type VoiceKeyUpdate,
    type VoiceLanguage,
    type VoiceProvider,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import {
    getTranslationConfig,
    translateTextDetailed
} from '@/services/translationService';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent, CardHeader } from '@/ui/shadcn/card';
import { Field, FieldLabel } from '@/ui/shadcn/field';
import { Progress, ProgressValue } from '@/ui/shadcn/progress';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/ui/shadcn/tabs';
import { Textarea } from '@/ui/shadcn/textarea';

import { VoiceDeviceField } from './VoiceDeviceField';
import { VoiceInputSettings } from './VoiceInputSettings';
import { VoiceSelect } from './VoiceSelect';
import { VoiceTtsPanel } from './VoiceTtsPanel';

const scope = 'view.tools.chatbox.voice';
const modes = ['translate', 'transcribe', 'tts'] as const;
const inputLanguages = ['auto', 'chinese', 'japanese', 'english'] as const;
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

const micIssues = new Set([
    'mic_permission',
    'mic_busy',
    'mic_format',
    'mic_open_failed'
]);

function voiceErrorLabel(error: unknown) {
    if (typeof error === 'string' && micIssues.has(error))
        return 'voice_tool.' + error;
    return (
        scope +
        '.issue.' +
        (typeof error === 'string' && voiceIssues.has(error)
            ? error
            : 'request_failed')
    );
}

export function VoiceTranscriptionPage() {
    const { t, i18n } = useTranslation();
    const id = useId();
    const label = (key: string) => t('voice_tool.' + key);
    const [mode, setMode] = useState<Mode>('translate');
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
    const provider = snapshot?.settings.provider ?? 'local';
    const useKikitan = provider === 'kikitan';
    const supported = snapshot?.supported ?? false;
    const listening = snapshot?.listening ?? false;
    const useLocalEnglish = target === localEnglish && provider === 'local';
    const outputLanguage = target === localEnglish ? 'en' : target;

    const translationConfig = useQuery({
        queryKey: ['voice-tool', 'translation-config'],
        queryFn: getTranslationConfig,
        enabled: mode === 'translate' && !useKikitan,
        staleTime: 0,
        retry: false,
        refetchOnWindowFocus: true
    });
    const translationReady =
        useKikitan || (translationConfig.data?.enabled ?? false);
    async function translate(text: string) {
        if (useKikitan) {
            return commands.appVoiceChatboxGoogleTranslate(
                text,
                outputLanguage
            );
        }
        const result = await translateTextDetailed(text, outputLanguage);
        return result.text;
    }
    const speechText = voiceTranslationEnabled
        ? preview?.transcript
        : undefined;
    const translation = useQuery({
        queryKey: [
            'voice-tool',
            'speech-translation',
            provider,
            preview?.id,
            speechText,
            outputLanguage
        ],
        queryFn: () => translate(speechText ?? ''),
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
            provider,
            manualRequest,
            outputLanguage
        ],
        queryFn: () => translate(manualRequest),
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

    function selectProvider(next: string) {
        if (!snapshot || !['local', 'kikitan', 'groq'].includes(next)) return;
        setManualRequest('');
        setVoiceTranslationEnabled(false);
        const locale = i18n?.language ?? 'en';
        const preferredLanguage = locale.startsWith('zh')
            ? 'chinese'
            : locale.startsWith('ja')
              ? 'japanese'
              : 'english';
        const sourceLanguage =
            next === 'kikitan' &&
            (!snapshot.settings.sourceLanguage ||
                snapshot.settings.sourceLanguage === 'auto')
                ? preferredLanguage
                : snapshot.settings.sourceLanguage;
        void save({
            ...snapshot.settings,
            provider: next as VoiceProvider,
            sourceLanguage
        });
    }

    const busy = listeningAction.isPending || saveAction.isPending;
    const result =
        mode === 'translate'
            ? useLocalEnglish && voiceTranslationEnabled
                ? (preview?.translation ??
                  (snapshot?.settings.sourceLanguage === 'english'
                      ? preview?.transcript
                      : undefined))
                : translation.data
            : preview?.sendText;
    const issue = listeningAction.error ?? snapshot?.issue;
    const translationOptions = languageCodes.map((value) => ({
        value,
        label: getLanguageName(value)
    }));

    const translating = mode === 'translate';
    const previewVisible = preview && (!translating || voiceTranslationEnabled);
    return (
        <PageScaffold>
            <ToolPageHeader toolKey="voice-transcription" />
            <PageBody>
                <div className="min-h-0 flex-1 overflow-y-auto">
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
                        {mode !== 'tts' && (
                            <TabsContent
                                value={mode}
                                className="flex flex-col gap-3 px-px pb-px"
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
                                                snapshot?.phase ===
                                                    'transcribing' ||
                                                    snapshot?.phase ===
                                                        'preparing' ||
                                                    snapshot?.phase ===
                                                        'connecting' ||
                                                    snapshot?.phase ===
                                                        'translating'
                                                    ? 'phase.' + snapshot.phase
                                                    : listening
                                                      ? 'phase.listening'
                                                      : 'waiting_for_speech'
                                            )}
                                        >
                                            {snapshot?.partial ??
                                                (previewVisible
                                                    ? preview.transcript
                                                    : undefined)}
                                        </VoiceResult>
                                        {snapshot && supported && (
                                            <Field
                                                orientation="horizontal"
                                                className="min-w-0 flex-wrap items-center gap-2"
                                            >
                                                <FieldLabel
                                                    htmlFor={id + '-source'}
                                                >
                                                    {t(
                                                        scope +
                                                            '.source_language'
                                                    )}
                                                </FieldLabel>
                                                <div className="w-44 max-w-full">
                                                    <VoiceSelect
                                                        id={id + '-source'}
                                                        value={
                                                            snapshot.settings
                                                                .sourceLanguage ??
                                                            'auto'
                                                        }
                                                        disabled={
                                                            listening || busy
                                                        }
                                                        items={inputLanguages
                                                            .filter(
                                                                (language) =>
                                                                    !useKikitan ||
                                                                    language !==
                                                                        'auto'
                                                            )
                                                            .map((value) => ({
                                                                value,
                                                                label: t(
                                                                    scope +
                                                                        '.language.' +
                                                                        value
                                                                )
                                                            }))}
                                                        onChange={(value) =>
                                                            void save({
                                                                ...snapshot.settings,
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
                                                title={label(
                                                    'translation_result'
                                                )}
                                                empty={
                                                    translation.isFetching
                                                        ? label('translating')
                                                        : label(
                                                              'waiting_for_translation'
                                                          )
                                                }
                                            >
                                                {previewVisible
                                                    ? result
                                                    : undefined}
                                            </VoiceResult>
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
                                                            useLocalEnglish
                                                                ? localEnglish
                                                                : outputLanguage
                                                        }
                                                        disabled={
                                                            listening || busy
                                                        }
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
                                                </div>
                                            </Field>
                                        </div>
                                    )}
                                </div>
                                <div className="flex flex-wrap items-center gap-2">
                                    {snapshot && supported ? (
                                        <>
                                            <Button
                                                type="button"
                                                size="sm"
                                                variant={
                                                    listening
                                                        ? 'destructive'
                                                        : 'default'
                                                }
                                                disabled={
                                                    busy ||
                                                    (!listening &&
                                                        translating &&
                                                        !useLocalEnglish &&
                                                        !translationReady)
                                                }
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
                                                {label(
                                                    listening
                                                        ? 'phase.' +
                                                              snapshot.phase
                                                        : 'phase.idle'
                                                )}
                                            </span>
                                            {previewVisible && (
                                                <Button
                                                    type="button"
                                                    size="sm"
                                                    variant="outline"
                                                    className="sm:ml-auto"
                                                    disabled={
                                                        !result ||
                                                        Boolean(
                                                            snapshot.partial
                                                        ) ||
                                                        sendAction.isPending ||
                                                        preview.sent
                                                    }
                                                    onClick={() =>
                                                        sendAction.mutate({
                                                            id: preview.id,
                                                            text: translating
                                                                ? (result ??
                                                                  null)
                                                                : null
                                                        })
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
                                        </>
                                    ) : state.isError ? (
                                        <Button
                                            type="button"
                                            variant="outline"
                                            size="sm"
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
                                                ? t(
                                                      scope +
                                                          '.issue.unsupported'
                                                  )
                                                : label('loading')}
                                        </p>
                                    )}
                                </div>
                                {snapshot && supported && (
                                    <div className="flex flex-wrap items-start gap-3">
                                        <VoiceDeviceField
                                            selected={
                                                snapshot.settings.deviceId
                                            }
                                            disabled={busy || listening}
                                            onChange={(deviceId) =>
                                                void save({
                                                    ...snapshot.settings,
                                                    deviceId
                                                })
                                            }
                                        />
                                        <Field
                                            orientation="horizontal"
                                            className="w-auto flex-wrap items-center gap-2"
                                        >
                                            <FieldLabel
                                                htmlFor={id + '-provider'}
                                            >
                                                {t(scope + '.provider')}
                                            </FieldLabel>
                                            <div className="w-48 max-w-full">
                                                <VoiceSelect
                                                    id={id + '-provider'}
                                                    value={provider}
                                                    disabled={busy || listening}
                                                    items={[
                                                        {
                                                            value: 'local',
                                                            label: t(
                                                                scope +
                                                                    '.provider_local'
                                                            )
                                                        },
                                                        {
                                                            value: 'kikitan',
                                                            label: label(
                                                                'provider_kikitan'
                                                            )
                                                        },
                                                        {
                                                            value: 'groq',
                                                            label: t(
                                                                scope +
                                                                    '.provider_groq'
                                                            )
                                                        }
                                                    ]}
                                                    onChange={selectProvider}
                                                />
                                            </div>
                                        </Field>
                                    </div>
                                )}
                                {useKikitan && (
                                    <p className="text-muted-foreground text-xs">
                                        {label('kikitan_notice')}
                                    </p>
                                )}
                                {snapshot?.phase === 'preparing' && (
                                    <Progress
                                        aria-label={label('phase.preparing')}
                                        value={snapshot.modelDownloadProgress}
                                    >
                                        <ProgressValue />
                                    </Progress>
                                )}
                                {issue && (
                                    <p
                                        role="alert"
                                        className="text-destructive text-sm"
                                    >
                                        {issue === 'timeout' &&
                                        provider === 'local'
                                            ? label('local_timeout')
                                            : t(voiceErrorLabel(issue))}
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
                                {translation.isError && (
                                    <p
                                        role="alert"
                                        className="text-destructive text-sm"
                                    >
                                        {label('translation_failed')}
                                    </p>
                                )}
                                {sendAction.isError &&
                                    sendAction.variables?.id ===
                                        preview?.id && (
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
                                {translating &&
                                    !useLocalEnglish &&
                                    !translationReady && (
                                        <p className="text-muted-foreground text-xs">
                                            {label('translation_setup')}
                                        </p>
                                    )}
                                {snapshot && supported && (
                                    <SettingsCard
                                        cardId="voice-transcription.input"
                                        title={label('input_settings')}
                                        defaultOpen={false}
                                    >
                                        <VoiceInputSettings
                                            settings={snapshot.settings}
                                            hasApiKey={snapshot.hasApiKey}
                                            disabled={busy || listening}
                                            showAutoSend={!translating}
                                            onSave={save}
                                        />
                                    </SettingsCard>
                                )}
                                {translating && (
                                    <SettingsCard
                                        cardId="voice-transcription.manual"
                                        title={label('manual_input')}
                                        defaultOpen={false}
                                        bodyClassName="gap-2"
                                    >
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
                                        <p className="text-muted-foreground text-xs">
                                            {useKikitan
                                                ? label('google_usage')
                                                : translationReady
                                                  ? label('text_usage')
                                                  : label('translation_setup')}
                                        </p>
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
                                                {label('translation_failed')}
                                            </p>
                                        )}
                                        {typedTranslation.data && (
                                            <p className="bg-muted/40 rounded-lg px-3 py-2 text-sm break-words whitespace-pre-wrap">
                                                {typedTranslation.data}
                                            </p>
                                        )}
                                    </SettingsCard>
                                )}
                            </TabsContent>
                        )}
                        <TabsContent value="tts" className="px-px pb-px">
                            {mode === 'tts' && <VoiceTtsPanel />}
                        </TabsContent>
                    </Tabs>
                </div>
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
    children?: string;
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
