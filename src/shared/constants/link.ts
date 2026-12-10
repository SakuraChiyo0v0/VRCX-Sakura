import { vrchatPasswordUrl, vrchatRegisterUrl } from './vrchatWebUrls';

export const AVTRDB_AVATAR_SEARCH_URL =
    'https://api.avtrdb.com/v3/avatar/search/vrcx';
export const OPENROUTER_API_BASE_URL = 'https://openrouter.ai/api/v1';
export const IS_SAKURA_BUILD = import.meta.env.MODE === 'sakura';
export const APP_RELEASE_REPOSITORY = IS_SAKURA_BUILD
    ? 'SakuraChiyo0v0/VRCX-Sakura'
    : 'Map1en/VRCX-0';

const repositoryUrl = `https://github.com/${APP_RELEASE_REPOSITORY}`;

const links: Record<string, string> = {
    wiki: IS_SAKURA_BUILD ? repositoryUrl : `${repositoryUrl}/wiki`,
    github: repositoryUrl,
    githubSponsors: 'https://github.com/sponsors/Map1en',
    afdian: 'https://ifdian.net/a/map1en_',
    kofi: 'https://ko-fi.com/map1en_',
    issues: IS_SAKURA_BUILD ? repositoryUrl : `${repositoryUrl}/issues`,
    releases: `https://github.com/${APP_RELEASE_REPOSITORY}/releases`,
    contributorsApi: `https://api.github.com/repos/${APP_RELEASE_REPOSITORY}/contributors?per_page=100`,
    license: `${repositoryUrl}/blob/master/LICENSE`,
    discord: 'https://discord.gg/fehKP3SVPN',
    vrchatStatus: 'https://status.vrchat.com/',
    vrchatDocsConfigurationFile:
        'https://docs.vrchat.com/docs/configuration-file',
    vrchatDocsLaunchOptions: 'https://docs.vrchat.com/docs/launch-options',
    vrchatPassword: vrchatPasswordUrl(),
    vrchatRegister: vrchatRegisterUrl(),
    communityThemesRepository:
        'https://github.com/Map1en/VRCX-0-Community-Themes',
    communityThemesIndex:
        'https://raw.githubusercontent.com/Map1en/VRCX-0-Community-Themes/master/themes/index.json',
    communityThemesStatsApi: 'https://theme.vrcx-0.dev'
};

export { links };
