#[path = "../ai/server.rs"]
mod server;

use std::fs;

use gitui_rs::ai::Provider;
use gpui::{MouseButton, point, px};
use server::{mock_api, reply};
use tempfile::tempdir;

use super::*;
use crate::workspace::tests::{git, inspect, open_workspace, repository, update};

#[test]
fn ai_menu_offers_only_applicable_draft_actions() {
    use DraftAction::*;
    assert!(DraftAction::menu(false, true, false, false).is_empty());
    assert_eq!(DraftAction::menu(true, false, false, false), [Generate]);
    assert_eq!(DraftAction::menu(true, true, false, true), [Rewrite, Generate, Restore]);
    assert_eq!(DraftAction::menu(false, true, false, true), [Restore]);
    assert_eq!(DraftAction::menu(true, true, true, true), [Cancel]);
}

#[test]
fn ai_shortcut_rewrites_and_undo_restores_the_exact_draft() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::write(repo.join("hello.txt"), "Hello\n").unwrap();
    git(&repo, &["add", "hello.txt"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    let draft = "原始标题\n\n- 保留说明";
    let (settings, server) = mock_api(move |body| {
        let data: serde_json::Value =
            serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
        assert_eq!(data["draft"], draft);
        assert!(data["diff"].as_str().unwrap().contains("+Hello"));
        reply("添加问候语")
    });
    update(&mut window, |this, window, cx| {
        this.settings.ai = settings;
        this.tab().unwrap().message.update(cx, |input, cx| input.set_value(draft, window, cx));
    });
    window.draw();
    let shortcut = if cfg!(target_os = "macos") { "cmd-shift-g" } else { "ctrl-shift-g" };
    window.simulate_keystroke(shortcut);
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    inspect(&window, |this, cx| {
        assert!(this.tab().unwrap().ai_job.is_none());
        assert_eq!(this.tab().unwrap().message.read(cx).value(), draft);
    });
    window.simulate_keystroke(shortcut);
    app.simulate_prompt_answer("Allow and Rewrite");
    app.run_until_parked();
    server.join().unwrap();
    inspect(&window, |this, cx| {
        let tab = this.tab().unwrap();
        assert!(tab.ai_error.is_none(), "{:?}", tab.ai_error);
        assert_eq!(tab.message.read(cx).value(), "添加问候语");
        assert!(tab.can_restore_message(cx));
    });
    window.draw();
    let bounds = inspect(&window, |this, cx| this.tab().unwrap().message.read(cx).input_bounds());
    window.simulate_click(point(bounds.right() + px(18.), bounds.center().y), MouseButton::Right);
    window.simulate_keystrokes("down down down enter");
    app.run_until_parked();
    inspect(&window, |this, cx| {
        assert_eq!(this.tab().unwrap().message.read(cx).value(), draft);
        assert!(!this.tab().unwrap().can_restore_message(cx));
    });
}

#[test]
fn ai_cancel_failure_and_late_responses_preserve_user_edits() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::write(repo.join("hello.txt"), "Hello\n").unwrap();
    git(&repo, &["add", "hello.txt"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    update(&mut window, |this, window, cx| {
        this.settings.ai = server::settings("http://127.0.0.1:1/v1/chat/completions");
        this.rewrite_approved = Some(this.settings.ai.api_url.clone());
        this.tab().unwrap().message.update(cx, |input, cx| input.set_value("Draft", window, cx));
        this.generate_message(window, cx);
        assert!(this.tab().unwrap().ai_job.is_some());
        this.generate_message(window, cx);
        assert!(this.tab().unwrap().ai_job.is_none());
    });
    app.run_until_parked();
    let (settings, server) = mock_api(|_| ("429 Too Many Requests", serde_json::json!({})));
    update(&mut window, |this, window, cx| {
        assert!(this.tab().unwrap().ai_error.is_none());
        this.settings.ai = settings;
        this.start_generation(false, window, cx);
    });
    app.run_until_parked();
    server.join().unwrap();
    let (settings, server) = mock_api(|_| reply("Late response"));
    update(&mut window, |this, window, cx| {
        let tab = this.tab().unwrap();
        assert!(tab.ai_error.as_ref().unwrap().contains("rate limit"));
        assert_eq!(tab.message.read(cx).value(), "Draft");
        let retry = tab.ai_retry.unwrap();
        assert_eq!(retry, DraftAction::Generate);
        this.settings.ai = settings;
        this.draft_action(retry, window, cx);
        this.tab()
            .unwrap()
            .message
            .update(cx, |input, cx| input.set_value("Manual edit", window, cx));
    });
    app.run_until_parked();
    server.join().unwrap();
    inspect(&window, |this, cx| {
        let tab = this.tab().unwrap();
        assert!(tab.ai_error.is_none());
        assert!(tab.ai_retry.is_none());
        assert_eq!(tab.message.read(cx).value(), "Manual edit");
        assert!(!tab.can_restore_message(cx));
    });
}

#[test]
fn ai_quick_switch_persists_independent_models_and_style() {
    let dir = tempdir().unwrap();
    let (_app, mut window) = open_workspace(dir.path(), vec![]);
    let first = Provider::ALL[0].api_url;
    let second = Provider::ALL[2].api_url;
    update(&mut window, |this, _, cx| {
        let ai = &mut this.settings.ai;
        ai.api_url = first.into();
        ai.model = "flash".into();
        ai.remember(vec!["flash".into(), "pro".into()]);
        ai.switch_provider(second);
        ai.model = "M4".into();
        ai.remember(vec!["M4".into()]);
        this.choose_ai(Choice::Provider(first.into()), cx);
        this.choose_ai(Choice::Model("pro".into()), cx);
        this.choose_ai(Choice::Language(Language::Chinese), cx);
        this.choose_ai(Choice::Format(Format::Detailed), cx);
        this.choose_ai(Choice::Provider(second.into()), cx);
    });
    let mut ai = gitui_rs::settings::Settings::load(&dir.path().join("settings.json")).unwrap().ai;
    assert_eq!(ai.model, "M4");
    assert_eq!(ai.language, Language::Auto);
    assert_eq!(ai.format, Format::Default);
    ai.switch_provider(first);
    assert_eq!(ai.model, "pro");
    assert_eq!(ai.models(), ["flash", "pro"]);
    assert_eq!(ai.language, Language::Chinese);
    assert_eq!(ai.format, Format::Detailed);
}
