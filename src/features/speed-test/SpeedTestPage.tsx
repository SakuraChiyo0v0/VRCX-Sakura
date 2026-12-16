import { PlayIcon, RefreshCwIcon, SquareIcon } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { PageBody, PageScaffold } from '@/components/layout/PageScaffold';
import { ToolPageHeader } from '@/components/layout/ToolPageHeader';
import { cn } from '@/lib/utils';
import { commands, type SpeedTestReport } from '@/platform/tauri/bindings';
import { useFavoriteStore } from '@/state/favoriteStore';
import { useRuntimeStore } from '@/state/runtimeStore';
import { Button } from '@/ui/shadcn/button';
import {
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle
} from '@/ui/shadcn/card';
import { Input } from '@/ui/shadcn/input';
import { Tabs, TabsList, TabsTab, TabsPanel } from '@/ui/shadcn/tabs';

import { CachePanel } from './CachePanel';
import { GameDownloads } from './GameDownloads';
import {
    evaluateSpeedTest,
    formatSpeed,
    isVariantUrl,
    overallSpeed,
    specificTarget,
    loadAvatarSpeedTestTargets,
    loadWorldSpeedTestTargets,
    MIN_EVALUABLE_BYTES,
    speedTestFailure,
    speedTimeline,
    type SpeedTestProgressSample,
    type SpeedTestTarget,
    type SpeedTestTargetKind
} from './speedTest';
import { useLookupRunning } from './WorldLookupProvider';

type Slots<T> = Record<SpeedTestTargetKind, T>;

type TargetSlot = {
    targets: SpeedTestTarget[];
    index: number;
    loading: boolean;
    error: string | null;
};

type SlotStatus = 'idle' | 'running' | 'done' | 'stopped' | 'error';

type SlotResult = {
    status: SlotStatus;
    samples: SpeedTestProgressSample[];
    report: SpeedTestReport | null;
    error: string | null;
};

/** 与后端约定的单次测速时长上限，只用于显示进度。 */
const MAX_DURATION_MS = 10000;
const POLL_INTERVAL_MS = 250;
const I18N_PREFIX = 'speed_test';

const TARGET_KINDS: SpeedTestTargetKind[] = ['world', 'avatar'];

function createTargetSlots(): Slots<TargetSlot> {
    return {
        world: { targets: [], index: 0, loading: true, error: null },
        avatar: { targets: [], index: 0, loading: true, error: null }
    };
}

function createSlotResult(): SlotResult {
    return { status: 'idle', samples: [], report: null, error: null };
}

function createResultSlots(): Slots<SlotResult> {
    return { world: createSlotResult(), avatar: createSlotResult() };
}

function formatMiB(bytes: number): string {
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatSeconds(elapsedMs: number): string {
    return `${(elapsedMs / 1000).toFixed(1)} s`;
}

function currentTarget(slot: TargetSlot): SpeedTestTarget | null {
    return slot.targets[slot.index] ?? null;
}

function SpeedChart({
    samples,
    active
}: {
    samples: SpeedTestProgressSample[];
    active: boolean;
}) {
    const speeds = speedTimeline(samples);
    const max = Math.max(...speeds, 0);
    const points = speeds
        .map((speed, index) => {
            const x = (index / Math.max(speeds.length - 1, 1)) * 300;
            const y = 68 - (max > 0 ? (speed / max) * 60 : 0);
            return `${x.toFixed(1)},${y.toFixed(1)}`;
        })
        .join(' ');
    return (
        <svg
            aria-hidden="true"
            className="h-20 w-full"
            preserveAspectRatio="none"
            viewBox="0 0 300 72"
        >
            <polyline
                className={cn(
                    'fill-none',
                    active ? 'stroke-primary' : 'stroke-muted-foreground/60'
                )}
                points={points}
                strokeLinecap="round"
                strokeLinejoin="round"
                strokeWidth="2"
                vectorEffect="non-scaling-stroke"
            />
        </svg>
    );
}

function Stat({ label, value }: { label: string; value: string }) {
    return (
        <div className="flex min-w-0 flex-col gap-0.5">
            <span className="text-muted-foreground text-xs">{label}</span>
            <span className="text-sm font-medium wrap-anywhere tabular-nums">
                {value}
            </span>
        </div>
    );
}

export function SpeedTestPage() {
    const { t } = useTranslation();
    const identifying = useLookupRunning();
    const [tab, setTab] = useState(identifying ? 'cache' : 'network');
    const [inputs, setInputs] = useState<Slots<string>>({
        world: '',
        avatar: ''
    });
    const [targets, setTargets] =
        useState<Slots<TargetSlot>>(createTargetSlots);
    const [results, setResults] =
        useState<Slots<SlotResult>>(createResultSlots);
    const [activeKind, setActiveKind] = useState<SpeedTestTargetKind | null>(
        null
    );
    const runToken = useRef(0);
    const activeRequest = useRef<Promise<SpeedTestReport> | null>(null);
    const [stopping, setStopping] = useState(false);
    const targetLoads = useRef<Slots<number>>({ world: 0, avatar: 0 });
    const currentUserId = useRuntimeStore((state) => state.auth.currentUserId);
    const describeError = useCallback(
        (error: unknown) => {
            const failure = speedTestFailure(error);
            return t(`${I18N_PREFIX}.${failure.key}`, {
                status: failure.status
            });
        },
        [t]
    );

    const updateTargets = useCallback(
        (
            kind: SpeedTestTargetKind,
            update: (slot: TargetSlot) => TargetSlot
        ) => {
            setTargets((previous) => ({
                ...previous,
                [kind]: update(previous[kind])
            }));
        },
        []
    );

    const updateResult = useCallback(
        (
            kind: SpeedTestTargetKind,
            update: (slot: SlotResult) => SlotResult
        ) => {
            setResults((previous) => ({
                ...previous,
                [kind]: update(previous[kind])
            }));
        },
        []
    );

    const loadTargets = useCallback(
        async (kind: SpeedTestTargetKind, input = '') => {
            const token = ++targetLoads.current[kind];
            updateResult(kind, createSlotResult);
            updateTargets(kind, (slot) => ({
                ...slot,
                targets: [],
                index: 0,
                loading: true,
                error: null
            }));
            try {
                const custom = input ? await specificTarget(kind, input) : null;
                const list = input
                    ? custom
                        ? [custom]
                        : []
                    : kind === 'world'
                      ? await loadWorldSpeedTestTargets()
                      : await loadAvatarSpeedTestTargets(
                            useRuntimeStore.getState().auth.currentUserSnapshot
                                ?.currentAvatar,
                            useFavoriteStore.getState().favoriteAvatarIds
                        );
                if (token !== targetLoads.current[kind]) return;
                updateTargets(kind, (slot) => ({
                    ...slot,
                    targets: list,
                    index: 0,
                    loading: false,
                    error:
                        input && !list.length
                            ? t('catalog.invalidTarget')
                            : null
                }));
            } catch (error) {
                if (token !== targetLoads.current[kind]) return;
                updateTargets(kind, (slot) => ({
                    ...slot,
                    targets: [],
                    loading: false,
                    error: describeError(error)
                }));
            }
        },
        [describeError, updateTargets, updateResult, t]
    );

    useEffect(() => {
        const loads = targetLoads.current;
        setInputs({ world: '', avatar: '' });
        setActiveKind(null);
        setStopping(false);
        for (const kind of TARGET_KINDS) {
            void loadTargets(kind);
        }
        return () => {
            // 离开页面时中止尚未结束的测速。
            runToken.current += 1;
            for (const kind of TARGET_KINDS) {
                loads[kind] += 1;
            }
            if (activeRequest.current)
                void commands.appSpeedTestCancel().catch(() => undefined);
        };
    }, [currentUserId, loadTargets]);

    const measure = useCallback(
        async (
            kind: SpeedTestTargetKind,
            candidates: SpeedTestTarget[],
            token: number
        ): Promise<SpeedTestReport | null> => {
            updateResult(kind, () => ({
                status: 'running',
                samples: [],
                report: null,
                error: null
            }));
            let attempt = 0;
            const timer = window.setInterval(() => {
                const current = attempt;
                void commands
                    .appSpeedTestProgress()
                    .then((progress) => {
                        if (runToken.current !== token || current !== attempt) {
                            return;
                        }
                        updateResult(kind, (slot) => ({
                            ...slot,
                            samples: [
                                ...slot.samples,
                                {
                                    elapsedMs: progress.elapsedMs,
                                    bytes: progress.bytes
                                }
                            ]
                        }));
                    })
                    // 轮询失败时沿用上一次的进度。
                    .catch(() => undefined);
            }, POLL_INTERVAL_MS);
            try {
                for (const [index, target] of candidates.entries()) {
                    if (runToken.current !== token) return null;
                    attempt++;
                    try {
                        activeRequest.current = commands.appSpeedTestRun({
                            url: target.url
                        });
                        const report = await activeRequest.current;
                        if (runToken.current === token) {
                            updateResult(kind, (slot) => ({
                                ...slot,
                                status:
                                    report.end === 'cancelled'
                                        ? 'stopped'
                                        : 'done',
                                report
                            }));
                        }
                        return report;
                    } catch (error) {
                        if (runToken.current !== token) return null;
                        const next = candidates[index + 1];
                        if (next && speedTestFailure(error).tryNext) {
                            updateTargets(kind, (slot) => ({
                                ...slot,
                                index: Math.max(0, slot.targets.indexOf(next))
                            }));
                            updateResult(kind, (slot) => ({
                                ...slot,
                                samples: []
                            }));
                            continue;
                        }
                        updateResult(kind, (slot) => ({
                            ...slot,
                            status: 'error',
                            error: describeError(error)
                        }));
                        return null;
                    }
                }
                return null;
            } finally {
                attempt++;
                if (runToken.current === token) activeRequest.current = null;
                window.clearInterval(timer);
            }
        },
        [describeError, updateResult, updateTargets]
    );

    const start = useCallback(async () => {
        if (TARGET_KINDS.some((kind) => targets[kind].loading)) return;
        setResults(createResultSlots());
        const token = runToken.current + 1;
        runToken.current = token;
        // 两项依次进行，避免同时下载互相抢带宽。
        for (const kind of TARGET_KINDS) {
            if (runToken.current !== token) {
                return;
            }
            const slot = targets[kind];
            const candidates = [
                ...slot.targets.slice(slot.index),
                ...slot.targets.slice(0, slot.index)
            ].slice(0, 3);
            if (!candidates.length) continue;
            setActiveKind(kind);
            const report = await measure(kind, candidates, token);
            if (runToken.current !== token) return;
            if (report?.end === 'cancelled') break;
        }
        setActiveKind(null);
    }, [measure, targets]);

    const stop = useCallback(async () => {
        const token = ++runToken.current;
        setStopping(true);
        // Wait for the pending request to unwind before allowing another run.
        await Promise.allSettled([
            commands.appSpeedTestCancel(),
            activeRequest.current
        ]);
        if (runToken.current !== token) return;
        activeRequest.current = null;
        for (const kind of TARGET_KINDS) {
            updateResult(kind, (slot) =>
                slot.status === 'running'
                    ? { ...slot, status: 'stopped' }
                    : slot
            );
        }
        setActiveKind(null);
        setStopping(false);
    }, [updateResult]);

    function cycleTarget(kind: SpeedTestTargetKind) {
        updateResult(kind, createSlotResult);
        updateTargets(kind, (current) => ({
            ...current,
            index: (current.index + 1) % Math.max(current.targets.length, 1)
        }));
    }

    const hasTarget =
        TARGET_KINDS.every((kind) => !targets[kind].loading) &&
        TARGET_KINDS.some((kind) => currentTarget(targets[kind]));
    const hasResult = TARGET_KINDS.some(
        (kind) => results[kind].status !== 'idle'
    );
    const measuredRates = TARGET_KINDS.flatMap((kind) => {
        const report = results[kind].report;
        const average = report ? overallSpeed(report) : null;
        return results[kind].status === 'done' &&
            report &&
            report.bytes >= MIN_EVALUABLE_BYTES &&
            average !== null
            ? [average]
            : [];
    });
    const overallVerdict = evaluateSpeedTest(
        measuredRates.length === TARGET_KINDS.length
            ? Math.min(...measuredRates)
            : null
    );

    function renderSlot(kind: SpeedTestTargetKind) {
        const slot = targets[kind];
        const result = results[kind];
        const target = currentTarget(slot);
        const report = result.report;
        const running = result.status === 'running';
        const speeds = speedTimeline(result.samples);
        const firstSample = result.samples.find((sample) => sample.bytes > 0);
        const lastSample = result.samples[result.samples.length - 1];
        const progress =
            result.status === 'done'
                ? 100
                : running && firstSample && lastSample
                  ? Math.min(
                        ((lastSample.elapsedMs - firstSample.elapsedMs) /
                            MAX_DURATION_MS) *
                            100,
                        100
                    )
                  : 0;
        const verdict = evaluateSpeedTest(
            report && report.bytes >= MIN_EVALUABLE_BYTES
                ? overallSpeed(report)
                : null
        );
        const statusText =
            result.status === 'error'
                ? t(`${I18N_PREFIX}.error`, { message: result.error ?? '' })
                : t(`${I18N_PREFIX}.${result.status}`);

        return (
            <Card key={kind}>
                <CardHeader>
                    <CardTitle className="flex flex-wrap items-center gap-2">
                        <span>{t(`${I18N_PREFIX}.${kind}`)}</span>
                        <span
                            className={cn(
                                'text-muted-foreground text-xs font-normal',
                                running && 'text-primary'
                            )}
                        >
                            {statusText}
                        </span>
                        <Button
                            type="button"
                            className="ml-auto"
                            disabled={activeKind !== null || slot.loading}
                            onClick={() => {
                                if (slot.targets.length > 1) {
                                    cycleTarget(kind);
                                } else {
                                    void loadTargets(kind);
                                }
                            }}
                            size="sm"
                            variant="outline"
                        >
                            <RefreshCwIcon />
                            {slot.targets.length > 1
                                ? t(`${I18N_PREFIX}.change_target`)
                                : t('common.actions.refresh')}
                        </Button>
                    </CardTitle>
                    <CardDescription>
                        {target
                            ? t(`${I18N_PREFIX}.target`, {
                                  name:
                                      target.name ||
                                      t(`${I18N_PREFIX}.target_unnamed`)
                              })
                            : slot.loading
                              ? t(`${I18N_PREFIX}.preparing`)
                              : slot.error
                                ? t(`${I18N_PREFIX}.error`, {
                                      message: slot.error
                                  })
                                : kind === 'avatar'
                                  ? t(`${I18N_PREFIX}.no_target_hint`)
                                  : t('common.no_data')}
                    </CardDescription>
                    {target ? (
                        <p className="text-muted-foreground text-xs">
                            {t(
                                isVariantUrl(target.url)
                                    ? 'catalog.securitySource'
                                    : 'catalog.otherSource'
                            )}
                        </p>
                    ) : null}
                    <form
                        className="flex min-w-0 gap-2"
                        onSubmit={(e) => {
                            e.preventDefault();
                            if (
                                !activeKind &&
                                !slot.loading &&
                                inputs[kind].trim()
                            )
                                void loadTargets(kind, inputs[kind].trim());
                        }}
                    >
                        <Input
                            aria-label={t('catalog.input_' + kind)}
                            placeholder={t('catalog.input_' + kind)}
                            value={inputs[kind]}
                            onChange={(e) =>
                                setInputs({ ...inputs, [kind]: e.target.value })
                            }
                            disabled={Boolean(activeKind) || slot.loading}
                        />
                        <Button
                            type="submit"
                            size="sm"
                            variant="outline"
                            disabled={
                                Boolean(activeKind) ||
                                slot.loading ||
                                !inputs[kind].trim()
                            }
                        >
                            {t('catalog.useTarget')}
                        </Button>
                    </form>
                </CardHeader>
                {target ? (
                    <CardContent className="flex flex-col gap-4">
                        <div className="flex items-baseline gap-2">
                            <span className="text-3xl font-semibold tabular-nums">
                                {running
                                    ? formatSpeed(speeds[speeds.length - 1])
                                    : report && result.status === 'done'
                                      ? overallSpeed(report) === null
                                          ? '—'
                                          : formatSpeed(overallSpeed(report))
                                      : '—'}
                            </span>
                            <span className="text-muted-foreground text-sm">
                                {running
                                    ? t(`${I18N_PREFIX}.live_speed`)
                                    : t('catalog.overallSpeed')}
                            </span>
                        </div>
                        <SpeedChart active={running} samples={result.samples} />
                        <div
                            aria-valuemax={100}
                            aria-valuemin={0}
                            aria-valuenow={Math.round(progress)}
                            className="bg-muted h-1.5 overflow-hidden rounded-full"
                            role="progressbar"
                        >
                            <div
                                className="bg-primary h-full transition-[width] duration-(--motion-standard) ease-(--ease-out-ui) motion-reduce:transition-none"
                                style={{ width: `${progress}%` }}
                            />
                        </div>
                        <div className="grid grid-cols-2 gap-3 sm:grid-cols-[1fr_1fr_1fr_1.35fr]">
                            <Stat
                                label={t('catalog.transferSpeed')}
                                value={
                                    report?.averageBytesPerSecond == null
                                        ? '—'
                                        : formatSpeed(
                                              report.averageBytesPerSecond
                                          )
                                }
                            />
                            <Stat
                                label={t(`${I18N_PREFIX}.peak_speed`)}
                                value={
                                    report?.peakBytesPerSecond == null
                                        ? '—'
                                        : formatSpeed(report.peakBytesPerSecond)
                                }
                            />
                            <Stat
                                label={t(`${I18N_PREFIX}.first_byte`)}
                                value={
                                    report
                                        ? `${report.timeToFirstByteMs} ms`
                                        : '—'
                                }
                            />
                            <Stat
                                label={t(`${I18N_PREFIX}.downloaded`)}
                                value={
                                    report
                                        ? `${formatMiB(report.bytes)} · ${formatSeconds(report.timeToFirstByteMs + report.elapsedMs)}`
                                        : '—'
                                }
                            />
                        </div>
                        {result.status === 'done' ? (
                            <p className="flex flex-col gap-0.5 text-sm">
                                <span className="font-medium">
                                    {t(`${I18N_PREFIX}.verdict_title`)}
                                </span>
                                <span>
                                    {t(
                                        verdict.level === 'unknown'
                                            ? verdict.key
                                            : 'speed_test.resource_' +
                                                  verdict.level
                                    )}
                                </span>
                            </p>
                        ) : null}
                    </CardContent>
                ) : null}
            </Card>
        );
    }

    return (
        <PageScaffold>
            <ToolPageHeader
                actions={
                    tab !== 'network' && !activeKind ? null : activeKind ? (
                        <Button
                            type="button"
                            onClick={() => void stop()}
                            disabled={stopping}
                            size="sm"
                            variant="destructive"
                        >
                            <SquareIcon />
                            {t(
                                `${I18N_PREFIX}.${stopping ? 'stopping' : 'stop'}`
                            )}
                        </Button>
                    ) : (
                        <Button
                            type="button"
                            disabled={!hasTarget}
                            onClick={() => void start()}
                            size="sm"
                        >
                            <PlayIcon />
                            {t(
                                `${I18N_PREFIX}.${hasResult ? 'retry' : 'start'}`
                            )}
                        </Button>
                    )
                }
                toolKey="speed-test"
            />
            <PageBody>
                <Tabs
                    value={tab}
                    onValueChange={(v) => setTab(String(v))}
                    className="min-h-0 flex-1 gap-4"
                >
                    <TabsList className="max-w-full flex-wrap">
                        {['network', 'records', 'cache'].map((key) => (
                            <TabsTab key={key} value={key}>
                                {t('catalog.' + key)}
                            </TabsTab>
                        ))}
                    </TabsList>
                    <TabsPanel
                        value="network"
                        className="min-h-0 overflow-y-auto"
                    >
                        <div className="flex flex-col gap-4">
                            <p className="text-muted-foreground text-xs">
                                {t('catalog.networkNote')}
                            </p>
                            <div className="grid gap-4 lg:grid-cols-2">
                                {TARGET_KINDS.map(renderSlot)}
                            </div>
                            <Card>
                                <CardContent className="flex flex-col gap-1">
                                    <span className="text-muted-foreground text-xs">
                                        {t(`${I18N_PREFIX}.overall_title`)}
                                    </span>
                                    <span className="text-sm">
                                        {measuredRates.length ===
                                        TARGET_KINDS.length
                                            ? t(overallVerdict.key)
                                            : hasResult && !activeKind
                                              ? t(
                                                    `${I18N_PREFIX}.overall_incomplete`
                                                )
                                              : t(
                                                    `${I18N_PREFIX}.overall_pending`
                                                )}
                                    </span>
                                    <p className="text-muted-foreground mt-2 text-xs">
                                        {t(`${I18N_PREFIX}.note`, {
                                            size: formatMiB(64 * 1024 * 1024),
                                            seconds: MAX_DURATION_MS / 1000
                                        })}
                                    </p>
                                </CardContent>
                            </Card>
                        </div>
                    </TabsPanel>
                    <TabsPanel
                        value="records"
                        className="min-h-0 overflow-y-auto"
                    >
                        <GameDownloads
                            key={currentUserId}
                            owner={currentUserId ?? ''}
                        />
                    </TabsPanel>
                    <TabsPanel
                        value="cache"
                        className="min-h-0 overflow-y-auto"
                    >
                        <CachePanel
                            key={currentUserId}
                            owner={currentUserId ?? ''}
                        />
                    </TabsPanel>
                </Tabs>
            </PageBody>
        </PageScaffold>
    );
}
