import { useState, type FormEvent, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import {
    commands,
    type VoiceDevice,
    type VoiceKeyUpdate,
    type VoiceLanguage,
    type VoiceSettings,
    type VoiceSnapshot
} from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';

const scope = 'view.tools.chatbox.voice';
const languages = ['chinese', 'japanese', 'english'] as const;
const selectClass =
    'border-input bg-background h-9 w-full rounded-md border px-2 text-sm';

export function voiceErrorLabel(error: unknown) {
    const code = typeof error === 'string' ? error : 'service_unavailable';
    return `${scope}.issue.${code}`;
}

function Field({ name, children }: { name: string; children: ReactNode }) {
    return (
        <label className="grid gap-1.5 text-sm font-medium">
            {name}
            {children}
        </label>
    );
}

function OptionCheckbox({
    checked,
    onChange,
    children
}: {
    checked: boolean;
    onChange(checked: boolean): void;
    children: ReactNode;
}) {
    return (
        <label className="flex items-center gap-2 text-sm">
            <input
                type="checkbox"
                checked={checked}
                onChange={(event) => onChange(event.target.checked)}
            />
            {children}
        </label>
    );
}

export function VoiceChatboxSettings({
    snapshot,
    onSaved
}: {
    snapshot: VoiceSnapshot;
    onSaved(): Promise<void>;
}) {
    const { t } = useTranslation();
    const [draft, setDraft] = useState<VoiceSettings | null>(null);
    const [devices, setDevices] = useState<VoiceDevice[]>([]);
    const [keyValue, setKeyValue] = useState('');
    const [removeKey, setRemoveKey] = useState(false);
    const [busy, setBusy] = useState(false);
    const [issue, setIssue] = useState<string | null>(null);
    const settings = draft ?? snapshot.settings;
    const selected = settings.deviceId;
    const showSelected =
        selected && !devices.some((device) => device.id === selected);
    const label = (name: string) => t(`${scope}.${name}`);

    function update(patch: Partial<VoiceSettings>) {
        setDraft((previous) => ({
            ...(previous ?? snapshot.settings),
            ...patch
        }));
        setIssue(null);
    }

    async function run(action: () => Promise<void>) {
        setBusy(true);
        setIssue(null);
        try {
            await action();
        } catch (error) {
            setIssue(voiceErrorLabel(error));
        } finally {
            setBusy(false);
        }
    }

    function save(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        const key: VoiceKeyUpdate = removeKey
            ? { type: 'remove' }
            : keyValue.trim()
              ? { type: 'replace', value: keyValue.trim() }
              : { type: 'keep' };
        void run(async () => {
            await commands.appVoiceChatboxSave(settings, key);
            setKeyValue('');
            setRemoveKey(false);
            await onSaved();
            setDraft(null);
        });
    }

    return (
        <form className="space-y-3" onSubmit={save}>
            <fieldset className="space-y-3" disabled={busy}>
                <OptionCheckbox
                    checked={settings.enabled ?? false}
                    onChange={(enabled) => update({ enabled })}
                >
                    {label('enabled')}
                </OptionCheckbox>
                <p className="text-muted-foreground text-xs">
                    {label('cloud_usage')}
                </p>
                <div className="grid gap-3 sm:grid-cols-2">
                    <Field name={label('microphone')}>
                        <select
                            className={selectClass}
                            value={selected ?? ''}
                            onChange={(event) =>
                                update({ deviceId: event.target.value || null })
                            }
                        >
                            <option value="">{label('default_device')}</option>
                            {showSelected && (
                                <option value={selected}>
                                    {label('saved_device')}
                                </option>
                            )}
                            {devices.map((device) => (
                                <option key={device.id} value={device.id}>
                                    {device.name}
                                </option>
                            ))}
                        </select>
                    </Field>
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
                            {(['auto', ...languages] as const).map(
                                (language) => (
                                    <option key={language} value={language}>
                                        {label(`language.${language}`)}
                                    </option>
                                )
                            )}
                        </select>
                    </Field>
                    <Field name={label('target_language')}>
                        <select
                            className={selectClass}
                            value={settings.targetLanguage}
                            disabled={!settings.translate}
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
                </div>
                <div className="flex flex-wrap items-center gap-3">
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() =>
                            void run(async () =>
                                setDevices(
                                    await commands.appVoiceChatboxDevices()
                                )
                            )
                        }
                    >
                        {label('refresh_devices')}
                    </Button>
                    <OptionCheckbox
                        checked={settings.translate ?? false}
                        onChange={(translate) => update({ translate })}
                    >
                        {label('translate')}
                    </OptionCheckbox>
                    <OptionCheckbox
                        checked={settings.autoSend ?? false}
                        onChange={(autoSend) => update({ autoSend })}
                    >
                        {label('auto_send')}
                    </OptionCheckbox>
                </div>
                <details
                    open={!snapshot.hasApiKey || undefined}
                    className="space-y-3"
                >
                    <summary className="cursor-pointer text-sm font-medium">
                        {label('provider')}
                    </summary>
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
                            onChange={(event) =>
                                setKeyValue(event.target.value)
                            }
                        />
                    </Field>
                    {snapshot.hasApiKey && (
                        <OptionCheckbox
                            checked={removeKey}
                            onChange={(remove) => {
                                setRemoveKey(remove);
                                if (remove) {
                                    setKeyValue('');
                                    update({ enabled: false });
                                }
                            }}
                        >
                            {label('remove_key')}
                        </OptionCheckbox>
                    )}
                    <div className="grid gap-3 sm:grid-cols-2">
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
                    </div>
                </details>
            </fieldset>
            <Button
                type="submit"
                size="sm"
                disabled={busy || (!draft && !keyValue && !removeKey)}
            >
                {t('common.action.save')}
            </Button>
            {issue && (
                <p className="text-destructive text-sm" role="status">
                    {t(issue)}
                </p>
            )}
        </form>
    );
}
