import { CopyIcon } from 'lucide-react';
import type { MouseEvent } from 'react';
import { useTranslation } from 'react-i18next';

import { EntityFactAction } from '../../EntityDialogScaffold';
import { useUserDialogClipboardActions } from '../useUserDialogClipboardActions';

export function ProfileTextCopyButton({
    label,
    text
}: {
    label: string;
    text: string;
}) {
    const { t } = useTranslation();
    const { copyUserText } = useUserDialogClipboardActions();

    if (!text.trim()) {
        return null;
    }

    return (
        <EntityFactAction
            label={t('accessibility.copy_value', { value: label })}
            icon={CopyIcon}
            onClick={() => copyUserText(text, label)}
        />
    );
}

export function isProfileTextSelection(event: MouseEvent<HTMLElement>) {
    const selection = window.getSelection();
    return (
        event.detail > 0 &&
        selection &&
        !selection.isCollapsed &&
        event.currentTarget.contains(selection.anchorNode)
    );
}
