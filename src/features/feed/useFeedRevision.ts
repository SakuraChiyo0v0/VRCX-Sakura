import { useEffect, useState } from 'react';

import { useOfflineRecordStore } from '@/state/offlineRecordStore';

// Finish an in-flight page before rereading its window. Multiple changes
// during the request collapse into a single refresh with the new page size.
export function useFeedRevision(loadingOlder: boolean) {
    const revision = useOfflineRecordStore((state) => state.feedRevision);
    const [visibleRevision, setVisibleRevision] = useState(revision);
    useEffect(() => {
        if (!loadingOlder) setVisibleRevision(revision);
    }, [loadingOlder, revision]);
    return visibleRevision;
}
