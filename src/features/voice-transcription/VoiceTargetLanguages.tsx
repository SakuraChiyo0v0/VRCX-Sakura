import { Select as Primitive } from '@base-ui/react/select';
import { useTranslation } from 'react-i18next';

import { getLanguageName, languageCodes } from '@/localization/index';
import type { VoiceSettings } from '@/platform/tauri/bindings';
import { FieldLabel } from '@/ui/shadcn/field';
import {
    Select,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';

const maxTargets = 4;
const languages = languageCodes.map((value) => ({
    value,
    label: getLanguageName(value)
}));

export function VoiceTargetLanguages({
    id,
    settings,
    disabled,
    onChange
}: {
    id: string;
    settings: VoiceSettings;
    disabled: boolean;
    onChange(settings: Partial<VoiceSettings>): void;
}) {
    const { t } = useTranslation();
    const selected = [
        settings.targetLanguage ?? 'en',
        ...(settings.additionalTargetLanguages ?? [])
    ];
    return (
        <div className="flex min-w-0 flex-1 items-center gap-2">
            <FieldLabel htmlFor={id} className="shrink-0">
                {t('view.tools.chatbox.voice.target_language')}
            </FieldLabel>
            <Select
                multiple
                items={languages}
                value={selected}
                onOpenChange={(open, details) => {
                    if (open && disabled) details.cancel();
                }}
                onValueChange={(next, details) => {
                    if (disabled || !next.length || next.length > maxTargets) {
                        details.cancel();
                        return;
                    }
                    const [targetLanguage, ...additionalTargetLanguages] = next;
                    onChange({ targetLanguage, additionalTargetLanguages });
                }}
            >
                <SelectTrigger
                    id={id}
                    aria-disabled={disabled}
                    className="min-w-0 flex-1 py-1 data-[size=default]:h-auto data-[size=default]:min-h-8"
                >
                    <SelectValue className="min-w-0 flex-wrap">
                        {selected.map((language) => (
                            <span
                                className="bg-muted max-w-full truncate rounded-md px-1.5 text-xs leading-5"
                                key={language}
                            >
                                {getLanguageName(language)}
                            </span>
                        ))}
                    </SelectValue>
                    <span className="text-muted-foreground text-xs tabular-nums">
                        {selected.length}/{maxTargets}
                    </span>
                </SelectTrigger>
                <Primitive.Portal>
                    <Primitive.Positioner
                        sideOffset={4}
                        align="start"
                        alignItemWithTrigger={false}
                        collisionPadding={{
                            top: 40,
                            right: 8,
                            bottom: 8,
                            left: 8
                        }}
                        className="isolate z-50"
                    >
                        <Primitive.Popup className="bg-popover text-popover-foreground ring-stroke-subtle flex max-h-(--available-height) w-60 max-w-(--available-width) flex-col overflow-hidden rounded-lg p-1 shadow-md ring-1">
                            <p className="text-muted-foreground shrink-0 border-b px-2 py-1.5 text-xs">
                                {t('voice_tool.target_hint')}
                            </p>
                            <Primitive.List className="min-h-0 overflow-y-auto">
                                {languages.map(({ value, label }) => (
                                    <SelectItem
                                        key={value}
                                        value={value}
                                        disabled={
                                            selected.includes(value)
                                                ? selected.length === 1
                                                : selected.length >= maxTargets
                                        }
                                        className="data-highlighted:bg-accent"
                                    >
                                        {label}
                                    </SelectItem>
                                ))}
                            </Primitive.List>
                        </Primitive.Popup>
                    </Primitive.Positioner>
                </Primitive.Portal>
            </Select>
        </div>
    );
}
