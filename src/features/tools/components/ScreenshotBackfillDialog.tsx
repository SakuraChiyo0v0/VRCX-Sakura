import { FolderOpenIcon } from 'lucide-react';
import { useEffect, useEffectEvent, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { WizardProgress, WizardStep } from '@/components/WizardSteps';
import {
    commands,
    type ScreenshotBackfillProgress,
    type ScreenshotBackfillReport,
    type ScreenshotExternalDirectory
} from '@/platform/tauri/bindings';
import { subscribeScreenshotBackfillProgress } from '@/services/screenshotBackfillService';
import { Button } from '@/ui/shadcn/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle
} from '@/ui/shadcn/dialog';
import {
    Field,
    FieldContent,
    FieldDescription,
    FieldLabel
} from '@/ui/shadcn/field';
import { Progress, ProgressLabel, ProgressValue } from '@/ui/shadcn/progress';
import {
    Select,
    SelectContent,
    SelectGroup,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';
import { Spinner } from '@/ui/shadcn/spinner';
import { Switch } from '@/ui/shadcn/switch';

const steps = ['setup', 'review', 'writing', 'done'] as const;
type Step = (typeof steps)[number];
const reasons = [
    'noHistory',
    'missingTime',
    'hasPlayers',
    'unknownAuthor',
    'unsupported',
    'damaged'
] as const;
const outcomes = ['failed', 'remaining'] as const;
type CountKey = (typeof reasons)[number] | (typeof outcomes)[number];

function folderName(path: string) {
    return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

function CountList({
    rows
}: {
    rows: { key: string; label: string; count: number }[];
}) {
    return (
        <ul className="divide-y rounded-lg border text-sm">
            {rows.map((row) => (
                <li
                    key={row.key}
                    className="flex items-center justify-between gap-4 px-3 py-2"
                >
                    <span>{row.label}</span>
                    <span className="text-muted-foreground tabular-nums">
                        {row.count}
                    </span>
                </li>
            ))}
        </ul>
    );
}

export function ScreenshotBackfillDialog({
    open,
    onClose,
    rootPath: galleryRoot,
    externalDirectories = []
}: {
    open: boolean;
    onClose: () => void;
    rootPath?: string;
    externalDirectories?: readonly ScreenshotExternalDirectory[];
}) {
    const { t } = useTranslation();
    const text = (key: string, options?: Record<string, unknown>) =>
        t('dialog.screenshot_metadata.backfill.' + key, options);
    const [step, setStep] = useState<Step>('setup');
    const [rootPath, setRootPath] = useState(galleryRoot);
    const [accounts, setAccounts] = useState<[string, string][]>([]);
    const [account, setAccount] = useState('');
    const [folder, setFolder] = useState('');
    const [picked, setPicked] = useState('');
    const [useIndex, setUseIndex] = useState(true);
    const [includeSubfolders, setIncludeSubfolders] = useState(true);
    const [report, setReport] = useState<ScreenshotBackfillReport | null>(null);
    const [progress, setProgress] = useState<ScreenshotBackfillProgress | null>(
        null
    );
    const [busy, setBusy] = useState(false);
    const [checking, setChecking] = useState(false);
    const checkRun = useRef(0);
    const [stopping, setStopping] = useState(false);
    const [error, setError] = useState('');
    const reportId = report?.id;

    useEffect(() => {
        if (step !== 'writing') return;
        return subscribeScreenshotBackfillProgress((value) => {
            if (value.phase === 'writing' && value.id === reportId)
                setProgress(value);
        });
    }, [step, reportId]);

    async function run(task: () => Promise<void>) {
        setBusy(true);
        setError('');
        try {
            await task();
        } catch (e) {
            setError(String(e));
        } finally {
            setBusy(false);
        }
    }

    const begin = useEffectEvent(() => {
        setStep('setup');
        setAccount('');
        setAccounts([]);
        setUseIndex(true);
        setStopping(false);
        setPicked('');
        setReport(null);
        void run(async () => {
            const root =
                galleryRoot ??
                (await commands.appGetScreenshotFolderTree()).rootPath;
            setRootPath(root);
            setFolder(root);
            const values = Object.entries(
                await commands.appScreenshotBackfillAccounts()
            ).map(([id, name]): [string, string] => [id, name || id]);
            setAccounts(values);
            if (values.length === 1) setAccount(values[0][0]);
        });
    });

    useEffect(() => {
        if (open) begin();
    }, [open]);

    function browse() {
        void run(async () => {
            const path = await commands.appPickScreenshotBackfillFolder();
            if (!path) return;
            setPicked(path);
            setFolder(path);
        });
    }

    function check() {
        const attempt = ++checkRun.current;
        setProgress(null);
        setChecking(true);
        setStopping(false);
        const unsubscribe = subscribeScreenshotBackfillProgress((value) => {
            if (attempt === checkRun.current && value.phase !== 'writing') {
                setProgress(value);
            }
        });
        void run(async () => {
            try {
                const result = await commands.appPreviewScreenshotBackfill(
                    folder,
                    includeSubfolders,
                    account,
                    useIndex
                );
                if (!result) return;
                if (attempt !== checkRun.current) {
                    await commands.appCancelScreenshotBackfill(result.id);
                    return;
                }
                setReport(result);
                setStep('review');
            } finally {
                unsubscribe();
                setChecking(false);
                setStopping(false);
            }
        });
    }

    async function discardPreview() {
        if (report && step === 'review') {
            await commands.appCancelScreenshotBackfill(report.id);
        }
    }

    function back() {
        void run(async () => {
            await discardPreview();
            setReport(null);
            setStep('setup');
        });
    }

    function write() {
        if (!report) return;
        setProgress(null);
        setStopping(false);
        setStep('writing');
        void run(async () => {
            try {
                setReport(await commands.appRunScreenshotBackfill(report.id));
                setStep('done');
            } catch (e) {
                setReport(null);
                setStep('setup');
                throw e;
            }
        });
    }

    function stop() {
        if (!report) return;
        setStopping(true);
        commands.appCancelScreenshotBackfill(report.id).catch((e) => {
            setStopping(false);
            setError(String(e));
        });
    }

    function cancelCheck() {
        checkRun.current++;
        setStopping(true);
        commands.appCancelScreenshotBackfillCheck().catch((e) => {
            setStopping(false);
            setError(String(e));
        });
    }

    function close() {
        if (step === 'writing') return;
        if (checking) cancelCheck();
        void discardPreview().catch(() => undefined);
        onClose();
    }

    const folderItems = [
        ...(rootPath ? [{ value: rootPath, label: text('main') }] : []),
        ...externalDirectories.map((directory) => ({
            value: directory.path,
            label: folderName(directory.path) + ' · ' + text('external')
        })),
        ...(picked &&
        picked !== rootPath &&
        !externalDirectories.some((directory) => directory.path === picked)
            ? [{ value: picked, label: folderName(picked) }]
            : [])
    ];
    const accountItems = accounts.map(([id, name]) => ({
        value: id,
        label: name === id ? id : name + ' · ' + id
    }));
    const outsideLibrary = folder !== rootPath;
    const countRows = (keys: readonly CountKey[]) =>
        keys
            .map((key) => ({
                key,
                label: text(key),
                count: report?.[key] ?? 0
            }))
            .filter((row) => row.count > 0);
    const skippedRows = countRows(reasons);
    const outcomeRows = countRows(outcomes);
    const current = steps.indexOf(step) + 1;
    const percent =
        progress && progress.total > 0
            ? (progress.processed / progress.total) * 100
            : null;
    const scanning = progress?.phase === 'scanning';
    const currentFolder = progress?.folder ?? folder;

    return (
        <Dialog
            open={open}
            onOpenChange={(value) => {
                if (!value) close();
            }}
        >
            <DialogContent
                showCloseButton={step !== 'writing'}
                className="flex max-h-[85vh] min-h-0 flex-col gap-0 overflow-hidden p-0 sm:max-w-xl"
            >
                <DialogHeader className="border-b px-6 py-5">
                    <DialogTitle>{text('title')}</DialogTitle>
                    <DialogDescription>{text('description')}</DialogDescription>
                </DialogHeader>
                <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-6 py-5">
                    <WizardProgress
                        step={current}
                        total={steps.length}
                        label={text('progress', {
                            current,
                            total: steps.length
                        })}
                    />
                    {step === 'setup' && !checking && (
                        <WizardStep
                            title={text('setup_title')}
                            description={text('setup_description')}
                            actions={
                                <>
                                    <Button variant="outline" onClick={close}>
                                        {text('cancel')}
                                    </Button>
                                    <Button
                                        disabled={busy || !account || !folder}
                                        onClick={check}
                                    >
                                        {text('check')}
                                    </Button>
                                </>
                            }
                        >
                            <Field>
                                <FieldLabel>{text('folder')}</FieldLabel>
                                <div className="flex min-w-0 gap-2">
                                    <Select<string>
                                        value={folder || null}
                                        items={folderItems}
                                        disabled={busy}
                                        onValueChange={(value) => {
                                            if (value) setFolder(value);
                                        }}
                                    >
                                        <SelectTrigger
                                            className="min-w-0 flex-1"
                                            aria-label={text('folder')}
                                        >
                                            <SelectValue />
                                        </SelectTrigger>
                                        <SelectContent>
                                            <SelectGroup>
                                                {folderItems.map((item) => (
                                                    <SelectItem
                                                        key={item.value}
                                                        value={item.value}
                                                    >
                                                        {item.label}
                                                    </SelectItem>
                                                ))}
                                            </SelectGroup>
                                        </SelectContent>
                                    </Select>
                                    <Button
                                        variant="outline"
                                        disabled={busy}
                                        onClick={browse}
                                    >
                                        <FolderOpenIcon />
                                        {text('browse')}
                                    </Button>
                                </div>
                                <FieldDescription className="break-all">
                                    {folder}
                                </FieldDescription>
                                {outsideLibrary && (
                                    <FieldDescription className="text-amber-600 dark:text-amber-400">
                                        {text('cloud')}
                                    </FieldDescription>
                                )}
                            </Field>
                            <Field orientation="horizontal">
                                <Switch
                                    id="screenshot-backfill-subfolders"
                                    checked={includeSubfolders}
                                    disabled={busy}
                                    onCheckedChange={setIncludeSubfolders}
                                />
                                <FieldContent>
                                    <FieldLabel htmlFor="screenshot-backfill-subfolders">
                                        {text('subfolders')}
                                    </FieldLabel>
                                    <FieldDescription>
                                        {text('subfolders_hint')}
                                    </FieldDescription>
                                </FieldContent>
                            </Field>
                            <Field orientation="horizontal">
                                <Switch
                                    id="screenshot-backfill-index"
                                    checked={useIndex}
                                    disabled={busy}
                                    onCheckedChange={setUseIndex}
                                />
                                <FieldContent>
                                    <FieldLabel htmlFor="screenshot-backfill-index">
                                        {text('use_index')}
                                    </FieldLabel>
                                    <FieldDescription>
                                        {text('index_hint')}
                                    </FieldDescription>
                                </FieldContent>
                            </Field>
                            {accounts.length > 1 ? (
                                <Field>
                                    <FieldLabel>{text('account')}</FieldLabel>
                                    <Select<string>
                                        value={account || null}
                                        items={accountItems}
                                        disabled={busy}
                                        onValueChange={(value) => {
                                            if (value) setAccount(value);
                                        }}
                                    >
                                        <SelectTrigger
                                            className="w-full"
                                            aria-label={text('account')}
                                        >
                                            <SelectValue placeholder="—" />
                                        </SelectTrigger>
                                        <SelectContent>
                                            <SelectGroup>
                                                {accountItems.map((item) => (
                                                    <SelectItem
                                                        key={item.value}
                                                        value={item.value}
                                                    >
                                                        {item.label}
                                                    </SelectItem>
                                                ))}
                                            </SelectGroup>
                                        </SelectContent>
                                    </Select>
                                    <FieldDescription>
                                        {text('author')}
                                    </FieldDescription>
                                </Field>
                            ) : accounts.length === 1 ? (
                                <p className="text-muted-foreground text-sm">
                                    {text('author_single', {
                                        name: accounts[0][1]
                                    })}
                                </p>
                            ) : (
                                !busy &&
                                !error && (
                                    <p className="text-muted-foreground text-sm">
                                        {text('none')}
                                    </p>
                                )
                            )}
                        </WizardStep>
                    )}
                    {step === 'setup' && checking && (
                        <WizardStep
                            title={text('checking')}
                            description={text('setup_description')}
                            actions={
                                <Button
                                    variant="outline"
                                    disabled={stopping}
                                    onClick={cancelCheck}
                                >
                                    {text(
                                        stopping ? 'stopping_check' : 'cancel'
                                    )}
                                </Button>
                            }
                        >
                            <div className="flex min-w-0 flex-col gap-3 py-2">
                                {progress && percent !== null ? (
                                    <Progress value={percent}>
                                        <ProgressLabel className="text-sm font-medium">
                                            {text('matching')}
                                        </ProgressLabel>
                                        <ProgressValue>
                                            {() =>
                                                `${progress.processed} / ${progress.total}`
                                            }
                                        </ProgressValue>
                                    </Progress>
                                ) : (
                                    <div
                                        role="status"
                                        className="flex items-center gap-2 text-sm"
                                    >
                                        <Spinner
                                            aria-hidden="true"
                                            className="text-primary"
                                        />
                                        {scanning
                                            ? text('scanning', {
                                                  count: progress.processed
                                              })
                                            : text(
                                                  useIndex
                                                      ? 'reading_index'
                                                      : 'starting_scan'
                                              )}
                                    </div>
                                )}
                                <span
                                    className="text-muted-foreground text-xs break-all"
                                    title={currentFolder}
                                >
                                    {currentFolder}
                                </span>
                            </div>
                        </WizardStep>
                    )}
                    {step === 'review' && report && (
                        <WizardStep
                            title={
                                report.eligible > 0
                                    ? text('review_ready', {
                                          count: report.eligible
                                      })
                                    : text('review_none')
                            }
                            description={text('review_checked', {
                                count: report.eligible + report.skipped
                            })}
                            actions={
                                <>
                                    <Button
                                        variant="outline"
                                        disabled={busy}
                                        onClick={back}
                                    >
                                        {text('back')}
                                    </Button>
                                    {report.eligible > 0 ? (
                                        <Button disabled={busy} onClick={write}>
                                            {text('write', {
                                                count: report.eligible
                                            })}
                                        </Button>
                                    ) : (
                                        <Button onClick={close}>
                                            {text('close')}
                                        </Button>
                                    )}
                                </>
                            }
                        >
                            <p className="text-muted-foreground text-xs break-all">
                                {report.directory}
                            </p>
                            {report.indexed && (
                                <p className="text-muted-foreground text-xs">
                                    {text('index_review')}
                                </p>
                            )}
                            {skippedRows.length > 0 && (
                                <div className="flex flex-col gap-2">
                                    <span className="text-sm font-medium">
                                        {text('skipped')}
                                    </span>
                                    <CountList rows={skippedRows} />
                                    {report.noHistory > 0 && (
                                        <p className="text-muted-foreground text-xs leading-relaxed">
                                            {text('historyHint')}
                                        </p>
                                    )}
                                </div>
                            )}
                            {report.eligible > 0 && (
                                <p className="bg-muted/50 text-muted-foreground rounded-lg p-3 text-xs leading-relaxed">
                                    {text('privacy')}
                                </p>
                            )}
                        </WizardStep>
                    )}
                    {step === 'writing' && report && (
                        <WizardStep
                            title={text('writing_title')}
                            description={text('writing_description')}
                            actions={
                                <Button
                                    variant="outline"
                                    disabled={stopping}
                                    onClick={stop}
                                >
                                    {stopping
                                        ? text('cancelling')
                                        : text('stop')}
                                </Button>
                            }
                        >
                            <Progress value={percent ?? 0}>
                                <ProgressLabel className="text-muted-foreground text-sm font-normal">
                                    {text('writing_label')}
                                </ProgressLabel>
                                <ProgressValue>
                                    {() =>
                                        `${progress?.processed ?? 0} / ${progress?.total ?? report.eligible}`
                                    }
                                </ProgressValue>
                            </Progress>
                        </WizardStep>
                    )}
                    {step === 'done' && report && (
                        <WizardStep
                            title={
                                report.written > 0
                                    ? text('done_title', {
                                          count: report.written
                                      })
                                    : text('done_none')
                            }
                            description={text('done_description')}
                            actions={
                                <Button onClick={close}>{text('close')}</Button>
                            }
                        >
                            {outcomeRows.length > 0 && (
                                <CountList rows={outcomeRows} />
                            )}
                        </WizardStep>
                    )}
                    {error && (
                        <p
                            role="alert"
                            className="text-destructive text-xs break-all"
                        >
                            {error}
                        </p>
                    )}
                </div>
            </DialogContent>
        </Dialog>
    );
}
