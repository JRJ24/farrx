//! Test double: a tiny local HTTP server that plays an OpenAI-compatible API.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: String,
    pub body: String,
}

#[derive(Clone)]
pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
}

pub fn sse(status: u16, body: &str) -> Route {
    Route {
        method: "POST",
        path: "/chat/completions",
        status,
        content_type: "text/event-stream",
        body: body.to_string(),
    }
}

pub fn json_get(path: &'static str, status: u16, body: &str) -> Route {
    Route {
        method: "GET",
        path,
        status,
        content_type: "application/json",
        body: body.to_string(),
    }
}

pub struct FakeServer {
    /// `http://127.0.0.1:<port>` (no path).
    pub url: String,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
}

impl FakeServer {
    /// Each request consumes the next matching route (method + path); the last one repeats.
    pub async fn start(routes: Vec<Route>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<Recorded>>> = Arc::default();
        let routes = Arc::new(Mutex::new(routes));
        let seen = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let (routes, seen) = (routes.clone(), seen.clone());
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let mut buf = vec![0u8; 65536];
                    loop {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        got.extend_from_slice(&buf[..n]);
                        let s = String::from_utf8_lossy(&got).to_string();
                        if let Some(h) = s.find("\r\n\r\n") {
                            let len = s[..h]
                                .lines()
                                .find_map(|l| {
                                    l.to_lowercase()
                                        .strip_prefix("content-length: ")
                                        .and_then(|v| v.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            if got.len() >= h + 4 + len {
                                break;
                            }
                        }
                        if n == 0 {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&got).to_string();
                    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                    let mut first = head.lines().next().unwrap_or("").split_whitespace();
                    let method = first.next().unwrap_or("").to_string();
                    let path = first.next().unwrap_or("").to_string();
                    seen.lock().unwrap().push(Recorded {
                        method: method.clone(),
                        path: path.clone(),
                        headers: head.to_string(),
                        body: body.to_string(),
                    });
                    let route = {
                        let mut r = routes.lock().unwrap();
                        let pos = r
                            .iter()
                            .position(|x| x.method == method && path.ends_with(x.path));
                        match pos {
                            Some(i)
                                if r.iter()
                                    .filter(|x| x.method == method && path.ends_with(x.path))
                                    .count()
                                    > 1 =>
                            {
                                Some(r.remove(i))
                            }
                            Some(i) => Some(r[i].clone()),
                            None => None,
                        }
                    };
                    let (status, ct, body) = match route {
                        Some(r) => (r.status, r.content_type, r.body),
                        None => (404, "text/plain", "not found".to_string()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        Self { url, requests }
    }

    pub fn recorded(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    pub fn posts(&self) -> Vec<serde_json::Value> {
        self.recorded()
            .into_iter()
            .filter(|r| r.method == "POST")
            .map(|r| serde_json::from_str(&r.body).unwrap())
            .collect()
    }
}

/// An SSE body from JSON chunks, ending in `[DONE]`.
pub fn sse_body(chunks: &[&str]) -> String {
    let mut s = String::new();
    for c in chunks {
        s.push_str(&format!("data: {c}\n\n"));
    }
    s.push_str("data: [DONE]\n\n");
    s
}

pub fn text_chunks(text: &str) -> String {
    sse_body(&[
        &format!(
            r#"{{"choices":[{{"index":0,"delta":{{"role":"assistant","content":{}}}}}]}}"#,
            serde_json::json!(text)
        ),
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":3,"total_tokens":14}}"#,
    ])
}

pub fn tool_call_chunks(id: &str, name: &str, args: &str) -> String {
    let a1 = &args[..args.len() / 2];
    let a2 = &args[args.len() / 2..];
    sse_body(&[
        &format!(
            r#"{{"choices":[{{"index":0,"delta":{{"role":"assistant","content":null,"tool_calls":[{{"index":0,"id":"{id}","type":"function","function":{{"name":"{name}","arguments":""}}}}]}}}}]}}"#
        ),
        &format!(
            r#"{{"choices":[{{"index":0,"delta":{{"tool_calls":[{{"index":0,"function":{{"arguments":{}}}}}]}}}}]}}"#,
            serde_json::json!(a1)
        ),
        &format!(
            r#"{{"choices":[{{"index":0,"delta":{{"tool_calls":[{{"index":0,"function":{{"arguments":{}}}}}]}}}}]}}"#,
            serde_json::json!(a2)
        ),
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":20,"completion_tokens":8,"total_tokens":28}}"#,
    ])
}
