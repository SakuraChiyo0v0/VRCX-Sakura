import { useQuery } from '@tanstack/react-query';
import { SquareIcon, Volume2Icon } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { commands } from '@/platform/tauri/bindings';
import { Button } from '@/ui/shadcn/button';
import { Card, CardContent } from '@/ui/shadcn/card';
import { Field, FieldLabel } from '@/ui/shadcn/field';
import { Textarea } from '@/ui/shadcn/textarea';

import { VoiceSelect } from './VoiceSelect';

export function VoiceTtsPanel() {
    const { t } = useTranslation();
    const id = useId();
    const [text, setText] = useState('');
    const [voice, setVoice] = useState('');
    const [played, setPlayed] = useState(false);
    const [error, setError] = useState(false);
    const voices = useQuery({
        queryKey: ['voice-tool', 'tts-voices'],
        queryFn: commands.appHostTtsVoices,
        retry: false,
        staleTime: 5_000,
        refetchOnWindowFocus: true
    });

    async function speak(stop = false) {
        setError(false);
        try {
            await commands.appHostTtsSpeak(
                stop ? '' : text.trim(),
                stop ? null : voice || null,
                stop ? 0 : 100
            );
            setPlayed(!stop);
        } catch {
            setError(true);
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
                        onChange={(event) => setText(event.currentTarget.value)}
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
                        onChange={setVoice}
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
                        disabled={!text.trim() || !voices.data?.length}
                        onClick={() => void speak()}
                    >
                        <Volume2Icon />
                        {t('voice_tool.play')}
                    </Button>
                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={!played}
                        onClick={() => void speak(true)}
                    >
                        <SquareIcon />
                        {t('voice_tool.stop_playback')}
                    </Button>
                </div>
                {(error || voices.isError) && (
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
