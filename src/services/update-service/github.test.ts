// @vitest-environment jsdom

import { describe, expect, it, vi } from 'vitest';

import { commands } from '@/platform/tauri/bindings';

import { fetchBranchReleasePage } from './github';

vi.mock('@/platform/tauri/bindings', () => ({
    commands: { appExternalApiGithubReleasesGet: vi.fn() }
}));

vi.mock('@/shared/constants/link', () => ({
    IS_SAKURA_BUILD: true,
    APP_RELEASE_REPOSITORY: 'SakuraChiyo0v0/VRCX-Sakura',
    links: {
        releases: 'https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases'
    }
}));

describe('Sakura changelog fallback', () => {
    it('loads the public release feed when the REST API returns 403', async () => {
        const request = vi.mocked(commands.appExternalApiGithubReleasesGet);
        request.mockResolvedValueOnce({ status: 403, data: '', raw: null });
        request.mockResolvedValueOnce({
            status: 200,
            raw: null,
            data:
                '<feed xmlns="http://www.w3.org/2005/Atom"><entry>' +
                '<link href="https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/tag/v2.36.0-sakura.5"/>' +
                '<title>Sakura .5</title><updated>2026-12-10T03:30:18Z</updated>' +
                '<content type="html">&lt;h2&gt;更新&lt;/h2&gt;&lt;p&gt;签名验证&lt;/p&gt;</content>' +
                '</entry><entry><link href="https://example.org/releases/tag/v2.36.0-sakura.99"/></entry></feed>'
        });
        const result = await fetchBranchReleasePage('stable', 1);
        expect(result.hasMore).toBe(false);
        expect(result.releases).toHaveLength(1);
        expect(result.releases[0]).toMatchObject({
            canonicalVersion: '2.36.0-sakura.5',
            body: '更新\n\n签名验证'
        });
        expect(request).toHaveBeenLastCalledWith({
            url: 'https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases.atom',
            headers: { Accept: 'application/atom+xml' }
        });
    });
});
