// @vitest-environment jsdom

import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { SpeedTestReport } from '@/platform/tauri/bindings';

import type { SpeedTestTarget } from './speedTest';
import { SpeedTestPage } from './SpeedTestPage';

const mock = vi.hoisted(() => ({
    worlds: vi.fn(),
    avatars: vi.fn(),
    appSpeedTestRun: vi.fn(),
    appSpeedTestProgress: vi.fn(),
    appSpeedTestCancel: vi.fn()
}));
vi.mock('@/services/dialogService', () => ({ openWorldDialog: vi.fn() }));
vi.mock('@/platform/tauri/bindings', () => ({ commands: mock }));
vi.mock('./speedTest', async (importOriginal) => ({
    ...(await importOriginal<typeof import('./speedTest')>()),
    loadWorldSpeedTestTargets: mock.worlds,
    loadAvatarSpeedTestTargets: mock.avatars
}));
vi.mock('react-i18next', () => {
    const t = (key: string, args?: { name?: string }) => args?.name ?? key;
    return { useTranslation: () => ({ t }) };
});

const worlds: SpeedTestTarget[] = [
    { kind: 'world', url: 'world-a', name: 'World A' },
    { kind: 'world', url: 'world-b', name: 'World B' }
];
const avatars: SpeedTestTarget[] = [
    { kind: 'avatar', url: 'avatar-a', name: 'Avatar A' }
];
const report: SpeedTestReport = {
    bytes: 12 * 1024 * 1024,
    elapsedMs: 1000,
    timeToFirstByteMs: 80,
    averageBytesPerSecond: 12 * 1024 * 1024,
    peakBytesPerSecond: 15 * 1024 * 1024,
    end: 'exhausted'
};
function show() {
    render(
        <MemoryRouter>
            <SpeedTestPage />
        </MemoryRouter>
    );
    return userEvent.setup();
}
function startButton() {
    return screen.getByRole('button', {
        name: 'speed_test.start'
    }) as HTMLButtonElement;
}

describe('SpeedTestPage', () => {
    beforeEach(() => {
        vi.resetAllMocks();
        mock.worlds.mockResolvedValue(worlds);
        mock.avatars.mockResolvedValue(avatars);
        mock.appSpeedTestRun.mockResolvedValue(report);
        mock.appSpeedTestProgress.mockResolvedValue({
            bytes: 1024,
            elapsedMs: 250
        });
        mock.appSpeedTestCancel.mockResolvedValue(undefined);
    });
    afterEach(cleanup);

    it.each(['world', 'avatar'])(
        'waits for the slower %s list before starting',
        async (kind) => {
            const pending = Promise.withResolvers<SpeedTestTarget[]>();
            (kind === 'world' ? mock.worlds : mock.avatars).mockReturnValueOnce(
                pending.promise
            );
            const user = show();
            await screen.findByText(kind === 'world' ? 'Avatar A' : 'World A');
            expect(startButton().disabled).toBe(true);
            pending.resolve(kind === 'world' ? worlds : avatars);
            await waitFor(() => expect(startButton().disabled).toBe(false));
            await user.click(startButton());
            await waitFor(() =>
                expect(mock.appSpeedTestRun).toHaveBeenCalledTimes(2)
            );
            expect(mock.appSpeedTestRun.mock.calls).toEqual([
                [{ url: 'world-a' }],
                [{ url: 'avatar-a' }]
            ]);
        }
    );

    it('drops stale speeds and overall rating when cycling or refreshing a target', async () => {
        const user = show();
        await screen.findByText('World A');
        await user.click(startButton());
        await waitFor(() =>
            expect(
                screen.getAllByText('speed_test.resource_excellent')
            ).toHaveLength(2)
        );
        expect(screen.getAllByText('12.00 MB · 1.1 s')).toHaveLength(2);
        expect(screen.getAllByText('11.11 MB/s')).toHaveLength(2);
        expect(screen.getAllByText('12.00 MB/s')).toHaveLength(2);
        await user.click(
            screen.getByRole('button', { name: 'speed_test.change_target' })
        );
        expect(screen.getByText('World B')).toBeTruthy();
        expect(screen.queryByText('0 MB/s')).toBeNull();
        expect(screen.queryByText('speed_test.verdict_excellent')).toBeNull();
        expect(
            screen.getAllByText('speed_test.resource_excellent')
        ).toHaveLength(1);
        expect(screen.getByText('speed_test.idle')).toBeTruthy();
        await user.click(
            screen.getByRole('button', { name: 'common.actions.refresh' })
        );
        expect(screen.queryByText('speed_test.verdict_excellent')).toBeNull();
        expect(screen.queryByText('12.00 MB/s')).toBeNull();
    });

    it('gives no overall rating when only one target succeeds', async () => {
        mock.avatars.mockRejectedValueOnce(new Error('unavailable'));
        const user = show();
        await screen.findByText('World A');
        await user.click(startButton());
        await screen.findByText('speed_test.overall_incomplete');
        expect(mock.appSpeedTestRun).toHaveBeenCalledTimes(1);
        expect(screen.queryByText('speed_test.verdict_excellent')).toBeNull();
        expect(
            screen.getAllByText('speed_test.resource_excellent')
        ).toHaveLength(1);
    });

    it('does not start a new request until cancellation completes', async () => {
        const request = Promise.withResolvers<SpeedTestReport>();
        mock.appSpeedTestRun.mockReturnValueOnce(request.promise);
        const user = show();
        await screen.findByText('World A');
        await user.click(startButton());
        await user.click(
            await screen.findByRole('button', { name: 'speed_test.stop' })
        );
        expect(mock.appSpeedTestCancel).toHaveBeenCalledTimes(1);
        expect(screen.getByText('speed_test.stopping')).toBeTruthy();
        expect(screen.queryByText('speed_test.stopped')).toBeNull();
        request.resolve({ ...report, end: 'cancelled' });
        await screen.findByText('speed_test.stopped');
        await user.click(
            screen.getByRole('button', { name: 'speed_test.retry' })
        );
        await waitFor(() =>
            expect(mock.appSpeedTestRun).toHaveBeenCalledTimes(3)
        );
    });
});
