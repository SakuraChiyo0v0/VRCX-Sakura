import { Upload } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { LoadingState } from '@/components/layout/PageScaffold';
import { ImageCropDialog } from '@/components/media/ImageCropDialog';
import { VrcPlusLockedNotice } from '@/components/media/VrcPlusLockedNotice';
import { SelectableTile } from '@/components/tile/SelectableTile';
import vrchatMediaRepository from '@/repositories/vrchatMediaRepository';
import { toast } from '@/services/toastService';
import { IMAGE_UPLOAD_ACCEPT } from '@/shared/constants/imageUpload';
import {
    isProfileMediaFileUsableWithoutVrcPlus,
    type ProfileMediaField
} from '@/shared/utils/currentUserMedia';
import { convertFileUrlToImageUrl } from '@/shared/utils/entityMedia';
import { extractFileId } from '@/shared/utils/fileUtils';
import {
    readFileAsBase64,
    validateImageUploadFile,
    withUploadTimeout
} from '@/shared/utils/imageUpload';
import { Button } from '@/ui/shadcn/button';
import { Input } from '@/ui/shadcn/input';

import { getLatestFileUrl, type MediaFile } from '../../ProfileMediaPanel';
import { resolveUserDialogBannerColor } from '../userDialogProfileAppearance';
import type { UserDialogProfileRecord } from '../userDialogProfileTypes';

const DEFAULT_BANNER_COLOR = '#2cc968';
const AVATAR_PENDING_KEY = 'avatar';
const COLOR_PENDING_KEY = 'color';

function resolveCurrentSelection(
    field: ProfileMediaField,
    profile: UserDialogProfileRecord
) {
    if (field === 'userIcon') {
        const fileId = extractFileId(
            typeof profile.userIcon === 'string' ? profile.userIcon : ''
        );
        return { fileId, avatar: !fileId, color: '' };
    }
    const color = resolveUserDialogBannerColor(profile);
    const fileId =
        color || profile.bannerType === 'avatarBanner'
            ? ''
            : extractFileId(
                  typeof profile.bannerCustomUrl === 'string'
                      ? profile.bannerCustomUrl
                      : ''
              );
    return { fileId, avatar: !color && !fileId, color };
}

export function UserProfileMediaPicker({
    field,
    profile,
    isVrcPlus,
    busy,
    onSetFile,
    onSetBannerColor
}: {
    field: ProfileMediaField;
    profile: UserDialogProfileRecord;
    isVrcPlus: boolean;
    busy: boolean;
    onSetFile: (field: ProfileMediaField, fileId: string) => Promise<unknown>;
    onSetBannerColor: (hexColor: string) => Promise<unknown>;
}) {
    const { t } = useTranslation();
    const [files, setFiles] = useState<MediaFile[]>([]);
    const [loading, setLoading] = useState(true);
    const [pendingKey, setPendingKey] = useState('');
    const [cropFile, setCropFile] = useState<File | null>(null);
    const uploadInputRef = useRef<HTMLInputElement | null>(null);
    const current = resolveCurrentSelection(field, profile);
    const [colorDraft, setColorDraft] = useState(
        current.color || DEFAULT_BANNER_COLOR
    );
    const [showColorEditor, setShowColorEditor] = useState(
        Boolean(current.color)
    );
    const isBanner = field === 'banner';
    const canUpload = isBanner || isVrcPlus;
    const pending = busy || Boolean(pendingKey);
    const isLocked = (file: MediaFile) =>
        !isVrcPlus && !isProfileMediaFileUsableWithoutVrcPlus(field, file);
    const hasLockedFiles = files.some(isLocked);
    const vrcPlusHint = t('dialog.inventory.requires_vrc_plus');
    const aspectClassName = isBanner ? 'aspect-[4/3]' : 'aspect-square';
    const uploadLabel = isBanner
        ? t('dialog.user.profile_media.upload_banner')
        : t('dialog.user.profile_media.upload_profile_icon');
    const avatarImageUrl = convertFileUrlToImageUrl(
        isBanner
            ? profile.currentAvatarImageUrl
            : profile.currentAvatarThumbnailImageUrl,
        512
    );

    useEffect(() => {
        let active = true;
        setLoading(true);
        vrchatMediaRepository
            .getFileList({ n: 100, tag: isBanner ? 'gallery' : 'icon' })
            .then(({ json }) => {
                if (active) {
                    setFiles(Array.isArray(json) ? [...json].reverse() : []);
                }
            })
            .catch((error: unknown) => {
                if (active) {
                    toast.add({
                        type: 'error',
                        title:
                            error instanceof Error
                                ? error.message
                                : t('view.tools.toast.failed_to_load_value', {
                                      value: field
                                  })
                    });
                }
            })
            .finally(() => {
                if (active) {
                    setLoading(false);
                }
            });
        return () => {
            active = false;
        };
    }, [field, isBanner, t]);

    async function run(key: string, task: () => Promise<unknown>) {
        setPendingKey(key);
        try {
            await task();
        } finally {
            setPendingKey('');
        }
    }

    async function uploadAndApply(blob: Blob) {
        if (!canUpload) return;
        setPendingKey('upload');
        try {
            const base64Body = await readFileAsBase64(blob);
            const args = await withUploadTimeout(
                isBanner
                    ? vrchatMediaRepository.uploadGalleryImage(base64Body)
                    : vrchatMediaRepository.uploadVrcPlusIcon(base64Body)
            );
            const fileId =
                args.json && typeof args.json.id === 'string'
                    ? args.json.id
                    : '';
            if (!fileId) {
                throw new Error(t('dialog.user.profile_edit.upload_failed'));
            }
            const applied = await onSetFile(field, fileId);
            if (applied !== false) setCropFile(null);
        } catch (error) {
            toast.add({
                type: 'error',
                title:
                    error instanceof Error
                        ? error.message
                        : t('dialog.user.profile_edit.upload_failed')
            });
        } finally {
            setPendingKey('');
        }
    }

    return (
        <div className="flex flex-col gap-3">
            {hasLockedFiles ? <VrcPlusLockedNotice /> : null}
            <div>
                <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={pending || !canUpload}
                    onClick={() => uploadInputRef.current?.click()}
                >
                    <Upload data-icon="inline-start" />
                    {uploadLabel}
                </Button>
                <Input
                    ref={uploadInputRef}
                    type="file"
                    accept={IMAGE_UPLOAD_ACCEPT}
                    aria-label={uploadLabel}
                    className="hidden"
                    disabled={pending || !canUpload}
                    onChange={(event) => {
                        const input = event.currentTarget;
                        const file = input.files?.[0];
                        input.value = '';
                        if (!file || !canUpload) return;
                        const validation = validateImageUploadFile(file);
                        if (!validation.ok) {
                            toast.add({
                                type: 'error',
                                title:
                                    validation.reason === 'too_large'
                                        ? t(
                                              'dialog.avatar.toast.selected_file_is_too_large'
                                          )
                                        : t(
                                              'dialog.avatar.toast.selected_file_is_not_an_image'
                                          )
                            });
                            return;
                        }
                        setShowColorEditor(false);
                        setCropFile(file);
                    }}
                />
            </div>
            {isBanner && showColorEditor ? (
                <div className="border-border bg-muted/20 flex flex-wrap items-center gap-2 rounded-lg border p-2">
                    <label className="flex shrink-0 items-center gap-1.5 text-xs font-medium">
                        <span className="text-muted-foreground">
                            {t('dialog.user.profile_edit.solid_color')}
                        </span>
                        <Input
                            type="color"
                            value={colorDraft}
                            disabled={pending}
                            onChange={(event) =>
                                setColorDraft(event.target.value)
                            }
                            className="size-8 shrink-0 cursor-pointer p-0.5"
                        />
                    </label>
                    <Button
                        type="button"
                        size="sm"
                        className="ms-auto"
                        disabled={pending || colorDraft === current.color}
                        onClick={() =>
                            run(COLOR_PENDING_KEY, () =>
                                onSetBannerColor(colorDraft)
                            )
                        }
                    >
                        {t('dialog.user.profile_edit.apply_color')}
                    </Button>
                </div>
            ) : null}
            <div
                className={
                    isBanner
                        ? 'grid grid-cols-2 gap-2 sm:grid-cols-3'
                        : 'grid grid-cols-3 gap-2 sm:grid-cols-4'
                }
            >
                <SelectableTile
                    label={t('dialog.user.profile_edit.avatar_image')}
                    showLabel
                    imageUrl={avatarImageUrl}
                    imageClassName="size-full object-cover"
                    aspectClassName={aspectClassName}
                    isCurrent={current.avatar}
                    busy={pendingKey === AVATAR_PENDING_KEY}
                    inert={pending || current.avatar}
                    onClick={() => {
                        setShowColorEditor(false);
                        run(AVATAR_PENDING_KEY, () => onSetFile(field, ''));
                    }}
                />
                {isBanner ? (
                    <SelectableTile
                        label={t('dialog.user.profile_edit.solid_color')}
                        showLabel
                        fallbackIcon={false}
                        previewStyle={{ backgroundColor: colorDraft }}
                        aspectClassName={aspectClassName}
                        isCurrent={
                            Boolean(current.color) &&
                            colorDraft === current.color
                        }
                        busy={pendingKey === COLOR_PENDING_KEY}
                        inert={pending}
                        onClick={() => setShowColorEditor(true)}
                    />
                ) : null}
                {loading
                    ? null
                    : files.map((file) => {
                          const locked = isLocked(file);
                          const isCurrent = current.fileId === file.id;
                          return (
                              <SelectableTile
                                  key={file.id}
                                  label={
                                      locked
                                          ? vrcPlusHint
                                          : isBanner
                                            ? t(
                                                  'dialog.gallery_icons.use_banner'
                                              )
                                            : t(
                                                  'dialog.gallery_icons.use_profile_icon'
                                              )
                                  }
                                  imageUrl={getLatestFileUrl(file)}
                                  imageClassName="size-full object-cover"
                                  aspectClassName={aspectClassName}
                                  isCurrent={isCurrent}
                                  locked={locked}
                                  showLockIcon
                                  busy={pendingKey === file.id}
                                  inert={pending || locked || isCurrent}
                                  onClick={() => {
                                      setShowColorEditor(false);
                                      run(file.id, () =>
                                          onSetFile(field, file.id)
                                      );
                                  }}
                              />
                          );
                      })}
            </div>
            {loading ? <LoadingState className="min-h-32" /> : null}
            <ImageCropDialog
                open={Boolean(cropFile)}
                file={cropFile}
                aspectRatio={isBanner ? 4 / 3 : 1}
                title={uploadLabel}
                profilePreview={{ kind: isBanner ? 'banner' : 'avatar' }}
                onOpenChange={(open) => {
                    if (!open) setCropFile(null);
                }}
                onConfirm={uploadAndApply}
            />
        </div>
    );
}
