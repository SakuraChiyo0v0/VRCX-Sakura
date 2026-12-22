import { useQuery } from '@tanstack/react-query';
import { SquareIcon, Volume2Icon } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { create } from 'zustand';

import { commands } from '@/platform/tauri/bindings';
import { useRuntimeStore } from '@/state/runtimeStore';
import { useSessionStore } from '@/state/sessionStore';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent } from '@/ui/shadcn/card';
import { Field, FieldLabel } from '@/ui/shadcn/field';
import { Textarea } from '@/ui/shadcn/textarea';

import { VoiceSelect } from './VoiceSelect';

const useDraft = create(() => ({ text: '', voice: '' }));

useRuntimeStore.subscribe((next, previous) => {
    if (
        next.auth.currentUserId !== previous.auth.currentUserId ||
        next.auth.currentUserEndpoint !== previous.auth.currentUserEndpoint
    ) {
        useDraft.setState(useDraft.getInitialState());
    }
});
useSessionStore.subscribe((next, previous) => {
    if (previous.isLoggedIn && !next.isLoggedIn)
        useDraft.setState(useDraft.getInitialState());
});

export function VoiceTtsPanel() {
    const { t } = useTranslation();
    const id = useId();
    const { text, voice } = useDraft();
    const owner = useRuntimeStore((state) => state.auth.currentUserId);
    const playing = useQuery({
        queryKey: ['voice-tool', 'tts-playing', owner],
        queryFn: () => commands.appVoiceTtsPlaying(),
        networkMode: 'always',
        gcTime: 0,
        retry: false,
        refetchInterval: (query) =>
            query.state.status === 'error'
                ? 1000
                : query.state.data
                  ? 300
                  : false
    });
    const [pending, setPending] = useState(false);
    const [error, setError] = useState(false);
    const voices = useQuery({
        queryKey: ['voice-tool', 'tts-voices'],
        queryFn: () => commands.appHostTtsVoices(),
        networkMode: 'always',
        retry: false,
        staleTime: 5_000,
        refetchOnWindowFocus: true
    });

    async function speak(stop = false) {
        setError(false);
        setPending(true);
        try {
            await commands.appVoiceTtsSpeak(
                stop ? '' : text.trim(),
                stop ? null : voice || null,
                stop ? 0 : 100
            );
            await playing.refetch();
        } catch {
            setError(true);
        } finally {
            setPending(false);
        }
    }

    return (
        <Card>
            <CardContent className="flex flex-col gap-3">
                <Field className="gap-1.5">
                    <FieldLabel htmlFor={id + '-text'}>
                        {t('voice_tool.tts_text')}
                    </FieldLabel>
                    <Textarea
                        id={id + '-text'}
                        className="min-h-36"
                        value={text}
                        maxLength={2000}
                        onChange={(event) =>
                            useDraft.setState({
                                text: event.currentTarget.value
                            })
                        }
                    />
                </Field>
                <Field className="max-w-96 gap-1.5">
                    <FieldLabel htmlFor={id + '-voice'}>
                        {t('voice_tool.tts_voice')}
                    </FieldLabel>
                    <VoiceSelect
                        id={id + '-voice'}
                        value={voice}
                        disabled={!voices.data?.length}
                        onChange={(voice) => useDraft.setState({ voice })}
                        items={[
                            { value: '', label: t('voice_tool.default_voice') },
                            ...(voices.data ?? []).map((entry) => ({
                                value: entry.id,
                                label: entry.language
                                    ? entry.name + ' · ' + entry.language
                                    : entry.name
                            }))
                        ]}
                    />
                </Field>
                <div className="flex flex-wrap gap-2">
                    <Button
                        type="button"
                        size="sm"
                        disabled={
                            pending || !text.trim() || !voices.data?.length
                        }
                        onClick={() => void speak()}
                    >
                        <Volume2Icon />
                        {t('voice_tool.play')}
                    </Button>
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={
                            pending || (!playing.data && !playing.isError)
                        }
                        onClick={() => void speak(true)}
                    >
                        <SquareIcon />
                        {t('voice_tool.stop_playback')}
                    </Button>
                </div>
                {(error || voices.isError || playing.isError) && (
                    <p role="alert" className="text-destructive text-sm">
                        {t('voice_tool.tts_failed')}
                    </p>
                )}
                {voices.data?.length === 0 && (
                    <p role="status" className="text-muted-foreground text-xs">
                        {t('voice_tool.no_voices')}
                    </p>
                )}
            </CardContent>
        </Card>
    );
}
