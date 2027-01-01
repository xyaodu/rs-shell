//! 通知集成：系统通知的设置位 + 企业微信 / 钉钉 / 飞书 Webhook 推送。
//!
//! * 系统通知本身不在 core 实现（由 UI 层调用平台 API），这里只保存
//!   [`NotifySettings::system_notification`] 开关。
//! * Webhook URL 通常在查询串里携带 token，属于凭据：本模块的错误
//!   信息绝不回显完整 URL，调用方也不应把 URL 写进日志。
//! * URL 校验：必须为 `https`（本地测试可放行 `http://127.0.0.1` /
//!   `http://[::1]`），且拒绝带 userinfo 凭据（`user:pass@host`）的 URL。
//! * 发送不跟随重定向，避免 token 被带到重定向目标。

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Webhook 机器人类型。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookKind {
    #[default]
    None,
    /// 企业微信群机器人。
    WeCom,
    /// 钉钉群机器人。
    DingTalk,
    /// 飞书群机器人。
    Feishu,
}

impl WebhookKind {
    pub fn label(&self) -> &'static str {
        match self {
            WebhookKind::None => "不使用",
            WebhookKind::WeCom => "企业微信",
            WebhookKind::DingTalk => "钉钉",
            WebhookKind::Feishu => "飞书",
        }
    }
}

/// 通知设置。默认全部关闭。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifySettings {
    /// 通知总开关。
    #[serde(default)]
    pub enabled: bool,
    /// 是否弹系统通知（实现在 UI 层，core 只留设置位）。
    #[serde(default)]
    pub system_notification: bool,
    #[serde(default)]
    pub webhook_kind: WebhookKind,
    /// Webhook 地址（含 token，按凭据对待，勿写日志）。
    #[serde(default)]
    pub webhook_url: String,
}

/// 按机器人类型构造文本消息 payload。
///
/// 标题与正文合并为一段文本（`标题\n正文`；任一为空时只用另一段）。
/// [`WebhookKind::None`] 返回空对象，调用方不应发送。
pub fn build_webhook_payload(kind: WebhookKind, title: &str, body: &str) -> serde_json::Value {
    let text = match (title.trim(), body.trim()) {
        ("", b) => b.to_string(),
        (t, "") => t.to_string(),
        (t, b) => format!("{t}\n{b}"),
    };
    match kind {
        WebhookKind::None => serde_json::json!({}),
        // 企业微信与钉钉的文本消息格式一致。
        WebhookKind::WeCom | WebhookKind::DingTalk => serde_json::json!({
            "msgtype": "text",
            "text": { "content": text },
        }),
        WebhookKind::Feishu => serde_json::json!({
            "msg_type": "text",
            "content": { "text": text },
        }),
    }
}

/// 校验 Webhook URL 并返回解析结果。
///
/// 规则：必须为 `https`，或本地测试用的 `http://127.0.0.1` /
/// `http://[::1]`；拒绝带 userinfo 凭据的 URL；必须有主机名。
/// 错误信息不回显 URL 本身（可能含 token）。
pub fn validate_webhook_url(url: &str) -> Result<reqwest::Url, String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| "Webhook URL 格式无效".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Webhook URL 不得携带账号密码凭据".into());
    }
    let host = parsed.host_str().unwrap_or_default();
    if host.is_empty() {
        return Err("Webhook URL 缺少主机名".into());
    }
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if matches!(host, "127.0.0.1" | "::1" | "[::1]") => Ok(parsed),
        "http" => Err("Webhook URL 必须使用 https（仅本地测试可使用 http://127.0.0.1）".into()),
        _ => Err("Webhook URL 只支持 https".into()),
    }
}

/// 发送一条 Webhook 文本通知，超时 10 秒。
///
/// 通知总开关关闭或类型为 [`WebhookKind::None`] 时直接返回 `Ok(())`
/// 不发送，调用方可以无条件调用。HTTP 非 2xx 视为失败。
/// 错误信息不包含 Webhook URL。
pub async fn send_webhook(
    settings: &NotifySettings,
    title: &str,
    body: &str,
) -> Result<(), String> {
    if !settings.enabled || settings.webhook_kind == WebhookKind::None {
        return Ok(());
    }
    let url = validate_webhook_url(&settings.webhook_url)?;
    let payload = build_webhook_payload(settings.webhook_kind, title, body);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法创建 HTTP 客户端".to_string())?;
    let response = client
        .post(url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Webhook 发送失败：{}", e.without_url()))?;
    let status = response.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(format!(
            "Webhook 发送失败：{} 返回 HTTP {}",
            settings.webhook_kind.label(),
            status.as_u16()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_all_off() {
        let settings = NotifySettings::default();
        assert!(!settings.enabled);
        assert!(!settings.system_notification);
        assert_eq!(settings.webhook_kind, WebhookKind::None);
        assert!(settings.webhook_url.is_empty());

        // 旧配置缺字段时也能读，且默认全关。
        let loaded: NotifySettings = serde_json::from_str("{}").unwrap();
        assert_eq!(loaded, settings);
    }

    #[test]
    fn payload_formats_per_kind() {
        let wecom = build_webhook_payload(WebhookKind::WeCom, "巡检异常", "磁盘使用率 95%");
        assert_eq!(wecom["msgtype"], "text");
        assert_eq!(wecom["text"]["content"], "巡检异常\n磁盘使用率 95%");

        let dingtalk = build_webhook_payload(WebhookKind::DingTalk, "巡检异常", "磁盘使用率 95%");
        assert_eq!(dingtalk["msgtype"], "text");
        assert_eq!(dingtalk["text"]["content"], "巡检异常\n磁盘使用率 95%");

        let feishu = build_webhook_payload(WebhookKind::Feishu, "巡检异常", "磁盘使用率 95%");
        assert_eq!(feishu["msg_type"], "text");
        assert_eq!(feishu["content"]["text"], "巡检异常\n磁盘使用率 95%");

        // 标题或正文为空时不产生多余空行。
        let only_body = build_webhook_payload(WebhookKind::WeCom, "", "正文");
        assert_eq!(only_body["text"]["content"], "正文");

        assert_eq!(
            build_webhook_payload(WebhookKind::None, "t", "b"),
            serde_json::json!({})
        );
    }

    #[test]
    fn webhook_kind_serde_names() {
        for (kind, name) in [
            (WebhookKind::None, "\"none\""),
            (WebhookKind::WeCom, "\"we_com\""),
            (WebhookKind::DingTalk, "\"ding_talk\""),
            (WebhookKind::Feishu, "\"feishu\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), name);
            assert_eq!(serde_json::from_str::<WebhookKind>(name).unwrap(), kind);
        }
    }

    #[test]
    fn url_validation() {
        assert!(
            validate_webhook_url("https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abc")
                .is_ok()
        );
        assert!(validate_webhook_url("http://127.0.0.1:8080/hook").is_ok());
        assert!(validate_webhook_url("http://[::1]:8080/hook").is_ok());

        for bad in [
            "http://example.com/hook",            // 明文 http
            "https://user:pass@example.com/hook", // 带凭据
            "https://user@example.com/hook",      // 带用户名
            "ftp://example.com/hook",             // 非 http(s)
            "not a url",
            "",
        ] {
            assert!(validate_webhook_url(bad).is_err(), "应拒绝 `{bad}`");
        }
    }

    #[tokio::test]
    async fn send_is_noop_when_disabled() {
        // 关闭或未选类型时不发请求、不报错（URL 甚至可以是无效的）。
        let settings = NotifySettings {
            webhook_url: "not a url".into(),
            ..Default::default()
        };
        assert!(send_webhook(&settings, "t", "b").await.is_ok());

        let settings = NotifySettings {
            enabled: true,
            webhook_kind: WebhookKind::None,
            webhook_url: "not a url".into(),
            ..Default::default()
        };
        assert!(send_webhook(&settings, "t", "b").await.is_ok());
    }

    #[tokio::test]
    async fn send_rejects_bad_url_without_echoing_it() {
        let settings = NotifySettings {
            enabled: true,
            webhook_kind: WebhookKind::WeCom,
            webhook_url: "http://example.com/hook?key=secret-token".into(),
            ..Default::default()
        };
        let err = send_webhook(&settings, "t", "b").await.unwrap_err();
        assert!(!err.contains("secret-token"), "错误信息不得回显 URL：{err}");
    }
}
