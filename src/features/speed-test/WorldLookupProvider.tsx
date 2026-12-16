import {
    createContext,
    useContext,
    useLayoutEffect,
    useRef,
    useState,
    type ReactNode
} from 'react';

import {
    useResourceCatalog,
    type ResourceCatalog
} from '@/services/useResourceCatalog';
import {
    identifyWorlds,
    initialIdentification,
    type Identification
} from '@/services/worldIdentification';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useVrchatConfigStore } from '@/state/vrchatConfigStore';

type Run = { scope: string; owner: string; status: Identification };
function scopeOf(catalog: ResourceCatalog) {
    return JSON.stringify([
        catalog.owner,
        catalog.useLocal ? catalog.data?.localRoot : catalog.workspace,
        catalog.id
    ]);
}

function useIdentification() {
    const owner = useRuntimeStore((state) => state.auth.currentUserId) ?? '';
    const [visible, setVisible] = useState(false);
    const [run, setRun] = useState<Run | null>(null);
    const active = useRef<AbortController | null>(null);
    const [stopping, setStopping] = useState(false);
    const busy = run?.owner === owner && run.status.phase === 'running';
    const catalog = useResourceCatalog(owner, { active: visible || busy });
    const scope = scopeOf(catalog);
    const available = Boolean(
        catalog.owner && catalog.data && !catalog.stale && !catalog.failed
    );
    const latest = useRef(catalog);
    const status = run?.scope === scope ? run.status : null;

    useLayoutEffect(() => {
        latest.current = catalog;
    });

    useLayoutEffect(() => {
        if (
            run &&
            (run.owner !== owner ||
                (busy && (!available || run.scope !== scope)))
        ) {
            const controller = active.current;
            active.current = null;
            controller?.abort();
            setRun(null);
            setStopping(false);
        }
    }, [available, busy, owner, run, scope]);

    useLayoutEffect(
        () => () => {
            const controller = active.current;
            active.current = null;
            controller?.abort();
        },
        []
    );

    function start(manualId?: string) {
        if (!available || active.current || busy) return;
        const controller = new AbortController();
        active.current = controller;
        const resume =
            !manualId && !status?.manual && status?.remaining.length
                ? status
                : undefined;
        const source = () => {
            const current = latest.current;
            return active.current === controller &&
                useRuntimeStore.getState().auth.currentUserId === owner &&
                scopeOf(current) === scope &&
                !current.failed &&
                !current.stale &&
                current.data
                ? current
                : null;
        };
        const progress = (next: Identification) => {
            if (active.current !== controller) return;
            setRun({ scope, owner, status: next });
            if (next.phase !== 'running') {
                active.current = null;
                setStopping(false);
            }
        };
        progress({
            ...(resume ?? initialIdentification(Boolean(manualId))),
            phase: 'running',
            remaining: []
        });
        void identifyWorlds({
            source,
            manualId,
            resume,
            progress,
            signal: controller.signal,
            sdk: String(
                useVrchatConfigStore.getState().snapshot?.sdkUnityVersion || ''
            )
        });
    }

    function stop() {
        if (active.current) {
            setStopping(true);
            active.current.abort();
        }
    }

    return { catalog, setVisible, start, stop, status, busy, stopping };
}

const IdentificationContext = createContext<ReturnType<
    typeof useIdentification
> | null>(null);

export function WorldLookupProvider({ children }: { children: ReactNode }) {
    const session = useIdentification();
    return (
        <IdentificationContext.Provider value={session}>
            {children}
        </IdentificationContext.Provider>
    );
}

export function useWorldLookup() {
    const session = useContext(IdentificationContext);
    if (!session) throw new Error('Missing WorldLookupProvider');
    return session;
}

export function useLookupRunning() {
    return useContext(IdentificationContext)?.busy ?? false;
}
