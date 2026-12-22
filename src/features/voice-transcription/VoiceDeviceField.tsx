import { useQuery } from '@tanstack/react-query';
import { RefreshCwIcon } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';

import { commands } from '@/platform/tauri/bindings';
import { HintTooltip } from '@/ui/hint-tooltip';
import { Button } from '@/ui/shadcn/button';
import { Field, FieldLabel } from '@/ui/shadcn/field';

import { VoiceSelect } from './VoiceSelect';

const scope = 'view.tools.chatbox.voice';

export function VoiceDeviceField({
    selected,
    disabled,
    onChange
}: {
    selected: string | null | undefined;
    disabled: boolean;
    onChange(deviceId: string | null): void;
}) {
    const { t } = useTranslation();
    const label = (key: string) => t(scope + '.' + key);
    const id = useId();
    const devices = useQuery({
        queryKey: ['voice-chatbox', 'devices'],
        queryFn: () => commands.appVoiceChatboxDevices(),
        networkMode: 'always',
        retry: false,
        staleTime: 5_000,
        refetchOnWindowFocus: true
    });
    const inputs = devices.data ?? [];
    const selectedMissing = Boolean(
        devices.data &&
        selected &&
        !inputs.some((input) => input.id === selected)
    );
    const showPlaceholder =
        selected && !inputs.some((input) => input.id === selected);
    const issue = devices.isError
        ? 'device_read_failed'
        : selectedMissing
          ? 'selected_missing'
          : devices.data?.length === 0
            ? 'no_devices'
            : null;
    return (
        <Field className="w-auto min-w-0 gap-1">
            <div className="flex flex-wrap items-center gap-2">
                <FieldLabel htmlFor={id}>{label('microphone')}</FieldLabel>
                <div className="w-52 max-w-full min-w-0">
                    <VoiceSelect
                        id={id}
                        value={selected ?? ''}
                        disabled={disabled}
                        onOpen={() => void devices.refetch()}
                        onChange={(deviceId) => onChange(deviceId || null)}
                        items={[
                            { value: '', label: label('default_device') },
                            ...(showPlaceholder
                                ? [
                                      {
                                          value: selected,
                                          label: label('saved_device')
                                      }
                                  ]
                                : []),
                            ...inputs.map((device, index) => ({
                                value: device.id,
                                label:
                                    device.name ||
                                    t(scope + '.unnamed_device', {
                                        number: index + 1
                                    })
                            }))
                        ]}
                    />
                </div>
                <HintTooltip label={label('refresh_devices')}>
                    <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label={label('refresh_devices')}
                        disabled={disabled || devices.isFetching}
                        onClick={() => void devices.refetch()}
                    >
                        <RefreshCwIcon />
                    </Button>
                </HintTooltip>
            </div>
            {issue && (
                <p role="status" className="text-muted-foreground text-xs">
                    {label(issue)}
                </p>
            )}
        </Field>
    );
}
