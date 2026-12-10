import { useQuery } from '@tanstack/react-query';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    commands,
    type VoiceKeyUpdate,
    type VoiceLanguage,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { SecretInput } from '@/ui/secret-input';
import { Button } from '@/ui/shadcn/button';
import { Field, FieldGroup, FieldLabel } from '@/ui/shadcn/field';
import { Input } from '@/ui/shadcn/input';
import { Switch } from '@/ui/shadcn/switch';

import { VoiceSelect } from './VoiceSelect';

const scope = 'view.tools.chatbox.voice';
const inputLanguages = ['auto', 'chinese', 'japanese', 'english'] as const;

export function VoiceInputSettings({
    settings,
    hasApiKey,
    disabled,
    listening,
    showAutoSend,
    onSave
}: {
    settings: VoiceSettings;
    hasApiKey: boolean;
    disabled: boolean;
    listening: boolean;
    showAutoSend: boolean;
    onSave(settings: VoiceSettings, key?: VoiceKeyUpdate): Promise<boolean>;
}) {
    const { t } = useTranslation();
    const id = useId();
    const [keyValue, setKeyValue] = useState('');
    const devices = useQuery({
        queryKey: ['voice-chatbox', 'devices'],
        queryFn: commands.appVoiceChatboxDevices,
        retry: false,
        staleTime: 5_000,
        refetchOnWindowFocus: true
    });
    const inputs = devices.data ?? [];
    const selected = settings.deviceId;
    const selectedMissing =
        selected && !inputs.some(({ id }) => id === selected);
    const label = (name: string) => t(scope + '.' + name);

    function commit(next: Partial<VoiceSettings>) {
        void onSave({ ...settings, ...next });
    }

    return (
        <FieldGroup className="gap-3">
            <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                <Field className="min-w-0 gap-1.5">
                    <FieldLabel htmlFor={id + '-device'}>
                        {label('microphone')}
                    </FieldLabel>
                    <VoiceSelect
                        id={id + '-device'}
                        value={selected ?? ''}
                        disabled={disabled}
                        onOpen={() => void devices.refetch()}
                        onChange={(deviceId) =>
                            commit({ deviceId: deviceId || null })
                        }
                        items={[
                            { value: '', label: label('default_device') },
                            ...(selectedMissing
                                ? [
                                      {
                                          value: selected,
                                          label: label('saved_device')
                                      }
                                  ]
                                : []),
                            ...inputs.map((device) => ({
                                value: device.id,
                                label: device.name
                            }))
                        ]}
                    />
                    <div className="flex items-center justify-between gap-2">
                        <span
                            role="status"
                            className="text-muted-foreground text-xs"
                        >
                            {devices.isError
                                ? label('device_read_failed')
                                : devices.isPending
                                  ? label('loading_devices')
                                  : selectedMissing
                                    ? label('selected_missing')
                                    : inputs.length === 0
                                      ? label('no_devices')
                                      : t(scope + '.device_count', {
                                            count: inputs.length
                                        })}
                        </span>
                        <Button
                            type="button"
                            variant="ghost"
                            size="xs"
                            disabled={devices.isFetching || listening}
                            onClick={() => void devices.refetch()}
                        >
                            {label('refresh_devices')}
                        </Button>
                    </div>
                </Field>
                <Field className="gap-1.5">
                    <FieldLabel htmlFor={id + '-language'}>
                        {label('source_language')}
                    </FieldLabel>
                    <VoiceSelect
                        id={id + '-language'}
                        value={settings.sourceLanguage ?? 'auto'}
                        disabled={disabled}
                        items={inputLanguages.map((value) => ({
                            value,
                            label: label('language.' + value)
                        }))}
                        onChange={(sourceLanguage) =>
                            commit({
                                sourceLanguage: sourceLanguage as VoiceLanguage
                            })
                        }
                    />
                </Field>
                <Field className="gap-1.5">
                    <FieldLabel htmlFor={id + '-provider'}>
                        {label('provider')}
                    </FieldLabel>
                    <VoiceSelect
                        id={id + '-provider'}
                        value={settings.provider ?? 'local'}
                        disabled={disabled}
                        items={['local', 'groq'].map((value) => ({
                            value,
                            label: label('provider_' + value)
                        }))}
                        onChange={(provider) =>
                            commit({
                                provider: provider === 'groq' ? 'groq' : 'local'
                            })
                        }
                    />
                </Field>
            </div>
            {settings.provider === 'groq' && (
                <div className="grid gap-3 sm:grid-cols-2">
                    <Field className="gap-1.5">
                        <FieldLabel htmlFor={id + '-key'}>
                            {label('api_key')}
                        </FieldLabel>
                        <div className="flex flex-wrap gap-2">
                            <SecretInput
                                id={id + '-key'}
                                className="min-w-24 flex-1"
                                maxLength={512}
                                value={keyValue}
                                placeholder={
                                    hasApiKey ? label('key_saved') : undefined
                                }
                                disabled={disabled}
                                onChange={(event) =>
                                    setKeyValue(event.currentTarget.value)
                                }
                            />
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={disabled || !keyValue.trim()}
                                onClick={async () => {
                                    if (
                                        await onSave(settings, {
                                            type: 'replace',
                                            value: keyValue.trim()
                                        })
                                    )
                                        setKeyValue('');
                                }}
                            >
                                {t('voice_tool.save_key')}
                            </Button>
                            {hasApiKey && (
                                <Button
                                    type="button"
                                    variant="ghost"
                                    size="sm"
                                    disabled={disabled}
                                    onClick={() =>
                                        void onSave(settings, {
                                            type: 'remove'
                                        })
                                    }
                                >
                                    {label('remove_key')}
                                </Button>
                            )}
                        </div>
                    </Field>
                    <Field className="gap-1.5">
                        <FieldLabel htmlFor={id + '-model'}>
                            {label('speech_model')}
                        </FieldLabel>
                        <Input
                            key={settings.speechModel}
                            id={id + '-model'}
                            defaultValue={settings.speechModel}
                            maxLength={128}
                            disabled={disabled}
                            onBlur={(event) => {
                                const speechModel =
                                    event.currentTarget.value.trim();
                                if (
                                    speechModel &&
                                    speechModel !== settings.speechModel
                                )
                                    commit({ speechModel });
                            }}
                        />
                    </Field>
                </div>
            )}
            {showAutoSend && (
                <Field orientation="horizontal" className="gap-2">
                    <Switch
                        id={id + '-send'}
                        checked={settings.autoSend}
                        disabled={disabled}
                        onCheckedChange={(autoSend) => commit({ autoSend })}
                    />
                    <FieldLabel htmlFor={id + '-send'}>
                        {label('auto_send')}
                    </FieldLabel>
                </Field>
            )}
            <p className="text-muted-foreground text-xs">
                {settings.provider === 'groq'
                    ? t('voice_tool.groq_usage')
                    : label('local_usage')}
            </p>
        </FieldGroup>
    );
}
