import { RefreshCwIcon } from 'lucide-react';
import { useId, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import {
    commands,
    type VoiceDevice,
    type VoiceKeyUpdate,
    type VoiceLanguage,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { HintTooltip } from '@/ui/hint-tooltip';
import { SecretInput } from '@/ui/secret-input';
import { Button } from '@/ui/shadcn/button';
import { Field, FieldContent, FieldGroup, FieldLabel } from '@/ui/shadcn/field';
import { Input } from '@/ui/shadcn/input';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';
import { Switch } from '@/ui/shadcn/switch';

import { useSyncedDraft } from '../useSyncedDraft';

const scope = 'view.tools.chatbox.voice';
const languages = ['chinese', 'japanese', 'english'] as const;
const defaultDevice = 'default';
const providers = ['local', 'groq'] as const;
const voiceIssues = new Set([
    'unsupported',
    'device_unavailable',
    'recording_limit',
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
    'shortcut_unavailable',
    'context_changed',
    'chatbox_unavailable'
]);

export function voiceErrorLabel(error: unknown) {
    const code =
        typeof error === 'string' && voiceIssues.has(error)
            ? error
            : 'request_failed';
    return `${scope}.issue.${code}`;
}

function Row({
    controlId,
    label,
    children,
    inline = false
}: {
    controlId: string;
    label: string;
    children: ReactNode;
    inline?: boolean;
}) {
    return (
        <Field
            orientation={inline ? 'horizontal' : 'responsive'}
            className="min-w-0 gap-2"
        >
            <FieldContent className="min-w-0">
                <FieldLabel htmlFor={controlId}>{label}</FieldLabel>
            </FieldContent>
            {inline ? (
                children
            ) : (
                <div className="min-w-0 @md/field-group:shrink-0 @md/field-group:basis-56">
                    {children}
                </div>
            )}
        </Field>
    );
}

function CommitInput({
    id,
    value,
    maxLength,
    disabled,
    placeholder,
    onCommit
}: {
    id: string;
    value: string | undefined;
    maxLength: number;
    disabled: boolean;
    placeholder?: string;
    onCommit(value: string): void;
}) {
    const [text, setText] = useSyncedDraft(value ?? '');

    return (
        <Input
            id={id}
            className="w-full"
            value={text}
            maxLength={maxLength}
            disabled={disabled}
            placeholder={placeholder}
            spellCheck={false}
            onChange={(event) => setText(event.target.value)}
            onBlur={() => {
                const next = text.trim();
                if (next !== (value ?? '')) {
                    onCommit(next);
                }
            }}
        />
    );
}

export function VoiceChatboxSettings({
    settings,
    hasApiKey,
    busy,
    onSave
}: {
    settings: VoiceSettings;
    hasApiKey: boolean;
    busy: boolean;
    onSave(settings: VoiceSettings, key?: VoiceKeyUpdate): Promise<boolean>;
}) {
    const { t } = useTranslation();
    const [devices, setDevices] = useState<VoiceDevice[]>([]);
    const [keyValue, setKeyValue] = useState('');
    const prefix = useId();
    const id = (name: string) => `${prefix}-${name}`;
    const label = (name: string) => t(`${scope}.${name}`);

    const selected = settings.deviceId;
    const showSelected = Boolean(
        selected && !devices.some((device) => device.id === selected)
    );
    const deviceLabel =
        devices.find((device) => device.id === selected)?.name ??
        (selected ? label('saved_device') : label('default_device'));
    const translate = settings.translate ?? false;
    const provider = settings.provider ?? 'local';
    const useGroq = provider === 'groq';

    function commit(next: Partial<VoiceSettings>, key?: VoiceKeyUpdate) {
        void onSave({ ...settings, ...next }, key);
    }

    async function refreshDevices() {
        try {
            setDevices(await commands.appVoiceChatboxDevices());
        } catch (error) {
            toast.add({ type: 'error', title: t(voiceErrorLabel(error)) });
        }
    }

    async function saveKey() {
        const value = keyValue.trim();
        if (!value) return;
        if (await onSave(settings, { type: 'replace', value })) {
            setKeyValue('');
        }
    }

    return (
        <FieldGroup className="gap-3">
            <Row controlId={id('microphone')} label={label('microphone')}>
                <div className="flex min-w-0 items-center gap-1">
                    <Select
                        items={[
                            {
                                label: label('default_device'),
                                value: defaultDevice
                            },
                            ...(showSelected && selected
                                ? [
                                      {
                                          label: label('saved_device'),
                                          value: selected
                                      }
                                  ]
                                : []),
                            ...devices.map((device) => ({
                                label: device.name,
                                value: device.id
                            }))
                        ]}
                        value={selected ?? defaultDevice}
                        disabled={busy}
                        onValueChange={(value) =>
                            commit({
                                deviceId: value === defaultDevice ? null : value
                            })
                        }
                    >
                        <SelectTrigger
                            id={id('microphone')}
                            className="min-w-0 flex-1"
                        >
                            <SelectValue>{deviceLabel}</SelectValue>
                        </SelectTrigger>
                        <SelectContent>
                            <SelectItem value={defaultDevice}>
                                {label('default_device')}
                            </SelectItem>
                            {showSelected && selected ? (
                                <SelectItem value={selected}>
                                    {label('saved_device')}
                                </SelectItem>
                            ) : null}
                            {devices.map((device) => (
                                <SelectItem key={device.id} value={device.id}>
                                    {device.name}
                                </SelectItem>
                            ))}
                        </SelectContent>
                    </Select>
                    <HintTooltip label={label('refresh_devices')}>
                        <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label={label('refresh_devices')}
                            disabled={busy}
                            onClick={() => void refreshDevices()}
                        >
                            <RefreshCwIcon />
                        </Button>
                    </HintTooltip>
                </div>
            </Row>
            <Row controlId={id('provider')} label={label('provider')}>
                <Select
                    value={provider}
                    disabled={busy}
                    onValueChange={(next) => {
                        if (next === 'local') {
                            commit({
                                provider: next,
                                targetLanguage: 'english'
                            });
                        } else if (next === 'groq') {
                            commit({
                                provider: next,
                                enabled: hasApiKey && settings.enabled
                            });
                        }
                    }}
                >
                    <SelectTrigger id={id('provider')} className="w-full">
                        <SelectValue>
                            {label('provider_' + provider)}
                        </SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                        {providers.map((item) => (
                            <SelectItem key={item} value={item}>
                                {label('provider_' + item)}
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>
            </Row>
            <Row controlId={id('shortcut')} label={label('shortcut')}>
                <CommitInput
                    id={id('shortcut')}
                    value={settings.shortcut}
                    maxLength={64}
                    disabled={busy}
                    placeholder="Ctrl+Shift+F9"
                    onCommit={(shortcut) => commit({ shortcut })}
                />
            </Row>
            <Row controlId={id('source')} label={label('source_language')}>
                <Select
                    value={settings.sourceLanguage ?? 'auto'}
                    disabled={busy}
                    onValueChange={(sourceLanguage) =>
                        commit({
                            sourceLanguage: sourceLanguage as VoiceLanguage
                        })
                    }
                >
                    <SelectTrigger id={id('source')} className="w-full">
                        <SelectValue>
                            {label(
                                `language.${settings.sourceLanguage ?? 'auto'}`
                            )}
                        </SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                        {(['auto', ...languages] as const).map((language) => (
                            <SelectItem key={language} value={language}>
                                {label(`language.${language}`)}
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>
            </Row>
            <Row
                controlId={id('translate')}
                label={label(useGroq ? 'translate' : 'translate_english')}
                inline
            >
                <Switch
                    id={id('translate')}
                    checked={translate}
                    disabled={busy}
                    onCheckedChange={(next) =>
                        commit(
                            useGroq
                                ? { translate: next }
                                : { translate: next, targetLanguage: 'english' }
                        )
                    }
                />
            </Row>
            {useGroq && translate ? (
                <Row controlId={id('target')} label={label('target_language')}>
                    <Select
                        value={settings.targetLanguage ?? 'japanese'}
                        disabled={busy}
                        onValueChange={(targetLanguage) =>
                            commit({
                                targetLanguage: targetLanguage as VoiceLanguage
                            })
                        }
                    >
                        <SelectTrigger id={id('target')} className="w-full">
                            <SelectValue>
                                {label(
                                    `language.${settings.targetLanguage ?? 'japanese'}`
                                )}
                            </SelectValue>
                        </SelectTrigger>
                        <SelectContent>
                            {languages.map((language) => (
                                <SelectItem key={language} value={language}>
                                    {label(`language.${language}`)}
                                </SelectItem>
                            ))}
                        </SelectContent>
                    </Select>
                </Row>
            ) : null}
            <Row controlId={id('autoSend')} label={label('auto_send')} inline>
                <Switch
                    id={id('autoSend')}
                    checked={settings.autoSend ?? false}
                    disabled={busy}
                    onCheckedChange={(autoSend) => commit({ autoSend })}
                />
            </Row>
            {useGroq ? (
                <>
                    <Row controlId={id('key')} label={label('api_key')}>
                        <div className="flex flex-col items-start gap-1">
                            <SecretInput
                                id={id('key')}
                                className="w-full"
                                maxLength={512}
                                value={keyValue}
                                placeholder={
                                    hasApiKey ? label('key_saved') : undefined
                                }
                                disabled={busy}
                                onChange={(event) =>
                                    setKeyValue(event.currentTarget.value)
                                }
                                onBlur={() => void saveKey()}
                            />
                            {hasApiKey ? (
                                <Button
                                    type="button"
                                    variant="link"
                                    size="xs"
                                    className="text-muted-foreground px-0"
                                    disabled={busy}
                                    onClick={() =>
                                        commit(
                                            { enabled: false },
                                            { type: 'remove' }
                                        )
                                    }
                                >
                                    {label('remove_key')}
                                </Button>
                            ) : null}
                        </div>
                    </Row>
                    <Row
                        controlId={id('speechModel')}
                        label={label('speech_model')}
                    >
                        <CommitInput
                            id={id('speechModel')}
                            value={settings.speechModel}
                            maxLength={128}
                            disabled={busy}
                            onCommit={(speechModel) => commit({ speechModel })}
                        />
                    </Row>
                    {translate ? (
                        <Row
                            controlId={id('translationModel')}
                            label={label('translation_model')}
                        >
                            <CommitInput
                                id={id('translationModel')}
                                value={settings.translationModel}
                                maxLength={128}
                                disabled={busy}
                                onCommit={(translationModel) =>
                                    commit({ translationModel })
                                }
                            />
                        </Row>
                    ) : null}
                </>
            ) : null}
            <p className="border-stroke-subtle text-muted-foreground border-t pt-2.5 text-xs">
                {label(useGroq ? 'cloud_usage' : 'local_usage')}
            </p>
        </FieldGroup>
    );
}
