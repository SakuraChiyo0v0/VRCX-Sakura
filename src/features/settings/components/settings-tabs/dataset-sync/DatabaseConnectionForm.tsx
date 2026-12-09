import { useId } from 'react';
import { useTranslation } from 'react-i18next';

import type {
    DatabaseConnectionInput,
    DatabaseEngine,
    DatabaseTlsMode
} from '@/platform/tauri/bindings';
import { SecretInput } from '@/ui/secret-input';
import { Input } from '@/ui/shadcn/input';
import { Label } from '@/ui/shadcn/label';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue
} from '@/ui/shadcn/select';
import { ToggleGroup, ToggleGroupItem } from '@/ui/shadcn/toggle-group';

const scope = 'view.settings.integrations.dataset_sync.fields';

const engines: Record<
    DatabaseEngine,
    { name: string; defaultPort: number; example: string }
> = {
    postgresql: {
        name: 'PostgreSQL',
        defaultPort: 5432,
        example: 'postgresql://user:password@host:5432/database?sslmode=require'
    }
};

const tlsModes: readonly DatabaseTlsMode[] = [
    'automatic',
    'required',
    'verify_full',
    'disabled'
];

export function emptyDatabaseConnectionDraft() {
    return {
        engine: 'postgresql' as DatabaseEngine,
        mode: 'fields' as 'fields' | 'connection_string',
        host: '',
        port: '',
        database: '',
        username: '',
        password: '',
        tlsMode: 'automatic' as DatabaseTlsMode,
        connectionString: ''
    };
}

type ConnectionDraft = ReturnType<typeof emptyDatabaseConnectionDraft>;

export function buildDatabaseConnectionInput(
    draft: ConnectionDraft
): DatabaseConnectionInput | null {
    if (draft.mode === 'connection_string') {
        const value = draft.connectionString.trim();
        return value
            ? { engine: draft.engine, parameters: { mode: draft.mode, value } }
            : null;
    }
    const host = draft.host.trim();
    const database = draft.database.trim();
    const username = draft.username.trim();
    const port = draft.port.trim() ? Number(draft.port) : null;
    if (
        !host ||
        !database ||
        !username ||
        (port !== null && (!Number.isInteger(port) || port < 1 || port > 65535))
    ) {
        return null;
    }
    return {
        engine: draft.engine,
        parameters: {
            mode: 'fields',
            host,
            port,
            database,
            username,
            password: draft.password,
            tlsMode: draft.tlsMode
        }
    };
}

export function DatabaseConnectionForm({
    draft,
    onChange,
    disabled
}: {
    draft: ConnectionDraft;
    onChange: (draft: ConnectionDraft) => void;
    disabled: boolean;
}) {
    const { t } = useTranslation();
    const prefix = useId();
    const id = (name: string) => prefix + '-' + name;
    const text = (key: string) => t(scope + '.' + key);
    const engine = engines[draft.engine];

    return (
        <>
            <div className="grid gap-2">
                <Label htmlFor={id('engine')}>{text('database_type')}</Label>
                <Select
                    value={draft.engine}
                    disabled={disabled}
                    onValueChange={(value) => {
                        if (value && value !== draft.engine) {
                            onChange({
                                ...emptyDatabaseConnectionDraft(),
                                engine: value
                            });
                        }
                    }}
                >
                    <SelectTrigger id={id('engine')} className="w-full">
                        <SelectValue>{engine.name}</SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                        {(Object.keys(engines) as DatabaseEngine[]).map(
                            (value) => (
                                <SelectItem key={value} value={value}>
                                    {engines[value].name}
                                </SelectItem>
                            )
                        )}
                    </SelectContent>
                </Select>
            </div>
            <ToggleGroup
                variant="outline"
                size="sm"
                className="grid w-full grid-cols-2"
                aria-label={text('connection_method')}
                value={[draft.mode]}
                onValueChange={(nextValue) => {
                    const mode = nextValue[0];
                    if (
                        mode &&
                        (mode === 'fields' || mode === 'connection_string') &&
                        mode !== draft.mode
                    ) {
                        onChange({ ...draft, mode });
                    }
                }}
            >
                <ToggleGroupItem value="fields" className="flex-1">
                    {text('connection_fields')}
                </ToggleGroupItem>
                <ToggleGroupItem value="connection_string" className="flex-1">
                    {text('connection_string')}
                </ToggleGroupItem>
            </ToggleGroup>
            {draft.mode === 'connection_string' ? (
                <div className="grid gap-2">
                    <Label htmlFor={id('url')}>
                        {text('connection_string')}
                    </Label>
                    <SecretInput
                        id={id('url')}
                        value={draft.connectionString}
                        disabled={disabled}
                        placeholder={engine.example}
                        onChange={(event) =>
                            onChange({
                                ...draft,
                                connectionString: event.currentTarget.value
                            })
                        }
                    />
                </div>
            ) : (
                <>
                    <div className="grid grid-cols-[minmax(0,1fr)_6rem] gap-3">
                        <div className="grid gap-2">
                            <Label htmlFor={id('host')}>{text('host')}</Label>
                            <Input
                                id={id('host')}
                                value={draft.host}
                                disabled={disabled}
                                spellCheck={false}
                                placeholder="db.example.com"
                                onChange={(event) =>
                                    onChange({
                                        ...draft,
                                        host: event.currentTarget.value
                                    })
                                }
                            />
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor={id('port')}>{text('port')}</Label>
                            <Input
                                id={id('port')}
                                value={draft.port}
                                disabled={disabled}
                                type="number"
                                min={1}
                                max={65535}
                                placeholder={String(engine.defaultPort)}
                                onChange={(event) =>
                                    onChange({
                                        ...draft,
                                        port: event.currentTarget.value
                                    })
                                }
                            />
                        </div>
                    </div>
                    <div className="grid gap-2">
                        <Label htmlFor={id('database')}>
                            {text('database_name')}
                        </Label>
                        <Input
                            id={id('database')}
                            value={draft.database}
                            disabled={disabled}
                            spellCheck={false}
                            onChange={(event) =>
                                onChange({
                                    ...draft,
                                    database: event.currentTarget.value
                                })
                            }
                        />
                    </div>
                    <div className="grid grid-cols-2 gap-3">
                        <div className="grid gap-2">
                            <Label htmlFor={id('username')}>
                                {text('username')}
                            </Label>
                            <Input
                                id={id('username')}
                                value={draft.username}
                                disabled={disabled}
                                spellCheck={false}
                                onChange={(event) =>
                                    onChange({
                                        ...draft,
                                        username: event.currentTarget.value
                                    })
                                }
                            />
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor={id('password')}>
                                {text('password')}
                            </Label>
                            <SecretInput
                                id={id('password')}
                                value={draft.password}
                                disabled={disabled}
                                onChange={(event) =>
                                    onChange({
                                        ...draft,
                                        password: event.currentTarget.value
                                    })
                                }
                            />
                        </div>
                    </div>
                    <div className="grid gap-2">
                        <Label htmlFor={id('tls')}>{text('tls_mode')}</Label>
                        <Select
                            value={draft.tlsMode}
                            disabled={disabled}
                            onValueChange={(value) => {
                                if (value)
                                    onChange({ ...draft, tlsMode: value });
                            }}
                        >
                            <SelectTrigger id={id('tls')} className="w-full">
                                <SelectValue>
                                    {text('tls.' + draft.tlsMode)}
                                </SelectValue>
                            </SelectTrigger>
                            <SelectContent>
                                {tlsModes.map((value) => (
                                    <SelectItem key={value} value={value}>
                                        {text('tls.' + value)}
                                    </SelectItem>
                                ))}
                            </SelectContent>
                        </Select>
                    </div>
                </>
            )}
        </>
    );
}
