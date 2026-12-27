import { FolderPlusIcon, ImagesIcon, UsersRoundIcon } from 'lucide-react';
import {
    useCallback,
    useEffect,
    useEffectEvent,
    useMemo,
    useRef,
    useState
} from 'react';
import { useTranslation } from 'react-i18next';
import { useLocation, useSearchParams } from 'react-router';

import { LinkedPreview } from '@/components/dialogs/DialogScreenshotGrid';
import { FileDropOverlay } from '@/components/file-drop/FileDropOverlay';
import { useFileDropTarget } from '@/components/file-drop/useFileDropTarget';
import {
    hasCommandModifier,
    hasOpenDialogOutside,
    isImeComposing,
    isKeyboardControlTarget
} from '@/components/keyboard/keyboardShortcutGuards';
import { PageScaffold } from '@/components/layout/PageScaffold';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import { FullscreenImageViewer } from '@/components/media/FullscreenImageViewer';
import {
    getRememberedScreenshotThumbnailUrl,
    getScreenshotRevision
} from '@/components/media/screenshotThumbnailUrlCache';
import {
    STORAGE_KEYS,
    readStoredText,
    writeStoredText
} from '@/lib/browserStorage';
import { convertFileSrc } from '@/platform/tauri/assets';
import {
    commands,
    type ScreenshotExternalDirectory,
    type ScreenshotFacet
} from '@/platform/tauri/bindings';
import mediaFileRepository from '@/repositories/mediaFileRepository';
import vrchatMediaRepository from '@/repositories/vrchatMediaRepository';
import {
    COMPRESSED_IMAGE_LIMIT,
    confirmImageCompression
} from '@/services/imageCompressionService';
import { isSharedPhoto } from '@/services/linkedScreenshots';
import { openFolderAndSelectItem } from '@/services/shellIntegrationService';
import { toast } from '@/services/toastService';
import { withUploadTimeout } from '@/shared/utils/imageUpload';
import { useAssistantChatStore } from '@/state/assistantChatStore';
import { useModalStore } from '@/state/modalStore';
import { useRuntimeStore } from '@/state/runtimeStore';
import { Badge } from '@/ui/shadcn/badge';
import { Button } from '@/ui/shadcn/button';

import { ScreenshotBackfillDialog } from './components/ScreenshotBackfillDialog';
import { ScreenshotDetailViewer } from './components/ScreenshotDetailViewer';
import { ScreenshotExternalDirectoriesDialog } from './components/ScreenshotExternalDirectoriesDialog';
import {
    ScreenshotGalleryView,
    type ScreenshotAlbumKind
} from './components/ScreenshotGalleryView';
import {
    ScreenshotSearchControls,
    ScreenshotSearchResultBar
} from './components/ScreenshotMetadataSections';
import { ScreenshotSearchResultsView } from './components/ScreenshotSearchResultsView';
import { SharedGalleryDialog } from './components/SharedGalleryDialog';
import { ScreenshotPrintDialog } from './screenshot-share/ScreenshotPrintDialog';
import { copyScreenshotPrint } from './screenshot-share/screenshotPrintService';
import {
    activeScreenshotExternalDirectories,
    screenshotExternalDirectoryForPath
} from './screenshotExternalDirectories';
import {
    EMPTY_SCREENSHOT_SEARCH,
    hasScreenshotSearch,
    isScreenshotVirtualFolder,
    libraryImageSearchRow,
    normalizeScreenshotMetadata,
    parseScreenshotFilterParam,
    resolvePathAfterScreenshotDelete,
    SCREENSHOT_FAVORITES_FOLDER,
    SCREENSHOT_PEOPLE_FOLDER,
    screenshotFilterFromScope,
    screenshotScopeFromFilter,
    type ScreenshotSearchScope
} from './screenshotMetadataValues';
import { useScreenshotBrowseImages } from './useScreenshotBrowseImages';
import { useScreenshotBrowseSelection } from './useScreenshotBrowseSelection';
import { useScreenshotBulkDelete } from './useScreenshotBulkDelete';
import { useScreenshotDetailPreview } from './useScreenshotDetailPreview';
import { useScreenshotFavorites } from './useScreenshotFavorites';
import { useScreenshotGalleryController } from './useScreenshotGalleryController';
import { useScreenshotMetadataNavigation } from './useScreenshotMetadataNavigation';
import { useScreenshotMetadataSearch } from './useScreenshotMetadataSearch';
import { useScreenshotPeopleSections } from './useScreenshotPeopleSections';
import { useScreenshotSearchFacets } from './useScreenshotSearchFacets';
import { useScreenshotZipExport } from './useScreenshotZipExport';

const DETAILS_VISIBLE_STORAGE_KEY = STORAGE_KEYS.screenshotDetailsVisible;

function readDetailsVisible() {
    return readStoredText(DETAILS_VISIBLE_STORAGE_KEY) !== 'false';
}

function writeDetailsVisible(visible: boolean) {
    writeStoredText(DETAILS_VISIBLE_STORAGE_KEY, String(visible));
}

function hasTextSelection() {
    return Boolean(window.getSelection()?.toString());
}

function recordFromUnknown(value: unknown): Record<string, unknown> {
    return value && typeof value === 'object' && !Array.isArray(value)
        ? Object.fromEntries(Object.entries(value))
        : {};
}

export function ScreenshotMetadataPage() {
    const [searchParams, setSearchParams] = useSearchParams();
    const { state: routeState } = useLocation();
    const { i18n, t } = useTranslation();
    const confirm = useModalStore((state) => state.confirm);
    const screenshotCacheStatus = useRuntimeStore(
        (state) => state.hostCapabilities.screenshotCache
    );
    const favoriteOwner = useRuntimeStore((state) => state.auth.currentUserId);
    const [sharedPreview, setSharedPreview] = useState('');
    const currentUserSnapshot = useRuntimeStore(
        (state) => state.auth.currentUserSnapshot
    );
    const isVrcPlusSupporter = Boolean(
        currentUserSnapshot?.$isVRCPlus ||
        currentUserSnapshot?.tags?.includes?.('system_supporter') ||
        globalThis.$debug?.debugVrcPlus
    );
    const [imageVersions, setImageVersions] = useState(
        () => new Map<string, number>()
    );
    const metadataRequestRef = useRef(0);
    const searchRequestRef = useRef(0);
    const routePath = searchParams.get('path') || '';
    const routeFolder = searchParams.get('folder') || '';
    const isGalleryMode = !routePath;
    const routeFilter = searchParams.get('filter') || '';
    const {
        removeSearchPaths,
        resetSearchResults,
        searchDraft,
        searchLayout,
        searchNavigationPaths,
        searchRows,
        searchScope,
        searchSort,
        searchViewMode,
        selectedPath,
        setSearchDraft,
        setSearchLayout,
        setSearchResults,
        setSearchScope,
        setSearchViewMode,
        setSelectedPath,
        sortedSearchImages,
        sortedSearchRows,
        toggleSearchSort,
        withoutPeopleCount
    } = useScreenshotMetadataSearch();
    const searchKey = JSON.stringify(searchScope);
    const showSearchResults = searchViewMode === 'results';
    const [loadedMetadata, setMetadata] = useState<ReturnType<
        typeof normalizeScreenshotMetadata
    > | null>(null);
    const [metadataError, setMetadataError] = useState('');
    const [printPaths, setPrintPaths] = useState<string[] | null>(null);
    const [openDialog, setOpenDialog] = useState<
        'backfill' | 'externalDirectories' | 'sharedGallery' | null
    >(null);
    const [isMetadataLoading, setIsMetadataLoading] = useState(false);
    const [isSearchLoading, setIsSearchLoading] = useState(false);
    const [isDeletingMetadata, setIsDeletingMetadata] = useState(false);
    const [isDeletingFile, setIsDeletingFile] = useState(false);
    const [isUploadingScreenshot, setIsUploadingScreenshot] = useState(false);
    const [isDetailsVisible, setIsDetailsVisible] =
        useState(readDetailsVisible);
    const [galleryRevealPath, setGalleryRevealPath] = useState('');
    const [isFullscreenOpen, setIsFullscreenOpen] = useState(false);
    const dateLocale = i18n.resolvedLanguage || i18n.language;
    const {
        folderTree,
        galleryRevision,
        galleryImagesError,
        galleryScanError,
        galleryTreeError,
        isGalleryTreeLoading,
        openGalleryRoute,
        refreshGallery,
        refreshGalleryTree,
        removeGalleryImages,
        scanStatus,
        selectedGalleryFolder,
        selectedGalleryScrollTop,
        selectGalleryFolder,
        shouldShowGalleryImagesLoading,
        updateGalleryScrollPosition,
        visibleGalleryImages
    } = useScreenshotGalleryController({
        isGalleryMode,
        routeFolder,
        screenshotCacheStatus,
        setSearchParams
    });
    const {
        favoriteImages,
        favoritePaths,
        forgetFavoritePaths,
        forgetMissingFavorites,
        isLoading: isFavoritesLoading,
        missingCount: favoritesMissingCount,
        pendingCount,
        reloadFavorites,
        setFavorite
    } = useScreenshotFavorites(
        Boolean(screenshotCacheStatus?.available),
        favoriteOwner
    );
    const lastScanAt = scanStatus?.lastScanAt;
    const [directoryRevision, setDirectoryRevision] = useState(0);
    const [externalDirectories, setExternalDirectories] = useState<
        ScreenshotExternalDirectory[]
    >([]);
    const directoryRequest = useRef(0);
    const reloadExternalDirectories = useCallback(async () => {
        const request = ++directoryRequest.current;
        const directories =
            await commands.appGetScreenshotExternalDirectories();
        if (request === directoryRequest.current) {
            setExternalDirectories(directories);
        }
    }, []);
    const screenshotCacheAvailable = Boolean(screenshotCacheStatus?.available);
    useEffect(() => {
        if (!screenshotCacheAvailable) return undefined;
        let active = true;
        let timer: number | undefined;

        async function pollDirectories() {
            if (!document.hidden) {
                await reloadExternalDirectories().catch(() => {});
            }
            if (active) {
                timer = window.setTimeout(pollDirectories, 15000);
            }
        }

        void pollDirectories();
        return () => {
            active = false;
            directoryRequest.current += 1;
            window.clearTimeout(timer);
        };
    }, [lastScanAt, reloadExternalDirectories, screenshotCacheAvailable]);
    const activeExternalDirectories = useMemo(
        () => activeScreenshotExternalDirectories(externalDirectories),
        [externalDirectories]
    );
    const detailDirectory = screenshotExternalDirectoryForPath(
        routePath,
        activeExternalDirectories
    );
    const { peopleFacets, worldFacets, avatars } = useScreenshotSearchFacets(
        Boolean(screenshotCacheStatus?.available),
        `${galleryRevision}:${directoryRevision}`
    );
    const peopleSections = useScreenshotPeopleSections(
        peopleFacets,
        selectedGalleryFolder === SCREENSHOT_PEOPLE_FOLDER
    );
    useEffect(() => {
        if (lastScanAt) {
            void reloadFavorites();
        }
    }, [lastScanAt, reloadFavorites]);
    const isFavoritesFolder =
        selectedGalleryFolder === SCREENSHOT_FAVORITES_FOLDER;
    const {
        images: galleryItems,
        setSort: setGallerySort,
        sort: gallerySort
    } = useScreenshotBrowseImages(
        isFavoritesFolder ? favoriteImages : visibleGalleryImages
    );
    const browseImages = useMemo(
        () => galleryItems.filter((image) => !isSharedPhoto(image.path)),
        [galleryItems]
    );
    const visibleGalleryImagePaths = useMemo(
        () => browseImages.map((image) => image.path),
        [browseImages]
    );
    const previewIndex = sharedPreview
        ? galleryItems.findIndex((item) => item.path === sharedPreview)
        : -1;
    const browseSelection = useScreenshotBrowseSelection(
        visibleGalleryImagePaths
    );
    const { bulkDeleteRunning, deleteScreenshots } = useScreenshotBulkDelete({
        scopeKey: showSearchResults ? `search:${searchKey}` : 'browse',
        removeDeletedImages: (paths) => {
            removeGalleryImages(paths);
            removeSearchPaths(paths);
            forgetFavoritePaths(paths);
            browseSelection.removePaths(paths);
        },
        refreshGalleryTree
    });
    const { exportScreenshots: exportZip } = useScreenshotZipExport();

    async function confirmOriginalFiles(action: string) {
        const result = await confirm({
            title: action,
            description: t(
                'dialog.screenshot_metadata.original_metadata_warning'
            ),
            confirmText: action,
            cancelText: t('common.actions.cancel')
        });
        return result.ok;
    }

    async function exportScreenshots(paths: string[], groupByFolder: boolean) {
        if (
            paths.length &&
            (await confirmOriginalFiles(
                t('view.tools.gallery_selection.export_zip')
            ))
        ) {
            await exportZip(paths, groupByFolder);
        }
    }

    const clearGalleryRevealPath = useCallback(() => {
        setGalleryRevealPath('');
    }, []);

    const toggleDetailsVisible = useCallback(() => {
        const nextVisible = !isDetailsVisible;
        setIsDetailsVisible(nextVisible);
        writeDetailsVisible(nextVisible);
    }, [isDetailsVisible]);

    const isDetailView = !isGalleryMode && searchViewMode === 'detail';
    const isSearchNavigation = searchNavigationPaths.includes(routePath);
    const filmstripImages = isSearchNavigation
        ? sortedSearchImages
        : browseImages;
    const navigationPaths = isSearchNavigation
        ? searchNavigationPaths
        : visibleGalleryImagePaths;
    const navigationIndex = navigationPaths.indexOf(routePath);
    const crossFolderAtEdges = !isScreenshotVirtualFolder(
        selectedGalleryFolder
    );
    const image = filmstripImages[navigationIndex];
    const currentImage = image?.path === routePath ? image : undefined;
    const revision = currentImage && getScreenshotRevision(currentImage);
    const editVersion = imageVersions.get(routePath) ?? 0;
    const photoVersion =
        revision || editVersion ? `${revision ?? ''}:${editVersion}` : '';
    const imageUrl = isDetailView
        ? `${convertFileSrc(routePath, 'vrcx-0-img')}?v=${photoVersion}`
        : '';
    const thumbnailUrl = imageUrl
        ? getRememberedScreenshotThumbnailUrl(routePath, revision)
        : '';

    function neighbor(offset: number) {
        if (navigationIndex < 0 || navigationPaths.length < 2) {
            return undefined;
        }
        const index = navigationIndex + offset;
        const adjacent =
            filmstripImages[
                isSearchNavigation
                    ? (index + navigationPaths.length) % navigationPaths.length
                    : index
            ];
        if (!adjacent) {
            return undefined;
        }
        return {
            path: adjacent.path,
            revision: `${getScreenshotRevision(adjacent)}:${imageVersions.get(adjacent.path) ?? 0}`
        };
    }

    const previewUrl = useScreenshotDetailPreview({
        path: imageUrl ? routePath : '',
        revision: photoVersion,
        paused: isFullscreenOpen || !screenshotCacheStatus?.available,
        previous: neighbor(-1),
        next: neighbor(1)
    });

    // Physical folder boundaries need the global neighbours from the backend.
    // Within the list the scanner already read the PNG metadata and dimensions.
    const needsGlobalNeighbors =
        !isSearchNavigation &&
        crossFolderAtEdges &&
        (navigationIndex <= 0 ||
            navigationIndex === navigationPaths.length - 1);
    const indexedMetadata = useMemo(() => {
        if (
            !currentImage?.width ||
            !currentImage.height ||
            editVersion ||
            needsGlobalNeighbors ||
            (!currentImage.metadata && !currentImage.error)
        ) {
            return null;
        }
        return normalizeScreenshotMetadata(currentImage.metadata, {
            filePath: currentImage.path,
            fileName: currentImage.fileName,
            fileSizeBytes: currentImage.sizeBytes,
            resolution: `${currentImage.width}x${currentImage.height}`,
            creationDate: currentImage.createdAt
                ? new Date(currentImage.createdAt).toISOString()
                : null
        });
    }, [currentImage, editVersion, needsGlobalNeighbors]);
    const metadata =
        indexedMetadata ??
        (loadedMetadata?.filePath === routePath ? loadedMetadata : null);
    const capturedAvatarId = metadata?.author.avatarId?.trim().toLowerCase();
    const capturedAvatarName = avatars.data?.find(
        (facet) => facet.id === capturedAvatarId
    )?.name;

    const updateRoutePath = useCallback(
        (path: string, folderPath?: string) => {
            const nextParams = new URLSearchParams();
            nextParams.set('path', path);
            const folder = folderPath || selectedGalleryFolder || routeFolder;
            if (folder) {
                nextParams.set('folder', folder);
            }
            setSearchParams(nextParams);
        },
        [routeFolder, selectedGalleryFolder, setSearchParams]
    );

    function openDetailPath(path: string) {
        if (path) {
            updateRoutePath(path);
        }
    }

    function openSearchResultPath(path: string) {
        setSelectedPath(path);
        setSearchViewMode('detail');
        openDetailPath(path);
    }

    function resetSearchContext(options?: { clearQuery?: boolean }) {
        searchRequestRef.current += 1;
        setIsSearchLoading(false);
        resetSearchResults(options);
    }

    const loadScreenshot = useCallback(
        async (path: string, withCarousel = true) => {
            if (!path) {
                return;
            }

            const requestId = metadataRequestRef.current + 1;
            metadataRequestRef.current = requestId;
            setIsMetadataLoading(true);
            setMetadataError('');

            try {
                const rawMetadata = recordFromUnknown(
                    await mediaFileRepository.getScreenshotMetadata(path)
                );

                if (metadataRequestRef.current !== requestId) {
                    return;
                }

                const sourceFile =
                    typeof rawMetadata.sourceFile === 'string'
                        ? rawMetadata.sourceFile
                        : '';
                if (!sourceFile) {
                    const message = t(
                        'dialog.screenshot_metadata.invalid_file'
                    );
                    setMetadata(null);
                    setMetadataError(message);
                    toast.add({ type: 'error', title: message });
                    return;
                }

                const extra = await mediaFileRepository.getExtraScreenshotData(
                    sourceFile,
                    withCarousel
                );

                if (metadataRequestRef.current !== requestId) {
                    return;
                }

                const nextMetadata = normalizeScreenshotMetadata(
                    rawMetadata,
                    extra
                );
                const nextMetadataError = rawMetadata?.error
                    ? String(rawMetadata.error)
                    : '';
                setMetadata(nextMetadata);
                setMetadataError(nextMetadataError);
            } catch (error) {
                if (metadataRequestRef.current !== requestId) {
                    return;
                }

                setMetadata(null);
                const message =
                    error instanceof Error
                        ? error.message
                        : 'Failed to load screenshot metadata.';
                setMetadataError(message);
                toast.add({ type: 'error', title: message });
            } finally {
                if (metadataRequestRef.current === requestId) {
                    setIsMetadataLoading(false);
                }
            }
        },
        [t]
    );

    useEffect(() => {
        if (routePath) {
            setSearchViewMode('detail');
        }
    }, [routePath, setSearchViewMode]);

    useEffect(() => {
        if (!isDetailView) {
            return;
        }
        setSelectedPath(routePath);
        setGalleryRevealPath(routePath);
        if (indexedMetadata) {
            setIsMetadataLoading(false);
            setMetadataError('');
            return;
        }
        void loadScreenshot(routePath, true);
        return () => {
            metadataRequestRef.current += 1;
        };
    }, [
        editVersion,
        indexedMetadata,
        isDetailView,
        loadScreenshot,
        routePath,
        setSelectedPath
    ]);

    const {
        canNavigateNext,
        canNavigatePrev,
        navigateNext,
        navigatePrev,
        nextFolderPath,
        nextPath,
        prevFolderPath,
        prevPath
    } = useScreenshotMetadataNavigation({
        browseNavigationPaths: visibleGalleryImagePaths,
        crossFolderAtEdges,
        enabled: isDetailView && !isFullscreenOpen,
        loadScreenshot,
        metadata,
        onPathChange: updateRoutePath,
        reverseMetadataOrder: gallerySort === 'captured-desc',
        searchNavigationPaths,
        selectedPath: routePath,
        setSelectedPath
    });

    useEffect(() => {
        if (!isDetailView || !imageUrl) {
            setIsFullscreenOpen(false);
        }
    }, [imageUrl, isDetailView]);

    async function openFolder() {
        if (!metadata?.filePath) {
            return;
        }

        try {
            await openFolderAndSelectItem(metadata.filePath, false);
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('view.tools.toast.failed_to_open_folder')
            });
        }
    }

    async function copyImage() {
        if (!metadata?.filePath) {
            return;
        }

        try {
            await commands.appCopyImageToClipboard(metadata.filePath);
            toast.add({
                type: 'success',
                title: t('message.image.copied_to_clipboard')
            });
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('view.tools.toast.failed_to_copy_image')
            });
        }
    }

    async function copyPrint() {
        if (metadata?.filePath) {
            await copyScreenshotPrint(metadata.filePath);
        }
    }

    async function deleteMetadata() {
        if (detailDirectory) return;
        const filePath = metadata?.filePath || '';
        if (!filePath) {
            return;
        }

        const result = await confirm({
            title: t('dialog.screenshot_metadata.delete_metadata'),
            description: metadata?.fileName || filePath,
            confirmText: t('dialog.screenshot_metadata.delete_metadata'),
            cancelText: t('common.actions.cancel'),
            destructive: true
        });
        if (!result.ok) {
            return;
        }

        setIsDeletingMetadata(true);

        try {
            const deleted =
                await commands.appDeleteScreenshotMetadata(filePath);
            if (!deleted) {
                toast.add({
                    type: 'error',
                    title: t('message.screenshot_metadata.delete_failed')
                });
                return;
            }

            toast.add({
                type: 'success',
                title: t('message.screenshot_metadata.deleted')
            });
            setImageVersions((versions) =>
                new Map(versions).set(
                    filePath,
                    (versions.get(filePath) ?? 0) + 1
                )
            );
            refreshGalleryTree();
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('message.screenshot_metadata.delete_failed')
            });
        } finally {
            setIsDeletingMetadata(false);
        }
    }

    async function deleteScreenshotFile() {
        if (detailDirectory) return;
        const filePath = metadata?.filePath || '';
        if (!filePath) {
            return;
        }

        const result = await confirm({
            title: t('dialog.screenshot_metadata.delete_file_confirm_title'),
            description: t(
                'dialog.screenshot_metadata.delete_file_confirm_description'
            ),
            confirmText: t('common.actions.delete'),
            cancelText: t('common.actions.cancel'),
            destructive: true
        });
        if (!result.ok) {
            return;
        }

        const neighborPath = nextPath || prevPath;
        const neighborFolderPath = nextPath ? nextFolderPath : prevFolderPath;
        const fallbackTarget = neighborPath
            ? null
            : resolvePathAfterScreenshotDelete(metadata);
        setIsDeletingFile(true);

        try {
            await commands.appDeleteScreenshotFile(filePath);
            forgetFavoritePaths([filePath]);
            removeGalleryImages([filePath]);
            removeSearchPaths([filePath]);
            refreshGalleryTree();
            toast.add({
                type: 'success',
                title: t('message.screenshot_metadata.file_deleted')
            });
            if (neighborPath) {
                if (neighborFolderPath) {
                    updateRoutePath(neighborPath, neighborFolderPath);
                } else {
                    updateRoutePath(neighborPath);
                }
                return;
            }
            if (fallbackTarget) {
                updateRoutePath(
                    fallbackTarget.filePath,
                    fallbackTarget.folderPath
                );
                return;
            }
            openGalleryRoute();
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('message.screenshot_metadata.file_delete_failed')
            });
        } finally {
            setIsDeletingFile(false);
        }
    }

    async function confirmForgetMissingFavorites() {
        const result = await confirm({
            title: t(
                'dialog.screenshot_metadata.forget_missing_favorites_confirm_title'
            ),
            description: t(
                'dialog.screenshot_metadata.forget_missing_favorites_confirm_description',
                { count: favoritesMissingCount }
            ),
            confirmText: t(
                'dialog.screenshot_metadata.forget_missing_favorites'
            ),
            cancelText: t('common.actions.cancel'),
            destructive: true
        });
        if (result.ok) {
            await forgetMissingFavorites();
        }
    }

    async function uploadScreenshotToGallery() {
        if (!metadata?.filePath) {
            return;
        }
        if (!isVrcPlusSupporter) {
            toast.add({ type: 'error', title: t('message.vrcplus.required') });
            return;
        }
        const compress = metadata.fileSizeBytes > COMPRESSED_IMAGE_LIMIT;
        const { currentUserId, currentUserEndpoint } =
            useRuntimeStore.getState().auth;
        if (
            compress &&
            !(await confirmImageCompression(COMPRESSED_IMAGE_LIMIT))
        )
            return;

        if (
            !(await confirmOriginalFiles(
                t('dialog.screenshot_metadata.upload')
            ))
        ) {
            return;
        }
        setIsUploadingScreenshot(true);
        try {
            const base64Body = await commands.appGetFileBase64(
                metadata.filePath
            );
            const image = compress
                ? await commands.appResizeImageToFitLimits(base64Body)
                : base64Body;
            const auth = useRuntimeStore.getState().auth;
            if (
                currentUserId !== auth.currentUserId ||
                currentUserEndpoint !== auth.currentUserEndpoint
            )
                return;
            await withUploadTimeout(
                vrchatMediaRepository.uploadGalleryImage(image)
            );
            toast.add({
                type: 'success',
                title: t('message.gallery.uploaded')
            });
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('message.gallery.failed')
            });
        } finally {
            setIsUploadingScreenshot(false);
        }
    }

    function toggleCurrentFavorite() {
        const filePath = metadata?.filePath;
        if (filePath) {
            void setFavorite(filePath, !favoritePaths.has(filePath));
        }
    }

    function backFromDetail() {
        if (isSearchNavigation && searchRows.length) {
            setSearchViewMode('results');
            return;
        }
        openGalleryRoute();
    }

    const handleViewerShortcut = useEffectEvent((event: KeyboardEvent) => {
        if (
            event.repeat ||
            isImeComposing(event) ||
            isKeyboardControlTarget(event.target) ||
            hasOpenDialogOutside(
                document.querySelector('[data-fullscreen-image-viewer]')
            )
        ) {
            return;
        }
        const key = event.key.toLowerCase();
        if (hasCommandModifier(event)) {
            if (key === 'c' && !event.altKey && !hasTextSelection()) {
                event.preventDefault();
                if (event.shiftKey) {
                    void copyPrint();
                } else {
                    void copyImage();
                }
            }
            return;
        }
        if (event.shiftKey) {
            return;
        }
        if (key === 'i') {
            event.preventDefault();
            toggleDetailsVisible();
            return;
        }
        if (key === ' ') {
            event.preventDefault();
            if (imageUrl) {
                setIsFullscreenOpen((current) => !current);
            }
            return;
        }
        if (key === 'f') {
            event.preventDefault();
            toggleCurrentFavorite();
            return;
        }
        if (event.key === 'Delete' && !isDeletingFile && !detailDirectory) {
            event.preventDefault();
            void deleteScreenshotFile();
        }
    });

    useEffect(() => {
        if (!isDetailView) {
            return undefined;
        }
        window.addEventListener('keydown', handleViewerShortcut);
        return () => {
            window.removeEventListener('keydown', handleViewerShortcut);
        };
    }, [isDetailView]);

    async function runSearch(scope: ScreenshotSearchScope, background = false) {
        if (!hasScreenshotSearch(scope)) {
            resetSearchContext();
            return;
        }

        const requestId = searchRequestRef.current + 1;
        searchRequestRef.current = requestId;
        if (!background) {
            setIsSearchLoading(true);
            setSearchViewMode('results');
        }

        try {
            const result = await commands.appQueryScreenshots(
                screenshotFilterFromScope(scope)
            );

            if (searchRequestRef.current !== requestId) {
                return;
            }

            setSearchResults({
                rows: result.images.map((image) =>
                    libraryImageSearchRow(image, scope, dateLocale)
                ),
                images: result.images,
                withoutPeople: result.withoutPeople
            });
            if (!background) {
                setMetadataError('');
                setSelectedPath('');
            }
        } catch (error) {
            if (searchRequestRef.current !== requestId || background) {
                return;
            }
            const message =
                error instanceof Error
                    ? error.message
                    : 'Failed to search screenshot metadata.';
            setSearchResults({ rows: [], images: [] });
            setMetadataError(message);
            toast.add({ type: 'error', title: message });
        } finally {
            if (searchRequestRef.current === requestId) {
                setIsSearchLoading(false);
            }
        }
    }

    const refreshSearch = useEffectEvent(() => {
        if (
            (showSearchResults || isSearchNavigation) &&
            hasScreenshotSearch(searchScope)
        ) {
            void runSearch(searchScope, true);
        }
    });
    useEffect(() => {
        if (galleryRevision || directoryRevision) {
            refreshSearch();
        }
    }, [galleryRevision, directoryRevision]);

    async function refreshScreenshotDirectories() {
        setDirectoryRevision((revision) => revision + 1);
        refreshGalleryTree();
        await Promise.all([reloadExternalDirectories(), reloadFavorites()]);
    }

    function updateSearchScope(patch: Partial<ScreenshotSearchScope>) {
        const next = { ...searchScope, ...patch };
        setSearchScope(next);
        void runSearch(next);
    }

    function openScreenshotAlbum(
        kind: ScreenshotAlbumKind,
        facet: ScreenshotFacet
    ) {
        const scope: ScreenshotSearchScope = {
            ...EMPTY_SCREENSHOT_SEARCH,
            people: kind === 'person' ? [facet.id] : [],
            worlds: kind === 'world' ? [facet.id] : [],
            text: kind === 'avatar' ? facet.id : ''
        };
        setSearchScope(scope);
        setSearchDraft(scope.text);
        void runSearch(scope);
    }

    function askAssistant() {
        const [personId] = searchScope.people;
        const [worldId] = searchScope.worlds;
        const onlyPerson =
            searchScope.people.length === 1 && !searchScope.worlds.length;
        const onlyWorld =
            searchScope.worlds.length === 1 && !searchScope.people.length;
        const facet = onlyPerson
            ? peopleFacets.find((item) => item.id === personId)
            : onlyWorld
              ? worldFacets.find((item) => item.id === worldId)
              : undefined;
        useAssistantChatStore.getState().startAssistantDraft({
            topic: 'screenshots',
            target: facet
                ? {
                      kind: onlyPerson ? 'user' : 'world',
                      id: facet.id,
                      name: facet.name || facet.id
                  }
                : null
        });
    }

    const applyRouteFilter = useEffectEvent((value: string) => {
        const filter = parseScreenshotFilterParam(value);
        const next = new URLSearchParams(searchParams);
        next.delete('filter');
        setSearchParams(next, { replace: true });
        if (!filter) {
            return;
        }
        const scope = screenshotScopeFromFilter(filter);
        // A profile can be missing from the top people facets or have a newer name.
        const name = recordFromUnknown(routeState).screenshotPersonName;
        if (
            scope.people.length === 1 &&
            typeof name === 'string' &&
            name.trim()
        ) {
            scope.personLabel = { id: scope.people[0], name: name.trim() };
        }
        resetSearchResults();
        setSearchScope(scope);
        setSearchDraft(scope.text);
        void runSearch(scope);
    });

    useEffect(() => {
        if (routeFilter) {
            applyRouteFilter(routeFilter);
        }
    }, [routeFilter]);

    const fileDropActive = useFileDropTarget({
        enabled: Boolean(screenshotCacheStatus?.available),
        onDrop: (paths) => {
            const [path] = paths;
            resetSearchContext({ clearQuery: true });
            if (path && isScreenshotVirtualFolder(selectedGalleryFolder)) {
                updateRoutePath(path, path.replace(/[\\/][^\\/]*$/, ''));
                return;
            }
            openDetailPath(path);
        }
    });

    if (!screenshotCacheStatus?.available) {
        return (
            <PageScaffold className="screenshot-metadata-page flex-1">
                <ToolPageHeader toolKey="screenshot-metadata" />
                <div className="text-muted-foreground mt-4 rounded-md border p-4 text-sm">
                    {screenshotCacheStatus?.reason ||
                        'Screenshot cache is unavailable on this platform.'}
                </div>
            </PageScaffold>
        );
    }

    return (
        <PageScaffold className="screenshot-metadata-page flex-1">
            <ToolPageHeader
                toolKey="screenshot-metadata"
                actions={
                    <>
                        <ScreenshotSearchControls
                            scope={searchScope}
                            draft={searchDraft}
                            peopleFacets={peopleFacets}
                            worldFacets={worldFacets}
                            isSearching={isSearchLoading}
                            onDraftChange={setSearchDraft}
                            onScopeChange={(people, worlds) => {
                                const added =
                                    people.length > searchScope.people.length ||
                                    worlds.length > searchScope.worlds.length;
                                const text = added ? '' : searchDraft;
                                setSearchDraft(text);
                                updateSearchScope({ people, worlds, text });
                            }}
                            onCommitText={() =>
                                updateSearchScope({ text: searchDraft })
                            }
                            onDateRangeChange={(dateFrom, dateTo) =>
                                updateSearchScope({ dateFrom, dateTo })
                            }
                            onClearSearch={() => {
                                resetSearchContext({ clearQuery: true });
                            }}
                            onAskAssistant={askAssistant}
                        />
                        <Button
                            variant="outline"
                            size="sm"
                            onClick={() => setOpenDialog('sharedGallery')}
                        >
                            <ImagesIcon data-icon="inline-start" />
                            {t(
                                'dialog.screenshot_metadata.shared_gallery.title'
                            )}
                        </Button>
                        <Button
                            variant="outline"
                            size="sm"
                            onClick={() => setOpenDialog('backfill')}
                        >
                            <UsersRoundIcon data-icon="inline-start" />
                            {t('dialog.screenshot_metadata.backfill.title')}
                        </Button>
                        <Button
                            variant="outline"
                            size="sm"
                            onClick={() => setOpenDialog('externalDirectories')}
                        >
                            <FolderPlusIcon data-icon="inline-start" />
                            {t(
                                'dialog.screenshot_metadata.external_directories.title'
                            )}
                        </Button>
                    </>
                }
                status={
                    <>
                        {isDeletingMetadata || isDeletingFile ? (
                            <Badge variant="outline">
                                {isDeletingFile
                                    ? t(
                                          'view.tools.loading.deleting_screenshot'
                                      )
                                    : t('view.tools.loading.deleting_metadata')}
                            </Badge>
                        ) : null}
                        {isUploadingScreenshot ? (
                            <Badge variant="outline">
                                {t('view.tools.loading.uploading_screenshot')}
                            </Badge>
                        ) : null}
                    </>
                }
            />
            {openDialog === 'sharedGallery' && (
                <SharedGalleryDialog
                    onClose={() => {
                        setOpenDialog(null);
                        void reloadFavorites();
                    }}
                />
            )}
            {isGalleryMode && isFavoritesFolder && previewIndex >= 0 && (
                <LinkedPreview
                    key={sharedPreview}
                    images={galleryItems}
                    index={previewIndex}
                    select={setSharedPreview}
                />
            )}
            <ScreenshotBackfillDialog
                open={openDialog === 'backfill'}
                onClose={() => setOpenDialog(null)}
                rootPath={folderTree?.rootPath}
                externalDirectories={activeExternalDirectories}
            />
            <ScreenshotExternalDirectoriesDialog
                open={openDialog === 'externalDirectories'}
                onClose={() => setOpenDialog(null)}
                directories={externalDirectories}
                scanRunning={Boolean(scanStatus?.running)}
                onChange={refreshScreenshotDirectories}
            />

            {showSearchResults ? (
                <>
                    <ScreenshotSearchResultBar
                        scope={searchScope}
                        searchLayout={searchLayout}
                        searchRowsCount={searchRows.length}
                        withoutPeopleCount={withoutPeopleCount}
                        onPeopleMatchChange={(peopleMatch) =>
                            updateSearchScope({ peopleMatch })
                        }
                        onSearchLayoutChange={setSearchLayout}
                    />
                    <ScreenshotSearchResultsView
                        externalDirectories={activeExternalDirectories}
                        isSearchLoading={isSearchLoading}
                        layout={searchLayout}
                        images={sortedSearchImages}
                        rows={sortedSearchRows}
                        showMatch={Boolean(
                            searchScope.people.length || searchScope.text.trim()
                        )}
                        searchSort={searchSort}
                        searchKey={searchKey}
                        selectedPath={selectedPath}
                        isDeleteRunning={bulkDeleteRunning}
                        onToggleSearchSort={toggleSearchSort}
                        onOpenResultPath={openSearchResultPath}
                        onDeleteSelection={(paths) => {
                            deleteScreenshots(paths);
                        }}
                        onExportSelection={(paths, groupByFolder) => {
                            exportScreenshots(paths, groupByFolder);
                        }}
                    />
                </>
            ) : isGalleryMode ? (
                <ScreenshotGalleryView
                    externalDirectories={activeExternalDirectories}
                    folderTree={folderTree}
                    images={galleryItems}
                    sort={gallerySort}
                    onSortChange={setGallerySort}
                    isImagesLoading={
                        isFavoritesFolder
                            ? isFavoritesLoading && favoriteImages.length === 0
                            : shouldShowGalleryImagesLoading
                    }
                    isTreeLoading={isGalleryTreeLoading && !folderTree}
                    error={
                        galleryScanError ||
                        galleryTreeError ||
                        galleryImagesError
                    }
                    scanStatus={scanStatus}
                    selectedFolder={selectedGalleryFolder}
                    onOpenImage={(path) => {
                        if (isSharedPhoto(path)) {
                            setSharedPreview(path);
                            return;
                        }
                        resetSearchContext();
                        openDetailPath(path);
                    }}
                    onRefresh={() => {
                        if (isFavoritesFolder) void reloadFavorites();
                        refreshGallery(true);
                    }}
                    onSelectFolder={selectGalleryFolder}
                    onDeleteSelection={(paths) => {
                        deleteScreenshots(paths);
                    }}
                    onExportSelection={(paths, groupByFolder) => {
                        exportScreenshots(paths, groupByFolder);
                    }}
                    onScrollPositionChange={updateGalleryScrollPosition}
                    isDeleteRunning={bulkDeleteRunning}
                    restoreScrollTop={selectedGalleryScrollTop}
                    revealPath={galleryRevealPath}
                    onRevealPathConsumed={clearGalleryRevealPath}
                    selection={browseSelection}
                    favorites={{
                        paths: favoritePaths,
                        count: favoriteImages.length,
                        missingCount: favoritesMissingCount,
                        pendingCount,
                        onToggle: (path, favorite) => {
                            void setFavorite(path, favorite);
                        },
                        onForgetMissing: () => {
                            void confirmForgetMissingFavorites();
                        }
                    }}
                    albums={{
                        worlds: worldFacets,
                        people: peopleSections,
                        avatars: avatars.data ?? [],
                        avatarsLoading: avatars.isLoading,
                        avatarsError: avatars.isError,
                        onOpen: openScreenshotAlbum
                    }}
                />
            ) : (
                <ScreenshotDetailViewer
                    readOnly={Boolean(detailDirectory)}
                    offline={detailDirectory?.online === false}
                    metadata={metadata}
                    metadataError={
                        indexedMetadata
                            ? currentImage?.error || ''
                            : metadataError
                    }
                    capturedAvatarName={capturedAvatarName}
                    imageUrl={imageUrl}
                    previewUrl={previewUrl}
                    placeholderUrl={thumbnailUrl}
                    isMetadataLoading={isMetadataLoading}
                    filmstripImages={filmstripImages}
                    positionLabel={
                        navigationIndex >= 0 && navigationPaths.length > 1
                            ? `${navigationIndex + 1}/${navigationPaths.length}`
                            : ''
                    }
                    canNavigatePrev={canNavigatePrev}
                    canNavigateNext={canNavigateNext}
                    isDetailsVisible={isDetailsVisible}
                    isFavorite={favoritePaths.has(metadata?.filePath || '')}
                    isVrcPlusSupporter={isVrcPlusSupporter}
                    isUploadingScreenshot={isUploadingScreenshot}
                    isDeletingMetadata={isDeletingMetadata}
                    isDeletingFile={isDeletingFile}
                    backLabel={
                        isSearchNavigation && searchRows.length
                            ? t('dialog.screenshot_metadata.back_to_results', {
                                  count: searchRows.length
                              })
                            : t('dialog.screenshot_metadata.gallery')
                    }
                    onBack={backFromDetail}
                    onNavigatePrev={() => {
                        void navigatePrev();
                    }}
                    onNavigateNext={() => {
                        void navigateNext();
                    }}
                    onSelectPath={updateRoutePath}
                    onToggleDetails={toggleDetailsVisible}
                    onToggleFavorite={toggleCurrentFavorite}
                    onCopyImage={() => {
                        void copyImage();
                    }}
                    onOpenPrint={() => {
                        if (metadata?.filePath) {
                            setPrintPaths([metadata.filePath]);
                        }
                    }}
                    onOpenFolder={() => {
                        void openFolder();
                    }}
                    onOpenFullscreen={() => setIsFullscreenOpen(true)}
                    onUpload={() => {
                        void uploadScreenshotToGallery();
                    }}
                    onDeleteMetadata={() => {
                        void deleteMetadata();
                    }}
                    onDeleteFile={() => {
                        void deleteScreenshotFile();
                    }}
                />
            )}

            {printPaths ? (
                <ScreenshotPrintDialog
                    open
                    paths={printPaths}
                    onOpenChange={(open) => {
                        if (!open) {
                            setPrintPaths(null);
                        }
                    }}
                />
            ) : null}

            <FullscreenImageViewer
                open={isFullscreenOpen}
                url={isFullscreenOpen ? imageUrl : ''}
                placeholderUrl={previewUrl || thumbnailUrl}
                originalResolution={metadata?.resolution}
                title={metadata?.fileName || 'Screenshot preview'}
                fileName={metadata?.fileName || ''}
                sourcePath={metadata?.filePath || ''}
                navigation={{
                    canNavigatePrev,
                    canNavigateNext,
                    onNavigatePrev: () => {
                        void navigatePrev();
                    },
                    onNavigateNext: () => {
                        void navigateNext();
                    }
                }}
                onClose={() => setIsFullscreenOpen(false)}
            />

            <FileDropOverlay
                active={fileDropActive}
                label={t('view.tools.file_drop.open_screenshot')}
            />
        </PageScaffold>
    );
}
