//! Minimal Model Context Protocol client for local stdio servers.
//!
//! A connector may run one local MCP server command. The server is started by
//! the user's explicit connector selection; tools are listed once for the
//! Agent session and calls are sent as JSON-RPC over stdin/stdout.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const MCP_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_TOOL_OUTPUT_CHARS: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct McpTool {
    pub original_name: String,
    pub model_name: String,
    pub description: String,
    pub input_schema: Value,
}

struct McpClient {
    server_name: String,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
    tools: Vec<McpTool>,
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl McpClient {
    fn connect(server_name: &str, command_line: &str, server_index: usize) -> Result<Self, String> {
        let parts = split_command_line(command_line)?;
        let mut child = spawn_process(&parts)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "MCP 服务器未提供 stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "MCP 服务器未提供 stdout".to_string())?;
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
        let mut client = Self {
            server_name: server_name.to_string(),
            child,
            stdin,
            lines: rx,
            next_id: 1,
            tools: Vec::new(),
        };
        let _initialized = client.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "rs-shell", "version": env!("CARGO_PKG_VERSION")},
            }),
        )?;
        client.notify("notifications/initialized", json!({}))?;
        let listed = client.request("tools/list", json!({}))?;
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
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        let deadline = Instant::now() + MCP_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!(
                    "MCP 服务器「{}」在 {} 秒内没有响应 {method}",
                    self.server_name,
                    MCP_TIMEOUT.as_secs()
                ));
            }
            let line = match self.lines.recv_timeout(remaining) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "MCP 服务器「{}」响应 {method} 超时",
                        self.server_name
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!(
                        "MCP 服务器「{}」已退出（{method} 失败）",
                        self.server_name
                    ))
                }
            };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| error.to_string());
                return Err(format!("MCP {method} 错误：{text}"));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }))
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(message)
            .map_err(|error| format!("无法序列化 MCP 请求：{error}"))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|error| format!("无法向 MCP 服务器「{}」发送请求：{error}", self.server_name))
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
            match McpClient::connect(name, command, server_index) {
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

fn configure_stdio(command: &mut Command) {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
}

fn spawn_process(parts: &[String]) -> Result<Child, String> {
    if parts.is_empty() {
        return Err("MCP 命令为空".into());
    }
    let mut command = Command::new(&parts[0]);
    command.args(&parts[1..]);
    configure_stdio(&mut command);
    match command.spawn() {
        Ok(child) => Ok(child),
        Err(first_error) => {
            #[cfg(windows)]
            {
                let mut fallback = Command::new("cmd");
                fallback.arg("/C").arg(&parts[0]).args(&parts[1..]);
                configure_stdio(&mut fallback);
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
}
