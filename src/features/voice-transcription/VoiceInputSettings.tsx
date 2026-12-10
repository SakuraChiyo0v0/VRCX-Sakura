import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';

import {
    type VoiceKeyUpdate,
    type VoiceSettings
} from '@/platform/tauri/bindings';
import { SecretInput } from '@/ui/secret-input';
import { Button } from '@/ui/shadcn/button';
import { Field, FieldGroup, FieldLabel } from '@/ui/shadcn/field';
import { Input } from '@/ui/shadcn/input';
import { Switch } from '@/ui/shadcn/switch';

import { VoiceSelect } from './VoiceSelect';

const scope = 'view.tools.chatbox.voice';

export function VoiceInputSettings({
    settings,
    hasApiKey,
    disabled,
    showAutoSend,
    onSave
}: {
    settings: VoiceSettings;
    hasApiKey: boolean;
    disabled: boolean;
    showAutoSend: boolean;
    onSave(settings: VoiceSettings, key?: VoiceKeyUpdate): Promise<boolean>;
}) {
    const { t } = useTranslation();
    const id = useId();
    const [keyValue, setKeyValue] = useState('');
    const label = (name: string) => t(scope + '.' + name);

    function commit(next: Partial<VoiceSettings>) {
        void onSave({ ...settings, ...next });
    }

    return (
        <FieldGroup className="gap-3">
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
