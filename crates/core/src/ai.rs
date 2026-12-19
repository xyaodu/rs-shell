//! Minimal OpenAI-compatible chat client with streaming (SSE).
//!
//! Security boundary: this module performs HTTP only. It knows nothing about
//! [`crate::ssh`], cannot open channels and cannot write to a terminal. The UI
//! turns model output into insertable text through [`crate::safety`].

use crate::analysis::SelectionReport;
use anyhow::{Context, Result};
use crossbeam_channel::Sender;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

use crate::config::AiSettings;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiEvent {
    Delta(String),
    Done,
    Error(String),
}

pub const SYSTEM_PROMPT: &str = r#"你是 rs-shell 内置的运维助手。rs-shell 是一个本地 SSH 客户端。

你必须遵守的硬性规则：
1. 你没有任何执行能力。不要声称「已执行」「已修复」，你只能给出建议和命令。
2. 需要命令时，把每条命令单独放在一个 ```bash 代码块里，一行一条，不要写行尾注释。不要使用 \ 续行。
3. 不要输出多行复合脚本、`curl | sh` 这类管道执行，除非用户明确要求并说明风险。
4. 涉及删除、格式化、重启、关机、改权限、改防火墙、数据库破坏性操作时，先在正文里用一句话说明风险，再给命令。
5. 不确定的地方直接说「不确定」，不要编造服务名、路径或版本。
6. 回答用中文，简洁、分点；命令块之外的文字不要写成命令。
7. 用户会自己决定是否把命令填进终端并回车，你的职责是解释清楚「为什么」。
"#;

pub fn selection_system_prompt() -> String {
    format!(
        "{}\n\n本次任务：用户选中了一段终端内容，先由本地规则做了结构化解析。请解释这段内容在说什么、可能的根因（按可能性排序）、下一步如何验证。只有在确实需要新命令时才给命令块。",
        SYSTEM_PROMPT
    )
}

pub fn selection_prompt(report: &SelectionReport, selection: &str) -> String {
    format!(
        "{}\n请给出：1) 这段输出说明什么；2) 最可能的根因（排序）；3）逐条验证命令（每条一行，放进 bash 代码块）；4）如果信息不足，指出还缺什么。",
        report.to_ai_context(selection)
    )
}

#[derive(Clone)]
pub struct AiClient {
    settings: AiSettings,
    api_key: Option<String>,
    http: reqwest::Client,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseChunk {
    Delta(String),
    Done,
    Error(String),
    Ignore,
}

/// Parse one SSE `data:` line from an OpenAI-compatible stream.
pub fn parse_sse_line(line: &str) -> SseChunk {
    let line = line.trim();
    let Some(payload) = line.strip_prefix("data:") else {
        return SseChunk::Ignore;
    };
    let payload = payload.trim();
    if payload.is_empty() {
        return SseChunk::Ignore;
    }
    if payload == "[DONE]" {
        return SseChunk::Done;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return SseChunk::Ignore;
    };
    if let Some(err) = value.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("模型返回错误");
        return SseChunk::Error(msg.to_string());
    }
    if let Some(choice) = value.get("choices").and_then(|c| c.get(0)) {
        if let Some(delta) = choice
            .get("delta")
            .and_then(|d| d.get("content"))
            .and_then(|c| c.as_str())
        {
            if !delta.is_empty() {
                return SseChunk::Delta(delta.to_string());
            }
        }
        if let Some(text) = choice.get("text").and_then(|t| t.as_str()) {
            if !text.is_empty() {
                return SseChunk::Delta(text.to_string());
            }
        }
        if let Some(content) = choice
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
        {
            if !content.is_empty() {
                return SseChunk::Delta(content.to_string());
            }
        }
    }
    SseChunk::Ignore
}

impl AiClient {
    pub fn new(settings: AiSettings, api_key: Option<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            .build()
            .context("无法创建 HTTP 客户端")?;
        Ok(Self {
            settings,
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            http,
        })
    }

    /// Resolve the key from an explicitly typed value, then the configured
    /// environment variable. Keys are never written to disk by rs-shell.
    pub fn resolve_key(settings: &AiSettings, typed: Option<&str>) -> Option<String> {
        typed
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::var(&settings.api_key_env)
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
    }

    pub fn model(&self) -> &str {
        &self.settings.model
    }

    pub fn is_configured(&self) -> bool {
        self.settings.enabled && !self.settings.model.trim().is_empty()
    }

    /// Stream a completion. Emits [`AiEvent::Delta`] as tokens arrive and ends
    /// with exactly one [`AiEvent::Done`] or [`AiEvent::Error`].
    pub async fn stream_chat(&self, messages: Vec<ChatMessage>, tx: Sender<AiEvent>) {
        if !self.settings.enabled {
            let _ = tx.send(AiEvent::Error("AI 已在设置中关闭".into()));
            return;
        }
        if self.settings.model.trim().is_empty() {
            let _ = tx.send(AiEvent::Error("未配置模型名称".into()));
            return;
        }

        let body = json!({
            "model": self.settings.model,
            "messages": messages,
            "temperature": self.settings.temperature,
            "stream": true,
        });

        let mut request = self
            .http
            .post(self.settings.endpoint())
            .header("Content-Type", "application/json")
            .json(&body);
        if let Some(key) = &self.api_key {
            request = request.header("Authorization", format!("Bearer {key}"));
        }

        let response = match request.send().await {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(AiEvent::Error(format!(
                    "请求 AI 服务失败：{e}（检查 Base URL 与网络）"
                )));
                return;
            }
        };

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let detail: String = text.chars().take(600).collect();
            let _ = tx.send(AiEvent::Error(format!(
                "AI 服务返回 HTTP {status}: {detail}"
            )));
            return;
        }

        let is_json = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.contains("application/json"))
            .unwrap_or(false);

        if is_json {
            // Some compatible servers ignore `stream: true`.
            match response.json::<serde_json::Value>().await {
                Ok(value) => {
                    let content = value
                        .get("choices")
                        .and_then(|c| c.get(0))
                        .and_then(|c| c.get("message"))
                        .and_then(|m| m.get("content"))
                        .and_then(|c| c.as_str())
                        .unwrap_or("");
                    if content.is_empty() {
                        let _ = tx.send(AiEvent::Error("模型返回了空内容".into()));
                    } else {
                        let _ = tx.send(AiEvent::Delta(content.to_string()));
                        let _ = tx.send(AiEvent::Done);
                    }
                }
                Err(e) => {
                    let _ = tx.send(AiEvent::Error(format!("解析 AI 响应失败：{e}")));
                }
            }
            return;
        }

        let mut stream = response.bytes_stream();
        let mut pending: Vec<u8> = Vec::new();
        let mut finished = false;

        while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(AiEvent::Error(format!("读取流式响应失败：{e}")));
                    return;
                }
            };
            pending.extend_from_slice(&chunk);
            while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = pending.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line);
                match parse_sse_line(&line) {
                    SseChunk::Delta(d) => {
                        let _ = tx.send(AiEvent::Delta(d));
                    }
                    SseChunk::Done => {
                        finished = true;
                        break;
                    }
                    SseChunk::Error(e) => {
                        let _ = tx.send(AiEvent::Error(e));
                        return;
                    }
                    SseChunk::Ignore => {}
                }
            }
            if finished {
                break;
            }
        }

        if !pending.is_empty() {
            if let SseChunk::Delta(d) = parse_sse_line(&String::from_utf8_lossy(&pending)) {
                let _ = tx.send(AiEvent::Delta(d));
            }
        }
        let _ = tx.send(AiEvent::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parses_delta_done_and_errors() {
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":"你好"}}]}"#),
            SseChunk::Delta("你好".into())
        );
        assert_eq!(parse_sse_line("data: [DONE]"), SseChunk::Done);
        assert_eq!(
            parse_sse_line(r#"data: {"error":{"message":"bad key"}}"#),
            SseChunk::Error("bad key".into())
        );
        assert_eq!(parse_sse_line(": keep-alive"), SseChunk::Ignore);
        assert_eq!(parse_sse_line("data: not-json"), SseChunk::Ignore);
    }

    #[test]
    fn prompt_forbids_execution_claims() {
        assert!(SYSTEM_PROMPT.contains("没有任何执行能力"));
        assert!(SYSTEM_PROMPT.contains("不要声称"));
        let report = crate::analysis::analyze("ERROR boom");
        let prompt = selection_prompt(&report, "ERROR boom");
        assert!(prompt.contains("最可能的根因"));
        assert!(prompt.contains("ERROR boom"));
    }

    #[tokio::test]
    async fn streams_from_an_openai_compatible_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request);
            assert!(request.contains("POST /v1/chat/completions"));
            assert!(request.contains("Bearer test-key"));

            let body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"，世界\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
        });

        let settings = AiSettings {
            base_url: format!("http://{addr}/v1"),
            model: "test-model".into(),
            ..Default::default()
        };
        let client = AiClient::new(settings, Some("test-key".into())).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        client.stream_chat(vec![ChatMessage::user("hi")], tx).await;

        let mut text = String::new();
        let mut done = false;
        let timeout = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < timeout {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(AiEvent::Delta(d)) => text.push_str(&d),
                Ok(AiEvent::Done) => {
                    done = true;
                    break;
                }
                Ok(AiEvent::Error(e)) => panic!("unexpected error: {e}"),
                Err(_) => break,
            }
        }
        assert_eq!(text, "你好，世界");
        assert!(done);
        server.await.unwrap();
    }
}
