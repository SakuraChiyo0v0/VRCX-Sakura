import { Select as Primitive } from '@base-ui/react/select';

import {
    Select,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';

export type VoiceOption = { value: string; label: string };

export function VoiceSelect({
    id,
    value,
    items,
    onChange,
    onOpen,
    disabled
}: {
    id: string;
    value: string;
    items: VoiceOption[];
    onChange(value: string): void;
    onOpen?(): void;
    disabled?: boolean;
}) {
    return (
        <Select
            items={items}
            value={value}
            disabled={disabled}
            onOpenChange={(open) => {
                if (open) onOpen?.();
            }}
            onValueChange={(next) => {
                if (next !== null) onChange(next);
            }}
        >
            <SelectTrigger id={id} className="w-full min-w-0">
                <SelectValue />
            </SelectTrigger>
            <Primitive.Portal>
                <Primitive.Positioner
                    sideOffset={4}
                    align="start"
                    alignItemWithTrigger={false}
                    collisionPadding={{ top: 40, right: 8, bottom: 8, left: 8 }}
                    className="isolate z-50"
                >
                    <Primitive.Popup className="bg-popover text-popover-foreground ring-stroke-subtle max-h-(--available-height) w-(--anchor-width) min-w-36 overflow-x-hidden overflow-y-auto rounded-lg p-1 shadow-md ring-1">
                        <Primitive.List>
                            {items.map((item) => (
                                <SelectItem
                                    key={item.value}
                                    value={item.value}
                                    className="data-highlighted:bg-accent overflow-hidden"
                                >
                                    {item.label}
                                </SelectItem>
                            ))}
                        </Primitive.List>
                    </Primitive.Popup>
                </Primitive.Positioner>
            </Primitive.Portal>
        </Select>
    );
}
