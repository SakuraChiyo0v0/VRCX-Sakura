// @vitest-environment jsdom

import {
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor
} from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import en from '@/localization/en.json';
import { commands, type FriendNumberPreview } from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import '@/services/i18nService';

import { FriendNumberDialog } from './FriendNumberDialog';

vi.unmock('react-i18next');
vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appFriendNumbersSave: vi.fn(),
        appFriendNumbersPreview: vi.fn(),
        appFriendNumbersRestore: vi.fn()
    }
}));
vi.mock('@/services/toastService', () => ({ toast: { add: vi.fn() } }));
vi.mock('@/ui/text-input-context-menu', () => ({
    useTextInputContextMenu: () => ({})
}));

const copy = en.view.friend_list.recover;
const plan: FriendNumberPreview = {
    token: 'preview-one',
    rows: [
        {
            userId: 'usr_a',
            displayName: 'Anchor',
            previousNumber: 9,
            number: 1,
            basis: 'original'
        },
        {
            userId: 'usr_b',
            displayName: 'New',
            previousNumber: 1,
            number: 10,
            basis: 'added'
        },
        {
            userId: 'usr_c',
            displayName: 'Unknown',
            previousNumber: 11,
            number: 11,
            basis: 'estimated'
        }
    ]
};
const apply = copy.apply.replace('{total}', '2');

afterEach(() => {
    cleanup();
    vi.resetAllMocks();
});

it('previews first and restores the full plan rather than only search results', async () => {
    vi.mocked(commands.appFriendNumbersPreview).mockResolvedValue(plan);
    vi.mocked(commands.appFriendNumbersRestore).mockResolvedValue(null);
    const close = vi.fn();
    render(<FriendNumberDialog onClose={close} />);
    expect(await screen.findByText('Anchor')).toBeTruthy();
    expect(screen.getByText(copy.original)).toBeTruthy();
    expect(screen.getByText(copy.added)).toBeTruthy();
    expect(screen.getByText(copy.estimated)).toBeTruthy();
    expect(commands.appFriendNumbersRestore).not.toHaveBeenCalled();
    expect(commands.appFriendNumbersPreview).toHaveBeenCalledWith('vrcx');
    const input = screen.getByRole('searchbox');
    fireEvent.change(input, { target: { value: '9' } });
    expect(screen.getByText('Anchor')).toBeTruthy();
    expect(screen.queryByText('New')).toBeNull();
    fireEvent.change(input, { target: { value: 'new' } });
    expect(screen.getByText('New')).toBeTruthy();
    expect(screen.queryByText('Anchor')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: apply }));
    await waitFor(() => expect(close).toHaveBeenCalledOnce());
    expect(commands.appFriendNumbersRestore).toHaveBeenCalledWith(
        'vrcx',
        'preview-one'
    );
    expect(toast.add).toHaveBeenCalledWith({
        type: 'success',
        title: copy.done.replace('{total}', '2')
    });
});

it('discards late previews, handles missing and unchanged backups and never applies on cancel', async () => {
    const slow = Promise.withResolvers<FriendNumberPreview>();
    vi.mocked(commands.appFriendNumbersPreview)
        .mockReturnValueOnce(slow.promise)
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce({ ...plan, rows: [plan.rows[2]] });
    const close = vi.fn();
    render(<FriendNumberDialog onClose={close} />);
    fireEvent.click(screen.getByRole('button', { name: 'VRCX-0' }));
    expect(await screen.findByText(copy.missing)).toBeTruthy();
    slow.resolve(plan);
    fireEvent.click(screen.getByRole('button', { name: copy.backup }));
    expect(await screen.findByText(copy.same)).toBeTruthy();
    expect(screen.queryByText('Anchor')).toBeNull();
    expect(screen.queryByRole('button', { name: apply })).toBeNull();
    fireEvent.click(
        screen.getByRole('button', { name: en.common.actions.cancel })
    );
    expect(close).toHaveBeenCalledOnce();
    expect(commands.appFriendNumbersRestore).not.toHaveBeenCalled();
});

it('requires a fresh preview after a failed restore and prevents double submit', async () => {
    vi.mocked(commands.appFriendNumbersPreview)
        .mockResolvedValueOnce(plan)
        .mockResolvedValueOnce(null);
    const wait = Promise.withResolvers<null>();
    vi.mocked(commands.appFriendNumbersRestore).mockReturnValue(wait.promise);
    const close = vi.fn();
    render(<FriendNumberDialog onClose={close} />);
    const confirm = await screen.findByRole('button', { name: apply });
    fireEvent.click(confirm);
    fireEvent.click(confirm);
    expect(commands.appFriendNumbersRestore).toHaveBeenCalledOnce();
    wait.reject(new Error('stale'));
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(screen.queryByRole('button', { name: apply })).toBeNull();
    expect(close).not.toHaveBeenCalled();
    fireEvent.click(
        screen.getByRole('button', { name: en.common.action.retry })
    );
    expect(await screen.findByText(copy.missing)).toBeTruthy();
    expect(toast.add).not.toHaveBeenCalled();
});

it('saves a local reference explicitly and previews it without applying changes', async () => {
    vi.mocked(commands.appFriendNumbersPreview)
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce(plan);
    vi.mocked(commands.appFriendNumbersSave).mockResolvedValueOnce(true);
    render(<FriendNumberDialog onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: copy.snapshot }));
    const save = await screen.findByRole('button', {
        name: copy.snapshot_save
    });
    expect(commands.appFriendNumbersSave).not.toHaveBeenCalled();
    fireEvent.click(save);
    expect(await screen.findByText('Anchor')).toBeTruthy();
    expect(commands.appFriendNumbersPreview).toHaveBeenLastCalledWith(
        'snapshot'
    );
    expect(commands.appFriendNumbersRestore).not.toHaveBeenCalled();
});
