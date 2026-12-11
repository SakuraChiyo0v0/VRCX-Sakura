import type { TFunction } from 'i18next';
import { describe, expect, it, vi } from 'vitest';

import {
    getResponseLabel,
    shouldShowDeleteLog
} from './notificationCenterUtils';

describe('shouldShowDeleteLog', () => {
    it.each(['friendRequest', 'ignoredFriendRequest'])(
        'allows deleting a %s only after it expired',
        (type) => {
            expect(shouldShowDeleteLog({ id: 'not_1', type })).toBe(false);
            expect(
                shouldShowDeleteLog({ id: 'not_1', type, expired: false })
            ).toBe(false);
            expect(
                shouldShowDeleteLog({ id: 'not_1', type, expired: true })
            ).toBe(true);
        }
    );

    it('allows deleting other notification types', () => {
        expect(shouldShowDeleteLog({ id: 'not_1', type: 'invite' })).toBe(true);
    });
});

describe('getResponseLabel', () => {
    it('localizes profile and boop reply actions supplied by VRChat', () => {
        const translate = vi.fn((key: string) => key);
        const t = translate as unknown as TFunction;
        getResponseLabel({ type: 'link', text: 'View Pine’s profile' }, t);
        expect(translate).toHaveBeenLastCalledWith(
            'view.notification.responses.view_named_profile',
            { name: 'Pine' }
        );
        expect(
            getResponseLabel({ type: 'reply', text: 'Reply to this boop!' }, t)
        ).toBe('view.notification.responses.reply_to_boop');
    });
});
