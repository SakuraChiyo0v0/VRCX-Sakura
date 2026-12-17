import { describe, expect, it } from 'vitest';

import {
    normalizeSidebarTabLayout,
    orderedSectionKeys,
    serializeSidebarTabLayout,
    type SidebarTabLayout
} from '@/shared/utils/sidebarTabLayout';

const WORLD_ID = 'wrld_11111111-1111-1111-1111-111111111111';

function savedWorldTabs(saved: unknown) {
    return normalizeSidebarTabLayout(JSON.stringify(saved))
        .filter((item) => item.type === 'worldRooms')
        .map((item) => item.id);
}

describe('saved sidebar layout with world tabs', () => {
    it('restores a pinned world tab exactly as it was saved', () => {
        const layout: SidebarTabLayout = [
            {
                id: 'friends',
                type: 'system',
                systemTab: 'friends',
                icon: 'lucide:UserRound',
                visible: true
            },
            {
                id: 'world-karaoke',
                type: 'worldRooms',
                worldId: WORLD_ID,
                name: 'Karaoke',
                visible: false
            },
            {
                id: 'groups',
                type: 'system',
                systemTab: 'groups',
                icon: 'lucide:UsersRound',
                visible: true
            }
        ];

        expect(
            normalizeSidebarTabLayout(serializeSidebarTabLayout(layout))
        ).toEqual(layout);
    });

    it('ignores a custom icon saved on a world tab because the world cover is its icon', () => {
        const [worldTab] = normalizeSidebarTabLayout(
            JSON.stringify([
                {
                    id: 'world-karaoke',
                    type: 'worldRooms',
                    worldId: WORLD_ID,
                    name: 'Karaoke',
                    icon: 'lucide:Gamepad2'
                }
            ])
        ).filter((item) => item.type === 'worldRooms');

        expect(worldTab).not.toHaveProperty('icon');
    });

    it('drops a saved world tab that has no valid world id', () => {
        expect(
            savedWorldTabs([
                { id: 'a', type: 'worldRooms', worldId: '', name: 'A' },
                { id: 'b', type: 'worldRooms', worldId: 'usr_x', name: 'B' }
            ])
        ).toEqual([]);
    });

    it('keeps a single tab when the same world was saved twice', () => {
        expect(
            savedWorldTabs([
                { id: 'a', type: 'worldRooms', worldId: WORLD_ID, name: 'A' },
                { id: 'b', type: 'worldRooms', worldId: WORLD_ID, name: 'B' }
            ])
        ).toEqual(['a']);
    });
});

it('keeps folder order until customized and appends new groups in their original order', () => {
    const keys = ['z', 'a', 'local:4', 'local:2'];
    expect(orderedSectionKeys(keys)).toEqual(keys);
    expect(
        orderedSectionKeys(keys, ['local:4', 'gone', 'local:4', 'a'])
    ).toEqual(['local:4', 'a', 'z', 'local:2']);
});
it('restores status section order independently per favorite tab', () => {
    const layout = normalizeSidebarTabLayout(
        JSON.stringify(
            ['offline', 'active'].map((id) => ({
                id,
                type: 'favoriteCollection',
                sourceGroupKeys: ['z'],
                sectionOrder: [id, id, 'unknown', 'online']
            }))
        )
    );
    const restored = normalizeSidebarTabLayout(
        serializeSidebarTabLayout(layout)
    );
    expect(
        restored
            .filter((tab) => tab.type === 'favoriteCollection')
            .map((tab) => tab.sectionOrder)
    ).toEqual([
        ['offline', 'online'],
        ['active', 'online']
    ]);
});
