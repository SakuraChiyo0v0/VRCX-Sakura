import { useQuery } from '@tanstack/react-query';
import {
    ArrowLeftIcon,
    ChevronLeftIcon,
    ChevronRightIcon,
    FolderOpenIcon,
    ImageOffIcon,
    RefreshCwIcon
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { FullscreenImageViewer } from '@/components/media/FullscreenImageViewer';
import {
    commands,
    type GalleryPhoto,
    type GalleryLibrary,
    type GalleryRequest
} from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';
import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import { Input } from '@/ui/shadcn/input';

const scope = 'dialog.screenshot_metadata.shared_gallery';
const pageSize = 24;
type Reader = { owner: string; library: GalleryLibrary };
type Cursor = [string, string];

function GalleryImage({
    owner,
    library,
    photo,
    thumbnail
}: Reader & { photo: GalleryPhoto; thumbnail: boolean }) {
    const { t } = useTranslation();
    const [url, setUrl] = useState('');
    const [failed, setFailed] = useState(false);
    const [fullscreen, setFullscreen] = useState(false);
    useEffect(() => {
        if (!library.mounted) return;
        let closed = false;
        let objectUrl = '';
        // IPC returns a binary response, independent of the generated JSON types.
        void commands
            .appGalleryBytes(
                owner,
                library.workspace,
                library.id,
                photo.sha,
                thumbnail
            )
            .then((bytes) => {
                if (closed) return;
                if (!(bytes instanceof ArrayBuffer))
                    throw new Error('Invalid gallery response');
                const type = thumbnail
                    ? 'image/webp'
                    : photo.format === 'jpg'
                      ? 'image/jpeg'
                      : 'image/' + photo.format;
                objectUrl = URL.createObjectURL(new Blob([bytes], { type }));
                setUrl(objectUrl);
            })
            .catch(() => {
                if (!closed) setFailed(true);
            });
        return () => {
            closed = true;
            if (objectUrl) URL.revokeObjectURL(objectUrl);
        };
    }, [
        owner,
        library.id,
        library.workspace,
        library.mounted,
        photo.sha,
        photo.format,
        thumbnail
    ]);
    if (!library.mounted || failed)
        return (
            <span className="text-muted-foreground flex flex-col items-center gap-2 p-3 text-xs">
                <ImageOffIcon className="size-5" />
                {t(scope + (library.mounted ? '.offline' : '.not_mounted'))}
            </span>
        );
    if (!url)
        return (
            <span className="text-muted-foreground text-xs">
                {t(scope + '.loading')}
            </span>
        );
    const image = (
        <img
            src={url}
            alt={photo.worldName || t(scope + '.title')}
            onError={() => setFailed(true)}
            className={
                thumbnail
                    ? 'size-full object-cover'
                    : 'max-h-[55vh] max-w-full object-contain'
            }
        />
    );
    if (thumbnail) return image;
    return (
        <>
            <button
                type="button"
                className="cursor-zoom-in"
                aria-label={t('dialog.screenshot_metadata.fullscreen')}
                onClick={() => setFullscreen(true)}
            >
                {image}
            </button>
            {fullscreen && (
                <FullscreenImageViewer
                    open
                    url={url}
                    fileName={photo.sha + '.' + photo.format}
                    title={photo.worldName}
                    originalResolution={photo.width + ' × ' + photo.height}
                    onClose={() => setFullscreen(false)}
                />
            )}
        </>
    );
}

function GalleryPage({ owner, library }: Reader) {
    const { t, i18n } = useTranslation();
    const [history, setHistory] = useState<Cursor[]>([]);
    const [draft, setDraft] = useState('');
    const [filter, setFilter] = useState('');
    const [selected, setSelected] = useState<GalleryPhoto | null>(null);
    const before = history.at(-1) ?? null;
    const query: GalleryRequest = {
        workspace: library.workspace,
        library: library.id,
        before,
        world: filter.startsWith('wrld_') ? filter : null,
        avatar: filter.startsWith('avtr_') ? filter : null,
        player: filter.startsWith('usr_') ? filter : null
    };
    const result = useQuery({
        queryKey: ['shared-gallery-page', owner, query],
        queryFn: () => commands.appGalleryPage(owner, query),
        gcTime: 0,
        retry: false,
        refetchOnWindowFocus: false
    });
    const rows = result.data?.slice(0, pageSize) ?? [];
    const last = rows.at(-1);
    const index = rows.findIndex((p) => p.sha === selected?.sha);
    const date = (p: GalleryPhoto) =>
        new Date(Number(p.capturedMs)).toLocaleString(i18n.language);
    function search(value: string) {
        setFilter(value);
        setDraft(value);
        setHistory([]);
        setSelected(null);
    }
    const invalid =
        !!draft.trim() && !/^(usr|avtr|wrld)_[\da-f-]+$/i.test(draft.trim());
    if (selected)
        return (
            <>
                <div className="flex flex-wrap items-center gap-3">
                    <Button
                        size="sm"
                        variant="outline"
                        onClick={() => setSelected(null)}
                    >
                        <ArrowLeftIcon />
                        {t(scope + '.back')}
                    </Button>
                    <strong>
                        {selected.worldName || t(scope + '.unknown')}
                    </strong>
                    <span className="text-muted-foreground text-xs">
                        {date(selected)} · {selected.width} × {selected.height}
                        {selected.instanceId
                            ? ' · #' + selected.instanceId
                            : ''}
                    </span>
                    <div className="ml-auto flex items-center gap-2">
                        <Button
                            size="icon-sm"
                            variant="outline"
                            aria-label={t(scope + '.previous')}
                            disabled={index <= 0}
                            onClick={() => setSelected(rows[index - 1] ?? null)}
                        >
                            <ChevronLeftIcon />
                        </Button>
                        <span className="text-muted-foreground text-xs">
                            {index + 1} / {rows.length}
                        </span>
                        <Button
                            size="icon-sm"
                            variant="outline"
                            aria-label={t(scope + '.next')}
                            disabled={index < 0 || index === rows.length - 1}
                            onClick={() => setSelected(rows[index + 1] ?? null)}
                        >
                            <ChevronRightIcon />
                        </Button>
                    </div>
                </div>
                <div className="bg-muted flex min-h-44 items-center justify-center overflow-hidden rounded-lg">
                    <GalleryImage
                        key={selected.sha}
                        owner={owner}
                        library={library}
                        photo={selected}
                        thumbnail={false}
                    />
                </div>
                <div className="flex flex-wrap items-center gap-2">
                    {selected.worldId && (
                        <Button
                            size="sm"
                            variant="outline"
                            onClick={() => search(selected.worldId!)}
                        >
                            {t(scope + '.world')}
                        </Button>
                    )}
                    {selected.avatarId && (
                        <Button
                            size="sm"
                            variant="outline"
                            onClick={() => search(selected.avatarId!)}
                        >
                            {t(scope + '.avatar')}
                        </Button>
                    )}
                    {selected.players.length > 0 && (
                        <details className="w-full">
                            <summary className="cursor-pointer">
                                {t(scope + '.players', {
                                    total: selected.players.length
                                })}
                                {selected.inferred
                                    ? ' · ' + t(scope + '.inferred')
                                    : ''}
                            </summary>
                            <div className="mt-2 flex max-h-36 flex-wrap gap-2 overflow-auto">
                                {selected.players.map((id) => (
                                    <button
                                        type="button"
                                        className="text-xs break-all underline"
                                        key={id}
                                        onClick={() => search(id)}
                                    >
                                        {id}
                                    </button>
                                ))}
                            </div>
                        </details>
                    )}
                </div>
            </>
        );
    return (
        <>
            <form
                className="flex flex-wrap items-center gap-2"
                onSubmit={(e) => {
                    e.preventDefault();
                    if (!invalid) search(draft.trim().toLowerCase());
                }}
            >
                <Input
                    className="min-w-32 flex-1"
                    value={draft}
                    onChange={(e) => setDraft(e.target.value)}
                    aria-label={t(scope + '.filter')}
                    placeholder={t(scope + '.filter')}
                    aria-invalid={invalid}
                />
                <Button size="sm" disabled={invalid}>
                    {t(scope + '.search')}
                </Button>
                {filter && (
                    <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={() => search('')}
                    >
                        {t(scope + '.clear')}
                    </Button>
                )}
            </form>
            {result.isError ? (
                <p role="alert">{t(scope + '.error')}</p>
            ) : result.isPending ? (
                <p>{t(scope + '.loading')}</p>
            ) : !rows.length ? (
                <p>{t(scope + '.empty')}</p>
            ) : (
                <div className="grid min-h-0 grid-cols-2 gap-3 overflow-auto sm:grid-cols-3 lg:grid-cols-4">
                    {rows.map((photo) => (
                        <button
                            type="button"
                            key={photo.sha}
                            className="hover:bg-muted focus-visible:ring-ring min-w-0 overflow-hidden rounded-lg border text-left focus-visible:ring-2"
                            onClick={() => setSelected(photo)}
                        >
                            <span className="bg-muted flex aspect-video items-center justify-center overflow-hidden">
                                <GalleryImage
                                    owner={owner}
                                    library={library}
                                    photo={photo}
                                    thumbnail
                                />
                            </span>
                            <span className="block truncate px-3 pt-2 font-medium">
                                {photo.worldName || t(scope + '.unknown')}
                            </span>
                            <span className="text-muted-foreground block truncate px-3 py-1.5 text-xs">
                                {date(photo)}
                            </span>
                        </button>
                    ))}
                </div>
            )}
            <div className="flex items-center justify-end gap-3">
                <Button
                    variant="outline"
                    size="sm"
                    disabled={!before}
                    onClick={() => setHistory(history.slice(0, -1))}
                >
                    <ChevronLeftIcon />
                    {t(scope + '.previous')}
                </Button>
                {history.length + 1}
                <Button
                    variant="outline"
                    size="sm"
                    disabled={!last || (result.data?.length ?? 0) <= pageSize}
                    onClick={() => {
                        if (last)
                            setHistory([
                                ...history,
                                [last.capturedMs, last.sha]
                            ]);
                    }}
                >
                    {t(scope + '.next')}
                    <ChevronRightIcon />
                </Button>
            </div>
        </>
    );
}

function Libraries({ owner }: { owner: string }) {
    const { t } = useTranslation();
    const [id, setId] = useState('');
    const [revision, setRevision] = useState(0);
    const [busy, setBusy] = useState(false);
    const [failed, setFailed] = useState(false);
    const list = useQuery({
        queryKey: ['shared-gallery-libraries', owner],
        queryFn: () => commands.appGalleryLibraries(owner),
        retry: false,
        gcTime: 0,
        refetchInterval: 15000
    });
    const library = list.isError
        ? null
        : (list.data?.find((v) => v.id === id) ?? list.data?.[0]);
    async function refresh() {
        setFailed(false);
        await list.refetch();
        setRevision((v) => v + 1);
    }
    async function mount() {
        if (!library) return;
        setFailed(false);
        setBusy(true);
        try {
            if (
                await commands.appGalleryMount(
                    owner,
                    library.workspace,
                    library.id
                )
            )
                await refresh();
        } catch {
            setFailed(true);
        } finally {
            setBusy(false);
        }
    }
    return (
        <>
            <div className="flex flex-wrap items-center gap-2">
                {library && (
                    <select
                        className="bg-background h-8 rounded-md border px-2 text-sm"
                        aria-label={t(scope + '.library')}
                        value={library.id}
                        disabled={busy}
                        onChange={(e) => {
                            setId(e.target.value);
                            setFailed(false);
                        }}
                    >
                        {list.data?.map((v) => (
                            <option value={v.id} key={v.id}>
                                {v.id.slice(0, 8)} ·{' '}
                                {t(scope + '.count', { total: v.count })}
                            </option>
                        ))}
                    </select>
                )}
                {library && (
                    <Button
                        size="sm"
                        variant="outline"
                        disabled={busy}
                        onClick={mount}
                    >
                        <FolderOpenIcon />
                        {t(scope + (library.mounted ? '.remount' : '.mount'))}
                    </Button>
                )}
                <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy || list.isFetching}
                    onClick={refresh}
                >
                    <RefreshCwIcon />
                    {t(scope + '.refresh')}
                </Button>
            </div>
            {failed && (
                <p role="alert" className="text-destructive">
                    {t(scope + '.wrong')}
                </p>
            )}
            {library ? (
                <GalleryPage
                    key={[
                        library.workspace,
                        library.id,
                        library.mounted,
                        revision
                    ].join(':')}
                    owner={owner}
                    library={library}
                />
            ) : (
                <p>
                    {t(
                        scope +
                            (list.isError
                                ? '.error'
                                : list.isPending
                                  ? '.loading'
                                  : '.no_library')
                    )}
                </p>
            )}
        </>
    );
}

export function SharedGalleryDialog({ onClose }: { onClose: () => void }) {
    const { t } = useTranslation();
    const owner = useRuntimeStore((s) => s.auth.currentUserId);
    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open) onClose();
            }}
        >
            <DialogContent className="sm:max-w-5xl">
                <DialogHeader>
                    <DialogTitle>{t(scope + '.title')}</DialogTitle>
                    <DialogDescription>
                        {t(scope + '.description')}
                    </DialogDescription>
                </DialogHeader>
                {owner ? (
                    <Libraries key={owner} owner={owner} />
                ) : (
                    <p>{t(scope + '.login')}</p>
                )}
            </DialogContent>
        </Dialog>
    );
}
