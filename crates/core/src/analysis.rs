//! Local, offline analysis of whatever the user selected in a terminal.
//!
//! This runs before any AI call, so the parse panel is useful with AI disabled
//! and the AI prompt only ever sends a compact, already-structured digest.

use std::collections::BTreeSet;

#[derive(Debug, Clone, Default)]
pub struct Entities {
    pub urls: Vec<String>,
    pub ips: Vec<String>,
    pub paths: Vec<String>,
    pub ports: Vec<String>,
    pub emails: Vec<String>,
    pub hashes: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SelectionReport {
    pub lines: usize,
    pub chars: usize,
    pub formats: Vec<String>,
    pub entities: Entities,
    /// (1-based line number inside the selection, line text)
    pub error_lines: Vec<(usize, String)>,
    pub warnings: Vec<String>,
    pub summary: String,
    pub suggested_actions: Vec<String>,
}

impl SelectionReport {
    pub fn is_empty(&self) -> bool {
        self.chars == 0
    }

    /// Compact context for the AI prompt. Raw selection is included once,
    /// capped, so the model can reason about the actual text.
    pub fn to_ai_context(&self, selection: &str) -> String {
        let mut s = String::new();
        s.push_str("【选中内容解析（本地）】\n");
        s.push_str(&format!("行数 {} · 字符 {}\n", self.lines, self.chars));
        if !self.formats.is_empty() {
            s.push_str(&format!("格式: {}\n", self.formats.join(" / ")));
        }
        if !self.error_lines.is_empty() {
            s.push_str("可能的错误行:\n");
            for (n, line) in self.error_lines.iter().take(8) {
                s.push_str(&format!("  L{}: {}\n", n, line));
            }
        }
        let e = &self.entities;
        if !e.ips.is_empty() {
            s.push_str(&format!("IP: {}\n", e.ips.join(", ")));
        }
        if !e.urls.is_empty() {
            s.push_str(&format!("URL: {}\n", e.urls.join(", ")));
        }
        if !e.paths.is_empty() {
            s.push_str(&format!("路径: {}\n", e.paths.join(", ")));
        }
        if !e.ports.is_empty() {
            s.push_str(&format!("端口: {}\n", e.ports.join(", ")));
        }
        if !self.warnings.is_empty() {
            s.push_str(&format!("注意: {}\n", self.warnings.join("; ")));
        }
        s.push_str("\n【原始选中内容】\n```\n");
        let capped: String = selection.chars().take(12_000).collect();
        s.push_str(&capped);
        if selection.chars().count() > 12_000 {
            s.push_str("\n…（已截断）");
        }
        s.push_str("\n```\n");
        s
    }
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if value.is_empty() || list.iter().any(|v| v == value) {
        return;
    }
    if list.len() < 24 {
        list.push(value.to_string());
    }
}

fn is_ipv4(token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty() && p.len() <= 3 && p.parse::<u16>().map(|n| n <= 255).unwrap_or(false)
        })
}

fn is_hex_hash(token: &str) -> bool {
    (token.len() == 40 || token.len() == 64) && token.chars().all(|c| c.is_ascii_hexdigit())
}

fn starts_with_level(line: &str) -> bool {
    let l = line.trim_start();
    ["ERROR", "FATAL", "CRITICAL", "WARN", "WARNING", "TRACE"]
        .iter()
        .any(|k| l.starts_with(k))
}

fn looks_like_error(line: &str) -> bool {
    let lower = line.to_lowercase();
    if lower.contains("error") || lower.contains("failed") || lower.contains("failure") {
        return true;
    }
    starts_with_level(line)
        || lower.contains("exception")
        || lower.contains("traceback")
        || lower.contains("panicked")
        || lower.contains("permission denied")
        || lower.contains("connection refused")
        || lower.contains("no such file")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("denied")
        || lower.contains("not found")
        || lower.contains("oom")
}

fn detect_formats(text: &str) -> Vec<String> {
    let mut formats = Vec::new();
    let trimmed = text.trim();

    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
    {
        formats.push("JSON".to_string());
    } else {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() >= 2
            && lines
                .iter()
                .all(|l| serde_json::from_str::<serde_json::Value>(l.trim()).is_ok())
        {
            formats.push("JSON Lines".to_string());
        }
    }

    let lines: Vec<&str> = text.lines().collect();
    if trimmed.starts_with("HTTP/1.") || trimmed.starts_with("HTTP/2") {
        formats.push("HTTP 响应".to_string());
    }
    if trimmed.starts_with("--- ") || trimmed.starts_with("+++ ") || text.contains("\n@@ ") {
        formats.push("diff".to_string());
    }
    if lines.iter().any(|l| {
        l.trim_start()
            .starts_with("Traceback (most recent call last)")
    }) || lines
        .iter()
        .any(|l| l.trim_start().starts_with("at ") && l.contains('('))
    {
        formats.push("堆栈跟踪".to_string());
    }
    if lines
        .iter()
        .any(|l| l.starts_with("$ ") || l.contains(":~$ "))
    {
        formats.push("终端会话".to_string());
    }

    let kv_lines = lines
        .iter()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty()
                && !t.starts_with('#')
                && t.contains('=')
                && t.split('=').next().is_some_and(|k| {
                    !k.is_empty()
                        && k.chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                })
        })
        .count();
    if kv_lines >= 2 {
        formats.push("键值对".to_string());
    }

    let yaml_lines = lines
        .iter()
        .filter(|l| {
            let t = l.trim();
            t.contains(": ")
                && !t.starts_with('{')
                && !t.starts_with('-')
                && t.split(':').next().is_some_and(|k| {
                    !k.contains(' ')
                        && !k.is_empty()
                        && k.chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
                })
        })
        .count();
    if yaml_lines >= 2 && !formats.iter().any(|f| f == "JSON") {
        formats.push("YAML/配置".to_string());
    }

    let csv_lines = lines
        .iter()
        .filter(|l| !l.trim().is_empty() && l.matches(',').count() >= 2)
        .count();
    if csv_lines >= 3 && !formats.iter().any(|f| f == "JSON") {
        formats.push("CSV/逗号分隔".to_string());
    }

    if lines.len() >= 2 {
        let mut table_rows = 0;
        for l in &lines {
            let runs = l.split("  ").filter(|s| !s.trim().is_empty()).count();
            if runs >= 3 {
                table_rows += 1;
            }
        }
        if table_rows >= 2 {
            formats.push("对齐表格".to_string());
        }
    }

    let log_lines = lines
        .iter()
        .filter(|l| {
            starts_with_level(l)
                || l.contains(" INFO ")
                || l.contains(" DEBUG ")
                || l.contains(" ERROR ")
                || l.contains(" WARN ")
                || l.starts_with('[')
        })
        .count();
    if log_lines >= 2 {
        formats.push("日志".to_string());
    }

    let sql = trimmed.to_lowercase();
    if [
        "select ",
        "insert into ",
        "update ",
        "delete from ",
        "alter table ",
    ]
    .iter()
    .any(|k| sql.starts_with(k))
    {
        formats.push("SQL".to_string());
    }

    formats
}

fn detect_secrets(text: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    let lower = text.to_lowercase();
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
        warnings.push("内容里疑似有私钥，发给 AI 前请确认".to_string());
    }
    if lower.contains("aws_secret") || lower.contains("akia") {
        warnings.push("内容里疑似有云厂商密钥".to_string());
    }
    if lower.contains("password=")
        || lower.contains("passwd=")
        || lower.contains("token=")
        || lower.contains("secret=")
    {
        warnings.push("内容里疑似有口令/令牌，注意脱敏".to_string());
    }
    warnings
}

fn push_suggestion(out: &mut Vec<String>, s: &str) {
    if !out.iter().any(|v| v == s) {
        out.push(s.to_string());
    }
}

fn suggestions(text: &str, formats: &[String]) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    if lower.contains("permission denied") {
        push_suggestion(
            &mut out,
            "检查文件属主/权限：ls -l，确认当前用户是否需要 sudo",
        );
    }
    if lower.contains("connection refused") {
        push_suggestion(
            &mut out,
            "确认服务是否监听：ss -lntp，再检查防火墙与端口映射",
        );
    }
    if lower.contains("no such file or directory") {
        push_suggestion(&mut out, "确认路径拼写与工作目录：pwd && ls -l <路径>");
    }
    if lower.contains("no space left") {
        push_suggestion(
            &mut out,
            "检查磁盘 inode 与容量：df -h && df -i，清理大文件/日志",
        );
    }
    if lower.contains("out of memory") || lower.contains("oom") {
        push_suggestion(
            &mut out,
            "检查内存与 OOM 记录：free -h; dmesg | grep -i oom",
        );
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        push_suggestion(
            &mut out,
            "排查网络与上游服务：ping/nc 目标端口，查看上游日志",
        );
    }
    if lower.contains("502") || lower.contains("504") {
        push_suggestion(
            &mut out,
            "网关错误通常是上游服务异常：检查后端健康与超时配置",
        );
    }
    if formats.iter().any(|f| f == "JSON") {
        push_suggestion(
            &mut out,
            "JSON 已通过本地校验；如需改动可先 jq 格式化再比对",
        );
    }
    if formats.iter().any(|f| f == "堆栈跟踪") {
        push_suggestion(&mut out, "从堆栈最内层 frame 开始定位，再对照源码行号");
    }
    if out.is_empty() {
        push_suggestion(&mut out, "可以点击「AI 分析」让模型给出更具体的排查步骤");
    }
    out
}

pub fn analyze(selection: &str) -> SelectionReport {
    let mut report = SelectionReport {
        lines: selection.lines().count(),
        chars: selection.chars().count(),
        ..Default::default()
    };
    if selection.trim().is_empty() {
        report.lines = 0;
        report.chars = 0;
        report.summary = "没有选中内容".to_string();
        return report;
    }

    report.formats = detect_formats(selection);

    for (idx, raw) in selection.lines().enumerate() {
        let line = raw.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        if report.error_lines.len() < 20 && looks_like_error(line) {
            report
                .error_lines
                .push((idx + 1, line.trim().chars().take(240).collect()));
        }
        for token in line.split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>'
                )
        }) {
            let token =
                token.trim_matches(|c: char| matches!(c, '.' | ':' | '`' | '*' | '!' | '?' | '='));
            if token.is_empty() {
                continue;
            }
            if token.starts_with("http://") || token.starts_with("https://") {
                push_unique(&mut report.entities.urls, token);
                continue;
            }
            // `KEY=value` lines: analyze the value, never the key.
            let token = match token.rsplit_once('=') {
                Some((_, value)) if !value.is_empty() => value,
                _ => token,
            };
            if token.contains('@') && token.contains('.') && !token.starts_with('@') {
                push_unique(&mut report.entities.emails, token);
            }
            let (host, maybe_port) = match token.rsplit_once(':') {
                Some((host, port))
                    if !host.is_empty()
                        && !port.is_empty()
                        && port.len() <= 5
                        && port.chars().all(|c| c.is_ascii_digit()) =>
                {
                    (host, Some(port))
                }
                _ => (token, None),
            };
            if is_ipv4(host) {
                push_unique(&mut report.entities.ips, host);
            }
            if is_ipv4(token) {
                push_unique(&mut report.entities.ips, token);
            }
            if is_hex_hash(token) {
                push_unique(&mut report.entities.hashes, token);
            }
            let is_path = (host.starts_with('/') && host.len() > 1)
                || (host.len() > 2
                    && host.chars().nth(1) == Some(':')
                    && host.chars().nth(2) == Some('\\'));
            if is_path {
                push_unique(&mut report.entities.paths, host);
            }
            if let Some(port) = maybe_port {
                if port.parse::<u16>().map(|p| p > 0).unwrap_or(false) {
                    push_unique(&mut report.entities.ports, port);
                }
            }
        }
    }

    let ip_count = report.entities.ips.len();
    let port_count = report.entities.ports.len();
    let url_count = report.entities.urls.len();
    report.warnings = detect_secrets(selection);

    let mut summary = format!("{} 行 / {} 字符", report.lines, report.chars);
    if !report.formats.is_empty() {
        summary.push_str(&format!("，识别为 {}", report.formats.join(" + ")));
    }
    if ip_count + port_count + url_count > 0 {
        summary.push_str(&format!(
            "，含 {} 个 IP、{} 个端口、{} 个 URL",
            ip_count, port_count, url_count
        ));
    }
    if !report.error_lines.is_empty() {
        summary.push_str(&format!("，{} 行疑似错误", report.error_lines.len()));
    }
    report.summary = summary;
    report.suggested_actions = suggestions(selection, &report.formats);

    // Stable ordering for display.
    let mut formats = BTreeSet::new();
    formats.extend(report.formats.drain(..));
    report.formats = formats.into_iter().collect();

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_runtime_error_with_ip_and_port() {
        let text = "\
ERROR connect to 10.0.3.7:5432 failed
WARN retrying in 2s
Traceback (most recent call last):
  File \"/opt/app/main.py\", line 42, in <module>
Connection refused
";
        let r = analyze(text);
        assert!(r.formats.iter().any(|f| f == "堆栈跟踪"));
        assert!(r.formats.iter().any(|f| f == "日志"));
        assert_eq!(r.entities.ips, vec!["10.0.3.7"]);
        assert!(r.entities.ports.contains(&"5432".to_string()));
        assert!(r.entities.paths.contains(&"/opt/app/main.py".to_string()));
        assert!(r.error_lines.len() >= 3);
        assert!(r.suggested_actions.iter().any(|s| s.contains("ss -lntp")));
        assert!(r.summary.contains("疑似错误"));
    }

    #[test]
    fn detects_json_and_does_not_invent_errors() {
        let text = r#"{"ok": true, "url": "https://example.com/a?b=1"}"#;
        let r = analyze(text);
        assert_eq!(r.formats, vec!["JSON"]);
        assert!(r.error_lines.is_empty());
        assert_eq!(r.entities.urls, vec!["https://example.com/a?b=1"]);
    }

    #[test]
    fn detects_kv_and_table() {
        let kv = "DB_HOST=10.0.0.1\nDB_PORT=3306\nDB_USER=app\n";
        let r = analyze(kv);
        assert!(r.formats.iter().any(|f| f == "键值对"));
        assert!(r.entities.ips.contains(&"10.0.0.1".to_string()));

        let table = "\
NAME      STATUS   AGE
api       Running  3d
worker    Running  2d
";
        let r = analyze(table);
        assert!(r.formats.iter().any(|f| f == "对齐表格"));
    }

    #[test]
    fn warns_about_secrets() {
        let r = analyze("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n");
        assert!(r.warnings.iter().any(|w| w.contains("私钥")));
    }

    #[test]
    fn empty_selection_is_reported() {
        let r = analyze("   \n");
        assert_eq!(r.summary, "没有选中内容");
        assert!(r.is_empty());
    }

    #[test]
    fn ai_context_is_capped() {
        let text = "x".repeat(20_000);
        let r = analyze(&text);
        let ctx = r.to_ai_context(&text);
        assert!(ctx.contains("已截断"));
        assert!(ctx.len() < 13_500);
    }
}
