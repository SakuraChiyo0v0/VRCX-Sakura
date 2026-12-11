// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import type { PropsWithChildren } from 'react';
import { expect, it, vi } from 'vitest';

import { commands } from '@/platform/tauri/bindings';

import { useAboutContributors } from './useAboutContributors';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appExternalApiGithubContributorsGet: vi.fn() }
}));

vi.mock('@/shared/constants/link', () => ({
    IS_SAKURA_BUILD: true,
    links: {
        contributorsApi:
            'https://api.github.com/repos/SakuraChiyo0v0/VRCX-Sakura/contributors?per_page=100'
    }
}));

function renderSakuraContributors() {
    const client = new QueryClient({
        defaultOptions: { queries: { retryDelay: 0 } }
    });
    const hook = renderHook(() => useAboutContributors(true), {
        wrapper: ({ children }: PropsWithChildren) => (
            <QueryClientProvider client={client}>
                {children}
            </QueryClientProvider>
        )
    });
    return { client, ...hook };
}

it('keeps the bundled contributor list visible if GitHub rejects the request', async () => {
    vi.mocked(commands.appExternalApiGithubContributorsGet).mockResolvedValue({
        status: 403,
        data: '',
        raw: null
    });
    const { client, result } = renderSakuraContributors();
    expect(result.current.isPending).toBe(false);
    await waitFor(() =>
        expect(client.getQueryState(['about-contributors'])?.status).toBe(
            'error'
        )
    );
    expect(result.current.isError).toBe(false);
    expect(result.current.contributors.map(({ login }) => login)).toContain(
        'SakuraChiyo0v0'
    );
});

it('replaces the bundled list with live contributors and filters bots', async () => {
    vi.mocked(commands.appExternalApiGithubContributorsGet).mockResolvedValue({
        status: 200,
        data: JSON.stringify([
            {
                login: 'live-contributor',
                avatar_url: 'https://avatars.githubusercontent.com/u/1',
                html_url: 'https://github.com/live-contributor',
                type: 'User'
            },
            { login: 'project-bot[bot]', type: 'Bot' }
        ]),
        raw: null
    });
    const { result } = renderSakuraContributors();
    await waitFor(() =>
        expect(result.current.contributors.map(({ login }) => login)).toEqual([
            'live-contributor'
        ])
    );
});
