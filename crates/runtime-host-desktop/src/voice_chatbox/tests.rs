use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

fn translation(language: &str, text: &str) -> VoiceTranslation {
    VoiceTranslation::Translated {
        language: language.into(),
        text: text.into(),
    }
}

#[tokio::test]
#[ignore = "sends one fixed sample sentence to Microsoft Edge Translator, without a microphone or game"]
async fn microsoft_live_four_translations_in_one_mock_chatbox_message() {
    let directory = tempfile::tempdir().unwrap();
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let captured = delivered.clone();
    let runtime = VoiceChatbox::new(
        directory.path().join("voice.json"),
        VoiceContext::default,
        move |text| {
            captured.lock().unwrap().push(text.to_owned());
            Ok(ChatboxSendOutcome::Sent { text: text.into() })
        },
        || None,
    );
    let settings = VoiceSettings {
        translation_provider: VoiceTranslationProvider::Microsoft,
        source_language: VoiceLanguage::Chinese,
        target_language: "ja".into(),
        additional_target_languages: vec!["en".into(), "ko".into(), "zh-TW".into()],
        include_original: true,
        ..Default::default()
    };
    let mut translator =
        translation::Translator::new(runtime.translation_client().unwrap(), &settings, None);
    let targets = settings.normalized_targets();
    {
        let mut state = runtime.lock();
        state.settings = settings;
        state.mode = Some(VoiceListeningMode::Translation);
        state.listening = true;
    }
    let preview = runtime.begin_preview(0, 0, "欢迎来海边！".into()).unwrap();
    let results = translator
        .translate(
            &preview.transcript,
            targets.clone(),
            tokio::time::Instant::now() + Duration::from_secs(12),
        )
        .await;
    assert_eq!(results.len(), targets.len());
    for (result, target) in results.iter().zip(&targets) {
        match result {
            VoiceTranslation::Translated { language, text } => {
                assert_eq!(language, target);
                assert!(!text.trim().is_empty());
            }
            VoiceTranslation::Failed { language, issue } => panic!("{language}: {issue}"),
        }
    }
    let preview = runtime.finish_preview(0, preview, results).unwrap();
    runtime.send_queued(0, preview, &VoiceContext::default());
    let messages = delivered.lock().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].lines().count(), 5);
    assert!(messages[0].starts_with("欢迎来海边！\n"));
    assert!(messages[0].chars().count() <= vrcx_0_osc::CHATBOX_MAX_CHARS);
    println!("Synthetic test message:\n{}", messages[0]);
}

#[test]
fn restores_four_ordered_targets_and_rejects_invalid_edits_without_overwriting_preferences() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("voice.json");
    std::fs::write(&path, r#"{"settings":{"targetLanguage":"ko","additionalTargetLanguages":["ko","it","de","en","de","ja","cs"],"deviceId":"USB"}}"#).unwrap();
    let reopen = || {
        Arc::new(VoiceChatbox::new(
            path.clone(),
            VoiceContext::default,
            |_| unreachable!(),
            || None,
        ))
    };
    let runtime = reopen();
    let mut settings = runtime.snapshot().settings;
    assert_eq!(settings.normalized_targets(), ["ko", "de", "en", "ja"]);
    assert_eq!(settings.device_id.as_deref(), Some("USB"));
    settings.include_original = true;
    settings.translation_provider = VoiceTranslationProvider::Microsoft;
    runtime.save(settings.clone(), None).unwrap();
    let before = std::fs::read(&path).unwrap();
    let saved = reopen().snapshot().settings;
    assert_eq!(saved.normalized_targets(), ["ko", "de", "en", "ja"]);
    assert_eq!(
        saved.translation_provider,
        VoiceTranslationProvider::Microsoft
    );
    assert!(saved.include_original);
    for extra in [
        vec!["en", "de", "ja", "fr"],
        vec!["ko"],
        vec!["en", "en"],
        vec!["unknown"],
    ] {
        settings.additional_target_languages = extra.into_iter().map(String::from).collect();
        assert_eq!(
            runtime.save(settings.clone(), None),
            Err(VoiceIssue::InvalidSettings)
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!runtime.snapshot().listening);
}

#[test]
fn changes_output_live_but_never_leaks_queued_originals_or_publishes_an_all_failed_phrase() {
    let directory = tempfile::tempdir().unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let captured = sent.clone();
    let runtime = Arc::new(VoiceChatbox::new(
        directory.path().join("voice.json"),
        VoiceContext::default,
        move |text| {
            captured.lock().unwrap().push(text.to_owned());
            Ok(ChatboxSendOutcome::Sent { text: text.into() })
        },
        || None,
    ));
    let executor = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let _guard = executor.enter();
    runtime.lock().account_generation = Some(0);
    runtime
        .start_listening(VoiceListeningMode::Translation)
        .unwrap();
    let id = runtime.lock().id;
    let mut settings = runtime.snapshot().settings;
    settings.include_original = true;
    settings.additional_target_languages = vec!["ja".into(), "de".into(), "ko".into()];
    runtime.save(settings.clone(), None).unwrap();
    let (revision, targets) = runtime.caption_targets(id).unwrap();
    assert_eq!(targets, ["en", "ja", "de", "ko"]);
    let failed = || VoiceTranslation::Failed {
        language: "de".into(),
        issue: VoiceIssue::Timeout,
    };
    let begin = || runtime.begin_preview(id, revision, "你好".into()).unwrap();
    let preview = runtime
        .finish_preview(
            id,
            begin(),
            vec![
                translation("en", "Hello"),
                translation("ja", "こんにちは"),
                failed(),
                translation("ko", "안녕"),
            ],
        )
        .unwrap();
    assert_eq!(preview.translations.len(), 4);
    runtime.send_queued(id, preview.clone(), &VoiceContext::default());
    assert_eq!(*sent.lock().unwrap(), ["你好\nHello\nこんにちは\n안녕"]);
    let unavailable = runtime.finish_preview(id, begin(), vec![failed()]).unwrap();
    assert!(unavailable.send_text.is_none());
    assert_eq!(
        runtime.snapshot().issue,
        Some(VoiceIssue::TranslationFailed)
    );
    let pending = begin();
    settings.include_original = false;
    runtime.save(settings.clone(), None).unwrap();
    assert!(runtime.begin_preview(id, revision, "old".into()).is_none());
    assert!(runtime
        .finish_preview(id, pending, vec![translation("en", "old")])
        .is_none());
    assert_eq!(
        runtime.send_queued(id, preview.clone(), &VoiceContext::default()),
        0
    );
    settings.include_original = true;
    runtime.save(settings, None).unwrap();
    assert_eq!(
        runtime.send_queued(id, preview, &VoiceContext::default()),
        0
    );
    assert_eq!(sent.lock().unwrap().len(), 1);
    assert_eq!(runtime.lock().id, id);
    assert!(runtime.snapshot().listening);
    runtime.stop_listening();
}

#[test]
fn retries_transient_failures_with_backoff_and_stops_on_user_request_or_permission_denial() {
    let directory = tempfile::tempdir().unwrap();
    let runtime = Arc::new(VoiceChatbox::new(
        directory.path().join("voice.json"),
        VoiceContext::default,
        |_| unreachable!(),
        || None,
    ));
    let executor = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let _guard = executor.enter();
    let mode = VoiceListeningMode::Transcription;
    runtime.lock().account_generation = Some(0);
    runtime.start_listening(mode).unwrap();
    assert_eq!(
        retry_delay(VoiceIssue::Timeout, 0),
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        retry_delay(VoiceIssue::Timeout, 99),
        Some(Duration::from_secs(30))
    );
    assert_eq!(
        retry_delay(VoiceIssue::RateLimited, 1),
        Some(Duration::from_secs(60))
    );
    for issue in [
        VoiceIssue::ProcessingOverload,
        VoiceIssue::NetworkUnavailable,
        VoiceIssue::Timeout,
        VoiceIssue::RateLimited,
        VoiceIssue::DeviceUnavailable,
    ] {
        let id = runtime.lock().id;
        runtime.set_partial(id, Some("old".into()));
        runtime.session_ended(id, mode, issue);
        let snapshot = runtime.snapshot();
        assert!(snapshot.listening);
        assert_eq!(snapshot.phase, VoicePhase::Reconnecting);
        assert!(matches!(
            runtime.listener_status(),
            VoiceListenerStatus::Reconnecting
        ));
        assert!(snapshot.partial.is_none() && snapshot.preview.is_none());
        assert!(runtime.begin_preview(id, 0, "stale".into()).is_none());
    }
    let current = runtime.lock().id;
    assert!(runtime.set_phase(current, VoicePhase::Listening));
    assert!(runtime.snapshot().issue.is_none());
    assert_eq!(runtime.lock().retry_count, 0);
    assert!(matches!(
        runtime.listener_status(),
        VoiceListenerStatus::Listening
    ));
    runtime.session_ended(current, mode, VoiceIssue::Timeout);
    let waiting = runtime.lock().id;
    runtime.stop_listening();
    runtime.session_ended(waiting, mode, VoiceIssue::NetworkUnavailable);
    assert!(!runtime.snapshot().listening);
    assert!(matches!(
        runtime.listener_status(),
        VoiceListenerStatus::Idle
    ));
    runtime.start_listening(mode).unwrap();
    let id = runtime.lock().id;
    runtime.session_ended(id, mode, VoiceIssue::MicPermission);
    assert!(matches!(
        runtime.listener_status(),
        VoiceListenerStatus::Stopped {
            issue: VoiceIssue::MicPermission
        }
    ));
    assert!(!runtime.snapshot().listening);
}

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
    assert!(settings.additional_target_languages.is_empty());
    assert!(!settings.include_original);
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
        let preview = runtime.begin_preview(id, 0, "private".into()).unwrap();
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
        assert!(runtime.finish_preview(id, preview, Vec::new()).is_none());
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
    let (revision, targets) = runtime.caption_targets(session).unwrap();
    assert_eq!(targets, ["ja"]);
    runtime.set_partial(session, Some("Hel".into()));
    assert!(runtime.snapshot().preview.is_none());
    let preview = runtime
        .begin_preview(session, revision, "Hello".into())
        .unwrap();
    assert!(runtime.set_phase(session, VoicePhase::Reconnecting));
    assert!(runtime.set_phase(session, VoicePhase::Translating));
    let preview = runtime
        .finish_preview(
            session,
            preview,
            vec![VoiceTranslation::Translated {
                language: "ja".into(),
                text: "こんにちは".into(),
            }],
        )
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
        .begin_preview(session, revision, "stale phrase".into())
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
        .begin_preview(current, revision, "Another phrase".into())
        .unwrap();
    let waiting = runtime
        .finish_preview(current, waiting, Vec::new())
        .unwrap();
    runtime.stop_listening();
    assert!(!runtime.snapshot().listening);
    assert_eq!(
        runtime.send_queued(current, waiting, &VoiceContext::default()),
        0
    );
    assert_eq!(sent.load(Ordering::Relaxed), 1);
}
