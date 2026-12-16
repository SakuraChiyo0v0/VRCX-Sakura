use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

#[test]
fn applies_live_input_threshold_without_restarting_either_listening_mode() {
    // Enter without polling so no real audio or network tasks start.
    let executor = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let _guard = executor.enter();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("voice.json");
    std::fs::write(&path, r#"{"settings":{"targetLanguage":"ja"}}"#).unwrap();
    let reopen = || {
        Arc::new(VoiceChatbox::new(
            path.clone(),
            VoiceContext::default,
            |_| unreachable!(),
            || None,
        ))
    };
    let runtime = reopen();
    runtime.lock().account_generation = Some(0);
    let mut settings = runtime.snapshot().settings;
    assert_eq!(settings.target_language, "ja");
    assert!(!settings.input_threshold_enabled);
    assert_eq!(settings.input_threshold_db, -40);

    let quiet = 327_i16.to_le_bytes().repeat(320);
    let speech = (-328_i16).to_le_bytes().repeat(320);
    for mode in [
        VoiceListeningMode::Translation,
        VoiceListeningMode::Transcription,
    ] {
        runtime.start_listening(mode).unwrap();
        let id = runtime.lock().id;
        let mut pcm = quiet.clone();
        assert!(runtime.filter_input(id, &mut pcm));
        assert_eq!(pcm, quiet);
        assert_eq!(runtime.snapshot().input_level_db, Some(-41));

        settings.input_threshold_enabled = true;
        runtime.save(settings.clone(), None).unwrap();
        assert!(runtime.filter_input(id, &mut pcm));
        assert_eq!(pcm, [0; 640]);
        assert_eq!(runtime.snapshot().input_level_db, Some(-41));
        pcm.clone_from(&speech);
        assert!(runtime.filter_input(id, &mut pcm));
        assert_eq!(pcm, speech);

        // A brief peak remains visible for one UI poll but never opens the gate for quiet audio.
        for _ in 1..INPUT_METER_FRAMES {
            let mut next = quiet.clone();
            assert!(runtime.filter_input(id, &mut next));
            assert_eq!(next, [0; 640]);
        }
        assert_eq!(runtime.snapshot().input_level_db, Some(-40));
        assert!(runtime.filter_input(id, &mut quiet.clone()));
        assert_eq!(runtime.snapshot().input_level_db, Some(-41));

        settings.input_threshold_db = -39;
        runtime.save(settings.clone(), None).unwrap();
        assert!(runtime.filter_input(id, &mut pcm));
        assert_eq!(pcm, [0; 640]);
        let restored = reopen().snapshot();
        assert_eq!(restored.settings.input_threshold_db, -39);
        assert!(restored.settings.input_threshold_enabled);
        assert_eq!(restored.input_level_db, None);

        assert!(runtime.set_phase(id, VoicePhase::Reconnecting));
        assert_eq!(runtime.snapshot().input_level_db, None);
        assert!(runtime.set_phase(id, VoicePhase::Listening));
        settings.input_threshold_enabled = false;
        settings.input_threshold_db = -40;
        runtime.save(settings.clone(), None).unwrap();
        pcm.clone_from(&quiet);
        assert!(runtime.filter_input(id, &mut pcm));
        assert_eq!(pcm, quiet);
        runtime.stop_listening();
        assert!(!runtime.filter_input(id, &mut pcm));
        assert_eq!(runtime.snapshot().input_level_db, None);
    }
}

#[test]
fn invalid_input_threshold_cannot_replace_saved_settings() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("voice.json");
    let runtime = Arc::new(VoiceChatbox::new(
        path.clone(),
        VoiceContext::default,
        |_| unreachable!(),
        || None,
    ));
    let mut settings = runtime.snapshot().settings;
    for threshold in [-70, -10] {
        settings.input_threshold_db = threshold;
        runtime.save(settings.clone(), None).unwrap();
    }
    let before = std::fs::read(&path).unwrap();
    for threshold in [-71, -9] {
        settings.input_threshold_db = threshold;
        assert_eq!(
            runtime.save(settings.clone(), None),
            Err(VoiceIssue::InvalidSettings)
        );
        assert_eq!(runtime.snapshot().settings.input_threshold_db, -10);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn stores_baidu_credentials_encrypted_without_exposing_them_in_the_snapshot() {
    use vrcx_0_persistence::secrets;

    if !secrets::is_initialized() {
        secrets::init_secrets(Some([31; 32]), false);
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("voice.json");
    let new_runtime = || {
        Arc::new(VoiceChatbox::new(
            path.clone(),
            VoiceContext::default,
            |_| unreachable!(),
            || None,
        ))
    };
    let runtime = new_runtime();
    let mut settings = runtime.snapshot().settings;
    assert_eq!(
        settings.translation_provider,
        VoiceTranslationProvider::Google
    );
    settings.translation_provider = VoiceTranslationProvider::Baidu;
    let credentials = VoiceBaiduCredentials {
        app_id: "100200300".into(),
        secret: "synthetic-test-secret".into(),
    };
    runtime.save(settings, Some(credentials)).unwrap();
    let persisted = std::fs::read_to_string(&path).unwrap();
    assert!(persisted.contains("enc1:"));
    assert!(!persisted.contains("synthetic-test-secret"));
    assert!(!persisted.contains("100200300"));

    let reopened = new_runtime();
    let snapshot = reopened.snapshot();
    assert!(snapshot.baidu_configured);
    assert_eq!(
        snapshot.settings.translation_provider,
        VoiceTranslationProvider::Baidu
    );
    assert!(!serde_json::to_string(&snapshot)
        .unwrap()
        .contains("100200300"));
    let mut settings = snapshot.settings;
    settings.translation_provider = VoiceTranslationProvider::Google;
    reopened.save(settings, None).unwrap();
    assert!(new_runtime().snapshot().baidu_configured);
}

#[test]
fn account_change_clears_captions_and_rejects_late_work() {
    let scope = vrcx_0_application_core::RuntimeAuthScope::new();
    let current = scope.clone();
    let runtime = Arc::new(VoiceChatbox::new(
        tempfile::tempdir().unwrap().path().join("voice.json"),
        move || VoiceContext {
            login_generation: current.snapshot().generation,
            ..Default::default()
        },
        |_| unreachable!(),
        || None,
    ));
    scope.add_observer(runtime.clone());
    let executor = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let _guard = executor.enter();
    for next in ["usr_b", ""] {
        scope.set("usr_a", "");
        runtime
            .start_listening(VoiceListeningMode::Translation)
            .unwrap();
        let id = runtime.lock().id;
        runtime.set_partial(id, Some("private".into()));
        let preview = runtime.begin_preview(id, "private".into()).unwrap();
        if next.is_empty() {
            runtime.clear_account_session();
            let snapshot = runtime.snapshot();
            assert!(!snapshot.listening);
            assert!(snapshot.partial.is_none() && snapshot.preview.is_none());
        }
        scope.set(next, "");
        let snapshot = runtime.snapshot();
        assert!(!snapshot.listening);
        assert!(
            snapshot.preview.is_none() && snapshot.partial.is_none() && snapshot.mode.is_none()
        );
        assert!(runtime.finish_preview(id, preview, Ok(None)).is_none());
    }
    assert_eq!(
        runtime.start_listening(VoiceListeningMode::Translation),
        Err(VoiceIssue::ContextChanged)
    );
}

#[test]
fn confirmed_phrases_send_automatically_and_pause_cancels_waiting_messages() {
    // Enter without polling so no real audio or network tasks start.
    let executor = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let _guard = executor.enter();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("voice.json");
    std::fs::write(&path, r#"{"settings":{"autoSend":false}}"#).unwrap();
    let sent = Arc::new(AtomicU32::new(0));
    let counter = sent.clone();
    let runtime = Arc::new(VoiceChatbox::new(
        path,
        VoiceContext::default,
        move |text| {
            assert_eq!(text, "こんにちは");
            counter.fetch_add(1, Ordering::Relaxed);
            Ok(ChatboxSendOutcome::Sent { text: text.into() })
        },
        || None,
    ));
    runtime.lock().account_generation = Some(0);
    runtime
        .start_listening(VoiceListeningMode::Translation)
        .unwrap();
    let session = runtime.lock().id;
    let mut settings = runtime.snapshot().settings;
    settings.target_language = "ja".into();
    runtime.save(settings.clone(), None).unwrap();
    assert_eq!(runtime.target_language(session).as_deref(), Some("ja"));
    runtime.set_partial(session, Some("Hel".into()));
    assert!(runtime.snapshot().preview.is_none());
    let preview = runtime.begin_preview(session, "Hello".into()).unwrap();
    assert!(runtime.set_phase(session, VoicePhase::Reconnecting));
    assert!(runtime.set_phase(session, VoicePhase::Translating));
    let preview = runtime
        .finish_preview(session, preview, Ok(Some("こんにちは".into())))
        .unwrap();
    assert_eq!(runtime.snapshot().phase, VoicePhase::Reconnecting);
    assert!(runtime.set_phase(session, VoicePhase::Listening));
    assert_eq!(sent.load(Ordering::Relaxed), 0);
    assert_eq!(
        runtime.send_queued(session, preview, &VoiceContext::default()),
        5
    );
    assert!(runtime.snapshot().preview.unwrap().sent);

    settings.translation_provider = VoiceTranslationProvider::Baidu;
    runtime.save(settings.clone(), None).unwrap();
    assert!(runtime.snapshot().preview.is_none());
    assert!(runtime
        .begin_preview(session, "stale phrase".into())
        .is_none());

    settings.device_id = Some("mock-device".into());
    runtime.save(settings, None).unwrap();
    assert!(runtime.snapshot().listening);
    assert_ne!(runtime.lock().id, session);
    assert_eq!(runtime.lock().mode, Some(VoiceListeningMode::Translation));
    let restarted = runtime.lock().id;
    runtime
        .start_listening(VoiceListeningMode::Transcription)
        .unwrap();
    assert_ne!(runtime.lock().id, restarted);
    assert!(runtime.snapshot().preview.is_none());
    let current = runtime.lock().id;
    let waiting = runtime
        .begin_preview(current, "Another phrase".into())
        .unwrap();
    let waiting = runtime.finish_preview(current, waiting, Ok(None)).unwrap();
    runtime.stop_listening();
    assert!(!runtime.snapshot().listening);
    assert_eq!(
        runtime.send_queued(current, waiting, &VoiceContext::default()),
        0
    );
    assert_eq!(sent.load(Ordering::Relaxed), 1);
}
