import type { VoiceIssue } from '@/platform/tauri/bindings';

const scope = 'view.tools.chatbox.voice';
const issueLabels: Record<string, string> = {
    unsupported: scope + '.issue.unsupported',
    device_unavailable: scope + '.issue.device_unavailable',
    processing_overload: scope + '.issue.processing_overload',
    storage: scope + '.issue.storage',
    invalid_settings: scope + '.issue.invalid_settings',
    offline: 'voice_tool.offline',
    context_changed: 'voice_tool.result_changed',
    mic_permission: 'voice_tool.mic_permission',
    mic_busy: 'voice_tool.mic_busy',
    mic_format: 'voice_tool.mic_format',
    mic_open_failed: 'voice_tool.mic_open_failed',
    chatbox_isolated: 'voice_tool.chatbox_isolated',
    chatbox_unavailable: 'voice_tool.chatbox_send_failed',
    translation_failed: 'voice_tool.translation_failed',
    baidu_credentials_required: 'voice_tool.baidu_credentials_required',
    invalid_baidu_credentials: 'voice_tool.invalid_baidu_credentials',
    rate_limited: 'voice_tool.rate_limited',
    timeout: 'voice_tool.streaming_failed',
    network_unavailable: 'voice_tool.streaming_failed',
    service_rejected: 'voice_tool.streaming_failed',
    invalid_response: 'voice_tool.streaming_failed',
    service_unavailable: 'voice_tool.streaming_failed'
};

export function voiceErrorLabel(error: unknown) {
    const message = error instanceof Error ? error.message : error;
    const code =
        typeof message === 'string' ? message.split(': ').at(-1) : null;
    return (code && issueLabels[code]) || scope + '.issue.request_failed';
}

export function translationErrorLabel(issue: VoiceIssue) {
    switch (issue) {
        case 'baidu_credentials_required':
        case 'invalid_baidu_credentials':
        case 'rate_limited':
            return voiceErrorLabel(issue);
        default:
            return 'voice_tool.translation_failed';
    }
}
