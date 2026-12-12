use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use gitui_rs::ai::AiSettings;
use serde_json::{Value, json};

pub(super) fn settings(url: impl Into<String>) -> AiSettings {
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

pub(super) const POST: &str = "POST /v1/chat/completions";

pub(super) fn mock_api(
    respond: impl FnOnce(Value) -> (&'static str, Value) + Send + 'static,
) -> (AiSettings, JoinHandle<()>) {
    mock_request(POST, respond)
}

pub(super) fn mock_request(
    expected: &'static str,
    respond: impl FnOnce(Value) -> (&'static str, Value) + Send + 'static,
) -> (AiSettings, JoinHandle<()>) {
    mock_exchange(expected, move |stream, authorized, request| {
        if expected.starts_with("GET ") {
            assert!(authorized);
        }
        write_reply(stream, respond(request));
    })
}

pub(super) fn mock_exchange(
    expected: &'static str,
    respond: impl FnOnce(&mut TcpStream, bool, Value) + Send + 'static,
) -> (AiSettings, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let mut stream = accept(listener);
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), format!("{expected} HTTP/1.1"));
        let mut authorized = false;
        let mut size = None;
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            authorized |= line.trim_end() == "Authorization: Bearer test-token";
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = Some(value.trim().parse().unwrap());
            }
            if line == "\r\n" {
                break;
            }
        }
        let request = if expected.starts_with("GET ") {
            assert!(size.is_none());
            Value::Null
        } else {
            let mut body = vec![0; size.unwrap()];
            reader.read_exact(&mut body).unwrap();
            serde_json::from_slice(&body).unwrap()
        };
        respond(&mut stream, authorized, request);
    });
    (settings(url), task)
}

pub(super) fn write_reply(stream: &mut TcpStream, (status, reply): (&str, Value)) {
    let reply = reply.to_string();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    )
    .unwrap();
}

pub(super) fn reply(message: &str) -> (&'static str, Value) {
    ("200 OK", json!({ "choices": [{ "message": { "content": message } }] }))
}
