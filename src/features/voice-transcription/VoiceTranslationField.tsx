import { Settings2Icon } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';

import type {
    VoiceBaiduCredentials,
    VoiceTranslationProvider
} from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Field, FieldLabel } from '@/ui/shadcn/field';
import { Input } from '@/ui/shadcn/input';

import { VoiceSelect } from './VoiceSelect';

export function VoiceTranslationField({
    provider,
    baiduConfigured,
    disabled,
    onChange,
    onSaveBaidu
}: {
    provider: VoiceTranslationProvider;
    baiduConfigured: boolean;
    disabled: boolean;
    onChange(provider: VoiceTranslationProvider): void;
    onSaveBaidu(credentials: VoiceBaiduCredentials): Promise<boolean>;
}) {
    const { t } = useTranslation();
    const id = useId();
    const [editing, setEditing] = useState(false);
    const label = (key: string) => t('voice_tool.' + key);
    const showCredentials =
        editing || (provider === 'baidu' && !baiduConfigured);

    return (
        <div className="min-w-0 space-y-3">
            <div className="flex flex-wrap items-center gap-2">
                <FieldLabel htmlFor={id}>
                    {label('translation_provider')}
                </FieldLabel>
                <div className="w-48 max-w-full min-w-0">
                    <VoiceSelect
                        id={id}
                        value={editing ? 'baidu' : provider}
                        disabled={disabled}
                        items={[
                            {
                                value: 'microsoft',
                                label: label('provider_microsoft')
                            },
                            {
                                value: 'google',
                                label: label('provider_google')
                            },
                            { value: 'baidu', label: label('provider_baidu') }
                        ]}
                        onChange={(value) => {
                            if (value === 'baidu' && !baiduConfigured) {
                                setEditing(true);
                            } else if (
                                value === 'microsoft' ||
                                value === 'baidu' ||
                                value === 'google'
                            ) {
                                setEditing(false);
                                onChange(value);
                            }
                        }}
                    />
                </div>
                {provider === 'baidu' &&
                    baiduConfigured &&
                    !showCredentials && (
                        <Button
                            type="button"
                            size="icon-sm"
                            variant="ghost"
                            aria-label={label('configure_baidu')}
                            title={label('configure_baidu')}
                            disabled={disabled}
                            onClick={() => setEditing(true)}
                        >
                            <Settings2Icon />
                        </Button>
                    )}
            </div>
            {showCredentials && (
                <form
                    className="space-y-3 rounded-lg border p-3"
                    onSubmit={async (event) => {
                        event.preventDefault();
                        if (disabled) return;
                        const data = new FormData(event.currentTarget);
                        const saved = await onSaveBaidu({
                            appId: String(data.get('appId') ?? '').trim(),
                            secret: String(data.get('secret') ?? '').trim()
                        });
                        if (saved) setEditing(false);
                    }}
                >
                    <p className="text-muted-foreground text-xs">
                        {label('baidu_settings_hint')}
                    </p>
                    <Field>
                        <FieldLabel htmlFor={id + '-app-id'}>App ID</FieldLabel>
                        <Input
                            id={id + '-app-id'}
                            name="appId"
                            inputMode="numeric"
                            autoComplete="off"
                            maxLength={64}
                            required
                            disabled={disabled}
                        />
                    </Field>
                    <Field>
                        <FieldLabel htmlFor={id + '-secret'}>
                            {label('baidu_secret')}
                        </FieldLabel>
                        <Input
                            id={id + '-secret'}
                            name="secret"
                            type="password"
                            autoComplete="new-password"
                            maxLength={256}
                            required
                            disabled={disabled}
                        />
                    </Field>
                    <div className="flex flex-wrap gap-2">
                        <Button type="submit" size="sm" disabled={disabled}>
                            {label('save_baidu')}
                        </Button>
                        {editing && (
                            <Button
                                type="button"
                                size="sm"
                                variant="ghost"
                                disabled={disabled}
                                onClick={() => setEditing(false)}
                            >
                                {label('cancel_baidu')}
                            </Button>
                        )}
                    </div>
                </form>
            )}
        </div>
    );
}
