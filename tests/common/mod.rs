#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use secrecy::SecretString;
use serde_json::{Value, json};
use theta::service::llm::LlmConfig;

/// 极简的 OpenAI-compatible mock server。
///
/// 每次请求按顺序取一条预置响应，并记录请求 JSON。服务只监听 loopback，
/// 测试结束后通过 Drop 关闭。
pub struct MockServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<Value>>>,
    paths: Arc<Mutex<Vec<String>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockServer {
    pub fn start(responses: Vec<Value>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM server");
        let addr = listener.local_addr().expect("mock LLM server address");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let paths = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let responses = Arc::new(Mutex::new(responses));

        let thread_requests = Arc::clone(&requests);
        let thread_paths = Arc::clone(&paths);
        let thread_shutdown = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                if thread_shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else {
                    break;
                };
                let (path, body) = read_request(&mut stream);
                thread_paths.lock().unwrap().push(path);
                if let Ok(request) = serde_json::from_str::<Value>(&body) {
                    thread_requests.lock().unwrap().push(request);
                }
                let response = {
                    let mut responses = responses.lock().unwrap();
                    if responses.is_empty() {
                        json!({"error": {"message": "no scripted response"}})
                    } else {
                        responses.remove(0)
                    }
                };
                write_json_response(&mut stream, &response);
            }
        });

        Self {
            addr,
            requests,
            paths,
            shutdown,
            handle: Some(handle),
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    pub fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }

    pub fn paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn llm_config(base_url: impl Into<String>) -> LlmConfig {
    LlmConfig {
        api_key: SecretString::from("test-key"),
        base_url: base_url.into(),
        model: "test-model".to_string(),
        provider: "openai".to_string(),
    }
}

pub fn text_response(text: &str) -> Value {
    json!({
        "id": "resp_test",
        "model": "test-model",
        "usage": {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3},
        "choices": [{
            "finish_reason": "stop",
            "message": {"role": "assistant", "content": text}
        }]
    })
}

pub fn tool_call_response(call_id: &str, name: &str, arguments: &str) -> Value {
    json!({
        "id": "resp_tool",
        "model": "test-model",
        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
        "choices": [{
            "finish_reason": "tool_calls",
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": call_id,
                    "type": "function",
                    "function": {"name": name, "arguments": arguments}
                }]
            }
        }]
    })
}

fn read_request(stream: &mut TcpStream) -> (String, String) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return (String::new(), String::new()),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
        }
        if let Some(index) = find_header_end(&buffer) {
            break index;
        }
    };

    let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let path = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or_default()
        .to_string();
    let content_length = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    let body_start = header_end + 4;
    while buffer.len() < body_start + content_length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
        }
    }

    (
        path,
        String::from_utf8_lossy(&buffer[body_start..]).to_string(),
    )
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn write_json_response(stream: &mut TcpStream, value: &Value) {
    let body = value.to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}
