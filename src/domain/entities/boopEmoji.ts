import { findDefaultEmoji } from '@/shared/constants/vrchatDefaultEmojis';
import { isRecord } from '@/shared/utils/record';

const BOOP_EMOJI_KINDS = ['default', 'file', 'inventory'] as const;

type BoopEmojiKind = (typeof BOOP_EMOJI_KINDS)[number];

export type EmojiAnimation = {
    frames: number;
    framesOverTime: number;
    loopStyle: string;
};

export interface BoopEmojiChoice {
    kind: BoopEmojiKind;
    id: string;
    imageUrl: string;
    name: string;
    animation?: EmojiAnimation;
}

export function boopAnimation(value: unknown): BoopEmojiChoice['animation'] {
    if (!isRecord(value)) return;
    const frames = Number(value.frames ?? value.frameCount);
    if (!Number.isInteger(frames) || frames < 2 || frames > 64) return;
    const fps = Number(value.framesOverTime ?? value.framesPerSecond);
    return {
        frames,
        framesOverTime:
            Number.isFinite(fps) && fps > 0
                ? Math.min(64, Math.max(1, Math.round(fps)))
                : 15,
        loopStyle:
            String(value.loopStyle).toLowerCase() === 'pingpong'
                ? 'pingpong'
                : 'loop'
    };
}

export interface BoopEmojiSendParams {
    emojiId: string;
    inventoryItemId: string;
}

function isBoopEmojiKind(value: unknown): value is BoopEmojiKind {
    return (
        typeof value === 'string' &&
        BOOP_EMOJI_KINDS.some((kind) => kind === value)
    );
}

export function isSameBoopEmoji(
    left: BoopEmojiChoice | null,
    right: BoopEmojiChoice
): boolean {
    return left !== null && left.kind === right.kind && left.id === right.id;
}

export function toBoopEmojiSendParams(
    choice: BoopEmojiChoice | null
): BoopEmojiSendParams {
    if (!choice) {
        return { emojiId: '', inventoryItemId: '' };
    }
    if (choice.kind === 'inventory') {
        return { emojiId: '', inventoryItemId: choice.id };
    }
    const emojiId =
        choice.kind === 'default'
            ? (findDefaultEmoji(choice.id)?.id ?? choice.id)
            : choice.id;
    return { emojiId, inventoryItemId: '' };
}

export function parseBoopEmojiChoice(value: unknown): BoopEmojiChoice | null {
    if (!isRecord(value) || !isBoopEmojiKind(value.kind)) {
        return null;
    }
    const id = typeof value.id === 'string' ? value.id.trim() : '';
    if (!id) {
        return null;
    }
    if (value.kind === 'default') {
        const emoji = findDefaultEmoji(id);
        if (!emoji) {
            return null;
        }
        return {
            kind: 'default',
            id: emoji.id,
            imageUrl: emoji.previewUrl,
            name: emoji.name
        };
    }
    const imageUrl =
        typeof value.imageUrl === 'string' ? value.imageUrl.trim() : '';
    if (!imageUrl) {
        return null;
    }
    const animation = boopAnimation(value.animation);
    return {
        ...(animation ? { animation } : {}),
        kind: value.kind,
        id,
        imageUrl,
        name: typeof value.name === 'string' ? value.name : ''
    };
}
