import type {
    ProfileHistoryEntry,
    ProfileHistoryField
} from '@/platform/tauri/bindings';

export const profileHistoryScope = 'dialog.user.profile_history';
export const profileHistoryFieldLabels: Record<ProfileHistoryField, string> = {
    bio: 'bio',
    bioLinks: 'bio_links',
    displayName: 'display_name',
    status: 'status',
    statusDescription: 'status_description',
    avatar: 'avatar',
    profilePicture: 'profile_picture',
    background: 'background',
    pronouns: 'pronouns',
    languages: 'languages',
    representedGroup: 'represented_group',
    allowAvatarCopying: 'allow_avatar_copying'
};

export type ProfileChange = Pick<
    ProfileHistoryEntry,
    'field' | 'before' | 'after'
>;

export interface ProfileHistoryGroup {
    id: string;
    observedAt: string;
    entries: ProfileHistoryEntry[];
}

export function groupProfileHistory(entries: ProfileHistoryEntry[]) {
    const groups: ProfileHistoryGroup[] = [];
    for (const entry of entries) {
        const { observedAt, source, rowId } = entry.cursor;
        const batch = source === 1 || source === 2 ? `status-${rowId}` : source;
        const batchId = `${observedAt}/${batch}`;
        const group = groups.at(-1);
        if (
            group?.id.startsWith(`${batchId}/`) &&
            !group.entries.some((row) => row.field === entry.field)
        ) {
            group.entries.push(entry);
        } else {
            groups.push({
                id: `${batchId}/${rowId}`,
                observedAt,
                entries: [entry]
            });
        }
    }
    return groups;
}

export function compareProfileHistory(
    groups: ProfileHistoryGroup[],
    selected: string[]
) {
    const indexes = selected.map((id) =>
        groups.findIndex((group) => group.id === id)
    );
    if (indexes.length !== 2 || indexes.some((index) => index < 0)) return null;
    const [newer, older] = indexes.sort((left, right) => left - right);
    const changes = new Map<ProfileHistoryField, ProfileChange>();
    const knownOlderValues = new Map(
        groups[older].entries.map((entry) => [entry.field, entry.after])
    );
    for (const group of groups.slice(newer, older).reverse()) {
        for (const entry of group.entries) {
            const existing = changes.get(entry.field);
            changes.set(entry.field, {
                field: entry.field,
                before: existing
                    ? existing.before
                    : (knownOlderValues.get(entry.field) ?? entry.before),
                after: entry.after
            });
        }
    }
    return {
        older: groups[older].observedAt,
        newer: groups[newer].observedAt,
        changes: [...changes.values()].filter(
            (entry) => entry.before !== entry.after
        )
    };
}

type DiffLine = { kind: 'context' | 'removed' | 'added'; text: string };

export function diffBioLines(before: string, after: string): DiffLine[] {
    const previous = before ? before.replaceAll('\r\n', '\n').split('\n') : [];
    const current = after ? after.replaceAll('\r\n', '\n').split('\n') : [];
    if ((previous.length + 1) * (current.length + 1) > 100_000) {
        return [
            ...previous.map((text): DiffLine => ({ kind: 'removed', text })),
            ...current.map((text): DiffLine => ({ kind: 'added', text }))
        ];
    }
    const common = previous.map(() => new Uint32Array(current.length + 1));
    common.push(new Uint32Array(current.length + 1));
    for (let row = previous.length - 1; row >= 0; row--) {
        for (let column = current.length - 1; column >= 0; column--) {
            common[row][column] =
                previous[row] === current[column]
                    ? common[row + 1][column + 1] + 1
                    : Math.max(
                          common[row + 1][column],
                          common[row][column + 1]
                      );
        }
    }
    const lines: DiffLine[] = [];
    let row = 0;
    let column = 0;
    while (row < previous.length || column < current.length) {
        if (row < previous.length && previous[row] === current[column]) {
            lines.push({ kind: 'context', text: previous[row++] });
            column++;
        } else if (
            row < previous.length &&
            (column === current.length ||
                common[row + 1][column] >= common[row][column + 1])
        ) {
            lines.push({ kind: 'removed', text: previous[row++] });
        } else {
            lines.push({ kind: 'added', text: current[column++] });
        }
    }
    return lines;
}
