import { useQuery } from '@tanstack/react-query';
import { RefreshCwIcon } from 'lucide-react';
import { useId, useState, type FormEvent, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import {
    commands,
    type VoiceKeyUpdate,
    type VoiceLanguage,
    type VoiceSettings,
    type VoiceSnapshot
} from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';
import { Switch } from '@/ui/shadcn/switch';

const scope = 'view.tools.chatbox.voice';
const languages = ['chinese', 'japanese', 'english'] as const;
const selectClass =
    'border-input bg-background focus-visible:ring-ring h-8 w-full min-w-0 rounded-lg border px-2 text-sm focus-visible:ring-2 focus-visible:outline-none';

export function voiceErrorLabel(error: unknown) {
    const code =
        typeof error === 'string' && /^[a-z_]+$/.test(error)
            ? error
            : 'request_failed';
    return `${scope}.issue.${code}`;
}

function Field({ name, children }: { name: string; children: ReactNode }) {
    return (
        <label className="grid min-w-0 gap-1.5 text-sm font-medium">
            {name}
            {children}
        </label>
    );
}

function Toggle({
    checked,
    onChange,
    children
}: {
    checked: boolean;
    onChange(checked: boolean): void;
    children: ReactNode;
}) {
    return (
        <label className="flex items-center justify-between gap-3 text-sm">
            {children}
            <Switch checked={checked} onCheckedChange={onChange} />
        </label>
    );
}

export function VoiceChatboxSettings({
    snapshot,
    open,
    enableRequested,
    busy,
    onSave,
    onCancelEnable
}: {
    snapshot: VoiceSnapshot;
    open: boolean;
    enableRequested: boolean;
    busy: boolean;
    onSave(settings: VoiceSettings, key: VoiceKeyUpdate): Promise<boolean>;
    onCancelEnable(): void;
}) {
    const { t } = useTranslation();
    const deviceStatusId = useId();
    const devices = useQuery({
        queryKey: ['voice-chatbox', 'devices'],
        queryFn: commands.appVoiceChatboxDevices,
        enabled: open,
        retry: false,
        refetchOnWindowFocus: false,
        gcTime: 0
    });
    const [draft, setDraft] = useState<Partial<VoiceSettings>>({});
    const [keyValue, setKeyValue] = useState('');
    const [removeKey, setRemoveKey] = useState(false);
    const settings = { ...snapshot.settings, ...draft };
    const selected = settings.deviceId;
    const inputs = devices.data ?? [];
    const missingSelection =
        selected && !inputs.some((device) => device.id === selected);
    const label = (name: string) => t(`${scope}.${name}`);

    function update(patch: Partial<VoiceSettings>) {
        setDraft((previous) => ({ ...previous, ...patch }));
    }

    async function submit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        const value = keyValue.trim();
        if (enableRequested && !value) return;
        const key: VoiceKeyUpdate = removeKey
            ? { type: 'remove' }
            : value
              ? { type: 'replace', value }
              : { type: 'keep' };
        if (
            await onSave(
                {
                    ...settings,
                    enabled: !removeKey && (enableRequested || settings.enabled)
                },
                key
            )
        ) {
            setKeyValue('');
            setRemoveKey(false);
            setDraft({});
        }
    }

    return (
        <form
            className="flex flex-col gap-3"
            onSubmit={(event) => void submit(event)}
        >
            <fieldset disabled={busy} className="flex min-w-0 flex-col gap-3">
                <div className="flex flex-col gap-1.5">
                    <div className="flex items-end gap-2">
                        <div className="min-w-0 flex-1">
                            <Field name={label('microphone')}>
                                <select
                                    className={selectClass}
                                    aria-describedby={deviceStatusId}
                                    value={selected ?? ''}
                                    onChange={(event) =>
                                        update({
                                            deviceId: event.target.value || null
                                        })
                                    }
                                >
                                    <option value="">
                                        {label('default_device')}
                                    </option>
                                    {missingSelection && (
                                        <option value={selected}>
                                            {label('saved_device')}
                                        </option>
                                    )}
                                    {inputs.map((device, index) => (
                                        <option
                                            key={device.id}
                                            value={device.id}
                                        >
                                            {device.name ||
                                                t(`${scope}.unnamed_device`, {
                                                    number: index + 1
                                                })}
                                        </option>
                                    ))}
                                </select>
                            </Field>
                        </div>
                        <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            disabled={devices.isFetching}
                            onClick={() => void devices.refetch()}
                        >
                            <RefreshCwIcon aria-hidden="true" />
                            {label('refresh_devices')}
                        </Button>
                    </div>
                    <p
                        className="text-muted-foreground text-xs"
                        id={deviceStatusId}
                        role="status"
                    >
                        {devices.isFetching
                            ? label('loading_devices')
                            : devices.isError
                              ? label('device_read_failed')
                              : inputs.length === 0
                                ? label('no_devices')
                                : missingSelection
                                  ? label('selected_missing')
                                  : t(`${scope}.device_count`, {
                                        count: inputs.length
                                    })}
                    </p>
                </div>
                <Field name={label('shortcut')}>
                    <Input
                        value={settings.shortcut}
                        maxLength={64}
                        placeholder="Ctrl+Shift+F9"
                        onChange={(event) =>
                            update({ shortcut: event.target.value })
                        }
                        required
                    />
                </Field>
                <Field name={label('source_language')}>
                    <select
                        className={selectClass}
                        value={settings.sourceLanguage}
                        onChange={(event) =>
                            update({
                                sourceLanguage: event.target
                                    .value as VoiceLanguage
                            })
                        }
                    >
                        {(['auto', ...languages] as const).map((language) => (
                            <option key={language} value={language}>
                                {label(`language.${language}`)}
                            </option>
                        ))}
                    </select>
                </Field>
                <Toggle
                    checked={settings.translate ?? false}
                    onChange={(translate) => update({ translate })}
                >
                    {label('translate')}
                </Toggle>
                {settings.translate && (
                    <Field name={label('target_language')}>
                        <select
                            className={selectClass}
                            value={settings.targetLanguage}
                            onChange={(event) =>
                                update({
                                    targetLanguage: event.target
                                        .value as VoiceLanguage
                                })
                            }
                        >
                            {languages.map((language) => (
                                <option key={language} value={language}>
                                    {label(`language.${language}`)}
                                </option>
                            ))}
                        </select>
                    </Field>
                )}
                <Toggle
                    checked={settings.autoSend ?? false}
                    onChange={(autoSend) => update({ autoSend })}
                >
                    {label('auto_send')}
                </Toggle>
                <details
                    key={snapshot.hasApiKey ? 'configured' : 'setup'}
                    open={!snapshot.hasApiKey || enableRequested || undefined}
                    className="border-stroke-subtle space-y-2 border-t pt-3"
                >
                    <summary className="cursor-pointer text-sm font-medium">
                        {label('provider')}
                    </summary>
                    <p className="text-muted-foreground text-xs">
                        {label('cloud_usage')}
                    </p>
                    <Field name={label('api_key')}>
                        <Input
                            type="password"
                            autoComplete="off"
                            maxLength={512}
                            value={keyValue}
                            placeholder={
                                snapshot.hasApiKey
                                    ? label('key_saved')
                                    : undefined
                            }
                            disabled={removeKey}
                            required={enableRequested}
                            onChange={(event) =>
                                setKeyValue(event.target.value)
                            }
                        />
                    </Field>
                    {snapshot.hasApiKey && !enableRequested && (
                        <Toggle
                            checked={removeKey}
                            onChange={(remove) => {
                                setRemoveKey(remove);
                                if (remove) setKeyValue('');
                            }}
                        >
                            {label('remove_key')}
                        </Toggle>
                    )}
                    <Field name={label('speech_model')}>
                        <Input
                            value={settings.speechModel}
                            maxLength={128}
                            onChange={(event) =>
                                update({ speechModel: event.target.value })
                            }
                            required
                        />
                    </Field>
                    {settings.translate && (
                        <Field name={label('translation_model')}>
                            <Input
                                value={settings.translationModel}
                                maxLength={128}
                                onChange={(event) =>
                                    update({
                                        translationModel: event.target.value
                                    })
                                }
                                required
                            />
                        </Field>
                    )}
                </details>
            </fieldset>
            <div className="flex justify-end gap-2">
                {enableRequested && (
                    <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={onCancelEnable}
                    >
                        {t('common.actions.cancel')}
                    </Button>
                )}
                <Button
                    type="submit"
                    size="sm"
                    disabled={
                        busy ||
                        (enableRequested
                            ? !keyValue.trim()
                            : !Object.keys(draft).length &&
                              !keyValue.trim() &&
                              !removeKey)
                    }
                >
                    {enableRequested
                        ? label('save_and_enable')
                        : t('common.actions.save')}
                </Button>
            </div>
        </form>
    );
}
