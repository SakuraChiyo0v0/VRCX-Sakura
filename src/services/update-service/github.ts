import { commands } from '@/platform/tauri/bindings';
import { isPreviewBuildLabel } from '@/shared/buildLabel';
import { IS_SAKURA_BUILD, links } from '@/shared/constants/link';
import { GITHUB_RELEASES_URL } from '@/shared/constants/settings';
import type { ReleaseChannel } from '@/shared/utils/releaseVersion';

import { normalizeReleaseList } from './release';
import type { NormalizedRelease } from './types';

type PreviewStableReleaseUpdateMode = {
    enabled: boolean;
};

export function getPreviewStableReleaseUpdateMode(): PreviewStableReleaseUpdateMode {
    return {
        enabled: isPreviewBuildLabel()
    };
}

const GITHUB_RELEASES_PER_PAGE = 30;

type BranchReleasePage = {
    releases: NormalizedRelease[];
    hasMore: boolean;
};

export async function fetchBranchReleasePage(
    channel: ReleaseChannel,
    page: number
): Promise<BranchReleasePage> {
    const response = await commands.appExternalApiGithubReleasesGet({
        url: `${GITHUB_RELEASES_URL}?per_page=${GITHUB_RELEASES_PER_PAGE}&page=${page}`,
        headers: {
            Accept: 'application/vnd.github+json'
        }
    });
    if (IS_SAKURA_BUILD && [403, 429].includes(response.status) && page === 1) {
        return {
            releases: await fetchSakuraReleaseFeed(channel),
            hasMore: false
        };
    }
    if (response.status && response.status !== 200) {
        throw new Error(`GitHub release request failed (${response.status}).`);
    }

    const data =
        typeof response.data === 'string'
            ? JSON.parse(response.data)
            : response.data;
    if (data?.message) {
        throw new Error(data.message);
    }

    return {
        releases: normalizeReleaseList(channel, data),
        hasMore: Array.isArray(data) && data.length >= GITHUB_RELEASES_PER_PAGE
    };
}

async function fetchSakuraReleaseFeed(channel: ReleaseChannel) {
    const response = await commands.appExternalApiGithubReleasesGet({
        url: `${links.releases}.atom`,
        headers: { Accept: 'application/atom+xml' }
    });
    if (response.status !== 200 || typeof response.data !== 'string') {
        throw new Error('Sakura release feed is unavailable.');
    }

    const feed = new DOMParser().parseFromString(
        response.data,
        'application/xml'
    );
    const ns = 'http://www.w3.org/2005/Atom';
    if (
        feed.documentElement.localName !== 'feed' ||
        feed.documentElement.namespaceURI !== ns
    ) {
        throw new Error('Invalid Sakura release feed.');
    }

    const entries = Array.from(feed.getElementsByTagNameNS(ns, 'entry'));
    const prefix = `${links.releases}/tag/`;
    return normalizeReleaseList(
        channel,
        entries.flatMap((entry) => {
            const read = (name: string) =>
                entry.getElementsByTagNameNS(ns, name)[0]?.textContent ?? '';
            const href =
                entry
                    .getElementsByTagNameNS(ns, 'link')[0]
                    ?.getAttribute('href') ?? '';
            const tag = href.startsWith(prefix)
                ? href.slice(prefix.length)
                : '';
            if (!tag.match(/^v[0-9]+\.[0-9]+\.[0-9]+-sakura\.[0-9]+$/)) {
                return [];
            }
            const template = document.createElement('template');
            template.innerHTML = read('content');
            const body = Array.from(template.content.children)
                .filter(
                    (element) => !['SCRIPT', 'STYLE'].includes(element.tagName)
                )
                .map((element) => {
                    if (element.matches('ul, ol')) {
                        return Array.from(element.children)
                            .map(
                                (item) => `- ${item.textContent?.trim() ?? ''}`
                            )
                            .join('\n');
                    }
                    return element.textContent?.trim() ?? '';
                })
                .filter(Boolean)
                .join('\n\n');
            return [
                {
                    name: read('title'),
                    tag_name: tag,
                    html_url: href,
                    published_at: read('published') || read('updated'),
                    prerelease: false,
                    body
                }
            ];
        })
    );
}
