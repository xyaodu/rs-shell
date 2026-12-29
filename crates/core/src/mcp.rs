//! Minimal Model Context Protocol client for local stdio servers and remote
//! Streamable HTTP servers.
//!
//! A connector may configure one MCP server using:
//! - A local stdio command (e.g. `npx -y @modelcontextprotocol/server-filesystem C:\data`)
//! - A remote Streamable HTTP URL (e.g. `https://example.com/mcp`)
//! - An `mcpServers` JSON snippet (stdio with `command`/`args`/`env`, or HTTP
//!   with `url`/`headers`)
//!
//! The server is started/connected only by the user's explicit connector
//! selection or "Test connection" click.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MCP_TIMEOUT: Duration = Duration::from_secs(60);
const MCP_TEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TOOL_OUTPUT_CHARS: usize = 64 * 1024;
const MAX_STDERR_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone)]
pub struct McpTool {
    pub original_name: String,
    pub model_name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone)]
pub struct McpTestReport {
    pub elapsed: Duration,
    pub server_name: String,
    pub server_version: String,
    pub protocol_version: String,
    pub tools: Vec<McpTool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum McpSpec {
    Stdio {
        name: String,
        parts: Vec<String>,
        env: Vec<(String, String)>,
    },
    Http {
        name: String,
        url: String,
        headers: Vec<(String, String)>,
    },
}

struct StdioTransport {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    stderr_tail: Arc<Mutex<Vec<u8>>>,
}

impl Drop for StdioTransport {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct HttpRequest {
    body: Value,
    expect_response: bool,
    timeout: Duration,
    reply: mpsc::Sender<Result<Option<Value>, String>>,
}

struct HttpTransport {
    tx: mpsc::Sender<HttpRequest>,
}

impl HttpTransport {
    fn spawn(
        server_name: String,
        url: String,
        headers: Vec<(String, String)>,
        timeout: Duration,
    ) -> Result<Self, String> {
        // Validate configured headers upfront without leaking values in errors.
        for (k, v) in &headers {
            reqwest::header::HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| format!("MCP header 名称无效：{k}"))?;
            reqwest::header::HeaderValue::from_str(v)
                .map_err(|_| format!("MCP header「{k}」的值包含非法字符"))?;
        }
        let (tx, rx) = mpsc::channel::<HttpRequest>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        std::thread::Builder::new()
            .name("rs-shell-mcp-http".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(error) => {
                        let _ = ready_tx.send(Err(format!("无法创建 MCP HTTP 运行时：{error}")));
                        return;
                    }
                };
                let client = {
                    let _guard = rt.enter();
                    reqwest::Client::builder()
                        .connect_timeout(Duration::from_secs(15).min(timeout))
                        .timeout(timeout)
                        .build()
                };
                let client = match client {
                    Ok(c) => c,
                    Err(error) => {
                        let _ = ready_tx.send(Err(format!("无法初始化 MCP HTTP 客户端：{error}")));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                let mut session_id: Option<String> = None;
                while let Ok(req) = rx.recv() {
                    let result = rt.block_on(send_http_jsonrpc(
                        &client,
                        &server_name,
                        &url,
                        &headers,
                        &mut session_id,
                        &req.body,
                        req.expect_response,
                        req.timeout,
                    ));
                    let _ = req.reply.send(result);
                }
            })
            .map_err(|error| format!("无法创建 MCP HTTP 线程：{error}"))?;
        ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "MCP HTTP 线程启动超时".to_string())??;
        Ok(Self { tx })
    }

    fn request(&self, body: Value, expect_response: bool, timeout: Duration) -> Result<Option<Value>, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(HttpRequest {
                body,
                expect_response,
                timeout,
                reply: reply_tx,
            })
            .map_err(|_| "MCP HTTP 客户端线程已退出".to_string())?;
        reply_rx
            .recv_timeout(timeout + Duration::from_secs(5))
            .map_err(|_| "MCP HTTP 请求超时".to_string())?
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_http_jsonrpc(
    client: &reqwest::Client,
    server_name: &str,
    url: &str,
    headers: &[(String, String)],
    session_id: &mut Option<String>,
    body: &Value,
    expect_response: bool,
    timeout: Duration,
) -> Result<Option<Value>, String> {
    let mut builder = client
        .post(url)
        .timeout(timeout)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(
            reqwest::header::ACCEPT,
            "application/json, text/event-stream",
        );
    if let Some(sid) = session_id.as_deref() {
        builder = builder.header("mcp-session-id", sid);
    }
    for (k, v) in headers {
        builder = builder.header(k.as_str(), v.as_str());
    }
    let response = builder
        .json(body)
        .send()
        .await
        .map_err(|error| format!("MCP 服务器「{server_name}」HTTP 请求失败：{error}"))?;

    if let Some(sid) = response
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
    {
        if !sid.trim().is_empty() {
            *session_id = Some(sid.trim().to_string());
        }
    }

    let status = response.status();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let text = response
        .text()
        .await
        .map_err(|error| format!("读取 MCP 服务器「{server_name}」响应失败：{error}"))?;

    if !status.is_success() {
        let snippet = sanitize_http_snippet(&text);
        return Err(if snippet.is_empty() {
            format!("MCP 服务器「{server_name}」返回 HTTP {}", status.as_u16())
        } else {
            format!(
                "MCP 服务器「{server_name}」返回 HTTP {}：{snippet}",
                status.as_u16()
            )
        });
    }

    if !expect_response {
        return Ok(None);
    }
    if text.trim().is_empty() {
        return Err(format!(
            "MCP 服务器「{server_name}」返回了空响应（HTTP {}）",
            status.as_u16()
        ));
    }

    let expected_id = body.get("id").and_then(Value::as_u64);
    let parsed = parse_http_jsonrpc_body(&text, &content_type, expected_id)
        .ok_or_else(|| {
            let snippet = sanitize_http_snippet(&text);
            format!("无法解析 MCP 服务器「{server_name}」响应：{snippet}")
        })?;
    Ok(Some(parsed))
}

fn sanitize_http_snippet(text: &str) -> String {
    let one_line = text.replace('\r', "").replace('\n', " ");
    let trimmed = one_line.trim();
    if trimmed.chars().count() > 200 {
        let mut out: String = trimmed.chars().take(200).collect();
        out.push('…');
        out
    } else {
        trimmed.to_string()
    }
}

fn parse_http_jsonrpc_body(
    body: &str,
    content_type: &str,
    expected_id: Option<u64>,
) -> Option<Value> {
    let trimmed = body.trim();
    if !content_type.contains("text/event-stream") {
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            return Some(value);
        }
    }
    // Parse SSE events (`data:` lines separated by blank lines).
    let mut data_lines: Vec<&str> = Vec::new();
    let mut fallback: Option<Value> = None;
    for line in body.lines().chain(std::iter::once("")) {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if !data_lines.is_empty() {
                let payload = data_lines.join("\n");
                data_lines.clear();
                if let Ok(value) = serde_json::from_str::<Value>(payload.trim()) {
                    if expected_id.is_some()
                        && value.get("id").and_then(Value::as_u64) == expected_id
                    {
                        return Some(value);
                    }
                    if fallback.is_none()
                        && (value.get("result").is_some() || value.get("error").is_some())
                    {
                        fallback = Some(value);
                    }
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        }
    }
    fallback.or_else(|| serde_json::from_str::<Value>(trimmed).ok())
}

enum McpTransport {
    Stdio(StdioTransport),
    Http(HttpTransport),
}

struct McpClient {
    server_name: String,
    reported_name: String,
    reported_version: String,
    protocol_version: String,
    transport: McpTransport,
    next_id: u64,
    tools: Vec<McpTool>,
}

impl McpClient {
    fn connect(
        server_name: &str,
        command_line: &str,
        server_index: usize,
        timeout: Duration,
    ) -> Result<Self, String> {
        let spec = parse_mcp_spec(server_name, command_line)?;
        let (effective_name, transport) = match spec {
            McpSpec::Stdio { name, parts, env } => {
                let transport = spawn_stdio_transport(&parts, &env)?;
                (name, McpTransport::Stdio(transport))
            }
            McpSpec::Http { name, url, headers } => {
                let transport = HttpTransport::spawn(name.clone(), url, headers, timeout)?;
                (name, McpTransport::Http(transport))
            }
        };

        let mut client = Self {
            server_name: effective_name,
            reported_name: String::new(),
            reported_version: String::new(),
            protocol_version: String::new(),
            transport,
            next_id: 1,
            tools: Vec::new(),
        };
        let initialized = client.request_with_timeout(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "rs-shell", "version": env!("CARGO_PKG_VERSION")},
            }),
            timeout,
        )?;
        client.protocol_version = initialized
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(info) = initialized.get("serverInfo") {
            client.reported_name = info
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            client.reported_version = info
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
        }
        client.notify("notifications/initialized", json!({}))?;
        let listed = client.request_with_timeout("tools/list", json!({}), timeout)?;
        let mut tools = Vec::new();
        if let Some(items) = listed.get("tools").and_then(Value::as_array) {
            for (tool_index, item) in items.iter().enumerate() {
                let Some(original_name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let sanitized: String = original_name
                    .chars()
                    .map(|ch| {
                        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                            ch
                        } else {
                            '_'
                        }
                    })
                    .take(36)
                    .collect();
                let sanitized = if sanitized.is_empty() {
                    "tool".to_string()
                } else {
                    sanitized
                };
                let model_name = format!("mcp_{server_index}_{tool_index}_{sanitized}");
                let description = item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP tool");
                let input_schema = item
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                tools.push(McpTool {
                    original_name: original_name.to_string(),
                    model_name,
                    description: description.to_string(),
                    input_schema,
                });
            }
        }
        client.tools = tools;
        Ok(client)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.request_with_timeout(method, params, MCP_TIMEOUT)
    }

    fn request_with_timeout(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let message = match &mut self.transport {
            McpTransport::Stdio(stdio) => {
                send_stdio_line(stdio, &self.server_name, &payload)?;
                recv_stdio_response(stdio, &self.server_name, method, id, timeout)?
            }
            McpTransport::Http(http) => http
                .request(payload, true, timeout)?
                .ok_or_else(|| format!("MCP 服务器「{}」未返回 {method} 响应", self.server_name))?,
        };
        if let Some(error) = message.get("error") {
            let text = error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string());
            return Err(format!("MCP {method} 错误：{text}"));
        }
        Ok(message.get("result").cloned().unwrap_or(Value::Null))
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        match &mut self.transport {
            McpTransport::Stdio(stdio) => send_stdio_line(stdio, &self.server_name, &payload),
            McpTransport::Http(http) => {
                let _ = http.request(payload, false, Duration::from_secs(10));
                Ok(())
            }
        }
    }

    fn call_tool(&mut self, tool_name: &str, arguments: &Value) -> Result<String, String> {
        let result = self.request(
            "tools/call",
            json!({"name": tool_name, "arguments": arguments}),
        )?;
        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut pieces: Vec<String> = Vec::new();
        if let Some(content) = result.get("content").and_then(Value::as_array) {
            for item in content {
                if item.get("type").and_then(Value::as_str) == Some("text") {
                    if let Some(text) = item.get("text").and_then(Value::as_str) {
                        pieces.push(text.to_string());
                        continue;
                    }
                }
                pieces.push(
                    serde_json::to_string(item).unwrap_or_else(|_| "{\"type\":\"unknown\"}".into()),
                );
            }
        }
        let text = if pieces.is_empty() {
            serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".into())
        } else {
            pieces.join("\n")
        };
        let text = limit_chars(&text, MAX_TOOL_OUTPUT_CHARS);
        if is_error {
            Err(text)
        } else {
            Ok(text)
        }
    }
}

fn spawn_stdio_transport(
    parts: &[String],
    env: &[(String, String)],
) -> Result<StdioTransport, String> {
    let mut child = spawn_process(parts, env)?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "MCP 服务器未提供 stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "MCP 服务器未提供 stdout".to_string())?;
    let stderr = child.stderr.take();
    let stderr_tail = Arc::new(Mutex::new(Vec::<u8>::new()));
    if let Some(mut stderr) = stderr {
        let tail = Arc::clone(&stderr_tail);
        let _ = std::thread::Builder::new()
            .name("rs-shell-mcp-stderr".into())
            .spawn(move || {
                let mut buf = [0u8; 1024];
                loop {
                    match stderr.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut guard) = tail.lock() {
                                guard.extend_from_slice(&buf[..n]);
                                if guard.len() > MAX_STDERR_BYTES {
                                    let cut = guard.len() - MAX_STDERR_BYTES;
                                    guard.drain(..cut);
                                }
                            }
                        }
                    }
                }
            });
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("rs-shell-mcp-reader".into())
        .spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(|error| format!("无法创建 MCP 读取线程：{error}"))?;
    Ok(StdioTransport {
        child,
        stdin,
        lines: rx,
        stderr_tail,
    })
}

fn send_stdio_line(
    stdio: &mut StdioTransport,
    server_name: &str,
    message: &Value,
) -> Result<(), String> {
    let mut line =
        serde_json::to_string(message).map_err(|error| format!("无法序列化 MCP 请求：{error}"))?;
    line.push('\n');
    stdio
        .stdin
        .write_all(line.as_bytes())
        .and_then(|_| stdio.stdin.flush())
        .map_err(|error| format!("无法向 MCP 服务器「{server_name}」发送请求：{error}"))
}

fn recv_stdio_response(
    stdio: &mut StdioTransport,
    server_name: &str,
    method: &str,
    id: u64,
    timeout: Duration,
) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "MCP 服务器「{server_name}」在 {} 秒内没有响应 {method}{}",
                timeout.as_secs(),
                stderr_suffix(&stdio.stderr_tail)
            ));
        }
        let line = match stdio.lines.recv_timeout(remaining) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!(
                    "MCP 服务器「{server_name}」响应 {method} 超时{}",
                    stderr_suffix(&stdio.stderr_tail)
                ))
            }
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(80));
                return Err(format!(
                    "MCP 服务器「{server_name}」已退出（{method} 失败）{}",
                    stderr_suffix(&stdio.stderr_tail)
                ));
            }
        };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message.get("id").and_then(Value::as_u64) == Some(id) {
            return Ok(message);
        }
    }
}

fn stderr_suffix(stderr_tail: &Arc<Mutex<Vec<u8>>>) -> String {
    let raw = {
        let Ok(guard) = stderr_tail.lock() else {
            return String::new();
        };
        guard.clone()
    };
    let decoded = decode_stderr_bytes(&raw);
    let trimmed = decoded.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let tail: String = if trimmed.chars().count() > 240 {
        let skip = trimmed.chars().count() - 240;
        trimmed.chars().skip(skip).collect()
    } else {
        trimmed.to_string()
    };
    let tail = tail.replace('\r', "").trim().to_string();
    if tail.is_empty() {
        String::new()
    } else {
        format!(" | stderr: {tail}")
    }
}

/// Connected MCP servers for one Agent session, plus the model-facing tool
/// definitions and their routing back to the originating server.
pub struct McpHub {
    clients: Vec<McpClient>,
    routes: HashMap<String, (usize, String)>,
    definitions: Vec<Value>,
    errors: Vec<String>,
}

impl McpHub {
    pub fn connect(servers: &[(String, String)]) -> Self {
        let mut hub = Self {
            clients: Vec::new(),
            routes: HashMap::new(),
            definitions: Vec::new(),
            errors: Vec::new(),
        };
        for (server_index, (name, command)) in servers.iter().enumerate() {
            if command.trim().is_empty() {
                continue;
            }
            match McpClient::connect(name, command, server_index, MCP_TIMEOUT) {
                Ok(client) => {
                    for tool in &client.tools {
                        hub.routes.insert(
                            tool.model_name.clone(),
                            (hub.clients.len(), tool.original_name.clone()),
                        );
                        hub.definitions.push(json!({
                            "type": "function",
                            "function": {
                                "name": tool.model_name,
                                "description": format!("[MCP: {}] {}", name, tool.description),
                                "parameters": tool.input_schema,
                            }
                        }));
                    }
                    hub.clients.push(client);
                }
                Err(error) => hub.errors.push(format!("{name}: {error}")),
            }
        }
        hub
    }

    pub fn tool_definitions(&self) -> Vec<Value> {
        self.definitions.clone()
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    pub fn call_tool(
        &mut self,
        model_name: &str,
        arguments: &Value,
    ) -> Option<Result<String, String>> {
        let (client_index, tool_name) = self.routes.get(model_name)?.clone();
        Some(self.clients[client_index].call_tool(&tool_name, arguments))
    }
}

/// Connect to a configured MCP server (stdio command, HTTP URL, or JSON
/// `mcpServers` config), run `initialize` + `tools/list`, collect timing and
/// server metadata, and immediately disconnect/terminate.
pub fn test_connection(server_name: &str, command_line: &str) -> Result<McpTestReport, String> {
    let trimmed = command_line.trim();
    if trimmed.is_empty() {
        return Err("MCP 配置为空".into());
    }
    let started = Instant::now();
    let client = McpClient::connect(server_name, trimmed, 0, MCP_TEST_TIMEOUT)?;
    let elapsed = started.elapsed();
    let server_name = if client.reported_name.trim().is_empty() {
        client.server_name.clone()
    } else {
        client.reported_name.clone()
    };
    Ok(McpTestReport {
        elapsed,
        server_name,
        server_version: client.reported_version.clone(),
        protocol_version: client.protocol_version.clone(),
        tools: client.tools.clone(),
    })
}

fn parse_mcp_spec(server_name: &str, raw: &str) -> Result<McpSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("MCP 配置为空".into());
    }
    if trimmed.starts_with('{') {
        let value: Value = serde_json::from_str(trimmed)
            .map_err(|error| format!("MCP JSON 格式错误：{error}"))?;
        let obj = value
            .as_object()
            .ok_or_else(|| "MCP JSON 根节点必须是对象".to_string())?;
        let (entry_name, entry) = if let Some(servers) = obj.get("mcpServers").and_then(Value::as_object) {
            if servers.is_empty() {
                return Err("mcpServers 中没有服务器配置".into());
            }
            if servers.len() > 1 {
                return Err("每个连接器只支持一个 MCP 服务器，请在 mcpServers 中只保留一条".into());
            }
            let (k, v) = servers.iter().next().unwrap();
            let entry_obj = v
                .as_object()
                .ok_or_else(|| format!("mcpServers.{k} 必须是 JSON 对象"))?;
            let name = if k.trim().is_empty() {
                server_name.to_string()
            } else {
                k.trim().to_string()
            };
            (name, entry_obj)
        } else {
            (server_name.to_string(), obj)
        };

        let url = entry
            .get("url")
            .or_else(|| entry.get("serverUrl"))
            .or_else(|| entry.get("httpUrl"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(url) = url {
            let lower = url.to_ascii_lowercase();
            if !lower.starts_with("http://") && !lower.starts_with("https://") {
                return Err("MCP url 必须以 http:// 或 https:// 开头".into());
            }
            let headers = extract_string_map(entry.get("headers"));
            return Ok(McpSpec::Http {
                name: entry_name,
                url: url.to_string(),
                headers,
            });
        }

        if let Some(command) = entry
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut parts = vec![command.to_string()];
            if let Some(args) = entry.get("args").and_then(Value::as_array) {
                for arg in args {
                    if let Some(s) = arg.as_str() {
                        parts.push(s.to_string());
                    } else if !arg.is_null() {
                        parts.push(arg.to_string());
                    }
                }
            }
            let env = extract_string_map(entry.get("env"));
            return Ok(McpSpec::Stdio {
                name: entry_name,
                parts,
                env,
            });
        }

        return Err("JSON 配置中未找到 command（stdio）或 url（HTTP）字段".into());
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(McpSpec::Http {
            name: server_name.to_string(),
            url: trimmed.to_string(),
            headers: Vec::new(),
        });
    }

    let parts = split_command_line(trimmed)?;
    Ok(McpSpec::Stdio {
        name: server_name.to_string(),
        parts,
        env: Vec::new(),
    })
}

fn extract_string_map(value: Option<&Value>) -> Vec<(String, String)> {
    let Some(obj) = value.and_then(Value::as_object) else {
        return Vec::new();
    };
    obj.iter()
        .filter_map(|(k, v)| {
            let val = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            Some((k.clone(), val))
        })
        .collect()
}

fn decode_stderr_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    #[cfg(windows)]
    {
        if let Some(decoded) = decode_windows_acp(bytes) {
            return decoded;
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(windows)]
fn decode_windows_acp(bytes: &[u8]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let slice = if bytes.len() > 1024 {
        &bytes[bytes.len() - 1024..]
    } else {
        bytes
    };
    let mut hex = String::with_capacity(slice.len() * 2);
    for b in slice {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    let script = format!(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $h='{hex}'; $b=New-Object byte[] ($h.Length/2); for($i=0;$i -lt $b.Length;$i++){{$b[$i]=[Convert]::ToByte($h.Substring($i*2,2),16)}}; [Console]::Write([System.Text.Encoding]::Default.GetString($b))"
    );
    let output = Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn limit_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str("\n…（MCP 输出过长，已截断）");
    out
}

fn split_command_line(input: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    for ch in input.chars() {
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            has_token = true;
        } else if ch.is_whitespace() {
            if has_token {
                parts.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(ch);
            has_token = true;
        }
    }
    if quote.is_some() {
        return Err("MCP 命令中的引号没有闭合".into());
    }
    if has_token {
        parts.push(current);
    }
    if parts.is_empty() {
        return Err("MCP 命令为空".into());
    }
    Ok(parts)
}

fn configure_stdio(command: &mut Command, env: &[(String, String)]) {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        command.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
}

fn spawn_process(parts: &[String], env: &[(String, String)]) -> Result<Child, String> {
    if parts.is_empty() {
        return Err("MCP 命令为空".into());
    }
    let mut command = Command::new(&parts[0]);
    command.args(&parts[1..]);
    configure_stdio(&mut command, env);
    match command.spawn() {
        Ok(child) => Ok(child),
        Err(first_error) => {
            #[cfg(windows)]
            {
                let mut fallback = Command::new("cmd");
                fallback.arg("/C").arg(&parts[0]).args(&parts[1..]);
                configure_stdio(&mut fallback, env);
                if let Ok(child) = fallback.spawn() {
                    return Ok(child);
                }
            }
            Err(format!(
                "无法启动 MCP 服务器 `{}`：{first_error}。可尝试在命令中使用可执行文件完整路径，或在 Windows 上以 `cmd /C` 开头。",
                parts[0]
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_splitting_keeps_quoted_paths_and_backslashes() {
        assert_eq!(
            split_command_line(r#"npx -y server "C:\Program Files\demo" 'a b'"#).unwrap(),
            vec![
                "npx".to_string(),
                "-y".to_string(),
                "server".to_string(),
                r#"C:\Program Files\demo"#.to_string(),
                "a b".to_string(),
            ]
        );
        assert!(split_command_line("   ").is_err());
        assert!(split_command_line("cmd \"unclosed").is_err());
    }

    #[test]
    fn test_connection_rejects_empty_command() {
        let err = test_connection("demo", "   ").unwrap_err();
        assert!(err.contains("为空"), "unexpected error: {err}");
    }

    #[test]
    fn parse_mcp_spec_handles_stdio_json_http_json_and_url() {
        let stdio = parse_mcp_spec(
            "fallback",
            r#"{"mcpServers":{"fs":{"command":"npx","args":["-y","srv"],"env":{"A":"1"}}}}"#,
        )
        .unwrap();
        assert_eq!(
            stdio,
            McpSpec::Stdio {
                name: "fs".into(),
                parts: vec!["npx".into(), "-y".into(), "srv".into()],
                env: vec![("A".into(), "1".into())],
            }
        );

        let http = parse_mcp_spec(
            "fallback",
            r#"{"mcpServers":{"kuboard":{"url":"https://kuboard.example/mcp","headers":{"Authorization":"Bearer tok"}}}}"#,
        )
        .unwrap();
        assert_eq!(
            http,
            McpSpec::Http {
                name: "kuboard".into(),
                url: "https://kuboard.example/mcp".into(),
                headers: vec![("Authorization".into(), "Bearer tok".into())],
            }
        );

        let bare_url = parse_mcp_spec("k", "https://example.com/mcp").unwrap();
        assert_eq!(
            bare_url,
            McpSpec::Http {
                name: "k".into(),
                url: "https://example.com/mcp".into(),
                headers: Vec::new(),
            }
        );

        let multi = parse_mcp_spec(
            "x",
            r#"{"mcpServers":{"a":{"url":"https://a/mcp"},"b":{"url":"https://b/mcp"}}}"#,
        );
        assert!(multi.is_err());
    }

    #[test]
    fn parse_http_jsonrpc_body_handles_plain_json_and_sse() {
        let plain = parse_http_jsonrpc_body(
            r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#,
            "application/json",
            Some(1),
        )
        .unwrap();
        assert!(plain.get("result").is_some());

        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"ok\":true}}\n\n";
        let parsed = parse_http_jsonrpc_body(sse, "text/event-stream", Some(2)).unwrap();
        assert_eq!(parsed["result"]["ok"], json!(true));
    }

    #[test]
    fn decode_stderr_bytes_handles_utf8_and_non_utf8() {
        assert_eq!(decode_stderr_bytes("连接失败".as_bytes()), "连接失败");
        #[cfg(windows)]
        {
            // GBK bytes for "不是内部或外部命令". On CP936 Windows this must
            // decode to exact Chinese text; on other Windows code pages (e.g.
            // CP1252 CI runners) it must still return clean non-empty UTF-8
            // without replacement characters.
            let gbk = [
                0xB2, 0xBB, 0xCA, 0xC7, 0xC4, 0xDA, 0xB2, 0xBF, 0xBB, 0xF2, 0xCD, 0xE2, 0xB2,
                0xBF, 0xC3, 0xFC, 0xC1, 0xEE,
            ];
            let decoded = decode_stderr_bytes(&gbk);
            assert!(!decoded.trim().is_empty(), "decoded text should be non-empty");
            assert!(
                !decoded.contains('\u{FFFD}'),
                "expected no replacement chars from ACP decode, got: {decoded:?}"
            );
            let is_cp936 = Command::new("powershell.exe")
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[System.Text.Encoding]::Default.CodePage",
                ])
                .output()
                .ok()
                .and_then(|out| String::from_utf8(out.stdout).ok())
                .map(|s| s.trim() == "936")
                .unwrap_or(false);
            if is_cp936 {
                assert!(
                    decoded.contains("不是内部或外部命令"),
                    "expected decoded GBK text on CP936, got: {decoded:?}"
                );
            }
        }
    }
}
