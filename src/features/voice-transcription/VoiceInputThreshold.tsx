import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';

import type { VoiceSettings } from '@/platform/tauri/bindings';
import { Checkbox } from '@/ui/shadcn/checkbox';
import { FieldLabel } from '@/ui/shadcn/field';
import { Slider } from '@/ui/shadcn/slider';

const minDb = -70;
const maxDb = -10;

function position(db: number) {
    return ((db - minDb) / (maxDb - minDb)) * 100 + '%';
}

export function VoiceInputThreshold({
    settings,
    level,
    disabled,
    onChange
}: {
    settings: VoiceSettings;
    level: number | null;
    disabled: boolean;
    onChange(settings: Partial<VoiceSettings>): void;
}) {
    const { t } = useTranslation();
    const id = useId();
    const [draft, setDraft] = useState<number | null>(null);
    const enabled = settings.inputThresholdEnabled ?? false;
    const threshold = draft ?? settings.inputThresholdDb ?? -40;
    const meter =
        level == null ? null : Math.max(minDb, Math.min(maxDb, level));

    return (
        <div className="flex flex-col gap-1.5">
            <div className="grid w-full max-w-xl grid-cols-[fit-content(45%)_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2 text-xs tabular-nums">
                <FieldLabel htmlFor={id} className="rounded-sm">
                    <Checkbox
                        id={id}
                        checked={enabled}
                        disabled={disabled}
                        aria-describedby={id + '-hint'}
                        onCheckedChange={(checked) =>
                            onChange({ inputThresholdEnabled: checked })
                        }
                    />
                    <span id={id + '-label'}>
                        {t('voice_tool.input_threshold')}
                    </span>
                </FieldLabel>
                <Slider
                    aria-labelledby={id + '-label'}
                    aria-disabled={disabled || !enabled}
                    thumbAlignment="center"
                    min={minDb}
                    max={maxDb}
                    step={1}
                    value={[threshold]}
                    disabled={!enabled}
                    onValueChange={(value, details) => {
                        // Native disabling on every save would drop keyboard focus.
                        if (disabled) return details.cancel();
                        setDraft(Array.isArray(value) ? value[0] : value);
                    }}
                    onValueCommitted={(value) => {
                        setDraft(null);
                        if (disabled) return;
                        onChange({
                            inputThresholdDb: Array.isArray(value)
                                ? value[0]
                                : value
                        });
                    }}
                />
                <span className="text-muted-foreground text-right">
                    {threshold} dBFS
                </span>
                {level != null && meter != null && (
                    <>
                        <span className="text-muted-foreground">
                            {t('voice_tool.input_level')}
                        </span>
                        <div
                            role="meter"
                            aria-label={t('voice_tool.input_level')}
                            aria-valuemin={minDb}
                            aria-valuemax={maxDb}
                            aria-valuenow={meter}
                            aria-valuetext={level + ' dBFS'}
                            className="bg-muted relative h-1.5 rounded-full"
                        >
                            <div
                                className={
                                    'h-full rounded-full transition-[width] motion-reduce:transition-none ' +
                                    (enabled && level < threshold
                                        ? 'bg-muted-foreground/60'
                                        : 'bg-primary')
                                }
                                style={{ width: position(meter) }}
                            />
                            {enabled && (
                                <span
                                    className="bg-foreground ring-background absolute -inset-y-0.5 w-px ring-1"
                                    style={{ left: position(threshold) }}
                                />
                            )}
                        </div>
                        <span className="text-muted-foreground text-right">
                            {level} dBFS
                        </span>
                    </>
                )}
            </div>
            <p id={id + '-hint'} className="text-muted-foreground text-xs">
                {t('voice_tool.input_threshold_hint')}
            </p>
        </div>
    );
}
