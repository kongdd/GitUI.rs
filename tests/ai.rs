use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Command,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use gitui_rs::{
    ai::{AiSettings, DEFAULT_COMMIT_PROMPT},
    git::Repository,
    settings::Settings,
};
use serde_json::{Value, json};
use tempfile::TempDir;

fn git(path: &Path, args: &[&str]) {
    assert!(Command::new("git").current_dir(path).args(args).status().unwrap().success());
}

fn repo() -> (TempDir, Repository) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "--template="]);
    let repo = Repository::open(dir.path()).unwrap();
    (dir, repo)
}

fn settings(url: impl Into<String>) -> AiSettings {
    AiSettings { api_url: url.into(), model: "test-model".into(), ..AiSettings::default() }
}

fn accept(listener: TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                // Winsock inherits the listener's nonblocking mode on accept.
                stream.set_nonblocking(false).unwrap();
                return stream;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("No AI request received: {error}"),
        }
    }
}

fn mock_api(
    respond: impl FnOnce(Value) -> (&'static str, Value) + Send + 'static,
) -> (AiSettings, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let mut stream = accept(listener);
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), "POST /v1/chat/completions HTTP/1.1");
        let mut size = None;
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = Some(value.trim().parse().unwrap());
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; size.unwrap()];
        reader.read_exact(&mut body).unwrap();
        let (status, reply) = respond(serde_json::from_slice(&body).unwrap());
        let reply = reply.to_string();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        )
        .unwrap();
    });
    (settings(url), task)
}

fn reply(message: &str) -> (&'static str, Value) {
    ("200 OK", json!({ "choices": [{ "message": { "content": message } }] }))
}

#[test]
fn sends_only_staged_diff_and_returns_an_editable_message() {
    let (dir, repo) = repo();
    let path = dir.path().join("file.txt");
    let staged = "staged: \"路径\\path\"";
    fs::write(&path, format!("{staged}\n")).unwrap();
    git(dir.path(), &["add", "file.txt"]);
    fs::write(path, "unstaged-only\n").unwrap();
    fs::write(dir.path().join("untracked.txt"), "untracked-only\n").unwrap();

    let (ai, server) = mock_api(move |request| {
        assert_eq!(request["model"], "test-model");
        assert!(
            request["messages"][0]["content"].as_str().unwrap().ends_with(DEFAULT_COMMIT_PROMPT)
        );
        let diff = request["messages"][1]["content"].as_str().unwrap();
        assert!(diff.contains(&format!("+{staged}\n")));
        assert!(!diff.contains("unstaged-only"));
        assert!(!diff.contains("untracked.txt"));
        assert!(request.get("tools").is_none());
        reply(" Update staged file\n\nSummarize the change.\n")
    });
    assert_eq!(
        ai.generate_commit_message(&repo).unwrap(),
        "Update staged file\n\nSummarize the change."
    );
    server.join().unwrap();
}

#[test]
fn sends_a_custom_multiline_prompt_instead_of_the_default_style() {
    let (dir, repo) = repo();
    fs::write(dir.path().join("file"), "original\n").unwrap();
    git(dir.path(), &["add", "file"]);
    let prompt = "用中文撰写提交说明。\n使用 Conventional Commits。";
    let (mut ai, server) = mock_api(move |request| {
        let system = &request["messages"][0];
        assert_eq!(system["role"], "system");
        let content = system["content"].as_str().unwrap();
        assert!(content.ends_with(prompt));
        assert!(!content.contains(DEFAULT_COMMIT_PROMPT));
        reply("feat: 添加文件")
    });
    ai.prompt = prompt.into();
    assert_eq!(ai.generate_commit_message(&repo).unwrap(), "feat: 添加文件");
    server.join().unwrap();
}

#[test]
fn rejects_a_result_when_the_staged_diff_changes() {
    let (dir, repo) = repo();
    fs::write(dir.path().join("file"), "original\n").unwrap();
    git(dir.path(), &["add", "file"]);
    let path = dir.path().to_owned();
    let (ai, server) = mock_api(move |_| {
        fs::write(path.join("file"), "changed\n").unwrap();
        git(&path, &["add", "file"]);
        reply("Add original file")
    });
    let error = ai.generate_commit_message(&repo).unwrap_err();
    assert!(error.to_string().contains("The staged diff changed"), "{error:#}");
    server.join().unwrap();
}

#[test]
fn does_not_request_generation_for_empty_or_oversized_staging() {
    let (dir, repo) = repo();
    let ai = settings("http://127.0.0.1:1/v1/chat/completions");
    let error = ai.generate_commit_message(&repo).unwrap_err();
    assert!(error.to_string().contains("Stage changes"), "{error:#}");

    fs::write(dir.path().join("large"), "line\n".repeat(15_000)).unwrap();
    git(dir.path(), &["add", "large"]);
    let error = ai.generate_commit_message(&repo).unwrap_err();
    assert!(error.to_string().contains("Staged diff exceeds"), "{error:#}");
}

#[test]
fn reports_http_errors_without_echoing_the_response() {
    let (dir, repo) = repo();
    fs::write(dir.path().join("file"), "original\n").unwrap();
    git(dir.path(), &["add", "file"]);

    let (ai, server) = mock_api(|_| ("401 Unauthorized", json!({"error": "secret detail"})));
    let error = ai.generate_commit_message(&repo).unwrap_err();
    assert_eq!(error.to_string(), "AI API returned HTTP 401");
    server.join().unwrap();
}

#[test]
fn saves_ai_preferences_and_rejects_unsafe_api_urls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"ai":{"model":"test-model"}}"#).unwrap();
    assert!(Settings::load(&path).unwrap().ai.prompt.is_empty());

    let mut ai = settings("https://example.com/v1/chat/completions");
    ai.prompt = "Write in Chinese.".into();
    let preferences = Settings { ai, ..Settings::default() };
    preferences.ai.validate().unwrap();
    preferences.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap().ai, preferences.ai);

    for url in [
        "http://example.com/v1/chat/completions",
        "file:///tmp/data",
        "https://user:password@example.com/v1/chat/completions",
        "https://example.com/v1/chat/completions?api_key=secret",
    ] {
        assert!(settings(url).validate().is_err(), "{url}");
    }
}
