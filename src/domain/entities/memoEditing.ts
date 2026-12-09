import { isRecord } from '@/shared/utils/record';

export function isStaleMemoError(error: unknown) {
    return isRecord(error) && error.code === 'memo_sync_stale';
}
