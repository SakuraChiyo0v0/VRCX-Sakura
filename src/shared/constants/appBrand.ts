import upstreamIconUrl from '../../../images/brand/VRCX-0.svg?url';
import sakuraIconUrl from '../../../images/brand/VRCX-Sakura.svg?url';

export const upstreamAppName = 'VRCX-0';
export const appDisplayName =
    import.meta.env.MODE === 'sakura' ? 'VRCX-Sakura' : upstreamAppName;

export const appIconUrl =
    import.meta.env.MODE === 'sakura' ? sakuraIconUrl : upstreamIconUrl;

export function brandAppText(text: string, displayName = appDisplayName) {
    if (displayName === upstreamAppName) return text;

    // Public source links, filenames, and protocol identifiers keep their upstream spelling.
    return text.replace(/(?<![\w/.-])VRCX-0\b(?!:\/\/|[.-]\w)/g, displayName);
}
