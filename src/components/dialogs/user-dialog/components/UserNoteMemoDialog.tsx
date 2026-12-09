import { useTranslation } from 'react-i18next';

import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import {
    Field,
    FieldDescription,
    FieldGroup,
    FieldLabel
} from '@/ui/shadcn/field';
import { Textarea } from '@/ui/shadcn/textarea';

export type UserNoteMemoDialogProps = {
    open: boolean;
    targetLabel: string;
    note: string;
    memo: string;
    latestMemo?: string | null;
    saving: boolean;
    onOpenChange: (open: boolean) => void;
    onNoteChange: (note: string) => void;
    onMemoChange: (memo: string) => void;
    onCancel: () => void;
    onReviewLatest?: (keepDraft: boolean) => void;
    onSave: () => void;
};

export function UserNoteMemoDialog({
    open,
    targetLabel,
    note,
    memo,
    latestMemo = null,
    saving,
    onOpenChange,
    onNoteChange,
    onMemoChange,
    onCancel,
    onReviewLatest,
    onSave
}: UserNoteMemoDialogProps) {
    const { t } = useTranslation();

    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent className="sm:max-w-xl">
                <DialogHeader>
                    <DialogTitle>
                        {t('dialog.user.note_memo.header')}
                    </DialogTitle>
                    {targetLabel ? (
                        <DialogDescription>{targetLabel}</DialogDescription>
                    ) : null}
                </DialogHeader>
                <FieldGroup>
                    <Field>
                        <FieldLabel htmlFor="user-note-memo-note">
                            {t('dialog.user.info.note')}
                        </FieldLabel>
                        <Textarea
                            id="user-note-memo-note"
                            value={note}
                            maxLength={256}
                            disabled={saving}
                            className="min-h-24 resize-y"
                            onChange={(event) =>
                                onNoteChange(event.target.value)
                            }
                        />
                        <FieldDescription className="text-right text-xs">
                            {String(note || '').length}/256
                        </FieldDescription>
                    </Field>
                    <Field>
                        <FieldLabel htmlFor="user-note-memo-memo">
                            {t('dialog.user.info.memo')}
                        </FieldLabel>
                        <Textarea
                            id="user-note-memo-memo"
                            value={memo}
                            disabled={saving}
                            className="min-h-32 resize-y"
                            onChange={(event) =>
                                onMemoChange(event.target.value)
                            }
                        />
                    </Field>
                </FieldGroup>
                {latestMemo !== null && onReviewLatest ? (
                    <div className="bg-muted/45 space-y-2 rounded-lg p-3">
                        <p className="text-sm font-medium">
                            {t(
                                'view.settings.integrations.memo_sync.latest_memo'
                            )}
                        </p>
                        <p className="max-h-40 overflow-auto text-sm break-words whitespace-pre-wrap">
                            {latestMemo ||
                                t(
                                    'view.settings.integrations.memo_sync.deleted'
                                )}
                        </p>
                        <div className="flex flex-wrap gap-2">
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                onClick={() => onReviewLatest(true)}
                            >
                                {t(
                                    'view.settings.integrations.memo_sync.keep_editing'
                                )}
                            </Button>
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                onClick={() => onReviewLatest(false)}
                            >
                                {t(
                                    'view.settings.integrations.memo_sync.use_latest'
                                )}
                            </Button>
                        </div>
                    </div>
                ) : null}
                <DialogFooter>
                    <Button
                        type="button"
                        variant="outline"
                        disabled={saving}
                        onClick={onCancel}
                    >
                        {t('common.actions.cancel')}
                    </Button>
                    <Button
                        type="button"
                        disabled={saving || latestMemo !== null}
                        onClick={onSave}
                    >
                        {t('common.actions.save')}
                    </Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
