use gitui_rs::settings::Settings;

use super::*;
use crate::workspace::tests::{inspect, open_workspace, update};

type Edit = fn(&mut Preferences, &mut Window, &mut Context<Preferences>);

fn edit_preferences(config: &std::path::Path, edits: &[Edit]) {
    let (mut app, mut workspace) = open_workspace(config, vec![]);
    update(&mut workspace, |this, _, cx| this.open_preferences(true, cx));
    app.run_until_parked();
    let handle = inspect(&workspace, |this, _| this.preferences.unwrap());
    for edit in edits {
        app.update(|cx| {
            handle
                .update(cx, |root, window, cx| {
                    let view = root.view().clone().downcast::<Preferences>().unwrap();
                    view.update(cx, |this, cx| edit(this, window, cx));
                })
                .unwrap();
        });
        app.run_until_parked();
    }
}

#[test]
fn ai_requires_retesting_after_token_or_provider_changes() {
    let dir = tempfile::tempdir().unwrap();
    edit_preferences(
        dir.path(),
        &[
            |this, window, cx| {
                assert!(this.ai.provider.is_none());
                assert!(!this.ai.can_save(cx));
                this.ai
                    .prompt
                    .update(cx, |input, cx| input.set_value("用中文分点说明。", window, cx));
                this.ai.config.language = Language::Chinese;
                this.ai.config.format = Format::Detailed;
                this.select_provider(Provider::ALL[0], window, cx);
                let settings = this.ai.settings(cx);
                assert_eq!(settings.prompt, "用中文分点说明。");
                assert_eq!(settings.language, Language::Chinese);
                assert_eq!(settings.format, Format::Detailed);
                assert!(!this.ai.can_save(cx));
                this.ai.key.update(cx, |input, cx| input.replace_all("test-token", window, cx));
            },
            |this, window, cx| {
                this.finish_connection_test(Err(anyhow::anyhow!("Rejected")), window, cx);
                assert!(matches!(this.ai.connection, Some(Check::Finished(Err(_)))));
                assert!(!this.ai.can_save(cx));
                this.finish_connection_test(Ok(vec!["first".into(), "second".into()]), window, cx);
                assert_eq!(this.ai.settings(cx).model, "first");
                assert!(this.ai.can_save(cx));
                this.ai.sample = Some(Check::Finished(Ok("Old sample".into())));
                this.ai.model_list.as_ref().unwrap().update(cx, |list, cx| {
                    list.set_selected_index(Some(IndexPath::new(1)), window, cx);
                    cx.emit(SelectEvent::Confirm(Some("second".into())));
                });
            },
            |this, window, cx| {
                assert_eq!(this.ai.settings(cx).model, "second");
                assert!(this.ai.sample.is_none());
                assert!(this.ai.can_save(cx));
                this.ai.sample = Some(Check::Finished(Ok("Old sample".into())));
                this.ai.key.update(cx, |input, cx| input.replace_all("new-token", window, cx));
            },
            |this, window, cx| {
                assert!(this.ai.sample.is_none());
                assert!(!this.ai.can_save(cx));
                this.finish_connection_test(Ok(vec!["first".into()]), window, cx);
                this.select_provider(Provider::ALL[1], window, cx);
                assert!(this.ai.key.read(cx).value().is_empty());
                assert!(this.ai.settings(cx).model.is_empty());
                assert!(!this.ai.can_save(cx));
                this.select_provider(Provider::ALL[0], window, cx);
                assert!(!this.ai.can_save(cx), "Tested but unsaved tokens do not carry over");
                this.select_provider(Provider::CUSTOM, window, cx);
                assert_eq!(this.ai.settings(cx).prompt, "用中文分点说明。");
                this.ai.key.update(cx, |input, cx| input.replace_all("custom-token", window, cx));
            },
            |this, _, cx| assert!(!this.ai.can_save(cx)),
        ],
    );
}

#[test]
fn ai_cached_profiles_restore_and_forgetting_persists_without_saving_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut ai = AiSettings {
        api_url: Provider::ALL[1].api_url.into(),
        model: "third".into(),
        prompt: "Second provider".into(),
        ..AiSettings::default()
    };
    ai.remember(vec!["third".into()]);
    ai.switch_provider(Provider::ALL[0].api_url);
    ai.model = "second".into();
    ai.language = Language::Chinese;
    ai.format = Format::Conventional;
    ai.prompt = "First provider".into();
    ai.remember(vec!["first".into(), "second".into()]);
    Settings { ai, ..Settings::default() }.save(&path).unwrap();

    edit_preferences(
        dir.path(),
        &[|this, window, cx| {
            assert!(this.ai.model_list.is_some());
            assert!(this.ai.connection.is_none());
            assert_eq!(this.ai.settings(cx).model, "second");
            assert!(this.ai.can_save(cx));
            this.select_provider(Provider::ALL[1], window, cx);
            assert_eq!(this.ai.settings(cx).model, "third");
            assert_eq!(this.ai.settings(cx).prompt, "Second provider");
            this.select_provider(Provider::ALL[0], window, cx);
            let restored = this.ai.settings(cx);
            assert_eq!(restored.model, "second");
            assert_eq!(restored.models(), &["first", "second"]);
            assert_eq!(restored.prompt, "First provider");
            assert_eq!(restored.language, Language::Chinese);
            assert_eq!(restored.format, Format::Conventional);
            assert!(this.ai.can_save(cx));
            this.ai.prompt.update(cx, |input, cx| input.set_value("Unsaved draft", window, cx));
            this.forget_ai_provider(this.ai.settings(cx), window, cx).unwrap();
            assert!(!this.ai.can_save(cx));
            assert!(this.ai.model_list.is_none());
            assert!(this.ai.settings(cx).model.is_empty());
            this.select_provider(Provider::ALL[1], window, cx);
            assert_eq!(this.ai.settings(cx).model, "third");
        }],
    );
    let mut saved = Settings::load(&path).unwrap().ai;
    assert!(saved.model.is_empty());
    assert!(saved.models().is_empty());
    assert_eq!(saved.prompt, "First provider");
    saved.switch_provider(Provider::ALL[1].api_url);
    assert_eq!(saved.model, "third");
}

#[test]
fn ai_custom_url_change_clears_token_and_restores_only_that_endpoints_models() {
    const FIRST: &str = "https://first.example.test/v1/chat/completions";
    const SECOND: &str = "https://second.example.test/v1/chat/completions";
    let dir = tempfile::tempdir().unwrap();
    let mut ai =
        AiSettings { api_url: FIRST.into(), model: "saved".into(), ..AiSettings::default() };
    ai.remember(vec!["saved".into()]);
    Settings { ai, ..Settings::default() }.save(&dir.path().join("settings.json")).unwrap();

    edit_preferences(
        dir.path(),
        &[
            |this, window, cx| {
                assert_eq!(this.ai.provider, Some(Provider::CUSTOM));
                assert!(this.ai.model_list.is_some());
                this.ai.key.update(cx, |input, cx| input.replace_all("test-token", window, cx));
            },
            |this, window, cx| {
                assert!(!this.ai.can_save(cx));
                this.finish_connection_test(Ok(vec!["fresh".into()]), window, cx);
                assert!(this.ai.settings(cx).model.is_empty());
                assert!(!this.ai.can_save(cx), "Do not silently replace a missing model");
                this.ai.model_list.as_ref().unwrap().update(cx, |list, cx| {
                    list.set_selected_index(Some(IndexPath::new(0)), window, cx);
                });
                assert!(this.ai.can_save(cx));
                this.ai.api_url.update(cx, |input, cx| input.replace_all(SECOND, window, cx));
            },
            |this, window, cx| {
                assert!(this.ai.token(cx).is_empty());
                assert!(this.ai.connection.is_none());
                assert!(this.ai.model_list.is_none());
                assert!(this.ai.settings(cx).model.is_empty());
                this.ai.model.update(cx, |input, cx| input.set_value("manual", window, cx));
                this.ai.key.update(cx, |input, cx| input.set_value("manual-token", window, cx));
                this.finish_connection_test(Err(anyhow::anyhow!("No models endpoint")), window, cx);
                assert!(!this.ai.can_save(cx));
                this.ai.sample = Some(Check::Finished(Ok("Sample".into())));
                assert!(this.ai.can_save(cx));
                this.ai.api_url.update(cx, |input, cx| input.replace_all(FIRST, window, cx));
            },
            |this, _, cx| {
                assert!(this.ai.model_list.is_some());
                assert_eq!(this.ai.settings(cx).model, "saved");
                assert!(this.ai.can_save(cx));
            },
            |this, window, cx| {
                this.finish_connection_test(Err(anyhow::anyhow!("No models endpoint")), window, cx);
                assert!(this.ai.model_list.is_none());
                assert_eq!(this.ai.settings(cx).model, "saved");
                this.ai.model.update(cx, |input, cx| input.set_value("manual", window, cx));
                this.save_ai(cx).unwrap();
                let workspace = this.workspace.upgrade().unwrap();
                let saved = &workspace.read(cx).settings.ai;
                assert_eq!(saved.model, "manual");
                assert!(saved.models().is_empty());
            },
        ],
    );
}
