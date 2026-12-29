import { useQuery } from '@tanstack/react-query';
import { BanIcon, CheckIcon, ImageIcon, RefreshCcwIcon } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useNavigate } from 'react-router';

import { FadeInImage } from '@/components/media/FadeInImage';
import { toFullSizeImageUrl } from '@/components/media/fullscreenImageViewerUtils';
import { GalleryEmojiImage } from '@/components/media/GalleryEmojiImage';
import { useEmojiPreview } from '@/components/media/useEmojiPreview';
import { TileShell } from '@/components/tile/TileShell';
import {
    boopAnimation,
    isSameBoopEmoji,
    type BoopEmojiChoice
} from '@/domain/entities/boopEmoji';
import {
    resolveInventoryImageUrl,
    resolveInventoryName
} from '@/domain/entities/inventory';
import { queryKeys } from '@/lib/entityQueryCache';
import { userFacingErrorMessage } from '@/lib/errorDisplay';
import { queryClient } from '@/lib/queryClient';
import { cn } from '@/lib/utils';
import { isTauri } from '@/platform/tauri/assets';
import vrchatMediaRepository, {
    type InventoryItemRecord
} from '@/repositories/vrchatMediaRepository';
import { getRecentBoopEmojis } from '@/services/boopRecentService';
import {
    convertFileUrlToImageUrl,
    defaultBoopPreviewSrc
} from '@/services/entityMediaService';
import {
    createUgcThumbnailRequest,
    lookupUgcThumbnail,
    refreshUgcThumbnail
} from '@/services/ugcThumbnailService';
import {
    TILE_CHECK,
    TILE_CHECK_ANCHOR,
    TILE_MOTION_STANDALONE
} from '@/shared/constants/selectableTile';
import { vrchatDefaultEmojis } from '@/shared/constants/vrchatDefaultEmojis';
import { isRecord } from '@/shared/utils/record';
import { useRuntimeStore } from '@/state/runtimeStore';
import { HintTooltip } from '@/ui/hint-tooltip';
import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import { Spinner } from '@/ui/shadcn/spinner';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/ui/shadcn/tabs';

const EMOJI_SOURCES = ['recent', 'default', 'custom', 'inventory'] as const;

type EmojiSource = (typeof EMOJI_SOURCES)[number];

type BoopEmojiDialogProps = {
    open: boolean;
    preloadCustom?: boolean;
    isLocalUserVrcPlusSupporter?: boolean;
    targetLabel?: string;
    sendDisabled?: boolean;
    onOpenChange: (open: boolean) => void;
    onSend: (choice: BoopEmojiChoice | null) => void | Promise<void>;
};

const defaultEmojiChoices: readonly BoopEmojiChoice[] = vrchatDefaultEmojis.map(
    (emoji) => ({
        kind: 'default',
        id: emoji.id,
        imageUrl: emoji.previewUrl,
        name: emoji.name
    })
);

function emojiPreviewSrc(choice: BoopEmojiChoice, retry: number): string {
    return choice.kind === 'default'
        ? defaultBoopPreviewSrc(choice.id, choice.imageUrl, retry)
        : choice.imageUrl;
}

function isEmojiSource(value: string): value is EmojiSource {
    return EMOJI_SOURCES.some((source) => source === value);
}

function getString(record: Record<string, unknown>, key: string): string {
    const value = record[key];
    return typeof value === 'string' ? value : '';
}

function getFileImageUrl(file: Record<string, unknown>): string {
    const versions = Array.isArray(file.versions) ? file.versions : [];
    const version = versions.at(-1);
    const versionFile =
        isRecord(version) && isRecord(version.file) ? version.file : {};
    const url =
        getString(versionFile, 'url') ||
        getString(file, 'url') ||
        getString(file, 'imageUrl');
    return url
        ? convertFileUrlToImageUrl(url, boopAnimation(file) ? 1024 : 128)
        : '';
}

function normalizeCustomEmoji(
    file: Record<string, unknown>
): BoopEmojiChoice | null {
    const id = getString(file, 'id');
    const imageUrl = getFileImageUrl(file);
    if (!id || !imageUrl) {
        return null;
    }
    const animation = boopAnimation(file);
    return {
        kind: 'file',
        id,
        imageUrl,
        name: '',
        ...(animation ? { animation } : {})
    };
}

function normalizeInventoryEmoji(
    item: InventoryItemRecord
): BoopEmojiChoice | null {
    const imageUrl = resolveInventoryImageUrl(item);
    if (!item.id || !imageUrl || !item.metadata?.fileId) {
        return null;
    }
    const animation = boopAnimation(item.metadata);
    return {
        ...(animation ? { animation } : {}),
        kind: 'inventory',
        id: item.id,
        imageUrl: convertFileUrlToImageUrl(imageUrl, animation ? 1024 : 128),
        name: resolveInventoryName(item)
    };
}

async function fetchCustomEmojis(): Promise<BoopEmojiChoice[]> {
    const { json } = await vrchatMediaRepository.getFileList({
        n: 100,
        tag: 'emoji'
    });
    return Array.isArray(json)
        ? [...json]
              .reverse()
              .map(normalizeCustomEmoji)
              .filter((emoji) => emoji !== null)
        : [];
}

async function fetchInventoryEmojis(): Promise<BoopEmojiChoice[]> {
    const { items } = await vrchatMediaRepository.collectInventoryItems({
        types: ['emoji'],
        notFlags: ['ugc'],
        archived: false
    });
    return items.map(normalizeInventoryEmoji).filter((emoji) => emoji !== null);
}

const rowLoaders = {
    recent: getRecentBoopEmojis,
    custom: fetchCustomEmojis,
    inventory: fetchInventoryEmojis
};
const emptyRows: BoopEmojiChoice[] = [];

function rowQuery(
    source: keyof typeof rowLoaders,
    accountId: string | null,
    endpoint: string
) {
    return {
        queryKey: queryKeys.boopEmojiRows(source, {
            userId: accountId,
            endpoint
        }),
        queryFn: rowLoaders[source],
        staleTime: source === 'recent' ? 0 : 120_000,
        gcTime: 10 * 60_000,
        retry: false,
        refetchOnWindowFocus: false
    };
}

function useEmojiRows(
    source: keyof typeof rowLoaders,
    enabled: boolean,
    preload = false
) {
    const { t } = useTranslation();
    const accountId = useRuntimeStore((state) => state.auth.currentUserId);
    const endpoint = useRuntimeStore((state) => state.auth.currentUserEndpoint);
    const query = useQuery(
        { ...rowQuery(source, accountId, endpoint), enabled },
        queryClient
    );
    const rows = query.data ?? emptyRows;

    useEffect(() => {
        if (!preload || !accountId || !isTauri()) return;
        const timer = window.setTimeout(() => {
            void queryClient.prefetchQuery(
                rowQuery(source, accountId, endpoint)
            );
        }, 8_000);
        return () => window.clearTimeout(timer);
    }, [preload, accountId, endpoint, source]);

    useEffect(() => {
        if (!preload || !accountId || !isTauri() || !rows.length) return;
        let stopped = false;
        const queue = rows.slice(0, 18);
        async function worker(user: string) {
            while (!stopped) {
                const row = queue.shift();
                if (!row) return;
                // Match GalleryEmojiImage's original sprite sheet and the
                // static tile's entity-specific thumbnail exactly.
                const request = createUgcThumbnailRequest(
                    row.animation
                        ? toFullSizeImageUrl(row.imageUrl)
                        : row.imageUrl,
                    user,
                    endpoint,
                    row.animation ? '' : `${row.kind}:${row.id}`
                );
                if (!request) continue;
                const cached = await lookupUgcThumbnail(request);
                if (stopped) return;
                await refreshUgcThumbnail(request, cached, false);
            }
        }
        void Promise.all([worker(accountId), worker(accountId)]).catch(() => {
            // Visible tiles still perform their normal lookup on demand.
        });
        return () => {
            stopped = true;
        };
    }, [preload, accountId, endpoint, rows]);

    return {
        rows,
        loading: query.isLoading,
        fetching: query.isFetching,
        error:
            enabled && query.error
                ? userFacingErrorMessage(
                      query.error,
                      t('dialog.boop_dialog.failed_to_load_emojis')
                  )
                : '',
        load: () => void query.refetch({ cancelRefetch: false })
    };
}

function EmojiChoice({
    animation: knownAnimation,
    imageUrl: sourceUrl,
    lookup = false,
    ugcKey,
    icon,
    label,
    imageOnly = false,
    selected,
    disabled,
    onClick
}: {
    animation?: BoopEmojiChoice['animation'];
    lookup?: boolean;
    imageUrl?: string;
    ugcKey?: string;
    icon?: ReactNode;
    label: string;
    imageOnly?: boolean;
    selected: boolean;
    disabled: boolean;
    onClick: (animation?: BoopEmojiChoice['animation']) => void;
}) {
    const { imageUrl, animation } = useEmojiPreview(
        sourceUrl ?? '',
        knownAnimation,
        lookup
    );
    return (
        <TileShell
            selected={selected}
            className={cn(
                'focus-visible:border-ring focus-visible:ring-ring/50 flex flex-col items-center gap-2 bg-clip-padding p-2.5 text-center outline-none select-none focus-visible:ring-3 disabled:pointer-events-none disabled:opacity-50',
                TILE_MOTION_STANDALONE,
                imageOnly && 'aspect-square justify-center p-3'
            )}
            render={
                <button
                    type="button"
                    aria-label={label}
                    aria-pressed={selected}
                    disabled={disabled}
                    onClick={() => onClick(animation)}
                />
            }
        >
            {selected ? (
                <span className={cn(TILE_CHECK, TILE_CHECK_ANCHOR)}>
                    <CheckIcon className="size-3" aria-hidden="true" />
                </span>
            ) : null}
            <span
                className={cn(
                    'flex items-center justify-center',
                    imageOnly ? 'size-full' : 'size-16'
                )}
            >
                {icon ??
                    (animation && imageUrl ? (
                        <GalleryEmojiImage
                            file={animation}
                            imageUrl={imageUrl}
                            alt={label}
                            className="size-full bg-transparent"
                        />
                    ) : (
                        <FadeInImage
                            key={ugcKey || imageUrl}
                            src={imageUrl}
                            ugcThumbnail={ugcKey ? { key: ugcKey } : undefined}
                            alt=""
                            loading="lazy"
                            decoding="async"
                            className={cn(
                                'object-contain',
                                imageOnly
                                    ? 'max-h-full max-w-full'
                                    : 'max-h-16 max-w-16'
                            )}
                            fallback={
                                <ImageIcon
                                    className="text-muted-foreground size-8"
                                    aria-hidden="true"
                                />
                            }
                        />
                    ))}
            </span>
            {imageOnly ? null : (
                <span className="w-full truncate text-xs font-medium">
                    {label}
                </span>
            )}
        </TileShell>
    );
}

function EmojiChoiceGrid({
    source,
    rows,
    selected,
    disabled,
    loading = false,
    previewRetry = 0,
    emptyLabel,
    onSelect,
    onSelectNone
}: {
    source: EmojiSource;
    rows: readonly BoopEmojiChoice[];
    selected: BoopEmojiChoice | null;
    disabled: boolean;
    loading?: boolean;
    previewRetry?: number;
    emptyLabel: string;
    onSelect: (choice: BoopEmojiChoice) => void;
    onSelectNone?: () => void;
}) {
    const { t } = useTranslation();
    return (
        <TabsContent
            value={source}
            className="bg-muted/20 max-h-[48vh] min-h-0 overflow-y-auto rounded-xl border p-2"
        >
            {loading ? (
                <div className="text-muted-foreground flex h-28 items-center justify-center gap-2 text-sm">
                    <Spinner className="size-4" />
                    {t('view.notification.loading.loading_emojis')}
                </div>
            ) : rows.length ? (
                <div className="grid grid-cols-[repeat(auto-fill,minmax(96px,1fr))] gap-2">
                    {onSelectNone ? (
                        <EmojiChoice
                            label={t('dialog.gallery_select.none')}
                            imageOnly
                            selected={selected === null}
                            disabled={disabled}
                            onClick={onSelectNone}
                            icon={
                                <span className="border-muted-foreground/50 text-muted-foreground flex size-12 items-center justify-center rounded-full border-2 border-dashed">
                                    <BanIcon
                                        className="size-5"
                                        aria-hidden="true"
                                    />
                                </span>
                            }
                        />
                    ) : null}
                    {rows.map((choice) => (
                        <EmojiChoice
                            key={`${choice.kind}:${choice.id}`}
                            animation={choice.animation}
                            lookup={
                                choice.kind === 'inventory' ||
                                (source === 'recent' && choice.kind === 'file')
                            }
                            imageUrl={emojiPreviewSrc(choice, previewRetry)}
                            ugcKey={
                                choice.kind === 'default'
                                    ? undefined
                                    : `${choice.kind}:${choice.id}`
                            }
                            label={
                                choice.name || t('dialog.gallery_icons.emoji')
                            }
                            imageOnly={!choice.name}
                            selected={isSameBoopEmoji(selected, choice)}
                            disabled={disabled}
                            onClick={(animation) =>
                                onSelect(
                                    animation
                                        ? { ...choice, animation }
                                        : choice
                                )
                            }
                        />
                    ))}
                </div>
            ) : (
                <div className="text-muted-foreground flex h-28 items-center justify-center text-sm">
                    {emptyLabel}
                </div>
            )}
        </TabsContent>
    );
}

const tabTriggerClassName = 'min-w-28 flex-none px-3';

export function BoopEmojiDialog({
    open,
    preloadCustom = false,
    isLocalUserVrcPlusSupporter = false,
    targetLabel = '',
    sendDisabled = false,
    onOpenChange,
    onSend
}: BoopEmojiDialogProps) {
    const { t } = useTranslation();
    const navigate = useNavigate();
    const [choice, setChoice] = useState<BoopEmojiChoice | null>(null);
    const [emojiSource, setEmojiSource] = useState<EmojiSource>('default');
    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState('');
    const [previewRetry, setPreviewRetry] = useState(0);
    const recent = useEmojiRows('recent', open);
    const custom = useEmojiRows(
        'custom',
        open && isLocalUserVrcPlusSupporter,
        preloadCustom && isLocalUserVrcPlusSupporter
    );
    const inventory = useEmojiRows('inventory', open);
    const recentChoices = recent.rows.map((saved) => {
        if (saved.kind === 'default') return saved;
        const source = saved.kind === 'file' ? custom : inventory;
        const current = source.rows.find((row) => isSameBoopEmoji(row, saved));
        if (current) return current;
        // Old records lack frame metadata. Do not flash the whole sheet
        // while the corresponding collection is still being loaded.
        return source.loading && !saved.animation
            ? { ...saved, imageUrl: '' }
            : saved;
    });

    useEffect(() => {
        if (open) {
            setChoice(null);
            setSendError('');
        } else {
            setPreviewRetry(0);
        }
    }, [open]);

    useEffect(() => {
        setEmojiSource((current) =>
            recent.rows.length
                ? 'recent'
                : current === 'recent'
                  ? 'default'
                  : current
        );
    }, [recent.rows]);

    const error = sendError || custom.error || inventory.error;
    const refreshable =
        emojiSource === 'custom'
            ? custom
            : emojiSource === 'inventory'
              ? inventory
              : null;
    const canRetryPreviews =
        isTauri() &&
        (emojiSource === 'default' ||
            (emojiSource === 'recent' &&
                recent.rows.some((emoji) => emoji.kind === 'default')));

    function toggleChoice(next: BoopEmojiChoice) {
        setChoice((current) => (isSameBoopEmoji(current, next) ? null : next));
    }

    async function handleSend() {
        if (sendDisabled || sending) {
            return;
        }
        setSending(true);
        setSendError('');
        try {
            await onSend(choice);
            onOpenChange(false);
        } catch (nextError) {
            setSendError(
                nextError instanceof Error
                    ? nextError.message
                    : 'Failed to send boop.'
            );
        } finally {
            setSending(false);
        }
    }

    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent className="flex max-h-[90vh] flex-col sm:max-w-[min(92vw,46rem)]">
                <DialogHeader>
                    <DialogTitle>{t('dialog.boop_dialog.header')}</DialogTitle>
                    <DialogDescription>
                        {targetLabel || t('view.notification.action.send_boop')}
                    </DialogDescription>
                </DialogHeader>
                <div className="flex min-h-0 flex-col gap-3">
                    <Tabs
                        value={emojiSource}
                        className="min-h-0 gap-3"
                        onValueChange={(value) => {
                            if (isEmojiSource(value)) {
                                setEmojiSource(value);
                            }
                        }}
                    >
                        <div className="flex min-h-8 items-center justify-between gap-3">
                            <TabsList className="justify-start">
                                {recent.rows.length ? (
                                    <TabsTrigger
                                        value="recent"
                                        className={tabTriggerClassName}
                                    >
                                        {t('dialog.boop_dialog.recent')}
                                    </TabsTrigger>
                                ) : null}
                                <TabsTrigger
                                    value="default"
                                    className={tabTriggerClassName}
                                >
                                    {t('dialog.boop_dialog.default_emojis')}
                                </TabsTrigger>
                                {isLocalUserVrcPlusSupporter ? (
                                    <TabsTrigger
                                        value="custom"
                                        className={tabTriggerClassName}
                                    >
                                        {t('dialog.inventory.custom')}
                                    </TabsTrigger>
                                ) : null}
                                <TabsTrigger
                                    value="inventory"
                                    className={tabTriggerClassName}
                                >
                                    {t('dialog.boop_dialog.inventory_emojis')}
                                </TabsTrigger>
                            </TabsList>
                            {canRetryPreviews ? (
                                <HintTooltip label={t('common.action.retry')}>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="icon-sm"
                                        aria-label={t('common.action.retry')}
                                        disabled={sending}
                                        onClick={() =>
                                            setPreviewRetry(
                                                (current) => current + 1
                                            )
                                        }
                                    >
                                        <RefreshCcwIcon />
                                    </Button>
                                </HintTooltip>
                            ) : refreshable ? (
                                <HintTooltip
                                    label={t('common.actions.refresh')}
                                >
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="icon-sm"
                                        disabled={
                                            refreshable.fetching || sending
                                        }
                                        onClick={refreshable.load}
                                    >
                                        <RefreshCcwIcon />
                                    </Button>
                                </HintTooltip>
                            ) : null}
                        </div>
                        {recent.rows.length ? (
                            <EmojiChoiceGrid
                                source="recent"
                                rows={recentChoices}
                                selected={choice}
                                disabled={sending}
                                previewRetry={previewRetry}
                                emptyLabel={t('empty_state.search_no_results')}
                                onSelect={toggleChoice}
                                onSelectNone={() => setChoice(null)}
                            />
                        ) : null}
                        <EmojiChoiceGrid
                            source="default"
                            rows={defaultEmojiChoices}
                            selected={choice}
                            disabled={sending}
                            previewRetry={previewRetry}
                            emptyLabel={t('empty_state.search_no_results')}
                            onSelect={toggleChoice}
                            onSelectNone={() => setChoice(null)}
                        />
                        {isLocalUserVrcPlusSupporter ? (
                            <EmojiChoiceGrid
                                source="custom"
                                rows={custom.rows}
                                selected={choice}
                                disabled={sending}
                                loading={custom.loading}
                                emptyLabel={t('empty_state.search_no_results')}
                                onSelect={toggleChoice}
                            />
                        ) : null}
                        <EmojiChoiceGrid
                            source="inventory"
                            rows={inventory.rows}
                            selected={choice}
                            disabled={sending}
                            loading={inventory.loading}
                            emptyLabel={t(
                                'dialog.boop_dialog.no_inventory_emojis'
                            )}
                            onSelect={toggleChoice}
                        />
                    </Tabs>
                    {error ? (
                        <div className="text-destructive text-sm">{error}</div>
                    ) : null}
                </div>
                <DialogFooter>
                    <Button
                        type="button"
                        variant="outline"
                        className="sm:mr-auto"
                        disabled={sending}
                        onClick={() => {
                            onOpenChange(false);
                            navigate('/tools/inventory');
                        }}
                    >
                        {t('dialog.boop_dialog.emoji_manager')}
                    </Button>
                    <Button
                        type="button"
                        variant="secondary"
                        disabled={sending}
                        onClick={() => onOpenChange(false)}
                    >
                        {t('common.actions.cancel')}
                    </Button>
                    <Button
                        type="button"
                        disabled={sending || sendDisabled}
                        onClick={handleSend}
                    >
                        {sending ? <Spinner data-icon="inline-start" /> : null}
                        {t('dialog.boop_dialog.send')}
                    </Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
