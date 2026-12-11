import { useQuery } from '@tanstack/react-query';

import { commands } from '@/platform/tauri/bindings';
import { IS_SAKURA_BUILD, links } from '@/shared/constants/link';
import { HOUR_MS } from '@/shared/constants/time';
import { isRecord } from '@/shared/utils/record';

import sakuraContributorIds from './sakuraContributors.json';

export type AboutContributor = {
    login: string;
    avatarUrl: string;
    profileUrl: string;
};

// Public GitHub contributor snapshot used while the live list is unavailable.
const bundledContributors: AboutContributor[] = IS_SAKURA_BUILD
    ? Object.entries(sakuraContributorIds).map(([login, id]) => ({
          login,
          avatarUrl: `https://avatars.githubusercontent.com/u/${id}?s=88`,
          profileUrl: `https://github.com/${login}`
      }))
    : [];

function isBotContributor(entry: Record<string, unknown>): boolean {
    return (
        entry.type === 'Bot' ||
        entry.login === 'fossabot' ||
        String(entry.login || '').endsWith('[bot]')
    );
}

function parseContributors(data: string): AboutContributor[] {
    const parsed: unknown = JSON.parse(data);
    if (!Array.isArray(parsed)) {
        throw new Error('GitHub contributors payload is not a list.');
    }
    return parsed
        .filter(isRecord)
        .filter((entry) => !isBotContributor(entry))
        .map((entry) => ({
            login: String(entry.login || ''),
            avatarUrl: String(entry.avatar_url || ''),
            profileUrl: String(entry.html_url || '')
        }))
        .filter((entry) => entry.login);
}

export function useAboutContributors(enabled: boolean) {
    const query = useQuery({
        queryKey: ['about-contributors'],
        queryFn: async () => {
            const response = await commands.appExternalApiGithubContributorsGet(
                {
                    url: links.contributorsApi,
                    headers: { Accept: 'application/vnd.github+json' }
                }
            );
            if (response.status !== 200) {
                throw new Error(
                    `GitHub contributors request failed (${response.status}).`
                );
            }
            return parseContributors(response.data);
        },
        enabled,
        staleTime: 6 * HOUR_MS,
        retry: 1,
        refetchOnWindowFocus: false
    });

    const contributors = query.data ?? bundledContributors;
    return {
        contributors,
        isPending: query.isPending && contributors.length === 0,
        isError: query.isError && contributors.length === 0
    };
}
