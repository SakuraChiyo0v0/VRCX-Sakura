// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import type { WorldMapping } from '@/platform/tauri/bindings';
import { openWorldDialog } from '@/services/dialogService';
import { type ResourceEntry, versionNumbers } from '@/services/resourceCatalog';

import { CachePanel } from './CachePanel';

vi.mock('@/platform/tauri/bindings', () => ({ commands: {} }));
vi.mock('@/services/dialogService', () => ({ openWorldDialog: vi.fn() }));
vi.mock('@/services/useResourceCatalog', () => ({ LOCAL_STORE: '@local' }));
vi.mock('./CacheCleanup', () => ({ CacheCleanup: () => null }));
vi.mock('./WorldLookup', () => ({ WorldLookup: () => null }));
vi.mock('./WorldLookupProvider', () => ({
    useWorldLookup: () => ({ catalog, setVisible: vi.fn(), busy: false })
}));
vi.mock('react-i18next', () => ({
    useTranslation: () => ({
        t: (key: string, value?: { file: number; variant: number }) =>
            key === 'catalog.fullVersion' && value
                ? `v${value.file} · ${value.variant}`
                : key
    })
}));

const world: WorldMapping = {
    worldId: 'wrld_00000000-0000-4000-8000-000000000001',
    name: 'Bay',
    directory: 'B0AB5102509D4590',
    version: '502a206b000000000000000013000000',
    checkedAt: 5
};
const entry: ResourceEntry = {
    directory: world.directory,
    version: world.version,
    kind: 'world',
    bytes: 2048,
    modified: 3,
    touched: 5,
    locked: false,
    complete: true
};
const store = { id: 'home', label: 'Home', scannedAt: 5, online: true };
const catalog = {
    id: store.id,
    owner: 'usr_test',
    stores: [store],
    data: {
        store,
        mappings: [world],
        inventory: { skipped: 0, entries: [entry] }
    }
};
const show = (entries: ResourceEntry[], mappings = [world]) => {
    catalog.data.inventory.entries = entries;
    catalog.data.mappings = mappings;
    render(<CachePanel owner={catalog.owner} />);
};
function expectNoIdentifiers() {
    expect(document.body.textContent).not.toMatch(/wrld_|[0-9a-f]{16}|\d{10}/i);
}

afterEach(cleanup);

it('finds visible names, file versions and hidden keys without exposing IDs in normal rows', async () => {
    show([
        entry,
        {
            ...entry,
            directory: 'AAAAAAAAAAAAAAAA',
            version: '00000000000000000000000000000000'
        }
    ]);
    const search = screen.getByRole('searchbox');
    for (const text of [
        'bay',
        'v19',
        world.worldId,
        world.directory.toLowerCase(),
        world.version
    ]) {
        fireEvent.change(search, { target: { value: text } });
        expect(screen.getAllByRole('listitem'), text).toHaveLength(1);
        expect(screen.getByText('Bay')).toBeTruthy();
        expectNoIdentifiers();
    }
    fireEvent.click(screen.getByText('Bay'));
    expect(screen.getByText(/v19/)).toBeTruthy();
    expect(screen.getByText('catalog.match')).toBeTruthy();
    expectNoIdentifiers();
    fireEvent.click(screen.getByText('catalog.details'));
    expect(openWorldDialog).toHaveBeenCalledWith({ worldId: world.worldId });
    fireEvent.click(
        screen.getByRole('button', { name: 'catalog.technicalDetails' })
    );
    await screen.findByText(world.worldId);
    expect(
        screen.getByText(world.directory + '/' + entry.version)
    ).toBeTruthy();
    expect(
        screen.getByText('v19 · ' + versionNumbers(entry.version)?.variant)
    ).toBeTruthy();
});

it.each([
    ['512a206b000000000000000013000000', 'variantChanged', 'variantHint'],
    ['502a206b000000000000000012000000', 'fileChanged', 'fileHint']
])(
    'explains differences for %s without exposing variant numbers',
    async (version, status, hint) => {
        show([{ ...entry, version, locked: true }]);
        fireEvent.click(screen.getByText('Bay'));
        expect(screen.getByText('catalog.' + status)).toBeTruthy();
        expect(screen.getByText('catalog.' + hint)).toBeTruthy();
        expect(screen.getByText('catalog.lockNote')).toBeTruthy();
        expectNoIdentifiers();
        fireEvent.click(screen.getByText('catalog.technicalDetails'));
        await screen.findByText('catalog.onServer');
        expect(screen.getByText('catalog.onDisk')).toBeTruthy();
    }
);

it('hides raw fallback names and unparseable keys for unnamed, unknown and non-world resources', () => {
    show(
        [
            { ...entry, version: 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' },
            { ...entry, directory: 'AAAAAAAAAAAAAAAA' },
            { ...entry, directory: 'BBBBBBBBBBBBBBBB', kind: 'other' }
        ],
        [{ ...world, name: world.worldId }]
    );
    fireEvent.click(screen.getByText(/catalog.all/));
    for (const key of ['unnamedWorld', 'kind_world', 'kind_other']) {
        fireEvent.click(screen.getByText('catalog.' + key));
    }
    expect(screen.getAllByText('catalog.technicalDetails')).toHaveLength(3);
    expect(screen.getAllByText('catalog.details')).toHaveLength(1);
    expect(screen.queryByText(/v19/)).toBeNull();
    expectNoIdentifiers();
});
