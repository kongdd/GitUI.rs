use std::{
    io::{Read, Write},
    process::{Child, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use url::Url;

use super::{is_loopback, validate_key};

const RESPONSE_LIMIT: u64 = 64 * 1024;
const OUTPUT_LIMIT: u64 = RESPONSE_LIMIT + 4; // newline and HTTP status

/// A one-shot cancellation token shared by its clones.
#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(!self.0.load(Ordering::Relaxed), "AI request canceled.");
        Ok(())
    }
}

pub(super) fn request(
    url: &Url,
    key: Option<&str>,
    body: Option<&Value>,
    cancel: &Cancellation,
) -> Result<Value> {
    cancel.check()?;
    let config = curl_config(key, body)?;
    let mut curl =
        crate::process::command(if cfg!(target_os = "macos") { "/usr/bin/curl" } else { "curl" });
    curl.args([
        "--disable",
        "--silent",
        "--globoff",
        "--connect-timeout",
        "10",
        "--max-time",
        "45",
        "--write-out",
        "\n%{http_code}",
        "--config",
        "-",
        "--max-filesize",
    ])
    .arg(RESPONSE_LIMIT.to_string());
    if is_loopback(url) {
        curl.args(["--noproxy", "*"]);
    }
    let child = curl
        .args(["--url", url.as_str()])
        .env_remove("GITUI_AI_API_KEY")
        .env_remove("SSLKEYLOGFILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Could not start curl")?;
    let output = exchange(child, config, cancel)?;
    cancel.check()?;
    parse_response(&output)
}

fn curl_config(key: Option<&str>, body: Option<&Value>) -> Result<String> {
    // Keep the credential and request body out of process arguments and files.
    let mut config = String::new();
    if let Some(body) = body {
        config = format!(
            "header = \"Content-Type: application/json\"\ndata-binary = {}\n",
            json!(body.to_string()),
        );
    }
    if let Some(key) = key {
        validate_key(key)?;
        let header = json!(format!("Authorization: Bearer {key}"));
        config.push_str(&format!("header = {header}\n"));
    }
    Ok(config)
}

fn exchange(mut child: Child, config: String, cancel: &Cancellation) -> Result<Vec<u8>> {
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    thread::scope(|scope| {
        // Neither a full request pipe nor an idle response may delay cancellation.
        let io = thread::Builder::new().spawn_scoped(scope, move || {
            let sent = stdin.write_all(config.as_bytes());
            drop(stdin);
            let mut output = Vec::new();
            let read = stdout.take(OUTPUT_LIMIT + 1).read_to_end(&mut output);
            (sent, read.map(|_| output))
        });
        let result = (|| {
            let io = io.context("Could not start AI request I/O")?;
            let status = wait(&mut child, cancel)?;
            let (sent, output) = io.join().ok().context("Could not read the AI response")?;
            let output = output.context("Could not read the AI response")?;
            ensure!(output.len() as u64 <= OUTPUT_LIMIT, "The AI response is too large.");
            if !status.success() {
                bail!(curl_error(status.code()));
            }
            sent.context("Could not send the AI request")?;
            Ok(output)
        })();
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    })
}

fn wait(child: &mut Child, cancel: &Cancellation) -> Result<ExitStatus> {
    loop {
        cancel.check()?;
        if let Some(status) = child.try_wait().context("Could not wait for curl")? {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

const AUTH_ERROR: &str = "AI authentication failed. Check the API token and permissions.";
const BALANCE_ERROR: &str = "AI quota or balance is exhausted. Check your billing settings.";
const RATE_ERROR: &str = "AI rate limit reached. Try again later.";
const MODEL_ERROR: &str = "AI model not available. Check the selected model and API URL.";
const TIMEOUT_ERROR: &str = "The AI request timed out. Try again.";

fn curl_error(code: Option<i32>) -> &'static str {
    match code {
        Some(5 | 6) => {
            "Could not resolve the AI API host or proxy. Check your network and API URL."
        }
        Some(7 | 52 | 55 | 56) => {
            "Could not connect to the AI API. Check your network and API URL."
        }
        Some(28) => TIMEOUT_ERROR,
        Some(35 | 51 | 60 | 77) => {
            "Could not secure the AI connection. Check the server certificate."
        }
        Some(63) => "The AI response is too large.",
        _ => "AI connection failed. Check your network and API URL.",
    }
}

fn parse_response(output: &[u8]) -> Result<Value> {
    let mut parts = output.rsplitn(2, |&byte| byte == b'\n');
    let status = parts.next().context("Missing AI HTTP status")?;
    let body = parts.next().context("Missing AI HTTP response")?;
    let status = std::str::from_utf8(status)
        .ok()
        .filter(|s| s.len() == 3 && s.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|s| s.parse::<u16>().ok())
        .context("Invalid AI HTTP status")?;
    let response = serde_json::from_slice::<Value>(body).ok();
    if let Some(error) = response.as_ref().and_then(provider_error) {
        bail!(error);
    }
    match status {
        200..=299 => {}
        401 | 403 => bail!(AUTH_ERROR),
        402 => bail!(BALANCE_ERROR),
        404 => bail!(MODEL_ERROR),
        408 | 504 => bail!(TIMEOUT_ERROR),
        429 => bail!(RATE_ERROR),
        _ => bail!("AI API returned HTTP {status}."),
    }
    let response = response.context("Invalid AI response.")?;
    ensure!(response["error"].is_null(), "The AI API rejected the request.");
    ensure!(minimax_status(&response) == 0, "The AI API rejected the request.");
    Ok(response)
}

fn minimax_status(response: &Value) -> i64 {
    response["base_resp"]["status_code"].as_i64().unwrap_or(0)
}

fn provider_error(response: &Value) -> Option<&'static str> {
    // Use only allowlisted codes; a provider can echo secrets in any other field.
    let error = &response["error"];
    [error["code"].as_str(), error["type"].as_str()]
        .into_iter()
        .flatten()
        .find_map(|code| match code {
            "invalid_api_key" | "authentication_error" | "permission_denied" => Some(AUTH_ERROR),
            "insufficient_quota" | "insufficient_balance" | "billing_hard_limit_reached" => {
                Some(BALANCE_ERROR)
            }
            "rate_limit_exceeded" | "rate_limit_error" => Some(RATE_ERROR),
            "model_not_found" | "model_not_available" | "invalid_model" => Some(MODEL_ERROR),
            "request_timeout" => Some(TIMEOUT_ERROR),
            _ => None,
        })
        .or(match minimax_status(response) {
            1002 => Some(RATE_ERROR),
            1004 => Some(AUTH_ERROR),
            1008 => Some(BALANCE_ERROR),
            _ => None,
        })
}
