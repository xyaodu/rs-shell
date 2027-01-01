//! 命令片段库：可复用的命令模板，支持 `{{变量}}` 占位符。
//!
//! 安全约定：[`render_snippet`] 只做文本替换，渲染结果**只能填入**终端
//! 输入行（且填入前应再过 [`crate::safety::sanitize_for_insert`]），
//! 不得由程序直接执行——执行与否永远由用户在终端里按回车决定。
//! 变量值原样替换、不加引号，因此调用方若把值来自外部输入，应自行
//! 校验其内容（例如拒绝换行与控制字符）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 一条命令片段。`command` 可含 `{{var}}` 占位符。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub command: String,
    /// 分组名，空字符串表示未分组。
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub note: String,
}

impl Snippet {
    pub fn new(name: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            command: command.into(),
            group: String::new(),
            note: String::new(),
        }
    }

    /// 本片段用到的变量名（去重、保序）。
    pub fn variables(&self) -> Vec<String> {
        extract_variables(&self.command)
    }
}

fn is_valid_var_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// 提取命令中所有 `{{var}}` 占位符的变量名，去重且保持首次出现顺序。
///
/// 占位符内允许空白（`{{ var }}`）；变量名仅允许 ASCII 字母数字与
/// `_`、`-`、`.`。未闭合的 `{{`、空名或含非法字符的占位符不算变量，
/// 按普通文本处理。
pub fn extract_variables(cmd: &str) -> Vec<String> {
    let mut vars: Vec<String> = Vec::new();
    let mut rest = cmd;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let name = after[..end].trim();
        if is_valid_var_name(name) && !vars.iter().any(|v| v == name) {
            vars.push(name.to_string());
        }
        rest = &after[end + 2..];
    }
    vars
}

/// 把 `{{var}}` 占位符替换为 `values` 中对应的值。
///
/// * 缺少任一变量时返回 `Err`，错误信息列出全部缺项；
/// * 值原样替换、不加引号、不做转义；
/// * `values` 中多余的键被忽略；
/// * 不是合法占位符的 `{{...}}` 文本原样保留。
///
/// 渲染结果只应填入终端输入行供用户确认，不得直接执行（见模块文档）。
pub fn render_snippet(cmd: &str, values: &BTreeMap<String, String>) -> Result<String, String> {
    let missing: Vec<String> = extract_variables(cmd)
        .into_iter()
        .filter(|v| !values.contains_key(v))
        .collect();
    if !missing.is_empty() {
        return Err(format!("缺少变量值：{}", missing.join("、")));
    }

    let mut out = String::with_capacity(cmd.len());
    let mut rest = cmd;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let name = after[..end].trim();
        if is_valid_var_name(name) {
            out.push_str(&rest[..start]);
            // 上面已校验全部变量齐备，这里必然存在。
            out.push_str(&values[name]);
        } else {
            out.push_str(&rest[..start + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn extract_dedups_and_keeps_order() {
        assert_eq!(
            extract_variables("ssh {{user}}@{{ host }} -p {{port}} # {{user}}"),
            vec!["user", "host", "port"]
        );
        assert!(extract_variables("df -h").is_empty());
    }

    #[test]
    fn extract_ignores_malformed_placeholders() {
        // 未闭合、空名、非法字符都不算变量。
        assert_eq!(
            extract_variables("echo {{ }} {{a b}} {{ok}} {{unclosed"),
            vec!["ok"]
        );
    }

    #[test]
    fn render_replaces_verbatim_without_quotes() {
        let rendered = render_snippet(
            "tail -n {{lines}} {{path}}",
            &values(&[("lines", "100"), ("path", "/var/log/app.log")]),
        )
        .unwrap();
        assert_eq!(rendered, "tail -n 100 /var/log/app.log");
    }

    #[test]
    fn render_reports_all_missing_variables() {
        let err = render_snippet("ssh {{user}}@{{host}}", &values(&[])).unwrap_err();
        assert!(err.contains("user"), "{err}");
        assert!(err.contains("host"), "{err}");
    }

    #[test]
    fn render_ignores_extra_values_and_keeps_malformed_text() {
        let rendered = render_snippet(
            "echo {{ }} {{name}}",
            &values(&[("name", "rs-shell"), ("unused", "x")]),
        )
        .unwrap();
        assert_eq!(rendered, "echo {{ }} rs-shell");
    }

    #[test]
    fn snippet_serde_roundtrip_with_defaults() {
        let snippet = Snippet::new("看日志", "tail -n {{n}} /var/log/syslog");
        assert!(!snippet.id.is_empty());
        assert_eq!(snippet.variables(), vec!["n"]);

        let json = serde_json::to_string(&snippet).unwrap();
        let back: Snippet = serde_json::from_str(&json).unwrap();
        assert_eq!(back, snippet);

        // 旧数据缺 group/note/id 时也能读。
        let minimal: Snippet =
            serde_json::from_str(r#"{"name":"磁盘","command":"df -h"}"#).unwrap();
        assert_eq!(minimal.group, "");
        assert_eq!(minimal.note, "");
    }
}
