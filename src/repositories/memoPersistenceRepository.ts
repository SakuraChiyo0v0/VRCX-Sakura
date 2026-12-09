import { isStaleMemoError } from '@/domain/entities/memoEditing';
import {
    commands,
    type AvatarMemoOutput,
    type MemoSaveResult,
    type UserMemoOutput,
    type UserNoteOutput,
    type WorldMemoOutput
} from '@/platform/tauri/bindings';
import { normalizePlatformError } from '@/platform/tauri/errors';
import { invokeTauri } from '@/platform/tauri/invoke';

interface SaveUserMemoInput {
    userId?: string;
    memo?: string;
    expectedEditedAt?: string | null;
    expectedMemo?: string;
}

interface SaveWorldMemoInput {
    worldId?: string;
    memo?: string;
    expectedMemo?: string;
}

interface SaveAvatarMemoInput {
    avatarId?: string;
    memo?: string;
    expectedMemo?: string;
}

type UserMemoListEntry = Pick<UserMemoOutput, 'userId' | 'memo'>;

function normalizeEntityId(value?: string | null) {
    return value?.trim() ?? '';
}

function invokeCheckedMemoSave(
    command: string,
    args: Record<string, unknown>
): Promise<MemoSaveResult> {
    return invokeTauri<MemoSaveResult>(command, args).catch(
        (error: unknown) => {
            if (isStaleMemoError(error)) throw error;
            throw normalizePlatformError(error);
        }
    );
}

function createEmptyUserMemo(userId = ''): UserMemoOutput {
    return {
        userId,
        editedAt: '',
        memo: ''
    };
}

function createEmptyWorldMemo(worldId = ''): WorldMemoOutput {
    return {
        worldId,
        editedAt: '',
        memo: ''
    };
}

function createEmptyAvatarMemo(avatarId = ''): AvatarMemoOutput {
    return {
        avatarId,
        editedAt: '',
        memo: ''
    };
}

async function getUserMemo(userId: string | null): Promise<UserMemoOutput> {
    const normalizedUserId = normalizeEntityId(userId);
    if (!normalizedUserId) {
        return createEmptyUserMemo();
    }

    return (
        (await commands.appMemoGetUser(normalizedUserId)) ??
        createEmptyUserMemo(normalizedUserId)
    );
}

async function getAllUserMemos(): Promise<UserMemoListEntry[]> {
    const rows = await commands.appMemoListUsers();
    return rows.map((row) => ({
        userId: row.userId,
        memo: row.memo
    }));
}

async function getAllUserNotes(
    ownerUserId: string | null = ''
): Promise<UserNoteOutput[]> {
    const normalizedOwnerUserId = normalizeEntityId(ownerUserId);
    if (!normalizedOwnerUserId) {
        return [];
    }

    return commands.appMemoListUserNotes(normalizedOwnerUserId);
}

async function saveUserMemo({
    userId,
    memo,
    expectedEditedAt,
    expectedMemo
}: SaveUserMemoInput): Promise<UserMemoOutput> {
    const normalizedUserId = normalizeEntityId(userId);
    if (!normalizedUserId) {
        throw new Error('MemoRepository.saveUserMemo requires a user id.');
    }

    const nextMemo = memo ?? '';
    const entry =
        expectedEditedAt === undefined
            ? await commands.appMemoSaveUser(normalizedUserId, nextMemo)
            : await invokeCheckedMemoSave('app__memo_save_user_checked', {
                  userId: normalizedUserId,
                  memo: nextMemo,
                  expectedEditedAt,
                  expectedMemo: expectedMemo ?? null
              });
    return nextMemo
        ? { userId: entry.entityId, editedAt: entry.editedAt, memo: entry.memo }
        : createEmptyUserMemo(normalizedUserId);
}

async function getWorldMemo(worldId: string | null): Promise<WorldMemoOutput> {
    const normalizedWorldId = normalizeEntityId(worldId);
    if (!normalizedWorldId) {
        return createEmptyWorldMemo();
    }

    return (
        (await commands.appMemoGetWorld(normalizedWorldId)) ??
        createEmptyWorldMemo(normalizedWorldId)
    );
}

async function saveWorldMemo({
    worldId,
    memo,
    expectedMemo
}: SaveWorldMemoInput): Promise<WorldMemoOutput> {
    const normalizedWorldId = normalizeEntityId(worldId);
    if (!normalizedWorldId) {
        throw new Error('MemoRepository.saveWorldMemo requires a world id.');
    }

    const nextMemo = memo ?? '';
    const entry =
        expectedMemo === undefined
            ? await commands.appMemoSaveWorld(normalizedWorldId, nextMemo)
            : await invokeCheckedMemoSave('app__memo_save_world_checked', {
                  worldId: normalizedWorldId,
                  memo: nextMemo,
                  expectedMemo
              });
    return nextMemo
        ? {
              worldId: entry.entityId,
              editedAt: entry.editedAt,
              memo: entry.memo
          }
        : createEmptyWorldMemo(normalizedWorldId);
}

async function getAvatarMemo(
    avatarId: string | null
): Promise<AvatarMemoOutput> {
    const normalizedAvatarId = normalizeEntityId(avatarId);
    if (!normalizedAvatarId) {
        return createEmptyAvatarMemo();
    }

    return (
        (await commands.appMemoGetAvatar(normalizedAvatarId)) ??
        createEmptyAvatarMemo(normalizedAvatarId)
    );
}

async function saveAvatarMemo({
    avatarId,
    memo,
    expectedMemo
}: SaveAvatarMemoInput): Promise<AvatarMemoOutput> {
    const normalizedAvatarId = normalizeEntityId(avatarId);
    if (!normalizedAvatarId) {
        throw new Error('MemoRepository.saveAvatarMemo requires an avatar id.');
    }

    const nextMemo = memo ?? '';
    const entry =
        expectedMemo === undefined
            ? await commands.appMemoSaveAvatar(normalizedAvatarId, nextMemo)
            : await invokeCheckedMemoSave('app__memo_save_avatar_checked', {
                  avatarId: normalizedAvatarId,
                  memo: nextMemo,
                  expectedMemo
              });
    return nextMemo
        ? {
              avatarId: entry.entityId,
              editedAt: entry.editedAt,
              memo: entry.memo
          }
        : createEmptyAvatarMemo(normalizedAvatarId);
}

const memoPersistenceRepository = Object.freeze({
    createEmptyUserMemo,
    createEmptyWorldMemo,
    createEmptyAvatarMemo,
    getUserMemo,
    getAllUserMemos,
    getAllUserNotes,
    saveUserMemo,
    getWorldMemo,
    saveWorldMemo,
    getAvatarMemo,
    saveAvatarMemo
});

export default memoPersistenceRepository;
