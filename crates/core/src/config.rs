use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// How a server authenticates. Passwords and passphrases are **never**
/// persisted: they are collected at connect time and held in memory only.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuthMethod {
    Password,
    PrivateKey { path: String },
}

impl Default for AuthMethod {
    fn default() -> Self {
        AuthMethod::Password
    }
}

fn default_port() -> u16 {
    22
}

/// Reasoning effort for providers that support configurable thinking
/// (DeepSeek, GLM / Zhipu). `Off` disables thinking where supported;
/// Low/High/Max map to the provider's `reasoning_effort` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Off,
    Low,
    High,
    Max,
}

impl ReasoningEffort {
    pub fn api_value(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Low => Some("low"),
            Self::High => Some("high"),
            Self::Max => Some("max"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Low => "Low",
            Self::High => "High",
            Self::Max => "Max",
        }
    }
}

impl Default for ReasoningEffort {
    fn default() -> Self {
        Self::High
    }
}

impl<'de> Deserialize<'de> for ReasoningEffort {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Bool(bool),
            Text(String),
        }
        match Repr::deserialize(deserializer)? {
            Repr::Bool(true) => Ok(Self::High),
            Repr::Bool(false) => Ok(Self::Off),
            Repr::Text(text) => match text.trim().to_ascii_lowercase().as_str() {
                "off" => Ok(Self::Off),
                "low" => Ok(Self::Low),
                "high" => Ok(Self::High),
                "max" => Ok(Self::Max),
                other => Err(serde::de::Error::custom(format!(
                    "unknown reasoning effort: {other}"
                ))),
            },
        }
    }
}

fn default_reasoning_effort() -> ReasoningEffort {
    ReasoningEffort::High
}

fn default_context_window() -> u32 {
    32_768
}

/// Upper bound for the user-configurable context budget (manual entry and
/// presets). Million-token models need far more headroom than the old 2M cap.
pub const MAX_CONTEXT_WINDOW: u32 = 10_000_000;

fn default_read_terminal() -> bool {
    true
}

/// Default for `AgentSettings::clear_context_on_target_change`: keep the
/// historical behaviour (isolate the model context when a selected target
/// terminal is deselected or closed) unless the user opts out.
fn default_clear_context_on_target_change() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    #[serde(default)]
    pub auth: AuthMethod,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub note: String,
    /// Trust-on-first-use fingerprint (`SHA256:...`) of the server host key.
    /// Stored locally, never uploaded anywhere.
    #[serde(default)]
    pub known_host_key: Option<String>,
    /// Unix timestamp (seconds) of the last successful connection. Used to
    /// sort the quick/recent list on the start page.
    #[serde(default)]
    pub last_connected_at: u64,
    /// Optional ProxyJump hop (`user@host[:port]` or another profile name),
    /// imported from ssh config or typed by hand. Empty = direct connection.
    #[serde(default)]
    pub proxy_jump: String,
}

impl ServerProfile {
    pub fn new(
        name: impl Into<String>,
        host: impl Into<String>,
        username: impl Into<String>,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            host: host.into(),
            port: 22,
            username: username.into(),
            auth: AuthMethod::Password,
            group: String::new(),
            note: String::new(),
            known_host_key: None,
            last_connected_at: 0,
            proxy_jump: String::new(),
        }
    }

    pub fn endpoint(&self) -> String {
        if self.port == 22 {
            format!("{}@{}", self.username, self.host)
        } else {
            format!("{}@{}:{}", self.username, self.host, self.port)
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            anyhow::bail!("名称不能为空");
        }
        if self.host.trim().is_empty() {
            anyhow::bail!("主机地址不能为空");
        }
        if self.username.trim().is_empty() {
            anyhow::bail!("用户名不能为空");
        }
        if self.port == 0 {
            anyhow::bail!("端口必须大于 0");
        }
        if let AuthMethod::PrivateKey { path } = &self.auth {
            if path.trim().is_empty() {
                anyhow::bail!("私钥路径不能为空");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TunnelKind {
    Local,
    Remote,
    Dynamic,
}

impl Default for TunnelKind {
    fn default() -> Self {
        Self::Local
    }
}

impl TunnelKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "本地转发",
            Self::Remote => "远程转发",
            Self::Dynamic => "动态 SOCKS5",
        }
    }

    pub fn flag(self) -> &'static str {
        match self {
            Self::Local => "-L",
            Self::Remote => "-R",
            Self::Dynamic => "-D",
        }
    }
}

fn default_tunnel_bind_host() -> String {
    "127.0.0.1".to_string()
}

/// A persisted SSH port-forwarding rule. Rules belong to one profile and are
/// only listened on after an authenticated SSH session for that profile is
/// available. Local / dynamic rules bind on this machine; remote rules ask
/// the SSH server to accept connections and relay them to a local target.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TunnelRule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: TunnelKind,
    #[serde(default = "default_tunnel_bind_host")]
    pub bind_host: String,
    #[serde(default)]
    pub bind_port: u16,
    #[serde(default)]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
    #[serde(default)]
    pub auto_start: bool,
}

impl TunnelRule {
    pub fn new(profile_id: &str, kind: TunnelKind) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            profile_id: profile_id.to_string(),
            name: String::new(),
            kind,
            bind_host: default_tunnel_bind_host(),
            bind_port: 0,
            target_host: if kind == TunnelKind::Dynamic {
                String::new()
            } else {
                "127.0.0.1".to_string()
            },
            target_port: 0,
            auto_start: false,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.profile_id.trim().is_empty() {
            anyhow::bail!("缺少关联的 SSH 连接");
        }
        if self.bind_host.trim().is_empty() {
            anyhow::bail!("监听地址不能为空");
        }
        if self.bind_port == 0 {
            anyhow::bail!("监听端口必须在 1–65535 之间");
        }
        if self.kind != TunnelKind::Dynamic {
            if self.target_host.trim().is_empty() {
                anyhow::bail!("目标地址不能为空");
            }
            if self.target_port == 0 {
                anyhow::bail!("目标端口必须在 1–65535 之间");
            }
        }
        Ok(())
    }

    pub fn display_name(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            name.to_string()
        } else if self.kind == TunnelKind::Dynamic {
            format!("SOCKS5 :{}", self.bind_port)
        } else {
            format!("{}:{}", self.bind_host, self.bind_port)
        }
    }

    pub fn route_summary(&self) -> String {
        match self.kind {
            TunnelKind::Local => format!(
                "本地 {}:{}  →  {}:{}",
                self.bind_host, self.bind_port, self.target_host, self.target_port
            ),
            TunnelKind::Remote => format!(
                "远端 {}:{}  →  本地 {}:{}",
                self.bind_host, self.bind_port, self.target_host, self.target_port
            ),
            TunnelKind::Dynamic => format!(
                "本地 SOCKS5 {}:{} → 动态目标",
                self.bind_host, self.bind_port
            ),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSettings {
    pub enabled: bool,
    /// OpenAI-compatible base URL, without the trailing `/chat/completions`.
    pub base_url: String,
    pub model: String,
    /// User-curated quick-pick models from「获取模型」or the built-in provider
    /// presets. `None` keeps the preset defaults; `Some(vec![])` means the user
    /// explicitly kept only the active model.
    #[serde(default)]
    pub model_choices: Option<Vec<String>>,
    pub temperature: f32,
    /// Configured context budget used for the usage ring and as the trigger
    /// for automatic older-conversation summarisation. It does not change the
    /// provider's actual model context window.
    #[serde(default = "default_context_window")]
    pub context_window: u32,
    /// Name of the environment variable that may hold the API key.
    /// A key typed into the settings dialog lives in memory for that run only.
    pub api_key_env: String,
    #[serde(default)]
    pub extra_system_prompt: String,
    /// Reasoning effort for providers that support thinking mode (DeepSeek,
    /// GLM / Zhipu). `reasoning_content` is echoed back when tools are attached.
    #[serde(default = "default_reasoning_effort")]
    pub deepseek_thinking: ReasoningEffort,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: "qwen2.5-coder:7b".to_string(),
            model_choices: None,
            temperature: 0.2,
            context_window: default_context_window(),
            api_key_env: "RS_SHELL_AI_KEY".to_string(),
            extra_system_prompt: String::new(),
            deepseek_thinking: ReasoningEffort::High,
        }
    }
}

impl AiSettings {
    pub fn endpoint(&self) -> String {
        format!(
            "{}/chat/completions",
            self.base_url
                .trim_end_matches('/')
                .trim_end_matches("/chat/completions")
        )
    }

    /// True for the official DeepSeek endpoint (including legacy `/v1` URLs).
    pub fn is_deepseek(&self) -> bool {
        self.base_url
            .trim()
            .to_ascii_lowercase()
            .contains("api.deepseek.com")
    }
}

/// One saved model provider. The active provider is mirrored into [`AiSettings`]
/// so the agent worker and composer keep using the single active endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProvider {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub preset: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key_env: String,
    /// Models offered for this provider in the chat model picker.
    #[serde(default)]
    pub models: Vec<String>,
    /// Model used when this provider becomes active.
    #[serde(default)]
    pub model: String,
}

/// Stable preset id derived from a base URL (used for migration and defaults).
pub fn provider_preset_for_url(base_url: &str) -> &'static str {
    let lower = base_url.trim().to_ascii_lowercase();
    if lower.contains("api.deepseek.com") {
        "deepseek"
    } else if lower.contains("bigmodel.cn")
        || lower.contains("api.z.ai")
        || lower.contains("://z.ai")
        || lower.contains("zhipu")
    {
        "glm"
    } else if lower.contains("moonshot") {
        "kimi"
    } else if lower.contains("minimax") {
        "minimax"
    } else if lower.contains("api.openai.com") {
        "openai"
    } else if lower.contains("11434") || lower.contains("ollama") {
        "ollama"
    } else if lower.contains("dashscope") || lower.contains("aliyuncs") {
        "dashscope"
    } else {
        "custom"
    }
}

/// Human-readable default provider name for a preset id.
pub fn provider_name_for_preset(preset: &str) -> &'static str {
    match preset {
        "deepseek" => "DeepSeek",
        "glm" => "GLM / 智谱",
        "kimi" => "Kimi",
        "minimax" => "MiniMax",
        "openai" => "OpenAI",
        "ollama" => "Ollama",
        "dashscope" => "阿里云百炼",
        _ => "自定义供应商",
    }
}

impl AiProvider {
    pub fn from_ai_settings(ai: &AiSettings) -> Self {
        let preset = provider_preset_for_url(&ai.base_url);
        let mut models = ai.model_choices.clone().unwrap_or_default();
        let current = ai.model.trim().to_string();
        if !current.is_empty() && !models.iter().any(|model| model == &current) {
            models.insert(0, current.clone());
        }
        Self {
            id: "default".to_string(),
            name: provider_name_for_preset(preset).to_string(),
            preset: preset.to_string(),
            base_url: ai.base_url.clone(),
            api_key_env: ai.api_key_env.clone(),
            models,
            model: current,
        }
    }

    /// Models offered by this provider, always including its current model.
    pub fn effective_models(&self) -> Vec<String> {
        let mut models = Vec::new();
        for model in &self.models {
            let model = model.trim();
            if !model.is_empty() && !models.iter().any(|item| item == model) {
                models.push(model.to_string());
            }
        }
        let current = self.model.trim();
        if !current.is_empty() && !models.iter().any(|item| item == current) {
            models.insert(0, current.to_string());
        }
        models
    }
}

/// UI language. Simplified Chinese is both the default and the fallback for
/// any missing, unknown, or malformed value so that a single bad string can
/// never make the whole [`AppConfig`] fail to deserialize (which would drop
/// the entire user configuration via `load_or_default`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLanguage {
    #[default]
    ZhCn,
    En,
}

impl UiLanguage {
    /// Canonical persisted code. Input accepts the common aliases
    /// (`zh-CN`/`zh`/`en-US`/`en`, case-insensitive, `_` treated as `-`);
    /// output always writes this fixed value back out.
    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en-US",
        }
    }

    fn parse(raw: &str) -> Self {
        let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
        match norm.as_str() {
            "zh" | "zh-cn" | "zh-hans" | "zh-hant" | "zh-tw" | "cn" | "chinese" => Self::ZhCn,
            "en" | "en-us" | "en-gb" | "english" => Self::En,
            // Unknown codes and corrupted values fall back to Simplified
            // Chinese rather than failing the whole config.
            _ => Self::ZhCn,
        }
    }
}

impl Serialize for UiLanguage {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for UiLanguage {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct LanguageVisitor;

        impl<'de> serde::de::Visitor<'de> for LanguageVisitor {
            type Value = UiLanguage;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a language code such as \"zh-CN\" or \"en-US\"")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UiLanguage::parse(value))
            }

            fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(UiLanguage::parse(&value))
            }

            // Any non-string representation (null, number, bool, object, array)
            // degrades to the default language instead of erroring.
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UiLanguage::default())
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UiLanguage::default())
            }

            fn visit_bool<E: serde::de::Error>(self, _v: bool) -> Result<Self::Value, E> {
                Ok(UiLanguage::default())
            }

            fn visit_i64<E: serde::de::Error>(self, _v: i64) -> Result<Self::Value, E> {
                Ok(UiLanguage::default())
            }

            fn visit_u64<E: serde::de::Error>(self, _v: u64) -> Result<Self::Value, E> {
                Ok(UiLanguage::default())
            }

            fn visit_f64<E: serde::de::Error>(self, _v: f64) -> Result<Self::Value, E> {
                Ok(UiLanguage::default())
            }
        }

        deserializer.deserialize_any(LanguageVisitor)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    /// Base size of the terminal text (before the global UI zoom).
    pub font_size: f32,
    /// Global application zoom / font-size multiplier, 12.5 = 100%.
    pub ui_font_size: f32,
    pub ui_font: UiFont,
    pub terminal_font: TerminalFont,
    pub theme: ThemeMode,
    /// Global interface density (row heights / form spacing). Defaults to
    /// Standard, which matches the historical layout; old configs without
    /// the field deserialize to Standard.
    #[serde(default)]
    pub density: UiDensity,
    /// UI language. Defaults to Simplified Chinese; unknown values in old
    /// configs fall back to Chinese instead of breaking deserialization.
    #[serde(default)]
    pub language: UiLanguage,
    pub scrollback: usize,
    pub show_ai_panel: bool,
    /// Legacy field from the old persistent connection sidebar. The current
    /// connection manager is an on-demand dialog and does not read this.
    pub show_connections: bool,
    pub ai_panel_width: f32,
    /// Width of the connection tree (resizable sidebar).
    pub connections_width: f32,
    /// UI-only pinned host ids for the left host rail. Never affects how a
    /// connection authenticates or whether it is reachable.
    #[serde(default)]
    pub favorite_profile_ids: Vec<String>,
    /// Whether a newly opened SSH tab shows the docked remote SFTP browser.
    pub sftp_dock_open: bool,
    /// Height of the docked SFTP browser below the terminal.
    pub sftp_dock_height: f32,
    /// Independent, hideable server-performance rail on the far left.
    pub show_perf_rail: bool,
    /// Width of the performance sidebar (CSS-pixel label;
    /// stored in logical points like the other layout widths).
    pub perf_rail_width: f32,
    /// Height of the on-demand connection manager dialog. The dialog fills
    /// this height (with a vertically scrolling list) and its bottom edge can
    /// be dragged to change it.
    pub connection_manager_height: f32,
    /// Whether the right-hand Agent output-artifact preview panel is open.
    /// It auto-opens when the agent writes a new or updated artifact.
    pub show_artifacts_panel: bool,
    /// Width of the Agent output-artifact preview panel.
    pub artifacts_panel_width: f32,
    /// Whether the conversation-list sidebar left of the AI panel is open.
    pub show_sessions_panel: bool,
    /// Width of the conversation-list sidebar.
    pub sessions_panel_width: f32,
    /// One-time Calm Desk layout migration. Existing configs get the calm
    /// defaults (legacy rails collapsed); later user toggles are respected.
    #[serde(default)]
    pub calm_desk_layout_migrated: bool,
    /// One-time interface-v2 migration: adopt the dark-first theme and the
    /// three-column workbench defaults. Later user choices are respected.
    #[serde(default)]
    pub ui_v2_migrated: bool,
    /// One-time repair after the first UI-v2 pass accidentally hid the
    /// artifact preview panel. Later user toggles are respected.
    #[serde(default)]
    pub ui_v2_artifacts_restored: bool,
    /// One-time normalization of the persisted UI zoom. Older builds let
    /// Ctrl+= push the whole UI to 132%, which made fixed-size chrome look
    /// oversized; reset to 100% once. Later zoom choices persist normally.
    #[serde(default)]
    pub ui_zoom_normalized: bool,
    /// User-chosen virtual skill directory per skill name (skill center drag
    /// moves). This never changes files on disk; it only overrides the menu
    /// grouping. Keys are skill names, values are category names.
    pub skill_category_overrides: BTreeMap<String, String>,
    /// Soft-removed (hidden) built-in skills by name. These are tombstones,
    /// not deletions: the skill source files stay on disk and can be restored.
    #[serde(default)]
    pub hidden_skills: BTreeSet<String>,
    /// Local folder where remote files are downloaded.
    pub download_dir: String,
    /// App-managed background images, in display order.
    pub backgrounds: Vec<String>,
    /// Index into `backgrounds`; ignored when the list is empty.
    pub background_index: usize,
    /// Background image opacity (0.0 transparent – 1.0 opaque).
    pub background_opacity: f32,
    pub background_fit: BackgroundFit,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            font_size: 12.5,
            ui_font_size: 12.5,
            ui_font: UiFont::System,
            terminal_font: TerminalFont::Consolas,
            theme: ThemeMode::Dark,
            density: UiDensity::Standard,
            language: UiLanguage::default(),
            scrollback: 5000,
            // The AI workspace stays on the right by default; hiding it is
            // always an explicit user choice in the title bar / View menu.
            show_ai_panel: true,
            show_connections: false,
            // 394 includes the 12px canvas gutter, leaving the prototype's
            // 382px assistant-card width for new profiles.
            ai_panel_width: 394.0,
            connections_width: 236.0,
            favorite_profile_ids: Vec::new(),
            sftp_dock_open: false,
            sftp_dock_height: 272.0,
            show_perf_rail: false,
            perf_rail_width: 236.0,
            connection_manager_height: 600.0,
            show_artifacts_panel: false,
            artifacts_panel_width: 280.0,
            show_sessions_panel: false,
            sessions_panel_width: 280.0,
            calm_desk_layout_migrated: false,
            ui_v2_migrated: false,
            ui_v2_artifacts_restored: false,
            ui_zoom_normalized: false,
            skill_category_overrides: BTreeMap::new(),
            hidden_skills: BTreeSet::new(),
            download_dir: String::new(),
            backgrounds: Vec::new(),
            background_index: 0,
            background_opacity: 0.4,
            background_fit: BackgroundFit::Cover,
        }
    }
}

impl UiSettings {
    /// The configured download folder, falling back to
    /// `<Downloads>/rs-shell` when unset or blank.
    pub fn download_dir_or_default(&self) -> PathBuf {
        let trimmed = self.download_dir.trim();
        if trimmed.is_empty() {
            default_download_dir()
        } else {
            PathBuf::from(trimmed)
        }
    }

    pub fn active_background(&self) -> Option<&str> {
        self.backgrounds
            .get(self.background_index)
            .map(String::as_str)
            .filter(|path| !path.trim().is_empty())
    }
}

/// Default download folder: `rs-shell` on the user's Desktop (for example
/// `%USERPROFILE%\Desktop\rs-shell` on Windows). If the platform does not
/// report a Desktop folder, fall back to Downloads and then the home folder.
pub fn default_download_dir() -> PathBuf {
    dirs::desktop_dir()
        .or_else(dirs::download_dir)
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rs-shell")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "深色",
            ThemeMode::Light => "浅色",
        }
    }
}

/// Global interface density. Presentation only: it changes row heights and
/// spacing, never behaviour or permissions. Unknown values in a hand-edited
/// config fall back to Standard instead of failing the whole config load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Comfortable,
    Compact,
    #[default]
    #[serde(other)]
    Standard,
}

impl UiDensity {
    pub const ALL: [UiDensity; 3] = [
        UiDensity::Comfortable,
        UiDensity::Standard,
        UiDensity::Compact,
    ];

    pub fn label(self) -> &'static str {
        match self {
            UiDensity::Comfortable => "舒适",
            UiDensity::Standard => "标准",
            UiDensity::Compact => "紧凑",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundFit {
    #[default]
    Cover,
    Contain,
    Stretch,
    Center,
    Tile,
}

impl BackgroundFit {
    pub const ALL: [BackgroundFit; 5] = [
        BackgroundFit::Cover,
        BackgroundFit::Contain,
        BackgroundFit::Stretch,
        BackgroundFit::Center,
        BackgroundFit::Tile,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackgroundFit::Cover => "填充（裁切）",
            BackgroundFit::Contain => "适应",
            BackgroundFit::Stretch => "拉伸",
            BackgroundFit::Center => "居中（原始大小）",
            BackgroundFit::Tile => "平铺",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiFont {
    #[default]
    System,
    DengXian,
    MicrosoftYaHei,
}

impl UiFont {
    pub const ALL: [UiFont; 3] = [UiFont::System, UiFont::DengXian, UiFont::MicrosoftYaHei];

    pub fn label(self) -> &'static str {
        match self {
            UiFont::System => "系统界面字体",
            UiFont::DengXian => "等线",
            UiFont::MicrosoftYaHei => "微软雅黑",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TerminalFont {
    #[default]
    Consolas,
    CascadiaMono,
    CourierNew,
    LucidaConsole,
}

impl TerminalFont {
    pub const ALL: [TerminalFont; 4] = [
        TerminalFont::Consolas,
        TerminalFont::CascadiaMono,
        TerminalFont::CourierNew,
        TerminalFont::LucidaConsole,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TerminalFont::Consolas => "Consolas",
            TerminalFont::CascadiaMono => "Cascadia Mono",
            TerminalFont::CourierNew => "Courier New",
            TerminalFont::LucidaConsole => "Lucida Console",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomCommand {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub command: String,
}

impl CustomCommand {
    pub fn new(name: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            command: command.into(),
        }
    }
}

/// Permission mode for the embedded native agent kernel.
///
/// * `ReadOnly`: the agent may inspect the terminal and generate commands, but
///   rs-shell rejects every tool call that would write to or execute on the
///   terminal.
/// * `ReadOnlyCommand`: the agent may execute single-line commands that pass
///   the strict Rust read-only allowlist (`safety::check_readonly_command`) to
///   inspect status, troubleshoot, and prepare plans; non-read-only commands
///   and `terminal_type` are rejected.
/// * `ReadWrite`: the agent may request to write to or execute on the terminal;
///   every such request is paused until the human approves it in the UI (or
///   runs directly when `terminal_full_access` is explicitly enabled).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    #[default]
    ReadOnly,
    ReadOnlyCommand,
    ReadWrite,
}

impl AgentMode {
    pub fn is_read_write(self) -> bool {
        matches!(self, AgentMode::ReadWrite)
    }

    pub fn allows_readonly_execute(self) -> bool {
        matches!(self, AgentMode::ReadOnlyCommand)
    }

    pub fn allows_execute(self) -> bool {
        matches!(self, AgentMode::ReadOnlyCommand | AgentMode::ReadWrite)
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentMode::ReadOnly => "查看",
            AgentMode::ReadOnlyCommand => "只读命令",
            AgentMode::ReadWrite => "读写",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSettings {
    #[serde(default)]
    pub mode: AgentMode,
    /// Extra skills directory. The bundled skills are always loaded.
    #[serde(default)]
    pub skills_dir: String,
    /// Extra instructions appended to the native agent system prompt.
    #[serde(default)]
    pub extra_prompt: String,
    /// Let the agent call `terminal_read` to inspect the active terminal.
    #[serde(default = "default_read_terminal")]
    pub read_terminal: bool,
    /// Local-directory permission for the native Agent. WorkspaceWrite exposes
    /// `write_workspace_file`; writes stay confined to the active work_dir.
    /// There is deliberately no unrestricted local-disk mode.
    #[serde(default)]
    pub directory_permission: DirectoryPermission,
    /// 完全权限 terminal mode: commands are executed without a per-command
    /// approval popup. Explicitly opted in by the user; off by default.
    #[serde(default)]
    pub terminal_full_access: bool,
    /// Opt-in exit-code sentinel appended visibly to approved non-readonly
    /// SSH commands (`; printf '\n__RS_RC=%s\n' $?`). Default off.
    #[serde(default)]
    pub exit_code_sentinel: bool,
    /// Opt-in gate allowing the Agent to call `knowledge_search` against the
    /// local lexical knowledge index. Default off so excerpts are only shared
    /// after explicit user authorization.
    #[serde(default)]
    pub allow_knowledge_search: bool,
    /// When a selected Agent target terminal is deselected, switched away
    /// from, or closed, reset the model context so one server's state never
    /// pollutes actions on another (visible history is kept). Default on
    /// (historical behaviour); turning it off keeps the conversation context
    /// across target changes. This only affects context retention — target
    /// selection and per-command approval are enforced in Rust either way.
    #[serde(default = "default_clear_context_on_target_change")]
    pub clear_context_on_target_change: bool,
    /// Named capability bundles. A connector combines local skills with an
    /// optional local stdio MCP server command; selected connectors are
    /// persisted per conversation and applied when the Agent starts.
    #[serde(default)]
    pub connectors: Vec<Connector>,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            mode: AgentMode::ReadOnly,
            skills_dir: String::new(),
            extra_prompt: String::new(),
            read_terminal: true,
            directory_permission: DirectoryPermission::ReadOnly,
            terminal_full_access: false,
            exit_code_sentinel: false,
            allow_knowledge_search: false,
            clear_context_on_target_change: true,
            connectors: Vec::new(),
        }
    }
}

/// What a connector connects to. Legacy connectors (saved before API
/// connectors existed) have no `kind` field and deserialize as MCP, which
/// matches their historical behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorKind {
    #[default]
    Mcp,
    Api,
    Database,
}

impl ConnectorKind {
    pub fn label(self) -> &'static str {
        match self {
            ConnectorKind::Mcp => "MCP",
            ConnectorKind::Api => "API",
            ConnectorKind::Database => "数据库",
        }
    }
}

/// Database engines reachable through a read-only database connector.
/// Persisted snake_case; Doris speaks the MySQL wire protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DbKind {
    #[default]
    Mysql,
    #[serde(rename = "postgresql", alias = "postgres", alias = "pg")]
    Postgresql,
    Redis,
    Doris,
    Sqlite,
    Mongodb,
}

impl DbKind {
    pub const ALL: [DbKind; 6] = [
        DbKind::Mysql,
        DbKind::Postgresql,
        DbKind::Redis,
        DbKind::Doris,
        DbKind::Sqlite,
        DbKind::Mongodb,
    ];
    pub fn label(self) -> &'static str {
        match self {
            DbKind::Mysql => "MySQL",
            DbKind::Postgresql => "PostgreSQL",
            DbKind::Redis => "Redis",
            DbKind::Doris => "Doris",
            DbKind::Sqlite => "SQLite",
            DbKind::Mongodb => "MongoDB",
        }
    }
    pub fn default_port(self) -> u16 {
        match self {
            DbKind::Mysql => 3306,
            DbKind::Postgresql => 5432,
            DbKind::Redis => 6379,
            DbKind::Doris => 9030,
            DbKind::Sqlite => 0,
            DbKind::Mongodb => 27017,
        }
    }
    pub fn is_sql(self) -> bool {
        matches!(self, DbKind::Mysql | DbKind::Postgresql | DbKind::Doris | DbKind::Sqlite)
    }
}

/// Persisted database connector settings. The password is never stored
/// here: it lives in the platform-encrypted secret store (keyed by
/// connector id) or in the environment variable named by
/// `credential_env`. For SQLite, `database` holds the local file path
/// and host/port/username are unused.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DbConnectorConfig {
    #[serde(default)]
    pub db_kind: DbKind,
    #[serde(default = "default_db_host")]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub credential_env: String,
    #[serde(default = "default_api_timeout_secs")]
    pub timeout_secs: u64,
    /// Request TLS where the engine supports it (MySQL/PostgreSQL/Redis).
    #[serde(default)]
    pub tls: bool,
    /// Read-only guard, on by default: statement/command whitelists are
    /// enforced in Rust and only reads run. Turning it off allows write
    /// statements, but every write must still pass the per-item approval
    /// card (statement, target database, risk) before execution.
    #[serde(default = "default_with_skill")]
    pub read_only: bool,
}

fn default_db_host() -> String {
    "127.0.0.1".to_string()
}

impl Default for DbConnectorConfig {
    fn default() -> Self {
        Self {
            db_kind: DbKind::default(),
            host: default_db_host(),
            port: DbKind::default().default_port(),
            username: String::new(),
            database: String::new(),
            credential_env: String::new(),
            timeout_secs: default_api_timeout_secs(),
            tls: false,
            read_only: true,
        }
    }
}

impl DbConnectorConfig {
    pub fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.timeout_secs.clamp(1, 120))
    }
    pub fn effective_port(&self) -> u16 {
        if self.port == 0 { self.db_kind.default_port() } else { self.port }
    }
}

/// API connector services. All tools are read-only queries. Persisted as
/// snake_case (`cloud_native` / `prometheus` / `loki` / `tempo` /
/// `docker` / `github`); older configs without the newer variants keep
/// deserializing unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ApiServiceKind {
    /// Kubernetes API server (cloud-native platform API), read-only.
    #[default]
    CloudNative,
    Prometheus,
    Loki,
    Tempo,
    /// Docker Engine API, read-only (list/inspect/logs/info/images only).
    Docker,
    /// GitHub REST API, read-only. `rename_all` would spell this
    /// `git_hub`, so pin the persisted name to `github` (accepting the
    /// snake_case spelling as an alias for robustness).
    #[serde(rename = "github", alias = "git_hub")]
    GitHub,
}

impl ApiServiceKind {
    pub fn label(self) -> &'static str {
        match self {
            ApiServiceKind::CloudNative => "云原生 API（Kubernetes）",
            ApiServiceKind::Prometheus => "Prometheus 监控",
            ApiServiceKind::Loki => "Loki 日志",
            ApiServiceKind::Tempo => "Tempo 链路",
            ApiServiceKind::Docker => "Docker 容器",
            ApiServiceKind::GitHub => "GitHub 仓库",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            ApiServiceKind::CloudNative => "https://127.0.0.1:6443",
            ApiServiceKind::Prometheus => "http://127.0.0.1:9090",
            ApiServiceKind::Loki => "http://127.0.0.1:3100",
            ApiServiceKind::Tempo => "http://127.0.0.1:3200",
            ApiServiceKind::Docker => "http://127.0.0.1:2375",
            ApiServiceKind::GitHub => "https://api.github.com",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ApiAuthKind {
    #[default]
    None,
    Bearer,
    Basic,
}

/// Persisted API connector settings. The credential itself is never stored
/// here: it lives in the platform-encrypted secret store (keyed by connector
/// id) or in the environment variable named by `credential_env`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiConnectorConfig {
    #[serde(default)]
    pub service: ApiServiceKind,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub auth: ApiAuthKind,
    /// Basic-auth username (not a secret). Unused for other auth kinds.
    #[serde(default)]
    pub username: String,
    /// Name of an environment variable holding the token/password, as an
    /// alternative to the encrypted secret store. Empty = unused.
    #[serde(default)]
    pub credential_env: String,
    #[serde(default = "default_api_timeout_secs")]
    pub timeout_secs: u64,
    /// Default Kubernetes namespace for resource queries (empty = all /
    /// cluster-scoped where applicable). Unused by other services.
    #[serde(default)]
    pub namespace: String,
    /// Optional PEM CA bundle path for self-signed endpoints.
    #[serde(default)]
    pub ca_cert_path: String,
    /// Explicit opt-in to skip TLS certificate verification. Off by
    /// default; the UI labels the risk when enabling it.
    #[serde(default)]
    pub insecure_skip_verify: bool,
}

fn default_api_timeout_secs() -> u64 {
    30
}

impl Default for ApiConnectorConfig {
    fn default() -> Self {
        Self {
            service: ApiServiceKind::default(),
            base_url: ApiServiceKind::default().default_base_url().to_string(),
            auth: ApiAuthKind::None,
            username: String::new(),
            credential_env: String::new(),
            timeout_secs: default_api_timeout_secs(),
            namespace: String::new(),
            ca_cert_path: String::new(),
            insecure_skip_verify: false,
        }
    }
}

impl ApiConnectorConfig {
    pub fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.timeout_secs.clamp(1, 120))
    }
}

/// A user-defined connector: an MCP server, a read-only API service or a
/// read-only database, optionally combined with a set of confirmed skills.
/// The add flow picks `kind` (MCP / API / Database) and a separate
/// bind-skill toggle (`with_skill`); the historical four combinations
/// (MCP+Skill / MCP only / API+Skill / API only) map onto exactly this
/// pair, so old configs load unchanged. Legacy connectors deserialize as
/// MCP with skill binding shown (historical UI).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Connector {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub mcp_command: String,
    #[serde(default)]
    pub kind: ConnectorKind,
    /// Whether this connector binds skills. When false the settings UI does
    /// not show the skill-binding section at all and `skills` stays empty.
    #[serde(default = "default_with_skill")]
    pub with_skill: bool,
    #[serde(default)]
    pub api: ApiConnectorConfig,
    #[serde(default)]
    pub db: DbConnectorConfig,
}

fn default_with_skill() -> bool {
    true
}

impl Default for Connector {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            skills: Vec::new(),
            mcp_command: String::new(),
            kind: ConnectorKind::Mcp,
            with_skill: true,
            api: ApiConnectorConfig::default(),
            db: DbConnectorConfig::default(),
        }
    }
}

impl Connector {
    pub fn new_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Self::new_id(),
            name: name.into(),
            ..Self::default()
        }
    }

    /// Create a connector of the given add-flow combination.
    pub fn new_typed(name: impl Into<String>, kind: ConnectorKind, with_skill: bool) -> Self {
        Self {
            kind,
            with_skill,
            ..Self::new(name)
        }
    }

    pub fn is_api(&self) -> bool {
        self.kind == ConnectorKind::Api
    }

    pub fn is_database(&self) -> bool {
        self.kind == ConnectorKind::Database
    }

    /// Whether the skill-binding UI applies to this connector.
    pub fn shows_skill_binding(&self) -> bool {
        self.with_skill
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryPermission {
    /// Local file tools are read-only (read/ls/grep/find + artifacts output).
    #[default]
    ReadOnly,
    /// Allows writing/overwriting text files inside the current work_dir via
    /// the dedicated `write_workspace_file` tool (no arbitrary path writes).
    WorkspaceWrite,
    /// Allows local file reads/writes anywhere the current OS user can access.
    /// Enabled only by an explicit user choice; off by default.
    FullAccess,
}

impl DirectoryPermission {
    pub fn label(self) -> &'static str {
        match self {
            DirectoryPermission::ReadOnly => "仅可查看",
            DirectoryPermission::WorkspaceWrite => "工作区内修改",
            DirectoryPermission::FullAccess => "完全权限",
        }
    }

    pub fn is_workspace_write(self) -> bool {
        matches!(self, DirectoryPermission::WorkspaceWrite)
    }

    pub fn allows_write(self) -> bool {
        matches!(
            self,
            DirectoryPermission::WorkspaceWrite | DirectoryPermission::FullAccess
        )
    }

    pub fn is_full_access(self) -> bool {
        matches!(self, DirectoryPermission::FullAccess)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub version: u32,
    #[serde(default)]
    pub profiles: Vec<ServerProfile>,
    #[serde(default)]
    pub ai: AiSettings,
    /// Saved model providers. Each has its own endpoint, env-var name and
    /// curated model list; the active one is mirrored into `ai`.
    #[serde(default)]
    pub ai_providers: Vec<AiProvider>,
    #[serde(default)]
    pub active_ai_provider: String,
    #[serde(default)]
    pub ui: UiSettings,
    #[serde(default)]
    pub agent: AgentSettings,
    /// User-defined quick commands, executed only from an explicit click.
    #[serde(default)]
    pub commands: Vec<CustomCommand>,
    /// Persistent connection folders, slash-separated relative paths
    /// (e.g. `"生产环境/数据库"`). Empty folders are stored explicitly;
    /// folders implied by `ServerProfile.group` are also accepted.
    #[serde(default)]
    pub connection_folders: Vec<String>,
    /// SSH port-forwarding rules. Stored without any passwords or keys; the
    /// credentials always come from the live SSH session they reuse.
    #[serde(default)]
    pub tunnels: Vec<TunnelRule>,
    /// Command snippet library (fill-in only, never auto-executed).
    #[serde(default)]
    pub snippets: Vec<crate::snippets::Snippet>,
    /// Scheduled read-only inspection tasks.
    #[serde(default)]
    pub inspections: Vec<crate::inspection::InspectionTask>,
    /// Notification integration (off by default).
    #[serde(default)]
    pub notify: crate::notify::NotifySettings,
    /// Custom keybindings; empty = built-in defaults.
    #[serde(default)]
    pub keybindings: Vec<crate::keymap::KeyBinding>,
    /// Imported terminal colour palettes and the active one (by name).
    #[serde(default)]
    pub terminal_palettes: Vec<crate::theme_import::TerminalPalette>,
    #[serde(default)]
    pub active_terminal_palette: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            profiles: Vec::new(),
            ai: AiSettings::default(),
            ai_providers: Vec::new(),
            active_ai_provider: String::new(),
            ui: UiSettings::default(),
            agent: AgentSettings::default(),
            commands: Vec::new(),
            connection_folders: Vec::new(),
            tunnels: Vec::new(),
            snippets: Vec::new(),
            inspections: Vec::new(),
            notify: crate::notify::NotifySettings::default(),
            keybindings: Vec::new(),
            terminal_palettes: Vec::new(),
            active_terminal_palette: String::new(),
        }
    }
}

impl AppConfig {
    pub fn find(&self, id: &str) -> Option<&ServerProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut ServerProfile> {
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    pub fn load_or_default(path: &Path) -> Self {
        let mut config = std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppConfig>(&raw).ok())
            .unwrap_or_default();
        config.normalize();
        config
    }

    /// Keep old DeepSeek configurations usable: the previous preset used the
    /// retired `deepseek-chat` name and a `/v1` base URL. Official DeepSeek V4
    /// models are `deepseek-flash` (default) and `deepseek-v4-pro`.
    fn normalize(&mut self) {
        self.ai.context_window = self.ai.context_window.clamp(1024, MAX_CONTEXT_WINDOW);
        if !self.ai.is_deepseek() {
            self.normalize_ai_providers();
            return;
        }
        let model = self.ai.model.trim().to_ascii_lowercase();
        if model == "deepseek-chat" || model == "deepseek-reasoner" {
            self.ai.model = "deepseek-flash".to_string();
        }
        if self
            .ai
            .base_url
            .trim()
            .trim_end_matches('/')
            .eq_ignore_ascii_case("https://api.deepseek.com/v1")
        {
            self.ai.base_url = "https://api.deepseek.com".to_string();
        }
        self.normalize_ai_providers();
    }

    /// Migrate the legacy single-provider settings into the provider list and
    /// keep `ai` in sync with the active provider. Idempotent.
    fn normalize_ai_providers(&mut self) {
        if self.ai_providers.is_empty() {
            self.ai_providers
                .push(AiProvider::from_ai_settings(&self.ai));
        }
        for provider in &mut self.ai_providers {
            provider.id = provider.id.trim().to_string();
            provider.name = provider.name.trim().to_string();
            provider.base_url = provider.base_url.trim().to_string();
            provider.api_key_env = provider.api_key_env.trim().to_string();
            provider.model = provider.model.trim().to_string();
            if provider.name.is_empty() {
                let preset = if provider.preset.trim().is_empty() {
                    provider_preset_for_url(&provider.base_url).to_string()
                } else {
                    provider.preset.clone()
                };
                provider.name = provider_name_for_preset(&preset).to_string();
            }
            let mut models: Vec<String> = Vec::new();
            for model in &provider.models {
                let model = model.trim().to_string();
                if !model.is_empty() && !models.contains(&model) {
                    models.push(model);
                }
            }
            if !provider.model.is_empty() && !models.contains(&provider.model) {
                models.insert(0, provider.model.clone());
            }
            provider.models = models;
        }
        if self.active_ai_provider.trim().is_empty()
            || !self
                .ai_providers
                .iter()
                .any(|provider| provider.id == self.active_ai_provider)
        {
            self.active_ai_provider = self.ai_providers[0].id.clone();
        }
        // `ai` holds the authoritative live endpoint/model (settings save and
        // chat switching write both); fold it back into the active provider so
        // configs edited through the legacy single-provider fields also load.
        if let Some(active) = self
            .ai_providers
            .iter_mut()
            .find(|provider| provider.id == self.active_ai_provider)
        {
            active.base_url = self.ai.base_url.trim().to_string();
            active.model = self.ai.model.trim().to_string();
            active.api_key_env = self.ai.api_key_env.trim().to_string();
            let mut models = active.models.clone();
            if let Some(choices) = &self.ai.model_choices {
                for choice in choices {
                    let choice = choice.trim();
                    if !choice.is_empty() && !models.iter().any(|item| item == choice) {
                        models.push(choice.to_string());
                    }
                }
            }
            if !active.model.is_empty() && !models.iter().any(|item| item == &active.model) {
                models.insert(0, active.model.clone());
            }
            active.models = models;
        }
        self.apply_active_ai_provider();
    }

    /// Copy the active provider's endpoint/model choices into `ai`.
    pub fn apply_active_ai_provider(&mut self) {
        let Some(provider) = self
            .ai_providers
            .iter()
            .find(|provider| provider.id == self.active_ai_provider)
            .cloned()
        else {
            return;
        };
        self.ai.base_url = provider.base_url.clone();
        self.ai.api_key_env = provider.api_key_env.clone();
        self.ai.model = provider.model.clone();
        let models = provider.effective_models();
        self.ai.model_choices = if models.is_empty() {
            None
        } else {
            Some(models)
        };
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("无法创建配置目录 {}", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).with_context(|| format!("无法写入 {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("无法保存 {}", path.display()))?;
        Ok(())
    }
}

/// `%APPDATA%\rs-shell\config.json` on Windows, `~/.config/rs-shell/config.json`
/// elsewhere. Purely local. Existing configurations in the legacy uppercase
/// `RS-shell` directory are still found (see [`resolve_config_path`]) so users
/// on case-sensitive filesystems keep their data.
pub fn default_config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let override_dir = std::env::var("RS_SHELL_CONFIG_DIR").ok();
    resolve_config_path(&base, override_dir.as_deref())
}

/// Resolve the config file path from a base directory.
///
/// Order of precedence:
///   1. a non-empty `env_override` directory → `<dir>/config.json`
///   2. the preferred lowercase `<base>/rs-shell/config.json` when it exists
///   3. the legacy `<base>/RS-shell/config.json` when that exists (fallback so
///      existing users on case-sensitive filesystems keep their data)
///   4. `<base>/rs-shell/config.json` for fresh installs
///
/// This never merges or deletes anything: when both directories exist the
/// lowercase one wins and the legacy directory is left untouched.
fn resolve_config_path(base_dir: &Path, env_override: Option<&str>) -> PathBuf {
    if let Some(dir) = env_override {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("config.json");
        }
    }
    let new_path = base_dir.join("rs-shell").join("config.json");
    let legacy_path = base_dir.join("RS-shell").join("config.json");
    if new_path.exists() {
        new_path
    } else if legacy_path.exists() {
        legacy_path
    } else {
        new_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rs-shell-test-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn density_defaults_to_standard_for_old_and_unknown_configs() {
        // Old config without the field.
        let ui: UiSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(ui.density, UiDensity::Standard);
        // Hand-edited unknown value falls back instead of failing the load.
        let ui: UiSettings = serde_json::from_str(r#"{"density":"roomy"}"#).unwrap();
        assert_eq!(ui.density, UiDensity::Standard);
        let ui: UiSettings = serde_json::from_str(r#"{"density":"compact"}"#).unwrap();
        assert_eq!(ui.density, UiDensity::Compact);
        let raw = serde_json::to_string(&UiSettings::default()).unwrap();
        assert!(raw.contains(r#""density":"standard""#));
    }

    #[test]
    fn roundtrip_keeps_no_secrets() {
        let dir = tmp_dir("cfg");
        let path = dir.join("config.json");

        let mut cfg = AppConfig::default();
        let mut profile = ServerProfile::new("prod", "10.0.0.5", "root");
        profile.known_host_key = Some("SHA256:abc".into());
        cfg.profiles.push(profile);
        cfg.ai.model = "qwen2.5-coder:7b".into();
        cfg.save(&path).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("\"password\":"));
        assert!(!raw.contains("\"passphrase\":"));
        assert!(raw.contains("qwen2.5-coder:7b"));
        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.profiles.len(), 1);
        assert_eq!(loaded.profiles[0].endpoint(), "root@10.0.0.5");
        assert_eq!(loaded.ai.model, "qwen2.5-coder:7b");
        assert_eq!(
            loaded.profiles[0].known_host_key.as_deref(),
            Some("SHA256:abc")
        );
    }

    #[test]
    fn corrupt_config_falls_back_to_default() {
        let dir = tmp_dir("corrupt");
        let path = dir.join("config.json");
        std::fs::write(&path, "{ not json").unwrap();
        let cfg = AppConfig::load_or_default(&path);
        assert!(cfg.profiles.is_empty());
        assert_eq!(cfg.version, 1);
    }

    #[test]
    fn endpoint_is_normalized() {
        let mut ai = AiSettings::default();
        ai.base_url = "https://api.example.com/v1/".into();
        assert_eq!(ai.endpoint(), "https://api.example.com/v1/chat/completions");
        ai.base_url = "https://api.example.com/v1/chat/completions".into();
        assert_eq!(ai.endpoint(), "https://api.example.com/v1/chat/completions");
    }

    #[test]
    fn agent_defaults_to_read_only() {
        let dir = tmp_dir("agent");
        let path = dir.join("config.json");
        let cfg = AppConfig::default();
        assert_eq!(cfg.agent.mode, AgentMode::ReadOnly);
        cfg.save(&path).unwrap();
        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.agent.mode, AgentMode::ReadOnly);
        assert!(loaded.agent.skills_dir.is_empty());
    }

    #[test]
    fn validation_rejects_empty_fields() {
        let mut p = ServerProfile::new("", "host", "root");
        assert!(p.validate().is_err());
        p.name = "ok".into();
        assert!(p.validate().is_ok());
        p.port = 0;
        assert!(p.validate().is_err());
    }

    #[test]
    fn legacy_config_without_new_ui_fields_still_loads() {
        let dir = tmp_dir("legacy");
        let path = dir.join("config.json");
        let raw = r#"{
            "version": 1,
            "profiles": [
                {"id":"p1","name":"old","host":"1.2.3.4","port":22,"username":"root"}
            ],
            "ai": {"enabled":false,"base_url":"http://example.invalid/v1","model":"m","temperature":0.0,"api_key_env":"K"},
            "ui": {"font_size":14.0,"scrollback":1000,"show_ai_panel":false,"ai_panel_width":380.0},
            "agent": {"mode":"read_only"}
        }"#;
        std::fs::write(&path, raw).unwrap();
        let cfg = AppConfig::load_or_default(&path);
        assert_eq!(cfg.profiles.len(), 1);
        assert_eq!(cfg.profiles[0].last_connected_at, 0);
        assert_eq!(cfg.ui.connections_width, 236.0);
        assert_eq!(cfg.ui.ai_panel_width, 380.0);
        assert_eq!(cfg.ai.model, "m");
    }

    #[test]
    fn appearance_preferences_and_commands_roundtrip() {
        let dir = tmp_dir("appearance");
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.ui.theme = ThemeMode::Light;
        cfg.ui.ui_font_size = 14.0;
        cfg.ui.ui_font = UiFont::MicrosoftYaHei;
        cfg.ui.terminal_font = TerminalFont::CascadiaMono;
        cfg.ui.backgrounds = vec!["C:/wallpapers/a.png".into(), "C:/wallpapers/b.jpg".into()];
        cfg.ui.background_index = 1;
        cfg.ui.background_opacity = 0.65;
        cfg.ui.background_fit = BackgroundFit::Contain;
        cfg.ui.sftp_dock_open = false;
        cfg.ui.sftp_dock_height = 330.0;
        cfg.ui.show_perf_rail = false;
        cfg.ui.perf_rail_width = 270.0;
        cfg.ui.connection_manager_height = 640.0;
        cfg.ai.deepseek_thinking = ReasoningEffort::Off;
        cfg.commands.push(CustomCommand::new("磁盘占用", "df -hT"));
        cfg.connection_folders.push("生产环境/数据库".to_string());
        cfg.save(&path).unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.ui.theme, ThemeMode::Light);
        assert_eq!(loaded.ui.ui_font_size, 14.0);
        assert_eq!(loaded.ui.ui_font, UiFont::MicrosoftYaHei);
        assert_eq!(loaded.ui.terminal_font, TerminalFont::CascadiaMono);
        assert_eq!(loaded.ui.active_background(), Some("C:/wallpapers/b.jpg"));
        assert!((loaded.ui.background_opacity - 0.65).abs() < 0.001);
        assert_eq!(loaded.ui.background_fit, BackgroundFit::Contain);
        assert!(!loaded.ui.sftp_dock_open);
        assert!((loaded.ui.sftp_dock_height - 330.0).abs() < 0.001);
        assert!(!loaded.ui.show_perf_rail);
        assert!((loaded.ui.perf_rail_width - 270.0).abs() < 0.001);
        assert!((loaded.ui.connection_manager_height - 640.0).abs() < 0.001);
        assert_eq!(loaded.commands.len(), 1);
        assert_eq!(loaded.commands[0].command, "df -hT");
        assert_eq!(loaded.connection_folders, vec!["生产环境/数据库"]);
        assert!(loaded.ui.download_dir_or_default().ends_with("rs-shell"));
        assert_eq!(loaded.ai.deepseek_thinking, ReasoningEffort::Off);
    }

    #[test]
    fn legacy_deepseek_model_names_are_migrated_to_current_models() {
        let dir = tmp_dir("deepseek");
        let path = dir.join("config.json");
        let raw = r#"{
            "version": 1,
            "ai": {"enabled":true,"base_url":"https://api.deepseek.com/v1","model":"deepseek-chat","temperature":0.2,"api_key_env":"RS_SHELL_AI_KEY"}
        }"#;
        std::fs::write(&path, raw).unwrap();
        let mut cfg = AppConfig::load_or_default(&path);
        assert!(cfg.ai.is_deepseek());
        assert_eq!(cfg.ai.model, "deepseek-flash");
        assert_eq!(cfg.ai.base_url, "https://api.deepseek.com");
        assert_eq!(
            cfg.ai.deepseek_thinking,
            ReasoningEffort::High,
            "missing field defaults to thinking enabled"
        );
        assert_eq!(
            cfg.ai.context_window, 32_768,
            "missing context window defaults to 32K"
        );
        cfg.ai.model = "deepseek-v4-pro".into();
        cfg.ai.context_window = 65_536;
        cfg.save(&path).unwrap();
        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.ai.model, "deepseek-v4-pro");
        assert_eq!(loaded.ai.context_window, 65_536);
        assert_eq!(
            loaded.ai.endpoint(),
            "https://api.deepseek.com/chat/completions"
        );
    }

    #[test]
    fn ai_providers_migrate_from_legacy_and_switch_active() {
        let mut cfg = AppConfig::default();
        cfg.ai.base_url = "https://api.deepseek.com".into();
        cfg.ai.model = "deepseek-flash".into();
        cfg.ai.model_choices = Some(vec!["deepseek-flash".into(), "deepseek-v4-pro".into()]);
        cfg.normalize();
        assert_eq!(cfg.ai_providers.len(), 1);
        assert_eq!(cfg.active_ai_provider, "default");
        assert_eq!(cfg.ai_providers[0].name, "DeepSeek");
        assert_eq!(cfg.ai_providers[0].preset, "deepseek");
        assert_eq!(
            cfg.ai_providers[0].models,
            vec!["deepseek-flash", "deepseek-v4-pro"]
        );
        assert_eq!(cfg.ai_providers[0].model, "deepseek-flash");

        cfg.ai_providers.push(AiProvider {
            id: "glm".into(),
            name: "GLM / 智谱".into(),
            preset: "glm".into(),
            base_url: "https://open.bigmodel.cn/api/paas/v4".into(),
            api_key_env: "ZHIPU_API_KEY".into(),
            models: vec!["glm-4.6".into()],
            model: "glm-4.6".into(),
        });
        cfg.active_ai_provider = "glm".into();
        cfg.apply_active_ai_provider();
        assert_eq!(cfg.ai.base_url, "https://open.bigmodel.cn/api/paas/v4");
        assert_eq!(cfg.ai.model, "glm-4.6");
        assert_eq!(cfg.ai.api_key_env, "ZHIPU_API_KEY");
        assert_eq!(
            cfg.ai.model_choices.as_deref(),
            Some(&["glm-4.6".to_string()][..])
        );

        // Round-trip keeps every provider, not only the active one.
        let json = serde_json::to_string(&cfg).unwrap();
        let loaded: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.ai_providers.len(), 2);
        assert_eq!(loaded.active_ai_provider, "glm");
        assert_eq!(loaded.ai.model, "glm-4.6");
        assert_eq!(loaded.ai_providers[0].base_url, "https://api.deepseek.com");
    }

    #[test]
    fn provider_effective_models_include_current_model_once() {
        let provider = AiProvider {
            id: "p".into(),
            name: "P".into(),
            preset: "custom".into(),
            base_url: "https://example.test/v1".into(),
            api_key_env: "KEY".into(),
            models: vec!["a".into(), "a".into(), "  ".into()],
            model: "b".into(),
        };
        // The provider's current model comes first, then the rest once each.
        assert_eq!(provider.effective_models(), vec!["b", "a"]);
    }

    #[test]
    fn reasoning_effort_accepts_legacy_bool_and_low_high_max() {
        use serde_json::from_str;
        assert_eq!(
            from_str::<ReasoningEffort>("true").unwrap(),
            ReasoningEffort::High
        );
        assert_eq!(
            from_str::<ReasoningEffort>("false").unwrap(),
            ReasoningEffort::Off
        );
        assert_eq!(
            from_str::<ReasoningEffort>("\"low\"").unwrap(),
            ReasoningEffort::Low
        );
        assert_eq!(
            from_str::<ReasoningEffort>("\"high\"").unwrap(),
            ReasoningEffort::High
        );
        assert_eq!(
            from_str::<ReasoningEffort>("\"max\"").unwrap(),
            ReasoningEffort::Max
        );
        assert_eq!(ReasoningEffort::Low.api_value(), Some("low"));
        assert_eq!(ReasoningEffort::High.api_value(), Some("high"));
        assert_eq!(ReasoningEffort::Max.api_value(), Some("max"));
        assert_eq!(ReasoningEffort::Off.api_value(), None);
    }

    #[test]
    fn tunnel_rules_validate_local_remote_and_dynamic() {
        let profile_id = "profile-1";
        let mut local = TunnelRule::new(profile_id, TunnelKind::Local);
        local.bind_port = 8080;
        local.target_host = "db.internal".into();
        local.target_port = 5432;
        assert!(local.validate().is_ok());
        assert_eq!(local.display_name(), "127.0.0.1:8080");
        assert_eq!(
            local.route_summary(),
            "本地 127.0.0.1:8080  →  db.internal:5432"
        );

        let mut remote = TunnelRule::new(profile_id, TunnelKind::Remote);
        remote.bind_host = "0.0.0.0".into();
        remote.bind_port = 9000;
        remote.target_host = "127.0.0.1".into();
        remote.target_port = 3000;
        assert!(remote.validate().is_ok());
        assert!(remote.route_summary().starts_with("远端 0.0.0.0:9000"));

        let mut dynamic = TunnelRule::new(profile_id, TunnelKind::Dynamic);
        dynamic.bind_port = 1080;
        assert!(dynamic.validate().is_ok());
        assert!(dynamic.target_host.is_empty());
        dynamic.bind_port = 0;
        assert!(dynamic.validate().is_err());
    }

    #[test]
    fn tunnel_rules_roundtrip_and_old_configs_default_to_empty() {
        let old: AppConfig = serde_json::from_str("{\"version\":1}").unwrap();
        assert!(old.tunnels.is_empty());
        let mut cfg = AppConfig::default();
        let mut rule = TunnelRule::new("profile-1", TunnelKind::Local);
        rule.name = "内网数据库".into();
        rule.bind_port = 5433;
        rule.target_host = "10.0.0.9".into();
        rule.target_port = 5432;
        rule.auto_start = true;
        cfg.tunnels.push(rule);
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"tunnels\""));
        let loaded: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.tunnels.len(), 1);
        assert_eq!(loaded.tunnels[0].name, "内网数据库");
        assert_eq!(loaded.tunnels[0].kind, TunnelKind::Local);
        assert!(loaded.tunnels[0].auto_start);
    }

    #[test]
    fn ui_language_defaults_to_chinese() {
        assert_eq!(UiLanguage::default(), UiLanguage::ZhCn);
        let cfg = AppConfig::default();
        assert_eq!(cfg.ui.language, UiLanguage::ZhCn);
        assert!(cfg.ui.hidden_skills.is_empty());
    }

    #[test]
    fn ui_language_parses_aliases_and_falls_back_to_chinese() {
        use serde_json::from_str;
        assert_eq!(
            from_str::<UiLanguage>("\"zh-CN\"").unwrap(),
            UiLanguage::ZhCn
        );
        assert_eq!(from_str::<UiLanguage>("\"zh\"").unwrap(), UiLanguage::ZhCn);
        assert_eq!(
            from_str::<UiLanguage>("\"ZH_cn\"").unwrap(),
            UiLanguage::ZhCn
        );
        assert_eq!(from_str::<UiLanguage>("\"en-US\"").unwrap(), UiLanguage::En);
        assert_eq!(from_str::<UiLanguage>("\"en\"").unwrap(), UiLanguage::En);
        assert_eq!(from_str::<UiLanguage>("\"EN_US\"").unwrap(), UiLanguage::En);
        // Unknown or malformed values never fail; they fall back to Chinese.
        assert_eq!(
            from_str::<UiLanguage>("\"klingon\"").unwrap(),
            UiLanguage::ZhCn
        );
        assert_eq!(from_str::<UiLanguage>("123").unwrap(), UiLanguage::ZhCn);
        assert_eq!(from_str::<UiLanguage>("null").unwrap(), UiLanguage::ZhCn);
        assert_eq!(from_str::<UiLanguage>("true").unwrap(), UiLanguage::ZhCn);
        // Serialization writes the canonical codes.
        assert_eq!(
            serde_json::to_string(&UiLanguage::ZhCn).unwrap(),
            "\"zh-CN\""
        );
        assert_eq!(serde_json::to_string(&UiLanguage::En).unwrap(), "\"en-US\"");
    }

    #[test]
    fn ui_language_and_hidden_skills_roundtrip() {
        let dir = tmp_dir("i18n");
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.ui.language = UiLanguage::En;
        cfg.ui.hidden_skills.insert("dangerous-skill".to_string());
        cfg.ui.hidden_skills.insert("alpha".to_string());
        cfg.save(&path).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"en-US\""));

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.ui.language, UiLanguage::En);
        assert_eq!(loaded.ui.hidden_skills.len(), 2);
        assert!(loaded.ui.hidden_skills.contains("dangerous-skill"));
        assert!(loaded.ui.hidden_skills.contains("alpha"));
        // BTreeSet keeps names in sorted order.
        let ordered: Vec<&str> = loaded.ui.hidden_skills.iter().map(String::as_str).collect();
        assert_eq!(ordered, vec!["alpha", "dangerous-skill"]);
    }

    #[test]
    fn old_config_without_language_or_hidden_skills_defaults() {
        let dir = tmp_dir("i18n-legacy");
        let path = dir.join("config.json");
        let raw = r#"{"version":1,"ui":{"font_size":14.0}}"#;
        std::fs::write(&path, raw).unwrap();
        let cfg = AppConfig::load_or_default(&path);
        assert_eq!(cfg.ui.language, UiLanguage::ZhCn);
        assert!(cfg.ui.hidden_skills.is_empty());
        assert!((cfg.ui.font_size - 14.0).abs() < 0.001);
    }

    #[test]
    fn unknown_language_does_not_drop_the_rest_of_the_config() {
        let dir = tmp_dir("i18n-unknown");
        let path = dir.join("config.json");
        let raw = r#"{
            "version": 1,
            "profiles": [{"id":"p1","name":"prod","host":"10.0.0.1","port":22,"username":"root"}],
            "ui": {"language":"esperanto","hidden_skills":["a","b"]}
        }"#;
        std::fs::write(&path, raw).unwrap();
        let cfg = AppConfig::load_or_default(&path);
        // Unknown language falls back to Chinese but the rest is preserved.
        assert_eq!(cfg.ui.language, UiLanguage::ZhCn);
        assert_eq!(cfg.profiles.len(), 1);
        assert_eq!(cfg.profiles[0].host, "10.0.0.1");
        assert_eq!(cfg.ui.hidden_skills.len(), 2);
    }

    /// True when creating `x` does not make `X` visible, i.e. the filesystem
    /// distinguishes case (Linux) rather than folding it (Windows/macOS).
    fn filesystem_is_case_sensitive(base: &Path) -> bool {
        let probe = base.join("case-probe");
        let _ = std::fs::create_dir_all(probe.join("x"));
        let sensitive = !probe.join("X").exists();
        let _ = std::fs::remove_dir_all(&probe);
        sensitive
    }

    #[test]
    fn default_download_dir_is_lowercase() {
        let dir = default_download_dir();
        assert!(dir.ends_with("rs-shell"));
        if let Some(desktop) = dirs::desktop_dir() {
            assert_eq!(dir, desktop.join("rs-shell"));
        }
    }

    #[test]
    fn config_path_prefers_lowercase_and_env_override() {
        let dir = tmp_dir("cfgpath-new");

        // Fresh install: no config anywhere → lowercase path.
        assert_eq!(
            resolve_config_path(&dir, None),
            dir.join("rs-shell").join("config.json")
        );

        // Environment override always wins, regardless of on-disk state.
        let env = dir.join("portable");
        assert_eq!(
            resolve_config_path(&dir, Some(env.to_str().unwrap())),
            env.join("config.json")
        );
        // A blank override is ignored and falls through to the default.
        assert_eq!(
            resolve_config_path(&dir, Some("   ")),
            dir.join("rs-shell").join("config.json")
        );
    }

    #[test]
    fn config_path_falls_back_to_legacy_uppercase_dir() {
        let dir = tmp_dir("cfgpath-legacy");
        let case_sensitive = filesystem_is_case_sensitive(&dir);

        if case_sensitive {
            // Only the legacy uppercase directory exists → fall back to it.
            let legacy = dir.join("RS-shell");
            std::fs::create_dir_all(&legacy).unwrap();
            std::fs::write(legacy.join("config.json"), "{}").unwrap();
            assert_eq!(resolve_config_path(&dir, None), legacy.join("config.json"));

            // Both exist → lowercase wins, legacy data is never deleted.
            let new = dir.join("rs-shell");
            std::fs::create_dir_all(&new).unwrap();
            std::fs::write(new.join("config.json"), "{}").unwrap();
            assert_eq!(resolve_config_path(&dir, None), new.join("config.json"));
            assert!(
                legacy.join("config.json").exists(),
                "legacy data must survive"
            );
        } else {
            // Case-insensitive filesystem: `rs-shell` and `RS-shell` are the
            // same directory, so the fallback is a no-op and no data can be
            // lost. Still, the resolved path must point at the config file.
            let legacy = dir.join("RS-shell");
            std::fs::create_dir_all(&legacy).unwrap();
            std::fs::write(legacy.join("config.json"), "{}").unwrap();
            let resolved = resolve_config_path(&dir, None);
            assert!(resolved.exists());
            assert_eq!(resolved, dir.join("rs-shell").join("config.json"));
        }
    }

    #[test]
    fn connectors_roundtrip_and_old_configs_default_to_none() {
        let legacy: AgentSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.connectors.is_empty());
        // Old configs predate the switch: default keeps historical
        // context-clearing behaviour.
        assert!(legacy.clear_context_on_target_change);
        assert!(AgentSettings::default().clear_context_on_target_change);

        let mut agent = AgentSettings::default();
        agent.connectors.push(Connector {
            id: "files".into(),
            name: "文件系统".into(),
            description: "读取工作区文件".into(),
            skills: vec!["logs".into(), "release".into()],
            mcp_command: "npx -y @modelcontextprotocol/server-filesystem C:\\data".into(),
            ..Connector::default()
        });
        let encoded = serde_json::to_string(&agent).unwrap();
        let decoded: AgentSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.connectors, agent.connectors);
        assert_eq!(decoded.connectors[0].skills, ["logs", "release"]);
        assert_eq!(
            decoded.connectors[0].mcp_command,
            agent.connectors[0].mcp_command
        );
    }

    #[test]
    fn legacy_connector_json_defaults_to_mcp_with_skill_binding() {
        // Saved before connector kinds existed: no kind/with_skill/api.
        let legacy: Connector = serde_json::from_str(
            r#"{"id":"a","name":"旧连接器","skills":["logs"],"mcp_command":"npx srv"}"#,
        )
        .unwrap();
        assert_eq!(legacy.kind, ConnectorKind::Mcp);
        assert!(legacy.with_skill);
        assert!(legacy.shows_skill_binding());
        assert_eq!(legacy.api.timeout_secs, 30);

        // The four add-flow combinations roundtrip.
        for (kind, with_skill) in [
            (ConnectorKind::Mcp, true),
            (ConnectorKind::Mcp, false),
            (ConnectorKind::Api, true),
            (ConnectorKind::Api, false),
        ] {
            let mut connector = Connector::new_typed("x", kind, with_skill);
            connector.api.service = ApiServiceKind::Prometheus;
            connector.api.base_url = "http://127.0.0.1:9090".into();
            connector.api.auth = ApiAuthKind::Bearer;
            let decoded: Connector =
                serde_json::from_str(&serde_json::to_string(&connector).unwrap()).unwrap();
            assert_eq!(decoded, connector);
            assert_eq!(decoded.shows_skill_binding(), with_skill);
        }
    }

    #[test]
    fn api_service_kind_serde_names_are_stable() {
        // Existing persisted names must not change; new services follow
        // snake_case, with GitHub pinned to "github" (not "git_hub").
        for (kind, name) in [
            (ApiServiceKind::CloudNative, "\"cloud_native\""),
            (ApiServiceKind::Prometheus, "\"prometheus\""),
            (ApiServiceKind::Loki, "\"loki\""),
            (ApiServiceKind::Tempo, "\"tempo\""),
            (ApiServiceKind::Docker, "\"docker\""),
            (ApiServiceKind::GitHub, "\"github\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), name);
            assert_eq!(serde_json::from_str::<ApiServiceKind>(name).unwrap(), kind);
        }
        assert_eq!(
            serde_json::from_str::<ApiServiceKind>("\"git_hub\"").unwrap(),
            ApiServiceKind::GitHub
        );
        assert_eq!(
            ApiServiceKind::Docker.default_base_url(),
            "http://127.0.0.1:2375"
        );
        assert_eq!(
            ApiServiceKind::GitHub.default_base_url(),
            "https://api.github.com"
        );
    }
}
