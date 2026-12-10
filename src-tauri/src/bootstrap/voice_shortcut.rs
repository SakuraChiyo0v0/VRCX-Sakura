use tauri::AppHandle;
use vrcx_0_runtime_host_desktop::voice_chatbox::{VoiceIssue, VoiceKeyUpdate, VoiceSettings};

pub(crate) fn setup(app: &AppHandle) {
    #[cfg(all(windows, feature = "sakura-build"))]
    native::setup(app);
    #[cfg(not(all(windows, feature = "sakura-build")))]
    let _ = app;
}

pub(crate) fn save(
    app: &AppHandle,
    settings: VoiceSettings,
    key: VoiceKeyUpdate,
) -> Result<(), VoiceIssue> {
    #[cfg(all(windows, feature = "sakura-build"))]
    return native::save(app, settings, key);
    #[cfg(not(all(windows, feature = "sakura-build")))]
    {
        let _ = (app, settings, key);
        Err(VoiceIssue::Unsupported)
    }
}

#[cfg(all(windows, feature = "sakura-build"))]
mod native {
    use super::*;
    use crate::state::AppState;
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        Mutex,
    };
    use tauri::Manager;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

    #[derive(Default)]
    struct VoiceShortcut {
        registered: Mutex<Option<Shortcut>>,
        active_id: AtomicU32,
    }

    pub(super) fn setup(app: &AppHandle) {
        app.manage(VoiceShortcut::default());
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let shared = app.state::<VoiceShortcut>();
            let mut current = shared
                .registered
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let voice = app.state::<AppState>().runtime_host().voice_chatbox();
            let settings = voice.snapshot().settings;
            if !settings.enabled || current.is_some() {
                return;
            }
            match parse(&settings).and_then(|next| {
                let next = next.ok_or(VoiceIssue::InvalidSettings)?;
                register(&app, next)?;
                Ok(next)
            }) {
                Ok(next) => {
                    shared.active_id.store(next.id(), Ordering::Release);
                    *current = Some(next);
                    prepare_local_model(voice.clone());
                }
                Err(_) => voice.shortcut_failed(),
            }
        });
    }

    pub(super) fn save(
        app: &AppHandle,
        settings: VoiceSettings,
        key: VoiceKeyUpdate,
    ) -> Result<(), VoiceIssue> {
        let shared = app.state::<VoiceShortcut>();
        let mut current = shared
            .registered
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let voice = app.state::<AppState>().runtime_host().voice_chatbox();
        let next = parse(&settings)?;
        if next == *current {
            voice.save(settings, key)?;
            prepare_local_model(voice);
            return Ok(());
        }
        if let Some(next) = next {
            register(app, next)?;
        }
        if let Err(issue) = voice.save(settings, key) {
            if let Some(next) = next {
                unregister(app, next);
            }
            return Err(issue);
        }
        shared
            .active_id
            .store(next.map_or(0, |shortcut| shortcut.id()), Ordering::Release);
        if let Some(previous) = std::mem::replace(&mut *current, next) {
            unregister(app, previous);
        }
        prepare_local_model(voice);
        Ok(())
    }

    fn prepare_local_model(
        voice: std::sync::Arc<vrcx_0_runtime_host_desktop::voice_chatbox::VoiceChatbox>,
    ) {
        tauri::async_runtime::spawn(async move {
            voice.prepare_local_model();
        });
    }

    fn parse(settings: &VoiceSettings) -> Result<Option<Shortcut>, VoiceIssue> {
        if !settings.enabled {
            return Ok(None);
        }
        settings
            .shortcut
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| VoiceIssue::InvalidSettings)
    }

    fn register(app: &AppHandle, shortcut: Shortcut) -> Result<(), VoiceIssue> {
        let plugin = app
            .try_state::<tauri_plugin_global_shortcut::GlobalShortcut<tauri::Wry>>()
            .ok_or(VoiceIssue::ShortcutUnavailable)?;
        if plugin.is_registered(shortcut) {
            return Err(VoiceIssue::ShortcutUnavailable);
        }
        plugin
            .on_shortcut(shortcut, |app, shortcut, event| {
                if app
                    .state::<VoiceShortcut>()
                    .active_id
                    .load(Ordering::Acquire)
                    != shortcut.id()
                {
                    return;
                }
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                let handle = tauri::async_runtime::handle();
                let _runtime = handle.inner().enter();
                state
                    .runtime_host()
                    .voice_chatbox()
                    .shortcut(event.state() == ShortcutState::Pressed);
            })
            .map_err(|_| VoiceIssue::ShortcutUnavailable)
    }

    fn unregister(app: &AppHandle, shortcut: Shortcut) {
        if app.global_shortcut().unregister(shortcut).is_err() {
            tracing::warn!("could not unregister the voice chatbox shortcut");
        }
    }
}
