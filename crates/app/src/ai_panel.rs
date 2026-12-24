use crate::i18n::{self, RichText};
use crate::theme;
use crate::widgets::{self, Btn};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Margin, Pos2, Rect, Rounding, Stroke, Ui, Vec2,
};
use rs_shell_core::agent::AgentEvent;
use rs_shell_core::config::{AgentMode, DirectoryPermission, ReasoningEffort, UiLanguage};
use rs_shell_core::safety::{extract_commands, Risk};
use rs_shell_core::skills::SkillInfo;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Context-budget presets offered both in the composer quick menu and in
/// Settings → 模型与上下文. Custom values can still be typed in Settings.
pub const CONTEXT_WINDOW_PRESETS: &[(&str, u32)] = &[
    ("32K", 32_768),
    ("128K", 131_072),
    ("1M", 1_048_576),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ToolApproval {
    Pending,
    Approved,
    Denied,
    Cancelled,
}

impl ToolApproval {
    pub fn label(self) -> &'static str {
        match self {
            ToolApproval::Pending => "等待审批",
            ToolApproval::Approved => "已批准",
            ToolApproval::Denied => "已拒绝",
            ToolApproval::Cancelled => "已取消",
        }
    }
}

/// How much of the SSH terminal the Agent may access. Mapping to the two
/// persisted knobs (`mode`, `read_terminal`, `terminal_full_access`) stays in
/// Rust. The default modes still require approval for every executable command;
/// the explicit opt-in Full mode skips the per-command popup.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TerminalPermission {
    Blocked,
    Observe,
    ReadOnlyCommand,
    AskEach,
    Full,
}

impl TerminalPermission {
    pub fn label(self) -> &'static str {
        match self {
            TerminalPermission::Blocked => "禁止访问",
            TerminalPermission::Observe => "仅查看",
            TerminalPermission::ReadOnlyCommand => "只读命令",
            TerminalPermission::AskEach => "逐条审批",
            TerminalPermission::Full => "完全权限",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            TerminalPermission::Blocked => {
                "不读取终端屏幕，也不能执行或输入命令。"
            }
            TerminalPermission::Observe => {
                "可读取终端屏幕输出，不能执行或输入命令。"
            }
            TerminalPermission::ReadOnlyCommand => {
                "可读取终端并直接执行通过安全校验的单行只读检查命令（用于总结现状、排查问题、准备方案；写操作、串联、重定向和危险命令一律拒绝，且仍记入审批记录）。"
            }
            TerminalPermission::AskEach => {
                "可读取终端并请求执行或输入命令；每条都需你在弹窗中确认。"
            }
            TerminalPermission::Full => {
                "可直接执行或输入终端命令，不再逐条确认。仅在可信任务中开启；可随时切回逐条审批。"
            }
        }
    }

    pub fn from_config(mode: AgentMode, read_terminal: bool, full_access: bool) -> Self {
        if full_access {
            TerminalPermission::Full
        } else if mode == AgentMode::ReadWrite {
            TerminalPermission::AskEach
        } else if mode == AgentMode::ReadOnlyCommand {
            TerminalPermission::ReadOnlyCommand
        } else if read_terminal {
            TerminalPermission::Observe
        } else {
            TerminalPermission::Blocked
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComposerMenu {
    Directory,
    Terminal,
    Model,
}

/// How a message typed while the Agent is busy is delivered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BusySend {
    /// Stop the running turn, then send the message immediately.
    Interrupt,
    /// Leave the running turn alone; send after it settles.
    Queue,
}

/// One item in the AI header's multi-select target-terminal picker.
#[derive(Clone)]
pub struct TerminalTargetChoice {
    pub term_id: String,
    pub title: String,
    pub endpoint: String,
    pub selected: bool,
    pub available: bool,
}

pub enum AgentStatus {
    NotStarted,
    Ready,
    Disabled,
    Failed(String),
}

impl AgentStatus {
    pub fn label(&self) -> &'static str {
        match self {
            AgentStatus::NotStarted => "未启动",
            AgentStatus::Ready => "就绪",
            AgentStatus::Disabled => "已关闭",
            AgentStatus::Failed(_) => "启动失败",
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self, AgentStatus::Ready)
    }
}

pub enum AiAction {
    Send(String),
    /// Deliver a message into the running turn: the Agent stops the current
    /// output / pending tool wait, receives the message, and continues the
    /// same task.
    Steer(String, Vec<AiReference>),
    /// A message was queued behind the running turn (feedback only).
    Queue,
    RemoveQueued(usize),
    Abort,
    Hide,
    SetDirectoryPermission(DirectoryPermission),
    SetTerminalPermission(TerminalPermission),
    SetTerminalTargets(Vec<String>),
    ContinueReadonlyReview,
    SelectModel(String),
    SetContextWindow(u32),
    SetReasoningEffort(ReasoningEffort),
    OpenSettings,
    Restart,
    Copy(String),
    InsertCompose(String),
    AddCustomCommand(String),
    OpenSkills,
    RemoveReference(usize),
    ClearReferences,
    OpenConversationReference,
    CopyConversationId,
    SetConversationArchived(bool),
}

/// A user message waiting to be sent after the running turn ends.
#[derive(Clone)]
pub struct QueuedPrompt {
    pub text: String,
    pub references: Vec<AiReference>,
}

/// A piece of terminal output the user attached to the next chat prompt.
#[derive(Clone, Serialize, Deserialize)]
pub struct AiReference {
    pub title: String,
    pub text: String,
    pub lines: usize,
    pub chars: usize,
}

impl AiReference {
    pub fn terminal_selection(text: String) -> Self {
        Self {
            title: "终端选区".into(),
            lines: text.lines().count().max(1),
            chars: text.chars().count(),
            text,
        }
    }

    pub fn preview(&self) -> String {
        let line = self
            .text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        truncate_chars(line, 64)
    }
}

pub struct SelectionPopup {
    pub selection: String,
    pub title: String,
    pub lines: usize,
    pub chars: usize,
    pub pos: Pos2,
    pub tab_id: u64,
    pub just_opened: bool,
}

impl SelectionPopup {
    pub fn preview(&self) -> String {
        let line = self
            .selection
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        truncate_chars(line, 68)
    }
}

#[derive(Clone, Copy, Default)]
struct ContextUsage {
    prompt_tokens: usize,
    completion_tokens: usize,
    total_tokens: usize,
}

pub enum AgentItem {
    User {
        text: String,
        references: Vec<AiReference>,
    },
    Assistant {
        text: String,
        thinking: String,
        streaming: bool,
        error: bool,
        round: usize,
        tools_used: usize,
    },
    Tool {
        id: String,
        name: String,
        args: Value,
        output: Option<String>,
        is_error: bool,
        running: bool,
        approval: Option<ToolApproval>,
        started: Instant,
        elapsed: Option<Duration>,
    },
    Notice(String),
}

pub struct AiPanel {
    pub input: String,
    pub references: Vec<AiReference>,
    /// Messages the user submitted while a turn was running. The composer
    /// queues them; the App sends the front item once the turn settles.
    pub queued: Vec<QueuedPrompt>,
    pub input_focus_pending: bool,
    pub items: Vec<AgentItem>,
    pub busy: bool,
    pub mode: AgentMode,
    pub status: AgentStatus,
    pub model: String,
    pub skills: Vec<SkillInfo>,
    pub status_line: Option<String>,
    pub conversation_id: String,
    pub conversation_archived: bool,
    /// Context budget shown by the usage ring (from settings, not tokenizer).
    pub context_window: usize,
    /// Snapshot of the host settings used by the composer permission menus.
    pub directory_permission: DirectoryPermission,
    pub terminal_permission: TerminalPermission,
    /// Quick model choices for the current provider and DeepSeek reasoning
    /// toggle. Filled by the host app immediately before `draw`.
    pub model_choices: Vec<String>,
    pub terminal_targets: Vec<TerminalTargetChoice>,
    pub deepseek: bool,
    pub deepseek_thinking: ReasoningEffort,
    composer_menu: Option<ComposerMenu>,
    /// Latest provider-reported prompt+completion usage for the current
    /// in-memory session. Cleared on chat/session reset and on new user input
    /// so the UI can fall back to a marked local estimate until the next
    /// completion reports usage.
    last_usage: Option<ContextUsage>,
    compaction_notice_index: Option<usize>,
    compaction_before_tokens: Option<usize>,
    post_compaction_tokens: Option<usize>,
    assistant_index: Option<usize>,
    round: usize,
    tools_used: usize,
    /// Fingerprint of the transcript last painted. A different fingerprint
    /// means new output arrived, so the conversation scrolls to the newest row.
    scroll_fingerprint: Option<u64>,
}

impl Default for AiPanel {
    fn default() -> Self {
        Self {
            input: String::new(),
            references: Vec::new(),
            queued: Vec::new(),
            input_focus_pending: false,
            items: Vec::new(),
            busy: false,
            mode: AgentMode::ReadOnly,
            status: AgentStatus::NotStarted,
            model: String::new(),
            skills: Vec::new(),
            status_line: None,
            conversation_id: String::new(),
            conversation_archived: false,
            context_window: 32_768,
            directory_permission: DirectoryPermission::ReadOnly,
            terminal_permission: TerminalPermission::Observe,
            model_choices: Vec::new(),
            terminal_targets: Vec::new(),
            deepseek: false,
        deepseek_thinking: ReasoningEffort::High,
            composer_menu: None,
            last_usage: None,
            compaction_notice_index: None,
            compaction_before_tokens: None,
            post_compaction_tokens: None,
            assistant_index: None,
            round: 0,
            tools_used: 0,
            scroll_fingerprint: None,
        }
    }
}

impl AiPanel {
    pub fn new(mode: AgentMode) -> Self {
        Self {
            mode,
            ..Default::default()
        }
    }

    pub fn reset_chat(&mut self) {
        self.items.clear();
        self.busy = false;
        self.status_line = None;
        self.assistant_index = None;
        self.compaction_notice_index = None;
        self.compaction_before_tokens = None;
        self.post_compaction_tokens = None;
        self.round = 0;
        self.tools_used = 0;
        self.references.clear();
        self.queued.clear();
        self.input_focus_pending = false;
        self.last_usage = None;
        self.scroll_fingerprint = None;
    }

    pub fn reset_stream_state(&mut self) {
        self.busy = false;
        self.status_line = None;
        self.assistant_index = None;
    }

    /// Move a queued prompt back into the composer so the user can edit it
    /// and send or queue it again.
    fn edit_queued(&mut self, index: usize) {
        if index >= self.queued.len() {
            return;
        }
        let item = self.queued.remove(index);
        self.input = item.text;
        self.references = item.references;
        self.input_focus_pending = true;
    }

    pub fn invalidate_usage(&mut self) {
        self.last_usage = None;
        self.post_compaction_tokens = None;
    }

    /// Replace the in-conversation "正在压缩上下文" banner once the worker
    /// reports success/failure. Falls back to appending if the original item
    /// was already removed (for example by a chat reset).
    fn replace_compaction_notice(&mut self, text: String) {
        if let Some(index) = self.compaction_notice_index.take() {
            if let Some(AgentItem::Notice(notice)) = self.items.get_mut(index) {
                *notice = text;
                return;
            }
        }
        self.items.push(AgentItem::Notice(text));
    }

    /// Returns `(used_tokens, is_provider_reported)`. When an endpoint doesn't
    /// include `usage`, estimate from visible text with a fixed prompt/tool
    /// overhead. The UI always marks this fallback as approximate.
    pub fn context_used_tokens(&self) -> (usize, bool) {
        if let Some(usage) = self.last_usage {
            let used = usage
                .total_tokens
                .max(usage.prompt_tokens.saturating_add(usage.completion_tokens));
            if used > 0 {
                return (used, true);
            }
        }
        if let Some(tokens) = self.post_compaction_tokens {
            return (tokens, false);
        }
        (self.estimate_context_tokens(), false)
    }

    fn estimate_context_tokens(&self) -> usize {
        // Tool definitions + native system prompt are not visible in the
        // transcript, so include a small fixed allowance.
        let mut tokens = 800usize;
        for item in &self.items {
            match item {
                AgentItem::User { text, references } => {
                    tokens += estimate_text_tokens(text);
                    for reference in references {
                        tokens += estimate_text_tokens(&reference.title);
                        tokens += estimate_text_tokens(&reference.text);
                    }
                }
                AgentItem::Assistant { text, thinking, .. } => {
                    tokens += estimate_text_tokens(text);
                    tokens += estimate_text_tokens(thinking);
                }
                AgentItem::Tool {
                    name, args, output, ..
                } => {
                    tokens += estimate_text_tokens(name);
                    tokens += estimate_text_tokens(&args.to_string());
                    if let Some(output) = output {
                        tokens += estimate_text_tokens(output);
                    }
                }
                AgentItem::Notice(text) => tokens += estimate_text_tokens(text),
            }
        }
        tokens
    }

    pub fn push_user_with_references(&mut self, text: String, references: Vec<AiReference>) {
        self.items.push(AgentItem::User { text, references });
        self.busy = true;
        self.status_line = Some(i18n::tr("思考中…").into());
        self.last_usage = None;
    }

    pub fn push_notice(&mut self, text: impl Into<String>) {
        self.items.push(AgentItem::Notice(text.into()));
    }

    pub fn mark_tool_approval(&mut self, id: &str, approval: Option<ToolApproval>) {
        for item in self.items.iter_mut().rev() {
            if let AgentItem::Tool {
                id: tool_id,
                approval: slot,
                ..
            } = item
            {
                if tool_id == id {
                    *slot = approval;
                    return;
                }
            }
        }
    }

    fn ensure_streaming_assistant(&mut self) -> usize {
        if let Some(idx) = self.assistant_index {
            if let Some(AgentItem::Assistant {
                streaming: true, ..
            }) = self.items.get(idx)
            {
                return idx;
            }
        }
        self.items.push(AgentItem::Assistant {
            text: String::new(),
            thinking: String::new(),
            streaming: true,
            error: false,
            round: self.round.max(1),
            tools_used: self.tools_used,
        });
        let idx = self.items.len() - 1;
        self.assistant_index = Some(idx);
        idx
    }

    pub fn handle_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::AgentStart => {
                self.busy = true;
                self.status_line = Some(i18n::tr("思考中…").into());
            }
            AgentEvent::AssistantStart => {
                self.round += 1;
                self.items.push(AgentItem::Assistant {
                    text: String::new(),
                    thinking: String::new(),
                    streaming: true,
                    error: false,
                    round: self.round,
                    tools_used: self.tools_used,
                });
                self.assistant_index = Some(self.items.len() - 1);
                self.status_line = Some(i18n::tr("生成中…").into());
            }
            AgentEvent::TextDelta(delta) => {
                let idx = self.ensure_streaming_assistant();
                if let Some(AgentItem::Assistant { text, .. }) = self.items.get_mut(idx) {
                    text.push_str(&delta);
                }
            }
            AgentEvent::ThinkingDelta(delta) => {
                let idx = self.ensure_streaming_assistant();
                if let Some(AgentItem::Assistant { thinking, .. }) = self.items.get_mut(idx) {
                    if thinking.chars().count() < 24_000 {
                        thinking.push_str(&delta);
                    }
                }
            }
            AgentEvent::AssistantEnd { text } => {
                let idx = self.ensure_streaming_assistant();
                let mut remove = false;
                if let Some(AgentItem::Assistant {
                    text: existing,
                    streaming,
                    ..
                }) = self.items.get_mut(idx)
                {
                    if !text.is_empty() {
                        *existing = text;
                    }
                    *streaming = false;
                    remove = existing.trim().is_empty();
                }
                if remove {
                    self.items.remove(idx);
                }
                self.assistant_index = None;
                self.status_line = Some(i18n::tr("思考中…").into());
            }
            AgentEvent::Usage {
                prompt_tokens,
                completion_tokens,
                total_tokens,
            } => {
                self.last_usage = Some(ContextUsage {
                    prompt_tokens,
                    completion_tokens,
                    total_tokens,
                });
                self.post_compaction_tokens = None;
            }
            AgentEvent::ContextCompactionStarted { before_tokens, .. } => {
                self.compaction_before_tokens = Some(before_tokens);
                if self.compaction_notice_index.is_none() {
                    self.compaction_notice_index = Some(self.items.len());
                    self.items.push(AgentItem::Notice(
                        i18n::tr("--------------正在压缩上下文-----------------").into(),
                    ));
                }
                self.status_line = Some(i18n::tr("正在压缩上下文…").into());
            }
            AgentEvent::ContextCompacted {
                before_tokens,
                after_tokens,
                ..
            } => {
                let notice = compaction_done_notice(
                    i18n::language(),
                    before_tokens,
                    after_tokens,
                );
                self.replace_compaction_notice(notice);
                self.compaction_before_tokens = None;
                self.last_usage = None;
                self.post_compaction_tokens = Some(after_tokens);
                self.status_line = Some(i18n::tr("上下文已压缩，继续处理…").into());
            }
            AgentEvent::ContextCompactionFailed {
                before_tokens,
                message,
            } => {
                // Core/worker error text: exact dictionary matches (from the
                // app/core i18n contributors) are translated; unknown messages
                // stay verbatim instead of being guessed at.
                let message = i18n::translate(&message);
                let notice = compaction_failed_notice(
                    i18n::language(),
                    before_tokens,
                    &message,
                );
                self.replace_compaction_notice(notice);
                self.compaction_before_tokens = None;
                self.status_line = Some(i18n::tr("上下文压缩失败").into());
            }
            AgentEvent::ToolStart { id, name, args } => {
                self.tools_used += 1;
                self.items.push(AgentItem::Tool {
                    id,
                    name: name.clone(),
                    args,
                    output: None,
                    is_error: false,
                    running: true,
                    approval: None,
                    started: Instant::now(),
                    elapsed: None,
                });
                self.status_line = Some(format!("{}{name}…", i18n::tr("调用工具 ")));
            }
            AgentEvent::TerminalTool { .. } => {
                // Handled by App; the card was already created by ToolStart.
            }
            AgentEvent::LocalAction { .. } => {
                // Handled by App (directory permission / approval); the tool
                // card was already created by ToolStart.
            }
            AgentEvent::ToolEnd {
                id,
                name,
                output,
                is_error,
            } => {
                let position = self.items.iter().rposition(|item| {
                    matches!(item, AgentItem::Tool { id: tid, running: true, .. } if *tid == id)
                });
                if let Some(idx) = position {
                    if let Some(AgentItem::Tool {
                        output: out,
                        is_error: err,
                        running,
                        elapsed,
                        started,
                        ..
                    }) = self.items.get_mut(idx)
                    {
                        *out = Some(output);
                        *err = is_error;
                        *running = false;
                        *elapsed = Some(started.elapsed());
                    }
                } else {
                    self.items.push(AgentItem::Tool {
                        id,
                        name,
                        args: Value::Null,
                        output: Some(output),
                        is_error,
                        running: false,
                        approval: None,
                        started: Instant::now(),
                        elapsed: None,
                    });
                }
                self.status_line = Some(i18n::tr("思考中…").into());
            }
            AgentEvent::AgentSettled { aborted } => {
                if self.compaction_notice_index.is_some() {
                    self.replace_compaction_notice(
                        i18n::tr("--------------上下文压缩已中断-----------------").into(),
                    );
                    self.compaction_before_tokens = None;
                }
                self.busy = false;
                self.status_line = if aborted {
                    Some(i18n::tr("已停止").into())
                } else {
                    None
                };
                if let Some(idx) = self.assistant_index.take() {
                    if let Some(AgentItem::Assistant {
                        text, streaming, ..
                    }) = self.items.get_mut(idx)
                    {
                        *streaming = false;
                        if aborted && text.trim().is_empty() {
                            *text = i18n::tr("（已停止）").into();
                        }
                    }
                }
                for item in self.items.iter_mut() {
                    match item {
                        AgentItem::Assistant { streaming, .. } => *streaming = false,
                        AgentItem::Tool {
                            running,
                            output,
                            elapsed,
                            started,
                            approval,
                            ..
                        } => {
                            if *running {
                                *running = false;
                                if output.is_none() {
                                    *output = Some(i18n::tr("已中断").into());
                                }
                                if elapsed.is_none() {
                                    *elapsed = Some(started.elapsed());
                                }
                                if *approval == Some(ToolApproval::Pending) {
                                    *approval = Some(ToolApproval::Cancelled);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                self.items.retain(|item| {
                    !matches!(
                        item,
                        AgentItem::Assistant { text, streaming, .. }
                            if !*streaming && text.trim().is_empty()
                    )
                });
            }
            AgentEvent::Error(message) => {
                if let Some(idx) = self.assistant_index.take() {
                    if let Some(AgentItem::Assistant {
                        text,
                        streaming,
                        error,
                        ..
                    }) = self.items.get_mut(idx)
                    {
                        *streaming = false;
                        *error = text.trim().is_empty();
                    }
                }
                let message = i18n::translate(&message);
                self.items
                    .push(AgentItem::Notice(format!("{}{message}", i18n::tr("错误："))));
                self.status_line = Some(i18n::tr("出错").into());
            }
        }
    }

    pub fn draw(&mut self, ui: &mut Ui) -> Vec<AiAction> {
        let mut actions = Vec::new();
        ui.spacing_mut().item_spacing.y = 0.0;
        let panel_width = ui.available_width();
        // The status pill and hide button now share this single toolbar row,
        // so move 「引用对话…」into「更多」earlier to keep everything one line
        // at the normal drawer width. It is always available in 「更多」.
        let compact_actions = panel_width < 430.0;
        let conversation_id = self.conversation_id.clone();
        let archived = self.conversation_archived;
        let skills_count = self.skills.len();
        let status_label = i18n::tr(self.status.label()).to_string();
        let status_color = match &self.status {
            AgentStatus::Ready => theme::ok(),
            AgentStatus::Disabled => theme::faint(),
            AgentStatus::NotStarted => theme::warn(),
            AgentStatus::Failed(_) => theme::danger(),
        };
        let choices = self.terminal_targets.clone();
        let selected: Vec<TerminalTargetChoice> =
            choices.iter().filter(|choice| choice.selected).cloned().collect();
        let label = target_terminal_label(&selected);
        let mut selected_ids: Vec<String> =
            selected.iter().map(|choice| choice.term_id.clone()).collect();
        let mut changed = false;
        let locked = self.busy;

        // Whole drawer floats as one rounded paper card with a gentle border.
        // Subtract the 2px stroke (1px left + 1px right) so the card never
        // overflows its SidePanel clip rect on the right edge.
        let inner_panel_width = (panel_width - 2.0).max(120.0);
        let card = egui::Frame::none()
            .fill(theme::panel())
            .stroke(Stroke::new(1.0_f32, theme::border()))
            .rounding(Rounding::same(18.0))
            .inner_margin(Margin::same(0.0))
            .show(ui, |ui| {
        ui.set_width(inner_panel_width);
        ui.set_max_width(inner_panel_width);

        // Slim Agent identity row + one compact utility toolbar. The old
        // multi-line identity block stays gone, but the drawer still names
        // the Agent and keeps status / hide out of the crowded toolbar.
        egui::Frame::none()
            .fill(Color32::TRANSPARENT)
            .inner_margin(Margin {
                left: 18.0,
                right: 18.0,
                top: 6.0,
                bottom: 0.0,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (glyph_rect, _) =
                        ui.allocate_exact_size(Vec2::new(20.0, 20.0), egui::Sense::hover());
                    paint_sparkle(ui.painter(), glyph_rect.center(), 7.5, theme::accent());
                    ui.add_space(1.0);
                    ui.label(
                        RichText::new("Agent")
                            .font(theme::heading_font(16.5))
                            .color(theme::text()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_button(ui, "»")
                            .on_hover_text(i18n::tr("隐藏 AI 面板（顶部「AI 对话」可重新打开）"))
                            .clicked()
                        {
                            actions.push(AiAction::Hide);
                        }
                        ui.add_space(3.0);
                        let _ = widgets::badge(
                            ui,
                            &status_label,
                            status_color,
                            theme::alpha(status_color, 16),
                            theme::alpha(status_color, 58),
                        );
                        let _ = widgets::dot(ui, status_color, 2.1);
                    });
                });
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let menu = ui.menu_button(format!("{label} ▾"), |ui| {
                        ui.set_min_width(330.0);
                        ui.label(RichText::new("当前对话的目标终端（可多选）").strong());
                        ui.label(
                            RichText::new(
                                "Agent 只能读取/执行这里勾选的终端。切换界面标签页不会改变目标；新对话不自动选当前活动标签。",
                            )
                            .size(10.0)
                            .color(theme::faint()),
                        );
                        ui.label(
                            RichText::new(
                                "也可以右键终端标签，快速设为 / 取消 Agent 目标。",
                            )
                            .size(10.0)
                            .color(theme::faint()),
                        );
                        if locked {
                            ui.label(
                                RichText::new("当前回合正在运行，目标终端已锁定；请等待完成或停止。")
                                    .size(10.0)
                                    .color(theme::warn()),
                            );
                        }
                        if choices.is_empty() {
                            ui.label(i18n::tr("尚无已连接终端：请先打开 SSH 终端，再回来选择目标。"));
                        }
                        if !locked && !choices.is_empty() {
                            ui.horizontal(|ui| {
                                if widgets::small_button(ui, i18n::tr("全选已连接"), Btn::Ghost)
                                    .clicked()
                                {
                                    for choice in &choices {
                                        if choice.available
                                            && !selected_ids.contains(&choice.term_id)
                                        {
                                            selected_ids.push(choice.term_id.clone());
                                        }
                                    }
                                    changed = true;
                                }
                                if widgets::small_button(ui, i18n::tr("清空选择"), Btn::Ghost)
                                    .clicked()
                                    && !selected_ids.is_empty()
                                {
                                    selected_ids.clear();
                                    changed = true;
                                }
                            });
                            ui.separator();
                        }
                        for choice in &choices {
                            let mut on = selected_ids.contains(&choice.term_id);
                            let suffix = unavailable_suffix(choice.available);
                            let text = format!(
                                "{} · {} · {}{}",
                                choice.term_id, choice.title, choice.endpoint, suffix
                            );
                            let response =
                                ui.add_enabled(!locked, egui::Checkbox::new(&mut on, text));
                            if response.changed() {
                                if on {
                                    selected_ids.push(choice.term_id.clone());
                                } else {
                                    selected_ids.retain(|id| id != &choice.term_id);
                                }
                                changed = true;
                            }
                        }
                        if !locked {
                            ui.separator();
                            ui.label(
                                RichText::new(
                                    "未勾选的终端对 Agent 完全不可见、不可读、不可执行；已断开的已选目标会保留以便重连，关闭终端标签会自动移除。",
                                )
                                .size(9.5)
                                .color(theme::faint()),
                            );
                        }
                    });
                    let hover = target_terminal_hover(&selected);
                    let _ = menu.response.on_hover_text(hover);
                    if changed {
                        actions.push(AiAction::SetTerminalTargets(selected_ids.clone()));
                    }
                    if !compact_actions {
                        if widgets::small_button(ui, i18n::tr("引用对话…"), Btn::Ghost)
                            .on_hover_text(
                                i18n::tr("从其他对话读取记录，作为当前输入的上下文引用（显式插入，不自动发送）"),
                            )
                            .clicked()
                        {
                            actions.push(AiAction::OpenConversationReference);
                        }
                    }
                    if widgets::small_button(
                        ui,
                        &format!("{} {skills_count}", i18n::tr("技能")),
                        Btn::Ghost,
                    )
                        .on_hover_text(i18n::tr("打开独立的技能中心：查看来源、全文与安全扫描；通过门禁后才能使用"))
                        .clicked()
                    {
                        actions.push(AiAction::OpenSkills);
                    }
                    ui.menu_button(i18n::tr("更多"), |ui| {
                        ui.set_min_width(230.0);
                        if compact_actions {
                            if widgets::small_button(ui, i18n::tr("引用其他对话…"), Btn::Ghost)
                                .on_hover_text(
                                    i18n::tr("从其他对话读取记录，作为当前输入的上下文引用（显式插入，不自动发送）"),
                                )
                                .clicked()
                            {
                                actions.push(AiAction::OpenConversationReference);
                                ui.close_menu();
                            }
                            ui.separator();
                        }
                        ui.label(
                            RichText::new("当前对话")
                                .size(10.0)
                                .color(theme::muted()),
                        );
                        let id_display = if conversation_id.is_empty() {
                            "—".to_string()
                        } else {
                            truncate_chars(&conversation_id, 36)
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(id_display)
                                    .font(theme::mono_font(9.4))
                                    .color(theme::text_dim()),
                            )
                            .wrap(),
                        );
                        if widgets::small_button(ui, i18n::tr("复制对话 ID"), Btn::Ghost)
                            .on_hover_text(i18n::tr("复制当前对话 ID"))
                            .clicked()
                        {
                            actions.push(AiAction::CopyConversationId);
                            ui.close_menu();
                        }
                        ui.separator();
                        if archived {
                            if widgets::small_button(ui, i18n::tr("取消归档"), Btn::Ghost)
                                .on_hover_text(i18n::tr("恢复为活跃对话，记录保持完整"))
                                .clicked()
                            {
                                actions.push(AiAction::SetConversationArchived(false));
                                ui.close_menu();
                            }
                            ui.label(
                                RichText::new("当前对话已归档")
                                    .size(9.5)
                                    .color(theme::warn()),
                            );
                        } else if widgets::small_button(ui, i18n::tr("归档对话"), Btn::Ghost)
                            .on_hover_text(i18n::tr("只归档、不清空：保留全部记录，可在会话列表的已归档中查看"))
                            .clicked()
                        {
                            actions.push(AiAction::SetConversationArchived(true));
                            ui.close_menu();
                        }
                        ui.separator();
                        if widgets::small_button(ui, i18n::tr("模型与上下文设置…"), Btn::Ghost)
                            .on_hover_text(i18n::tr("选择快捷模型当前在宽抽屉/设置中提供；这里打开模型与上下文设置"))
                            .clicked()
                        {
                            actions.push(AiAction::OpenSettings);
                            ui.close_menu();
                        }
                    })
                    .response
                    .on_hover_text(i18n::tr("对话 ID · 归档 · 复制"));
                });
                ui.add_space(7.0);
            });
        if selected.is_empty() && choices.iter().any(|choice| choice.available) {
            ui.horizontal_wrapped(|ui| {
                let _ = widgets::dot(ui, theme::warn(), 2.0);
                ui.label(
                    RichText::new(i18n::tr(
                        "有已连接终端尚未选为 Agent 目标：点击上方「目标终端」可多选。",
                    ))
                    .size(9.8)
                    .color(theme::warn()),
                );
            });
            ui.add_space(4.0);
        }
        if changed {
            actions.push(AiAction::SetTerminalTargets(selected_ids));
        }

        // Header bottom border.
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, theme::soft());

        self.draw_chat(ui, &mut actions, inner_panel_width);
            });
        let _ = card;
        actions
    }

    /// Fingerprint of everything the transcript visibly contains. A change
    /// means new output arrived (new message, streamed token, tool result,
    /// notice or approval state), which is the cue to scroll to the newest row.
    fn transcript_fingerprint(&self) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        self.items.len().hash(&mut hasher);
        self.busy.hash(&mut hasher);
        for item in &self.items {
            match item {
                AgentItem::User { text, references } => {
                    0u8.hash(&mut hasher);
                    text.len().hash(&mut hasher);
                    references.len().hash(&mut hasher);
                }
                AgentItem::Assistant {
                    text,
                    thinking,
                    streaming,
                    error,
                    tools_used,
                    ..
                } => {
                    1u8.hash(&mut hasher);
                    text.len().hash(&mut hasher);
                    thinking.len().hash(&mut hasher);
                    streaming.hash(&mut hasher);
                    error.hash(&mut hasher);
                    tools_used.hash(&mut hasher);
                }
                AgentItem::Tool {
                    name,
                    output,
                    is_error,
                    running,
                    approval,
                    ..
                } => {
                    2u8.hash(&mut hasher);
                    name.hash(&mut hasher);
                    output.as_ref().map(String::len).hash(&mut hasher);
                    is_error.hash(&mut hasher);
                    running.hash(&mut hasher);
                    let approval = match approval {
                        None => 0u8,
                        Some(ToolApproval::Pending) => 1,
                        Some(ToolApproval::Approved) => 2,
                        Some(ToolApproval::Denied) => 3,
                        Some(ToolApproval::Cancelled) => 4,
                    };
                    approval.hash(&mut hasher);
                }
                AgentItem::Notice(text) => {
                    3u8.hash(&mut hasher);
                    text.len().hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    fn draw_chat(&mut self, ui: &mut Ui, actions: &mut Vec<AiAction>, panel_width: f32) {
        if let AgentStatus::Failed(message) = &self.status {
            let message = message.clone();
            egui::Frame::none()
                .fill(theme::alpha(theme::danger(), 14))
                .stroke(Stroke::new(1.0_f32, theme::alpha(theme::danger(), 90)))
                .rounding(Rounding::same(7.0))
                .inner_margin(Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width((panel_width - 24.0).max(100.0));
                    ui.label(
                        RichText::new("Agent 内核未就绪")
                            .font(theme::heading_font(12.0))
                            .color(theme::danger()),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(message).size(11.5).color(theme::text()))
                            .wrap(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if widgets::small_button(ui, i18n::tr("重试初始化"), Btn::Ghost).clicked() {
                            actions.push(AiAction::Restart);
                        }
                        if widgets::small_button(ui, i18n::tr("打开设置"), Btn::Subtle).clicked() {
                            actions.push(AiAction::OpenSettings);
                        }
                    });
                });
            ui.add_space(6.0);
        } else if matches!(self.status, AgentStatus::Disabled) {
            egui::Frame::none()
                .fill(theme::alpha(theme::warn(), 12))
                .stroke(Stroke::new(1.0_f32, theme::alpha(theme::warn(), 80)))
                .rounding(Rounding::same(7.0))
                .inner_margin(Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width((panel_width - 24.0).max(100.0));
                    ui.label(
                        RichText::new("AI 已在设置中关闭。启用后即可使用原生 Agent。")
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                    if widgets::small_button(ui, i18n::tr("打开设置"), Btn::Ghost).clicked() {
                        actions.push(AiAction::OpenSettings);
                    }
                });
            ui.add_space(6.0);
        }
        // ScrollArea's content UI can report an unbounded width to its
        // children. Pin the column to the real panel width and reserve room
        // for the vertical scrollbar so right edges of messages/cards are
        // never clipped or covered by the scrollbar.
        const CHAT_LEFT_PAD: f32 = 16.0;
        const CHAT_RIGHT_PAD: f32 = 22.0;
        let chat_outer_width = ui.available_width();
        let chat_content_width = (chat_outer_width - CHAT_LEFT_PAD - CHAT_RIGHT_PAD).max(120.0);
        let reference_height = if self.references.is_empty() {
            0.0
        } else {
            32.0 + self.references.len() as f32 * 50.0
        };
        let queued_height = if self.queued.is_empty() {
            0.0
        } else {
            22.0 + self.queued.len() as f32 * 25.0
        };
        let busy_send_height = if self.busy && !self.input.trim().is_empty() {
            30.0
        } else {
            0.0
        };
        // Prototype composer: a 15px-radius input card with a single footer
        // row (permission chips left, context pill + send right) and one
        // centered hint. The row never wraps — overflow actions move to the
        // header "更多" menu instead.
        // English hint/footer copy is longer than the Chinese original and may
        // wrap to an extra line at narrow widths; reserve that line so the
        // composer is never clipped at the bottom of the drawer.
        let composer_height = 164.0 + reference_height + queued_height + busy_send_height
            + if i18n::language() == UiLanguage::En {
                14.0
            } else {
                0.0
            };
        let list_height = (ui.available_height() - composer_height).max(90.0);
        // Auto-follow new output: whenever the transcript changes (new message,
        // streamed token, tool result, notice or approval state) force the
        // viewport to the newest row, even if the user had scrolled up earlier.
        // Between output changes the normal stick-to-bottom behavior lets the
        // user scroll freely without being snapped back.
        let fingerprint = self.transcript_fingerprint();
        // The first paint of a fresh scroll area already starts stuck to the
        // bottom; only later changes need an explicit jump (forcing on the
        // very first frame would scroll before the content is measured).
        let has_new_output =
            matches!(self.scroll_fingerprint, Some(previous) if previous != fingerprint);
        // A large finite offset is clamped by egui to the real maximum.
        // (`f32::INFINITY` makes egui's content measurement NaN.)
        const SCROLL_TO_END: f32 = 1_000_000.0;
        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt("agent-chat")
            .stick_to_bottom(true)
            .max_height(list_height)
            .min_scrolled_height(list_height)
            .max_width(chat_outer_width)
            .auto_shrink([false, false]);
        if has_new_output {
            // Scroll to the very end for this frame.
            scroll_area = scroll_area.vertical_scroll_offset(SCROLL_TO_END);
        }
        scroll_area.show(ui, |ui| {
                egui::Frame::none()
                    .inner_margin(Margin {
                        left: CHAT_LEFT_PAD,
                        right: CHAT_RIGHT_PAD,
                        top: 14.0,
                        bottom: 8.0,
                    })
                    .show(ui, |ui| {
                        ui.set_width(chat_content_width);
                        ui.set_max_width(chat_content_width);
                        if self.items.is_empty() {
                            draw_empty_state(ui, self.mode, &mut self.input);
                            return;
                        }
                        for (msg_index, item) in self.items.iter().enumerate() {
                            // A wide child (long log line, code block or markdown
                            // table) must never be allowed to widen the whole
                            // scroll viewport. Restore the known column width
                            // before every message.
                            ui.set_width(chat_content_width);
                            ui.set_max_width(chat_content_width);
                            match item {
                                AgentItem::User { text, references } => {
                                    draw_user_message(ui, text, references)
                                }
                                AgentItem::Assistant {
                                    text,
                                    thinking,
                                    streaming,
                                    error,
                                    round,
                                    tools_used,
                                } => draw_assistant_message(
                                    ui,
                                    msg_index,
                                    text,
                                    thinking,
                                    *streaming,
                                    *error,
                                    *round,
                                    *tools_used,
                                    actions,
                                ),
                                AgentItem::Tool { .. } => {
                                    draw_tool_item(ui, item, actions);
                                }
                                AgentItem::Notice(text) => draw_notice(ui, text),
                            }
                            ui.add_space(9.0);
                        }
                    });
            });
        self.scroll_fingerprint = Some(fingerprint);

        // Composer pinned to the bottom: one rounded card containing the
        // input, permission menus, model menu, context gauge and round send
        // button (same information architecture as a chat coding agent).
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, theme::soft());
        egui::Frame::none()
            .fill(Color32::TRANSPARENT)
            .inner_margin(Margin {
                left: 14.0,
                right: 14.0,
                top: 0.0,
                bottom: 10.0,
            })
            .show(ui, |ui| {
                let input_width = (panel_width - 28.0).max(100.0);
                let mut edit_queued: Option<usize> = None;
                if !self.queued.is_empty() {
                    ui.horizontal(|ui| {
                        let _ = widgets::dot(ui, theme::accent(), 2.0);
                        ui.label(
                            RichText::new(format!("{} {}", i18n::tr("排队中"), self.queued.len()))
                                .size(10.0)
                                .color(theme::muted()),
                        );
                    });
                    ui.add_space(2.0);
                    for (index, item) in self.queued.iter().enumerate() {
                        let preview = item
                            .text
                            .lines()
                            .map(str::trim)
                            .find(|line| !line.is_empty())
                            .unwrap_or("");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{}. {}",
                                        index + 1,
                                        truncate_chars(preview, 42)
                                    ))
                                    .size(10.2)
                                    .color(theme::text_dim()),
                                )
                                .truncate(),
                            );
                            if !item.references.is_empty() {
                                ui.label(
                                    RichText::new(format!("+{}", item.references.len()))
                                        .size(9.2)
                                        .color(theme::faint()),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::small_button(ui, i18n::tr("取消"), Btn::Ghost).clicked()
                                {
                                    actions.push(AiAction::RemoveQueued(index));
                                }
                                if widgets::small_button(ui, i18n::tr("编辑"), Btn::Subtle).clicked() {
                                    edit_queued = Some(index);
                                }
                            });
                        });
                    }
                    ui.add_space(4.0);
                }
                if let Some(index) = edit_queued {
                    self.edit_queued(index);
                }
                                if !self.references.is_empty() {
                    ui.horizontal(|ui| {
                        let _ = widgets::dot(ui, theme::accent(), 2.0);
                        ui.label(
                            RichText::new(referenced_selections(self.references.len()))
                                .size(10.0)
                                .color(theme::muted()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::small_button(ui, i18n::tr("清空引用"), Btn::Ghost).clicked() {
                                actions.push(AiAction::ClearReferences);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    for (index, reference) in self.references.iter().enumerate() {
                        egui::Frame::none()
                            .fill(theme::panel())
                            .stroke(Stroke::new(1.0_f32, theme::alpha(theme::accent(), 85)))
                            .rounding(Rounding::same(5.0))
                            .inner_margin(Margin::symmetric(8.0, 4.0))
                            .show(ui, |ui| {
                                ui.set_width((input_width - 18.0).max(80.0));
                                ui.horizontal(|ui| {
                                    let _ = widgets::dot(ui, theme::accent(), 1.9);
                                    ui.label(
                                        RichText::new(&reference.title)
                                            .size(10.2)
                                            .color(theme::accent_text()),
                                    );
                                    ui.label(
                                        RichText::new(lines_and_chars(
                                            reference.lines,
                                            reference.chars,
                                        ))
                                        .size(9.4)
                                        .color(theme::faint()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if widgets::button_sized(ui, i18n::tr("移除"), Btn::Ghost, 18.0, 8.0)
                                            .clicked()
                                        {
                                            actions.push(AiAction::RemoveReference(index));
                                        }
                                    });
                                });
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(reference.preview())
                                            .font(theme::mono_font(9.5))
                                            .color(theme::text_dim()),
                                    )
                                    .truncate(),
                                );
                            });
                        ui.add_space(4.0);
                    }
                    ui.add_space(2.0);
                }
                let inner_width = (input_width - 18.0).max(80.0);
                let mut input_focused = false;
                let mut enter_send = false;
                let mut send_clicked = false;
                let mut busy_send: Option<BusySend> = None;
                let input_focus_pending = self.input_focus_pending;
                self.input_focus_pending = false;

                if self.busy {
                    let phase = ((ui.ctx().input(|i| i.time) * 2.2) as usize) % 3;
                    let dots = match phase {
                        0 => ".",
                        1 => "..",
                        _ => "…",
                    };
                    let working_label = match i18n::language() {
                        UiLanguage::En => format!("AI working{dots}"),
                        UiLanguage::ZhCn => format!("AI 工作中{dots}"),
                    };
                    ui.ctx().request_repaint_after(Duration::from_millis(350));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let _ = widgets::dot(ui, theme::accent(), 2.2);
                        ui.label(
                            RichText::new(working_label)
                                .size(10.5)
                                .color(theme::accent_text()),
                        );
                        if let Some(detail) = self
                            .status_line
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            ui.label(
                                RichText::new(format!("· {detail}"))
                                    .size(9.8)
                                    .color(theme::muted()),
                            );
                        }
                    });
                    ui.add_space(4.0);
                }

                let card = egui::Frame::none()
                    .fill(theme::input_bg())
                    .stroke(Stroke::new(1.0_f32, theme::border()))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(Margin {
                        left: 9.0,
                        right: 9.0,
                        top: 9.0,
                        bottom: 7.0,
                    })
                    .show(ui, |ui| {
                        ui.set_width(inner_width);
                        let edit = egui::TextEdit::multiline(&mut self.input)
                            .frame(false)
                            .hint_text(
                                RichText::new("描述你想完成的任务，或补充约束…")
                                    .color(theme::faint()),
                            )
                            .font(FontId::proportional(12.5))
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            // Enter sends (handled after the widget below);
                            // only Ctrl+Enter inserts a newline.
                            .return_key(Some(egui::KeyboardShortcut::new(
                                egui::Modifiers::CTRL,
                                egui::Key::Enter,
                            )))
                            .margin(Margin::symmetric(1.0, 2.0));
                        let response = ui.add_sized([inner_width, 44.0], edit);
                        if input_focus_pending {
                            response.request_focus();
                        }
                        input_focused = response.has_focus();
                        enter_send = input_focused
                            && ui.input(|i| {
                                i.key_pressed(egui::Key::Enter)
                                    && !i.modifiers.ctrl
                                    && !i.modifiers.command
                            });
                        ui.add_space(3.0);

                        if self.busy && !self.input.trim().is_empty() {
                            ui.add_space(1.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let _ = widgets::dot(ui, theme::accent(), 1.9);
                                ui.label(
                                    RichText::new(i18n::tr("AI 正在运行"))
                                        .size(9.6)
                                        .color(theme::muted()),
                                );
                                if widgets::small_button(ui, i18n::tr("插话"), Btn::Accent)
                                    .on_hover_text(i18n::tr(
                                        "中断当前输出或等待，把这条消息交给 AI 并继续当前任务",
                                    ))
                                    .clicked()
                                {
                                    busy_send = Some(BusySend::Interrupt);
                                }
                                if widgets::small_button(
                                    ui,
                                    i18n::tr("排队"),
                                    Btn::Subtle,
                                )
                                .on_hover_text(i18n::tr(
                                    "不打断当前回合；本轮结束后自动发送这条消息",
                                ))
                                .clicked()
                                {
                                    busy_send = Some(BusySend::Queue);
                                }
                            });
                        }

                        let dir = self.directory_permission;
                        let terminal = self.terminal_permission;
                        let choices = self.model_choices.clone();
                        let current_model = self.model.clone();
                        let deepseek = self.deepseek;
                        let reasoning_effort = self.deepseek_thinking;
                        let context_window = self.context_window;

                        let (used, reported) = self.context_used_tokens();
                        let can_send =
                            self.status.is_ready() && !self.busy && !self.input.trim().is_empty();
                        let mut menu_choice = self.composer_menu;
                        let mut dir_anchor = Rect::NOTHING;
                        let mut terminal_anchor = Rect::NOTHING;
                        let mut model_anchor = Rect::NOTHING;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let terminal_label = i18n::tr(terminal.label());
                            let terminal_response =
                                widgets::small_button(ui, terminal_label, Btn::Subtle)
                                    .on_hover_text(i18n::tr(terminal.detail()));
                            terminal_anchor = terminal_response.rect;
                            if terminal_response.clicked() {
                                menu_choice = if menu_choice == Some(ComposerMenu::Terminal) {
                                    None
                                } else {
                                    Some(ComposerMenu::Terminal)
                                };
                            }

                            let dir_label = match dir {
                                DirectoryPermission::ReadOnly => i18n::tr("仅可查看"),
                                DirectoryPermission::WorkspaceWrite => i18n::tr("工作区可写"),
                                DirectoryPermission::FullAccess => i18n::tr("完全权限"),
                            };
                            let dir_response = widgets::small_button(ui, dir_label, Btn::Subtle)
                                .on_hover_text(match dir {
                                    DirectoryPermission::ReadOnly => {
                                        i18n::tr("目录权限：仅可查看。Agent 只能读取工作区/技能文件及生成产出文档，不能写入或执行本机命令。")
                                    }
                                    DirectoryPermission::WorkspaceWrite => {
                                        i18n::tr("目录权限：工作区内修改。Agent 可在当前工作目录写入/覆盖文件、以它为启动目录运行本机命令；每次写入或命令都要你逐条审批。")
                                    }
                                    DirectoryPermission::FullAccess => {
                                        i18n::tr("目录权限：完全权限。Agent 可读写任意本地文件，并可直接执行本机 PowerShell 命令（仍记入审批记录）。")
                                    }
                                });
                            dir_anchor = dir_response.rect;
                            if dir_response.clicked() {
                                menu_choice = if menu_choice == Some(ComposerMenu::Directory) {
                                    None
                                } else {
                                    Some(ComposerMenu::Directory)
                                };
                            }

                            // The model selector belongs with the conversation:
                            // always show the current model name here (rather
                            // than only in the top bar or on hover).
                            let narrow_composer = inner_width < 295.0;
                            let model_label = if current_model.trim().is_empty() {
                                i18n::tr("未配置模型").to_string()
                            } else if narrow_composer {
                                // At the minimum drawer width the usage ring is
                                // hidden, leaving room for the full prefix and
                                // a 14-char model name (e.g. deepseek-flash).
                                format!(
                                    "{}{}",
                                    i18n::tr("模型："),
                                    truncate_chars(current_model.trim(), 14)
                                )
                            } else {
                                format!(
                                    "{}{}",
                                    i18n::tr("模型："),
                                    truncate_chars(current_model.trim(), 16)
                                )
                            };
                            let model_hover = match i18n::language() {
                                UiLanguage::En => format!(
                                    "Current model: {current_model} · Click to switch model, context budget, and thinking effort"
                                ),
                                UiLanguage::ZhCn => format!(
                                    "当前模型：{current_model} · 点击切换模型、上下文预算和思考强度"
                                ),
                            };
                            let model_response = widgets::small_button(ui, &model_label, Btn::Subtle)
                                .on_hover_text(model_hover);
                            model_anchor = model_response.rect;
                            if model_response.clicked() {
                                menu_choice = if menu_choice == Some(ComposerMenu::Model) {
                                    None
                                } else {
                                    Some(ComposerMenu::Model)
                                };
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (send_rect, send_response) = ui.allocate_exact_size(
                                    Vec2::new(34.0, 34.0),
                                    egui::Sense::click(),
                                );
                                let armed = self.busy || can_send;
                                let base_fill = if self.busy {
                                    theme::danger()
                                } else if can_send {
                                    theme::accent()
                                } else {
                                    theme::soft()
                                };
                                let fill = if armed && send_response.is_pointer_button_down_on() {
                                    theme::alpha(base_fill, 165)
                                } else if armed && send_response.hovered() {
                                    theme::alpha(base_fill, 220)
                                } else {
                                    base_fill
                                };
                                ui.painter().rect_filled(send_rect, Rounding::same(10.0), fill);
                                let glyph = if self.busy { "■" } else { "↑" };
                                ui.painter().text(
                                    send_rect.center(),
                                    Align2::CENTER_CENTER,
                                    glyph,
                                    FontId::proportional(21.0),
                                    if armed {
                                        theme::on_accent()
                                    } else {
                                        theme::faint()
                                    },
                                );
                                let send_response = if armed {
                                    send_response.on_hover_cursor(egui::CursorIcon::PointingHand)
                                } else {
                                    send_response
                                };
                                let send_response = send_response.on_hover_text(if self.busy {
                                    i18n::tr("停止当前回合")
                                } else {
                                    i18n::tr("发送 · Enter（Ctrl+Enter 换行）")
                                });
                                if send_response.clicked() {
                                    if self.busy {
                                        actions.push(AiAction::Abort);
                                    } else if can_send {
                                        send_clicked = true;
                                    }
                                }
                                if !narrow_composer {
                                    ui.add_space(7.0);
                                    let (context_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(34.0, 34.0),
                                        egui::Sense::hover(),
                                    );
                                    let context_response = draw_context_usage(
                                        ui,
                                        context_rect,
                                        used,
                                        self.context_window,
                                        reported,
                                    );
                                    if context_response.clicked() {
                                        menu_choice = if menu_choice == Some(ComposerMenu::Model) {
                                            None
                                        } else {
                                            Some(ComposerMenu::Model)
                                        };
                                    }
                                }
                            });
                        });
                        if let Some(menu) = menu_choice {
                            let anchor = match menu {
                                ComposerMenu::Directory => dir_anchor,
                                ComposerMenu::Terminal => terminal_anchor,
                                ComposerMenu::Model => model_anchor,
                            };
                            let (action, close) = draw_composer_menu(
                                ui.ctx(),
                                menu,
                                anchor,
                                dir,
                                terminal,
                                &choices,
                                &current_model,
                                deepseek,
                                reasoning_effort,
                                context_window,
                            );
                            if let Some(action) = action {
                                actions.push(action);
                            }
                            if close {
                                menu_choice = None;
                            }
                        }
                        self.composer_menu = menu_choice;
                    });
                if input_focused {
                    ui.painter().rect_stroke(
                        card.response.rect,
                        Rounding::same(12.0),
                        Stroke::new(1.0_f32, theme::accent()),
                    );
                }
                ui.add_space(3.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(if self.busy {
                            "Enter 插话（AI 收到并继续） · 「排队」本轮结束后自动发送"
                        } else {
                            "Enter 发送 · Ctrl+Enter 换行 · 写入与执行是否需审批，取决于当前终端权限"
                        })
                        .size(9.5)
                        .color(theme::muted()),
                    );
                });
                if self.busy && enter_send {
                    busy_send = Some(BusySend::Interrupt);
                }
                if let Some(kind) = busy_send {
                    if self.status.is_ready() && self.busy && !self.input.trim().is_empty() {
                        let prompt = self.input.trim().to_string();
                        self.input.clear();
                        let references = std::mem::take(&mut self.references);
                        let item = QueuedPrompt {
                            text: prompt,
                            references,
                        };
                        match kind {
                            BusySend::Interrupt => {
                                actions.push(AiAction::Steer(item.text, item.references));
                            }
                            BusySend::Queue => {
                                self.queued.push(item);
                                actions.push(AiAction::Queue);
                            }
                        }
                    }
                } else if (send_clicked || enter_send)
                    && self.status.is_ready()
                    && !self.busy
                    && !self.input.trim().is_empty()
                {
                    let prompt = self.input.trim().to_string();
                    self.input.clear();
                    actions.push(AiAction::Send(prompt));
                }
            });
    }
}

/// Permission/model popup for the composer. It opens *above* the bottom
/// composer (an `Area` with a bottom pivot) so the menu is never clipped by the
/// window edge. A click on another menu button, a selection, Escape or a click
/// outside dismisses it.
fn draw_composer_menu(
    ctx: &egui::Context,
    menu: ComposerMenu,
    anchor: Rect,
    dir: DirectoryPermission,
    terminal: TerminalPermission,
    choices: &[String],
    current_model: &str,
    deepseek: bool,
    reasoning_effort: ReasoningEffort,
    context_window: usize,
) -> (Option<AiAction>, bool) {
    let screen = ctx.screen_rect();
    let width = 350.0_f32;
    let min_x = screen.left() + 8.0;
    let max_x = (screen.right() - width - 8.0).max(min_x);
    let x = anchor.left().clamp(min_x, max_x);
    let pivot_pos = Pos2::new(x, (anchor.top() - 5.0).max(screen.top() + 8.0));
    let mut action = None;
    let mut close = false;
    let area = egui::Area::new(egui::Id::new("ai-composer-menu"))
        .order(egui::Order::Foreground)
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(pivot_pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(theme::panel())
                .stroke(Stroke::new(1.0_f32, theme::border()))
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.set_width(width - 24.0);
                    match menu {
                        ComposerMenu::Directory => {
                            ui.label(RichText::new("目录权限").strong());
                            ui.label(
                                RichText::new("Agent 对本机文件的读写权限（由应用强制执行）")
                                    .size(10.0)
                                    .color(theme::faint()),
                            );
                            ui.add_space(3.0);
                            for option in [
                                DirectoryPermission::ReadOnly,
                                DirectoryPermission::WorkspaceWrite,
                                DirectoryPermission::FullAccess,
                            ] {
                                let description = match option {
                                    DirectoryPermission::ReadOnly => {
                                        "仅可查看 · 读取工作区与技能文件、生成产出文档；不能写入或执行本机命令"
                                    }
                                    DirectoryPermission::WorkspaceWrite => {
                                        "工作区内修改 · 工作目录内写入/运行本机命令，每次写入或命令都需逐条审批"
                                    }
                                    DirectoryPermission::FullAccess => {
                                        "完全权限 · 任意路径读写 + 可直接执行本机 PowerShell 命令"
                                    }
                                };
                                let description = i18n::tr(description);
                                if ui.selectable_label(option == dir, description).clicked() {
                                    action = Some(AiAction::SetDirectoryPermission(option));
                                    close = true;
                                }
                            }
                            ui.separator();
                            ui.label(
                                RichText::new("完全权限：任意路径读写，并可直接执行本机 PowerShell 命令（仍记入审批记录）；工作区内修改下每次写入/命令都会弹审批。只建议在可信任务中开启。")
                                    .size(9.5)
                                    .color(theme::faint()),
                            );
                        }
                        ComposerMenu::Terminal => {
                            ui.label(RichText::new("终端权限").strong());
                            ui.label(
                                RichText::new("「只读命令」直接执行安全只读检查并记入审批记录；「逐条审批」每次确认；「完全权限」跳过逐条确认。")
                                    .size(10.0)
                                    .color(theme::faint()),
                            );
                            ui.add_space(3.0);
                            for option in [
                                TerminalPermission::Blocked,
                                TerminalPermission::Observe,
                                TerminalPermission::ReadOnlyCommand,
                                TerminalPermission::AskEach,
                                TerminalPermission::Full,
                            ] {
                                let text = format!(
                                    "{} — {}",
                                    i18n::tr(option.label()),
                                    i18n::tr(option.detail())
                                );
                                if ui.selectable_label(option == terminal, text).clicked() {
                                    action = Some(AiAction::SetTerminalPermission(option));
                                    close = true;
                                }
                            }
                        }
                        ComposerMenu::Model => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("模型选择").strong());
                                if choices.len() > 4 {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let count_label = match i18n::language() {
                                            UiLanguage::En => {
                                                format!("{} total · Scroll to choose", choices.len())
                                            }
                                            UiLanguage::ZhCn => {
                                                format!("共 {} 个 · 滚动选择", choices.len())
                                            }
                                        };
                                        ui.label(
                                            RichText::new(count_label)
                                            .size(9.5)
                                            .color(theme::faint()),
                                        );
                                    });
                                }
                            });
                            if choices.is_empty() {
                                ui.label(
                                    RichText::new("当前为自定义模型，请在设置里修改模型名称。")
                                        .size(10.0)
                                        .color(theme::faint()),
                                );
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("composer-model-choices")
                                    .max_height(136.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        for choice in choices {
                                            let response = ui
                                                .selectable_label(
                                                    *choice == current_model,
                                                    truncate_chars(choice, 46),
                                                )
                                                .on_hover_text(choice);
                                            if response.clicked() {
                                                action = Some(AiAction::SelectModel(choice.clone()));
                                                close = true;
                                            }
                                        }
                                    });
                            }
                            ui.add_space(3.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("上下文预算").strong());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} tokens",
                                            format_context_tokens(context_window)
                                        ))
                                        .size(10.0)
                                        .color(theme::muted()),
                                    );
                                });
                            });
                            ui.horizontal_wrapped(|ui| {
                                for (label, value) in CONTEXT_WINDOW_PRESETS.iter().copied() {
                                    let kind = if context_window == value as usize {
                                        Btn::Accent
                                    } else {
                                        Btn::Subtle
                                    };
                                    if widgets::small_button(ui, label, kind)
                                        .on_hover_text(format!("{value} tokens"))
                                        .clicked()
                                    {
                                        action = Some(AiAction::SetContextWindow(value));
                                        close = true;
                                    }
                                }
                            });
                            if !CONTEXT_WINDOW_PRESETS
                                .iter()
                                .any(|(_, value)| *value as usize == context_window)
                            {
                                let custom_budget = match i18n::language() {
                                    UiLanguage::En => format!(
                                        "Custom budget of {context_window} tokens; change it in Settings."
                                    ),
                                    UiLanguage::ZhCn => format!(
                                        "当前是自定义预算 {context_window} tokens；可在设置中修改。"
                                    ),
                                };
                                ui.label(
                                    RichText::new(custom_budget)
                                    .size(9.5)
                                    .color(theme::faint()),
                                );
                            }
                            ui.add_space(2.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("思考强度").strong());
                                if !deepseek {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new("仅 DeepSeek / GLM 生效")
                                                .size(9.5)
                                                .color(theme::faint()),
                                        );
                                    });
                                }
                            });
                            if deepseek {
                                ui.horizontal_wrapped(|ui| {
                                    for option in [
                                        ReasoningEffort::Off,
                                        ReasoningEffort::Low,
                                        ReasoningEffort::High,
                                        ReasoningEffort::Max,
                                    ] {
                                        let kind = if reasoning_effort == option {
                                            Btn::Accent
                                        } else {
                                            Btn::Subtle
                                        };
                                        if widgets::small_button(
                                            ui,
                                            reasoning_effort_label(option),
                                            kind,
                                        )
                                        .clicked()
                                        {
                                            action = Some(AiAction::SetReasoningEffort(option));
                                            close = true;
                                        }
                                    }
                                });
                                ui.label(
                                    RichText::new(
                                        "部分新版 GLM 模型要求开启思考；若「关闭」报错，请改选 Low。调低强度可明显缩短等待时间。",
                                    )
                                    .size(9.2)
                                    .color(theme::faint()),
                                );
                            } else {
                                ui.label(
                                    RichText::new(
                                        "当前接口不发送思考强度参数；切换到 DeepSeek 或 GLM 模型后可在此快捷调整。",
                                    )
                                    .size(9.5)
                                    .color(theme::faint()),
                                );
                            }
                            ui.add_space(3.0);
                            ui.separator();
                            if ui
                                .button(i18n::tr("管理模型列表…"))
                                .on_hover_text(
                                    i18n::tr("在设置中手动填写模型、获取模型并编辑快捷选择列表"),
                                )
                                .clicked()
                            {
                                action = Some(AiAction::OpenSettings);
                                close = true;
                            }
                        }
                    }
                });
        });
    let pointer = ctx.input(|i| i.pointer.interact_pos());
    let clicked = ctx.input(|i| i.pointer.any_click());
    let inside = pointer.is_some_and(|p| area.response.rect.contains(p));
    let on_anchor = pointer.is_some_and(|p| anchor.contains(p));
    if clicked && !inside && !on_anchor {
        close = true;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    (action, close)
}

pub fn status_detail(status: &AgentStatus) -> String {
    match status {
        AgentStatus::NotStarted => i18n::tr("Agent 尚未启动").into(),
        AgentStatus::Ready => i18n::tr("Agent 已就绪，可开始对话").into(),
        AgentStatus::Disabled => i18n::tr("AI 已在设置中关闭").into(),
        AgentStatus::Failed(error) => i18n::translate(error),
    }
}

fn estimate_text_tokens(text: &str) -> usize {
    let mut cjk = 0usize;
    let mut other = 0usize;
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(
            ch as u32,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
        ) {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    cjk + (other + 3) / 4
}

fn format_context_tokens(tokens: usize) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f32 / 1_000_000.0)
    } else if tokens >= 1000 {
        format!("{:.1}k", tokens as f32 / 1000.0)
    } else {
        tokens.to_string()
    }
}

/// Circular context-budget gauge shown beside the bottom model picker.
/// Filled arc ends clockwise from 12 o'clock; the percentage is painted inside
/// the ring and the exact/mark-estimated token counts sit next to it.
fn draw_context_usage(
    ui: &mut Ui,
    rect: Rect,
    used: usize,
    limit: usize,
    reported: bool,
) -> egui::Response {
    let response = ui.interact(rect, ui.id().with("ai-context-usage"), egui::Sense::click());
    let limit = limit.max(1);
    let ratio = used as f32 / limit as f32;
    let percent = (ratio * 100.0).round() as u32;
    let color = if ratio >= 0.9 {
        theme::danger()
    } else if ratio >= 0.7 {
        theme::warn()
    } else {
        theme::accent()
    };
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), theme::hover_bg());
    }
    // Prototype .context-pill: one compact 31px ring with just the % inside;
    // the detailed token counts live in the hover tooltip.
    let center = rect.center();
    let radius = 15.8;
    let painter = ui.painter();
    painter.circle_filled(center, radius, theme::soft());
    let progress = ratio.clamp(0.0, 1.0);
    if progress > 0.0 {
        let segments = ((progress * 48.0).ceil() as usize).max(2);
        let start = -std::f32::consts::FRAC_PI_2;
        let mut points = Vec::with_capacity(segments + 1);
        for step in 0..=segments {
            let angle = start + std::f32::consts::TAU * progress * (step as f32 / segments as f32);
            points.push(Pos2::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            ));
        }
        painter.add(egui::Shape::line(points, Stroke::new(3.2_f32, color)));
    }
    let percent_text = if used > 0 && percent == 0 {
        "<1%".to_string()
    } else {
        format!("{percent}%")
    };
    painter.text(
        center,
        Align2::CENTER_CENTER,
        percent_text,
        FontId::monospace(if percent >= 100 { 8.2 } else { 9.4 }),
        if response.hovered() {
            theme::text()
        } else if ratio >= 0.7 {
            color
        } else {
            theme::muted()
        },
    );
    let percent_detail = ratio * 100.0;
    let usage_source = if reported {
        i18n::tr("模型返回的用量统计")
    } else {
        i18n::tr("根据当前对话估算（模型未返回用量）")
    };
    let token_pair = format!(
        "{} / {}",
        format_context_tokens(used),
        format_context_tokens(limit)
    );
    let mut tooltip = match i18n::language() {
        UiLanguage::En => format!(
            "Context usage: {}{percent_detail:.1}% ({token_pair} tokens)\nSource: {usage_source}\nClick to open quick choices for model, context budget, and thinking effort",
            if reported { "" } else { "~" },
        ),
        UiLanguage::ZhCn => format!(
            "上下文用量：{}{percent_detail:.1}%（{token_pair} tokens）\n来源：{usage_source}\n点击打开模型、上下文预算和思考强度快捷选择",
            if reported { "" } else { "约 " },
        ),
    };
    if ratio >= 0.9 {
        tooltip.push('\n');
        tooltip.push_str(i18n::tr(
            "已接近或超过上下文预算：可调大「上下文预算」，或归档当前任务后新建任务。",
        ));
    }
    response
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Four-point sparkle used by the Calm Desk Agent surfaces. Painted instead
/// of using a Unicode symbol so it looks the same on every Windows font.
fn paint_sparkle(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let stroke = Stroke::new(1.15_f32, color);
    painter.line_segment(
        [center + Vec2::new(0.0, -radius), center + Vec2::new(0.0, radius)],
        stroke,
    );
    painter.line_segment(
        [center + Vec2::new(-radius, 0.0), center + Vec2::new(radius, 0.0)],
        stroke,
    );
    let d = radius * 0.5;
    let shorter = Stroke::new(0.85_f32, color);
    painter.line_segment([center + Vec2::new(-d, -d), center + Vec2::new(d, d)], shorter);
    painter.line_segment([center + Vec2::new(d, -d), center + Vec2::new(-d, d)], shorter);
}

fn draw_empty_state(ui: &mut Ui, mode: AgentMode, input: &mut String) {
    let (title, hint) = match mode {
        AgentMode::ReadOnly => (
            "先看看当前情况",
            "Agent 能读取什么、能否写入或执行，取决于当前选择的目录权限和终端权限。需要确认的操作会在弹窗中说明。",
        ),
        AgentMode::ReadOnlyCommand => (
            "先只读排查再出方案",
            "当前为「只读命令」模式：Agent 可直接执行通过安全校验的单行只读检查命令来总结现状和排查问题；写操作与危险命令一律拒绝。",
        ),
        AgentMode::ReadWrite => (
            "描述你要完成的任务",
            "Agent 能读取什么、能否写入或执行，取决于当前选择的目录权限和终端权限。需要确认的操作会在弹窗中说明。",
        ),
    };
    ui.add_space(20.0);
    let (glyph_rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), egui::Sense::hover());
    ui.painter().rect_filled(
        glyph_rect,
        Rounding::same(11.0),
        theme::alpha(theme::accent(), 20),
    );
    paint_sparkle(ui.painter(), glyph_rect.center(), 8.5, theme::accent());
    ui.add_space(10.0);
    ui.label(
        RichText::new("本地 Agent")
            .font(theme::mono_font(8.6))
            .color(theme::muted()),
    );
    ui.add_space(3.0);
    ui.label(
        RichText::new(title)
            .font(theme::heading_font(19.0))
            .color(theme::text()),
    );
    ui.add_space(6.0);
    ui.add(egui::Label::new(RichText::new(hint).size(11.5).color(theme::muted())).wrap());
    ui.add_space(18.0);
    ui.label(RichText::new("可以这样开始").size(10.0).color(theme::faint()));
    ui.add_space(6.0);
    for suggestion in [
        "看下当前终端有什么报错",
        "用 service-triage 技能排查 nginx 为什么起不来",
        "检查服务器当前的 CPU、内存和磁盘负载",
    ] {
        let suggestion = i18n::tr(suggestion);
        if widgets::button_sized(ui, suggestion, Btn::Ghost, 30.0, 11.0).clicked() {
            *input = suggestion.to_string();
        }
        ui.add_space(5.0);
    }
}

fn role_label(
    ui: &mut Ui,
    text: &str,
    streaming: bool,
    actions: &mut Vec<AiAction>,
    copy: Option<&str>,
) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
        ui.painter().rect_filled(
            rect,
            Rounding::same(7.0),
            theme::alpha(theme::accent(), 22),
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "RS",
            FontId::proportional(8.2),
            theme::accent_text(),
        );
        ui.add_space(2.0);
        ui.label(egui::RichText::new(text).size(9.8).color(theme::muted()));
        let _ = streaming;
        if let Some(copy) = copy {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::button_sized(ui, i18n::tr("复制"), Btn::Subtle, 20.0, 10.0).clicked() {
                    actions.push(AiAction::Copy(copy.to_string()));
                }
            });
        }
    });
}

fn draw_user_message(ui: &mut Ui, text: &str, references: &[AiReference]) {
    let max_width = (ui.available_width() * 0.92).max(120.0);
    let content_max = (max_width - 24.0).max(80.0);
    // Fit short messages to their content instead of stretching every bubble
    // to the full column width. Long messages still wrap at the same 92% cap.
    let measured_text_width = ui.fonts(|fonts| {
        fonts
            .layout(
                text.to_owned(),
                theme::body_font(12.3),
                Color32::PLACEHOLDER,
                content_max,
            )
            .size()
            .x
    });
    let inner_width = if references.is_empty() {
        (measured_text_width + 4.0).clamp(16.0, content_max)
    } else {
        content_max
    };
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.set_max_width(max_width);
        egui::Frame::none()
            .fill(theme::alpha(theme::accent(), 20))
            .stroke(Stroke::new(1.0_f32, theme::alpha(theme::accent(), 46)))
            .rounding(Rounding {
                nw: 12.0,
                ne: 12.0,
                sw: 12.0,
                se: 3.0,
            })
            .inner_margin(Margin::symmetric(12.0, 9.0))
            .show(ui, |ui| {
                ui.set_width(inner_width);
                // The outer message bubble is right-aligned, so its contents
                // must be switched back to top-down; otherwise the reference
                // card and wrapped text are laid out one glyph per line.
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(inner_width);
                    if !references.is_empty() {
                        for (index, reference) in references.iter().enumerate() {
                            egui::Frame::none()
                                .fill(theme::panel())
                                .stroke(Stroke::new(1.0_f32, theme::alpha(theme::accent(), 70)))
                                .rounding(Rounding::same(5.0))
                                .inner_margin(Margin::symmetric(8.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_width((inner_width - 18.0).max(80.0));
                                    ui.horizontal(|ui| {
                                        let _ = widgets::dot(ui, theme::accent(), 1.9);
                                        ui.label(
                                            RichText::new(reference_heading_label(
                                                index + 1,
                                                reference.lines,
                                                reference.chars,
                                            ))
                                            .size(9.8)
                                            .color(theme::accent_text()),
                                        );
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(reference.preview())
                                                .font(theme::mono_font(9.4))
                                                .color(theme::text_dim()),
                                        )
                                        .truncate(),
                                    );
                                });
                            ui.add_space(4.0);
                        }
                        ui.add_space(2.0);
                    }
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(text)
                                .size(12.3)
                                .color(theme::text_soft()),
                        )
                        .wrap(),
                    );
                });
            });
    });
}

fn draw_thinking_block(
    ui: &mut Ui,
    msg_index: usize,
    thinking: &str,
    streaming: bool,
) {
    let trimmed = thinking.trim();
    if trimmed.is_empty() {
        return;
    }
    let char_count = trimmed.chars().count();
    let state_id = ui.id().with(("ai-thinking-expanded", msg_index));
    let mut expanded = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(state_id))
        .unwrap_or(streaming);
    let header_label = match i18n::language() {
        UiLanguage::En => {
            if streaming {
                format!("Thinking · {char_count} chars (live)")
            } else {
                format!("Thinking · {char_count} chars")
            }
        }
        UiLanguage::ZhCn => {
            if streaming {
                format!("思考过程 · {char_count} 字符（实时）")
            } else {
                format!("思考过程 · {char_count} 字符")
            }
        }
    };
    egui::Frame::none()
        .fill(theme::panel_alt())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::symmetric(9.0, 5.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let resp = ui
                .horizontal(|ui| {
                    ui.label(
                        RichText::new(if expanded { "▾" } else { "▸" })
                            .font(theme::mono_font(9.5))
                            .color(theme::muted()),
                    );
                    ui.label(
                        RichText::new(&header_label)
                            .size(9.8)
                            .color(if streaming {
                                theme::accent_text()
                            } else {
                                theme::muted()
                            }),
                    );
                    if !expanded {
                        let tail = tail_chars(trimmed, 60);
                        ui.add(
                            egui::Label::new(
                                RichText::new(tail.replace('\n', " "))
                                    .size(9.5)
                                    .color(theme::faint()),
                            )
                            .truncate(),
                        );
                    }
                })
                .response;
            let toggle = ui
                .interact(
                    resp.rect,
                    ui.id().with(("ai-thinking-toggle", msg_index)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(i18n::tr("点击展开 / 收起完整思考过程"));
            if toggle.clicked() {
                expanded = !expanded;
                ui.ctx()
                    .data_mut(|data| data.insert_temp(state_id, expanded));
            }
            if expanded {
                ui.add_space(4.0);
                let max_h = if streaming { 200.0 } else { 320.0 };
                egui::ScrollArea::vertical()
                    .id_salt(("ai-thinking-scroll", msg_index))
                    .max_height(max_h)
                    .stick_to_bottom(streaming)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(trimmed)
                                    .size(10.6)
                                    .color(theme::text_dim()),
                            )
                            .wrap(),
                        );
                    });
            }
        });
    ui.add_space(4.0);
}

fn tail_chars(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        text.to_string()
    } else {
        let mut s = String::from("…");
        s.extend(text.chars().skip(total - max));
        s
    }
}

fn draw_assistant_message(
    ui: &mut Ui,
    msg_index: usize,
    text: &str,
    thinking: &str,
    streaming: bool,
    error: bool,
    round: usize,
    tools_used: usize,
    actions: &mut Vec<AiAction>,
) {
    let label = assistant_round_label(round, tools_used);
    role_label(
        ui,
        &label,
        streaming,
        actions,
        if !streaming && !text.trim().is_empty() {
            Some(text)
        } else {
            None
        },
    );
    if !thinking.trim().is_empty() {
        draw_thinking_block(ui, msg_index, thinking, streaming);
    }
    if streaming && text.is_empty() {
        if thinking.trim().is_empty() {
            ui.label(
                RichText::new(i18n::tr("正在等待模型响应…"))
                    .size(11.2)
                    .color(theme::muted()),
            );
        }
        return;
    }
    if streaming {
        let mut copy = text.to_string();
        if !copy.ends_with('▍') {
            copy.push('▍');
        }
        let frame = egui::Frame::none()
            .fill(theme::alpha(theme::accent(), 6))
            .inner_margin(Margin {
                left: 30.0,
                right: 2.0,
                top: 2.0,
                bottom: 2.0,
            })
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(copy).size(12.5).color(if error {
                        theme::danger()
                    } else {
                        theme::text_soft()
                    }))
                    .wrap(),
                );
            });
        let _ = frame;
        return;
    }
    if text.trim().is_empty() {
        return;
    }

    // Answer body: indented under its RS avatar with no heavy card, matching
    // the quiet hierarchy of the Calm Desk prototype.
    let frame = egui::Frame::none()
        .fill(Color32::TRANSPARENT)
        .inner_margin(Margin {
            left: 30.0,
            right: 0.0,
            top: 1.0,
            bottom: 1.0,
        })
        .show(ui, |ui| {
            let width = (ui.available_width() - 2.0).max(80.0);
            render_markdown(ui, text, error, width, actions);
        });
    let _ = frame;
}

enum MarkdownSegment {
    Prose(String),
    Code { lang: String, content: String },
}

fn split_markdown(text: &str) -> Vec<MarkdownSegment> {
    let mut segments = Vec::new();
    let mut prose = Vec::new();
    let mut code: Option<(String, Vec<String>)> = None;
    let flush_prose = |prose: &mut Vec<String>, segments: &mut Vec<MarkdownSegment>| {
        if !prose.is_empty() {
            let joined = prose.join("\n");
            let joined = joined.trim_matches('\n');
            if !joined.trim().is_empty() {
                segments.push(MarkdownSegment::Prose(joined.to_string()));
            }
            prose.clear();
        }
    };
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if let Some((lang, lines)) = code.take() {
                segments.push(MarkdownSegment::Code {
                    lang,
                    content: lines.join("\n"),
                });
            } else {
                flush_prose(&mut prose, &mut segments);
                let lang = rest
                    .trim()
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
                code = Some((lang, Vec::new()));
            }
            continue;
        }
        if let Some((_, lines)) = code.as_mut() {
            lines.push(line.to_string());
        } else {
            prose.push(line.to_string());
        }
    }
    if let Some((lang, lines)) = code {
        segments.push(MarkdownSegment::Code {
            lang,
            content: lines.join("\n"),
        });
    }
    flush_prose(&mut prose, &mut segments);
    segments
}

fn render_chat_table(ui: &mut Ui, rows: &[Vec<String>], width: f32, body: Color32) {
    if rows.is_empty() {
        return;
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    if columns != 2 || rows.len() < 2 {
        render_artifact_table(ui, rows);
        ui.add_space(4.0);
        return;
    }
    let header = &rows[0];
    let body_rows = &rows[1..];
    let mut label_width = 54.0_f32;
    for row in body_rows {
        let label = row.first().map(String::as_str).unwrap_or("");
        let measured = ui.fonts(|fonts| {
            fonts
                .layout(
                    label.to_owned(),
                    theme::heading_font(11.2),
                    Color32::PLACEHOLDER,
                    f32::INFINITY,
                )
                .size()
                .x
        });
        label_width = label_width.max(measured);
    }
    let label_width = label_width.clamp(54.0, 96.0);
    let gap = 10.0;
    let value_width = (width - label_width - gap).max(80.0);
    // A two-column table gets cramped in a narrow chat column. Below a
    // readable threshold, stack each row as a label followed by its value so
    // long entries keep the full width instead of breaking identifiers apart.
    if value_width < 190.0 {
        for (row_index, row) in body_rows.iter().enumerate() {
            let label = row.first().map(String::as_str).unwrap_or("");
            let value = row.get(1).map(String::as_str).unwrap_or("");
            ui.add(
                egui::Label::new(
                    egui::RichText::new(label)
                        .font(theme::heading_font(11.2))
                        .color(theme::text()),
                )
                .wrap(),
            );
            ui.add_space(2.0);
            let indent = 10.0;
            let value_width = (width - indent).max(80.0);
            ui.horizontal_top(|ui| {
                ui.add_space(indent);
                ui.vertical(|ui| {
                    ui.set_width(value_width);
                    inline_label(ui, value, body, 11.9, value_width, false);
                });
            });
            if row_index + 1 < body_rows.len() {
                ui.add_space(4.0);
                let (line_rect, _) = ui.allocate_exact_size(
                    Vec2::new(width.max(40.0), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(line_rect, 0.0, theme::soft());
                ui.add_space(5.0);
            }
        }
        return;
    }
    let header_font = theme::heading_font(9.6);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(label_width, 16.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(header.first().map(String::as_str).unwrap_or(""))
                        .font(header_font.clone())
                        .color(theme::faint()),
                );
            },
        );
        ui.add_space(gap);
        ui.label(
            egui::RichText::new(header.get(1).map(String::as_str).unwrap_or(""))
                .font(header_font)
                .color(theme::faint()),
        );
    });
    let (rule_rect, _) =
        ui.allocate_exact_size(Vec2::new(width.max(40.0), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rule_rect, 0.0, theme::soft());
    ui.add_space(5.0);
    for row in body_rows {
        let label = row.first().map(String::as_str).unwrap_or("");
        let value = row.get(1).map(String::as_str).unwrap_or("");
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(label_width);
                inline_label(ui, label, theme::text(), 11.2, label_width, true);
            });
            ui.add_space(gap);
            ui.vertical(|ui| {
                ui.set_width(value_width);
                inline_label(ui, value, body, 11.9, value_width, false);
            });
        });
        ui.add_space(5.0);
    }
}

fn render_chat_prose(ui: &mut Ui, prose: &str, width: f32, base_color: Color32) {
    let lines: Vec<&str> = prose.lines().collect();
    let mut index = 0;
    let mut last_was_list = false;
    while index < lines.len() {
        let raw = lines[index];
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            ui.add_space(6.0);
            last_was_list = false;
            index += 1;
            continue;
        }
        if parse_markdown_table_row(trimmed).is_some()
            && index + 1 < lines.len()
            && is_markdown_table_separator(lines[index + 1].trim())
        {
            let mut rows = Vec::new();
            if let Some(header) = parse_markdown_table_row(trimmed) {
                rows.push(header);
            }
            index += 2;
            while index < lines.len() {
                let row_line = lines[index].trim();
                if row_line.is_empty() {
                    break;
                }
                let Some(cells) = parse_markdown_table_row(row_line) else {
                    break;
                };
                rows.push(cells);
                index += 1;
            }
            render_chat_table(ui, &rows, width, base_color);
            last_was_list = false;
            continue;
        }
        if let Some((level, heading)) = markdown_heading(trimmed) {
            let size = match level {
                1 => 15.5,
                2 => 14.2,
                3 => 13.2,
                _ => 12.6,
            };
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(heading)
                        .font(theme::heading_font(size))
                        .color(theme::text()),
                )
                .wrap(),
            );
            ui.add_space(2.0);
            last_was_list = false;
            index += 1;
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(width.max(40.0), 1.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 0.0, theme::soft());
            ui.add_space(5.0);
            last_was_list = false;
            index += 1;
            continue;
        }
        if let Some(quote) = trimmed.strip_prefix('>') {
            render_markdown_list_item(
                ui,
                "▎",
                quote.trim_start(),
                0,
                theme::text_dim(),
                12.0,
                width,
                theme::muted(),
            );
            last_was_list = false;
            index += 1;
            continue;
        }
        if let Some((depth, marker, content)) = markdown_list_item(raw) {
            if !last_was_list {
                ui.add_space(1.0);
            }
            render_markdown_list_item(
                ui,
                &marker,
                content,
                depth,
                base_color,
                12.2,
                width,
                theme::muted(),
            );
            last_was_list = true;
            index += 1;
            continue;
        }
        if last_was_list {
            ui.add_space(2.0);
            last_was_list = false;
        }
        inline_label(ui, trimmed, base_color, 12.3, width, false);
        index += 1;
    }
}

fn render_markdown(ui: &mut Ui, text: &str, error: bool, width: f32, actions: &mut Vec<AiAction>) {
    let base_color = if error {
        theme::danger()
    } else {
        theme::text_soft()
    };
    for segment in split_markdown(text) {
        match segment {
            MarkdownSegment::Prose(prose) => render_chat_prose(ui, &prose, width, base_color),
            MarkdownSegment::Code { lang, content } => {
                let is_shell = matches!(
                    lang.to_ascii_lowercase().as_str(),
                    "bash" | "sh" | "shell" | "zsh" | "console"
                );
                let mut rendered = false;
                if is_shell {
                    for proposal in extract_commands(&format!("```{lang}\n{content}\n```")) {
                        draw_command_block(ui, &proposal.command, &proposal.risk, actions);
                        rendered = true;
                    }
                }
                if !rendered {
                    draw_code_block(
                        ui,
                        if lang.is_empty() { "text" } else { &lang },
                        &content,
                        actions,
                    );
                }
            }
        }
    }
}

fn markdown_heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|ch| *ch == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let text = line[level..].trim_start();
    if text.is_empty() {
        None
    } else {
        Some((level, text))
    }
}

/// Parse an unordered or ordered Markdown list item, preserving nesting depth.
/// Returns `(depth, marker, content)`.
fn markdown_list_item(line: &str) -> Option<(usize, String, &str)> {
    let trimmed = line.trim_start();
    let leading = &line[..line.len() - trimmed.len()];
    let indent_chars: usize = leading
        .chars()
        .map(|ch| if ch == '\t' { 2 } else { 1 })
        .sum();
    let depth = (indent_chars / 2).min(4);
    if let Some(item) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("• "))
    {
        let (marker, content) = if let Some(rest) = item.strip_prefix("[ ] ") {
            ("☐", rest)
        } else if let Some(rest) = item
            .strip_prefix("[x] ")
            .or_else(|| item.strip_prefix("[X] "))
        {
            ("☑", rest)
        } else {
            ("•", item)
        };
        return Some((depth, marker.to_string(), content.trim_end()));
    }
    let digits = trimmed.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if (1..=3).contains(&digits) {
        let rest = &trimmed[digits..];
        let mut chars = rest.chars();
        if matches!(chars.next(), Some('.' | ')')) && matches!(chars.next(), Some(' ')) {
            let content = rest[2..].trim_start();
            if !content.is_empty() {
                return Some((
                    depth,
                    trimmed[..digits + 1].to_string(),
                    content.trim_end(),
                ));
            }
        }
    }
    None
}

fn render_markdown_list_item(
    ui: &mut Ui,
    marker: &str,
    content: &str,
    depth: usize,
    color: Color32,
    size: f32,
    width: f32,
    marker_color: Color32,
) {
    let indent = depth as f32 * 14.0;
    let font = theme::body_font(size);
    let marker_width = ui
        .fonts(|fonts| {
            fonts
                .layout(
                    marker.to_owned(),
                    font.clone(),
                    Color32::PLACEHOLDER,
                    f32::INFINITY,
                )
                .size()
                .x
        })
        .max(6.0);
    let gap = 6.0;
    let available = width.min(ui.available_width()).max(80.0);
    let content_width = (available - indent - marker_width - gap).max(60.0);
    ui.horizontal_top(|ui| {
        ui.add_space(indent);
        let line_height = ui.fonts(|fonts| fonts.row_height(&font));
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(marker_width, line_height),
            egui::Sense::hover(),
        );
        ui.painter().text(
            rect.left_top(),
            Align2::LEFT_TOP,
            marker,
            font.clone(),
            marker_color,
        );
        ui.add_space(gap);
        ui.vertical(|ui| {
            ui.set_width(content_width);
            inline_label(ui, content, color, size, content_width, false);
        });
    });
    ui.add_space(3.0);
}

fn parse_markdown_table_row(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') {
        return None;
    }
    let inner = trimmed.trim_matches('|');
    let cells: Vec<String> = inner
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect();
    if cells.is_empty() {
        None
    } else {
        Some(cells)
    }
}

fn is_markdown_table_separator(line: &str) -> bool {
    let Some(cells) = parse_markdown_table_row(line) else {
        return false;
    };
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let trimmed = cell.trim().trim_matches(':');
            !trimmed.is_empty() && trimmed.chars().all(|ch| ch == '-' || ch == ' ')
        })
}

fn render_artifact_table(ui: &mut Ui, rows: &[Vec<String>]) {
    if rows.is_empty() {
        return;
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let salt = rows
        .first()
        .map(|row| row.join("|"))
        .unwrap_or_default();
    egui::ScrollArea::horizontal()
        .id_salt(("artifact-md-table-scroll", salt.clone()))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new(("artifact-md-table", salt))
                .num_columns(columns)
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for (row_index, cells) in rows.iter().enumerate() {
                        for column in 0..columns {
                            let text = cells
                                .get(column)
                                .map(String::as_str)
                                .unwrap_or("")
                                .trim_matches('`');
                            ui.add(egui::Label::new(
                                egui::RichText::new(text)
                                    .font(if row_index == 0 {
                                        theme::heading_font(10.8)
                                    } else {
                                        theme::body_font(10.8)
                                    })
                                    .color(if row_index == 0 {
                                        theme::text()
                                    } else {
                                        theme::text_soft()
                                    }),
                            ));
                        }
                        ui.end_row();
                    }
                });
        });
}

fn render_artifact_prose(ui: &mut Ui, prose: &str, width: f32, body: Color32) {
    let lines: Vec<&str> = prose.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        if trimmed.is_empty() {
            ui.add_space(5.0);
            index += 1;
            continue;
        }
        if parse_markdown_table_row(trimmed).is_some()
            && index + 1 < lines.len()
            && is_markdown_table_separator(lines[index + 1].trim())
        {
            let mut rows = Vec::new();
            if let Some(header) = parse_markdown_table_row(trimmed) {
                rows.push(header);
            }
            index += 2;
            while index < lines.len() {
                let row_line = lines[index].trim();
                if row_line.is_empty() {
                    break;
                }
                let Some(cells) = parse_markdown_table_row(row_line) else {
                    break;
                };
                rows.push(cells);
                index += 1;
            }
            render_artifact_table(ui, &rows);
            ui.add_space(4.0);
            continue;
        }
        if let Some((level, heading)) = markdown_heading(trimmed) {
            let size = match level {
                1 => 17.5,
                2 => 14.5,
                3 => 13.0,
                _ => 12.2,
            };
            if level <= 2 {
                ui.add_space(2.0);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(heading)
                        .font(theme::heading_font(size))
                        .color(theme::text()),
                )
                .wrap(),
            );
            ui.add_space(1.0);
            index += 1;
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 0.0, theme::border());
            ui.add_space(4.0);
            index += 1;
            continue;
        }
        if let Some(quote) = trimmed.strip_prefix('>') {
            inline_label(
                ui,
                &format!("▎ {}", quote.trim_start()),
                theme::text_dim(),
                12.0,
                width - 8.0,
                false,
            );
            index += 1;
            continue;
        }
        if let Some((depth, marker, content)) = markdown_list_item(lines[index]) {
            render_markdown_list_item(
                ui,
                &marker,
                content,
                depth,
                body,
                12.2,
                width,
                theme::muted(),
            );
            index += 1;
            continue;
        }
        inline_label(ui, trimmed, body, 12.2, width, false);
        index += 1;
    }
}

/// Read-only Markdown preview for generated artifacts. Reuses the chat
/// renderer's inline emphasis (`**bold**`, `` `code` ``), lists and fenced
/// code, with document-style heading sizes and simple table rendering. It
/// never executes fenced shell blocks — artifacts are reference documents,
/// not approvals.
pub fn render_artifact_markdown(ui: &mut Ui, text: &str, width: f32) {
    let width = width.max(80.0);
    let body = theme::text_soft();
    for segment in split_markdown(text) {
        match segment {
            MarkdownSegment::Prose(prose) => render_artifact_prose(ui, &prose, width, body),
            MarkdownSegment::Code { lang, content } => {
                egui::Frame::none()
                    .fill(theme::input_bg())
                    .stroke(Stroke::new(1.0_f32, theme::border()))
                    .rounding(Rounding::same(theme::radius::SM))
                    .inner_margin(Margin::symmetric(9.0, 7.0))
                    .show(ui, |ui| {
                        ui.set_width((width - 20.0).max(60.0));
                        if !lang.trim().is_empty() {
                            ui.label(
                                egui::RichText::new(lang.trim())
                                    .font(theme::mono_font(9.2))
                                    .color(theme::muted()),
                            );
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(content.trim_end())
                                    .font(theme::mono_font(10.8))
                                    .color(theme::text_dim()),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(4.0);
            }
        }
    }
}

/// epaint only offers a word-boundary break at whitespace, CJK ideographs and
/// before CJK characters. A `、`-separated run of Latin code tokens (common in
/// table cells such as "`bin`、`sbin`、...") therefore has no break point and
/// gets split mid-token when it overflows. A hair space after the enumeration
/// comma gives epaint that break point without a visible gap.
fn breakable_plain(text: &str) -> String {
    if !text.contains('、') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        out.push(ch);
        if ch == '、' && chars.peek().is_some_and(|next| !next.is_whitespace()) {
            out.push('\u{200A}');
        }
    }
    out
}

fn inline_label(
    ui: &mut Ui,
    text: &str,
    base_color: Color32,
    size: f32,
    wrap_width: f32,
    heading: bool,
) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width.max(40.0);
    // Prefer word boundaries so English identifiers (e.g. `defaults`) and
    // timestamps (`15:52`) are not split mid-token. epaint still falls back to
    // character-level breaks for an over-long unbroken token, so the answer
    // can never slide under the panel edge or be clipped on narrow windows.
    job.wrap.break_anywhere = false;
    let base_font = if heading {
        theme::heading_font(size)
    } else {
        FontId::proportional(size)
    };
    let strong_font = theme::heading_font(size);
    let code_font = theme::mono_font(size - 0.5);
    let mut rest = text;
    while !rest.is_empty() {
        let code_pos = rest.find('`');
        let bold_pos = rest.find("**");
        let next = match (code_pos, bold_pos) {
            (Some(a), Some(b)) => Some(if a <= b { (a, true) } else { (b, false) }),
            (Some(a), None) => Some((a, true)),
            (None, Some(b)) => Some((b, false)),
            (None, None) => None,
        };
        let Some((pos, is_code)) = next else {
            let chunk = breakable_plain(rest);
            job.append(
                &chunk,
                0.0,
                egui::TextFormat {
                    font_id: base_font.clone(),
                    color: base_color,
                    ..Default::default()
                },
            );
            break;
        };
        if pos > 0 {
            let chunk = breakable_plain(&rest[..pos]);
            job.append(
                &chunk,
                0.0,
                egui::TextFormat {
                    font_id: base_font.clone(),
                    color: base_color,
                    ..Default::default()
                },
            );
        }
        rest = &rest[pos..];
        let marker = if is_code { "`" } else { "**" };
        if let Some(end) = rest[marker.len()..].find(marker) {
            let content = &rest[marker.len()..marker.len() + end];
            let format = if is_code {
                egui::TextFormat {
                    font_id: code_font.clone(),
                    color: theme::cyan(),
                    ..Default::default()
                }
            } else {
                egui::TextFormat {
                    font_id: strong_font.clone(),
                    color: theme::text(),
                    ..Default::default()
                }
            };
            job.append(content, 0.0, format);
            rest = &rest[marker.len() + end + marker.len()..];
        } else {
            job.append(
                marker,
                0.0,
                egui::TextFormat {
                    font_id: base_font.clone(),
                    color: base_color,
                    ..Default::default()
                },
            );
            rest = &rest[marker.len()..];
        }
    }
    ui.add(egui::Label::new(job));
}

fn draw_command_block(ui: &mut Ui, command: &str, risk: &Risk, actions: &mut Vec<AiAction>) {
    egui::Frame::none()
        .fill(theme::input_bg())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(7.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Frame::none()
                .fill(theme::panel())
                .inner_margin(Margin::symmetric(9.0, 5.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("bash")
                                .font(theme::mono_font(10.5))
                                .color(theme::text_dim()),
                        );
                        let (label, color) = match risk {
                            Risk::Safe => (i18n::tr("普通命令"), theme::ok()),
                            Risk::Caution(_) => (i18n::tr("谨慎"), theme::warn()),
                            Risk::Dangerous(_) => (i18n::tr("高危"), theme::danger()),
                        };
                        let _ = widgets::badge(
                            ui,
                            label,
                            color,
                            theme::alpha(color, 20),
                            theme::alpha(color, 90),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::small_button(ui, i18n::tr("填入输入框"), Btn::Accent).clicked() {
                                actions.push(AiAction::InsertCompose(command.to_string()));
                            }
                            if widgets::small_button(ui, i18n::tr("加入自定义"), Btn::Outline)
                                .on_hover_text(i18n::tr("把这个 Agent 命令保存到终端工具栏的「命令」菜单"))
                                .clicked()
                            {
                                actions.push(AiAction::AddCustomCommand(command.to_string()));
                            }
                        });
                    });
                });
            egui::Frame::none()
                .fill(theme::input_bg())
                .inner_margin(Margin::symmetric(9.0, 7.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(command)
                                .font(theme::mono_font(11.5))
                                .color(theme::accent_text()),
                        )
                        .wrap(),
                    );
                });
        });
    ui.add_space(5.0);
}

fn draw_code_block(ui: &mut Ui, lang: &str, content: &str, actions: &mut Vec<AiAction>) {
    egui::Frame::none()
        .fill(theme::input_bg())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(7.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Frame::none()
                .fill(theme::panel())
                .inner_margin(Margin::symmetric(9.0, 5.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(lang)
                                .font(theme::mono_font(10.5))
                                .color(theme::text_dim()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::small_button(ui, i18n::tr("复制"), Btn::Subtle).clicked() {
                                actions.push(AiAction::Copy(content.to_string()));
                            }
                        });
                    });
                });
            egui::Frame::none()
                .fill(theme::input_bg())
                .inner_margin(Margin::symmetric(9.0, 7.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(truncate_chars(content, 4000))
                                .font(theme::mono_font(11.5))
                                .color(theme::accent_text()),
                        )
                        .wrap(),
                    );
                });
        });
    ui.add_space(5.0);
}

fn tool_arg_lines(name: &str, args: &Value) -> Vec<String> {
    match name {
        "terminal_execute" | "local_execute" => {
            let mut lines = Vec::new();
            if let Some(cmd) = args.get("command").and_then(Value::as_str) {
                lines.push(format!("$ {cmd}"));
            }
            if let Some(reason) = args.get("reason").and_then(Value::as_str) {
                if !reason.trim().is_empty() {
                    lines.push(format!("{}{reason}", i18n::tr("原因：")));
                }
            }
            lines
        }
        "terminal_type" => args
            .get("text")
            .and_then(Value::as_str)
            .map(|text| vec![format!("{}{text}", i18n::tr("写入输入行："))])
            .unwrap_or_default(),
        "terminal_read" => args
            .get("lines")
            .and_then(Value::as_u64)
            .map(|n| vec![read_active_terminal_lines(n)])
            .unwrap_or_else(|| vec![read_active_terminal_lines(120)]),
        "read" | "ls" | "grep" | "find" => args
            .get("path")
            .and_then(Value::as_str)
            .map(|path| vec![format!("{}{path}", i18n::tr("路径："))])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn tool_badges(item: &AgentItem) -> Vec<(String, Color32)> {
    let AgentItem::Tool { name, args, .. } = item
    else {
        return Vec::new();
    };
    let mut badges = Vec::new();
    // Lifecycle state (等待审批 / 运行中 / 已回读 / 失败 / 已拒绝 / 已取消)
    // is rendered once, in the header's right-hand status cluster. Badges here
    // describe the tool's kind and risk only.
    if name == "terminal_execute" || name == "local_execute" {
        if let Some(command) = args.get("command").and_then(Value::as_str) {
            let risk = rs_shell_core::safety::assess(command);
            let (label, color) = match risk {
                Risk::Safe => (i18n::tr("普通命令"), theme::ok()),
                Risk::Caution(_) => (i18n::tr("谨慎"), theme::warn()),
                Risk::Dangerous(_) => (i18n::tr("高危"), theme::danger()),
            };
            badges.push((label.into(), color));
        }
    } else if name == "terminal_type" {
        badges.push((i18n::tr("写输入行").into(), theme::warn()));
    } else if is_read_only_tool(name) {
        badges.push((i18n::tr("只读").into(), theme::muted()));
    }
    badges
}

/// Tools that only inspect state or files. Their cards are collapsed by default
/// so a quick status lookup does not fill the transcript; clicking the header
/// reveals the arguments and result.
fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        "read"
            | "ls"
            | "grep"
            | "find"
            | "session_info"
            | "terminal_list"
            | "terminal_read"
            | "server_info"
    )
}

fn draw_tool_item(ui: &mut Ui, item: &AgentItem, actions: &mut Vec<AiAction>) {
    let AgentItem::Tool {
        id,
        name,
        args,
        output,
        is_error,
        running,
        approval,
        started,
        elapsed,
        ..
    } = item
    else {
        return;
    };
    let expand_state_id = ui.id().with(("ai-tool-expanded", id.as_str()));
    let auto_expanded = *running || *is_error;
    let mut expanded = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(expand_state_id))
        .unwrap_or(auto_expanded);
    let pending_approval = matches!(approval, Some(ToolApproval::Pending));
    let (status, status_color) = if pending_approval {
        (i18n::tr("等待审批"), theme::warn())
    } else if *running {
        (i18n::tr("运行中"), theme::warn())
    } else if matches!(approval, Some(ToolApproval::Denied)) {
        (i18n::tr("已拒绝"), theme::danger())
    } else if matches!(approval, Some(ToolApproval::Cancelled)) {
        (i18n::tr("已取消"), theme::muted())
    } else if *is_error {
        (i18n::tr("失败"), theme::danger())
    } else if name == "terminal_execute" && output.is_some() {
        (i18n::tr("已回读"), theme::ok())
    } else {
        (i18n::tr("完成"), theme::ok())
    };
    let duration = if *running {
        Some(format_duration(started.elapsed()))
    } else {
        elapsed.map(format_duration)
    };
    let exit = output.as_deref().and_then(parse_exit_code);
    let arg_lines = tool_arg_lines(name, args);
    let summary = arg_lines
        .first()
        .map(|line| truncate_chars(line, 96))
        .unwrap_or_default();
    let border_color = if *is_error {
        theme::danger()
    } else if *running {
        theme::warn()
    } else {
        theme::border()
    };

    egui::Frame::none()
        .fill(theme::panel3())
        .stroke(Stroke::new(1.0_f32, border_color))
        .rounding(Rounding::same(theme::radius::MD))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let header = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(if expanded { "▾" } else { "▸" })
                            .font(theme::mono_font(10.0))
                            .color(theme::muted()),
                    );
                    let _ = widgets::dot(ui, status_color, 2.0);
                    ui.label(
                        RichText::new(name)
                            .font(theme::mono_font(11.0))
                            .color(theme::text()),
                    );
                    for (label, color) in tool_badges(item) {
                        let _ = widgets::badge(
                            ui,
                            &label,
                            color,
                            theme::alpha(color, 16),
                            theme::alpha(color, 70),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(status)
                                .size(10.2)
                                .color(status_color),
                        );
                        if let Some(duration) = &duration {
                            ui.label(
                                RichText::new(duration)
                                    .font(theme::mono_font(9.6))
                                    .color(theme::muted()),
                            );
                        }
                        if name == "terminal_execute" {
                            if let Some(exit) = exit {
                                ui.label(
                                    RichText::new(format!("exit {exit}"))
                                        .font(theme::mono_font(9.6))
                                        .color(if exit == 0 {
                                            theme::muted()
                                        } else {
                                            theme::danger()
                                        }),
                                );
                            }
                        }
                    });
                })
                .response;
            let toggle = ui
                .interact(
                    header.rect,
                    ui.id().with(("ai-tool-toggle", id.as_str())),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(i18n::tr("点击展开 / 收起工具详情"));
            if toggle.clicked() {
                expanded = !expanded;
                ui.ctx()
                    .data_mut(|data| data.insert_temp(expand_state_id, expanded));
            }

            if !expanded && !summary.is_empty() {
                ui.add_space(1.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(&summary)
                            .font(theme::mono_font(10.2))
                            .color(theme::muted()),
                    )
                    .truncate(),
                );
            }

            if expanded {
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(rect, 0.0, theme::soft());
                let has_output = output.is_some();
                if !arg_lines.is_empty() || has_output {
                    egui::Frame::none()
                        .fill(theme::input_bg())
                        .inner_margin(Margin::symmetric(10.0, 7.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if let Some(command) = args
                                .get("command")
                                .and_then(|value| value.as_str())
                                .or_else(|| {
                                    (name == "terminal_type")
                                        .then(|| args.get("text").and_then(|v| v.as_str()))
                                        .flatten()
                                })
                            {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(if name == "terminal_type" {
                                            i18n::tr("写入输入行（不回车）")
                                        } else {
                                            i18n::tr("命令")
                                        })
                                        .size(10.0)
                                        .color(theme::muted()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if widgets::small_button(
                                            ui,
                                            i18n::tr("复制命令"),
                                            Btn::Ghost,
                                        )
                                        .clicked()
                                        {
                                            actions.push(AiAction::Copy(command.to_string()));
                                        }
                                    });
                                });
                            }
                            for (index, line) in arg_lines.iter().enumerate() {
                                let color = if name == "terminal_execute" && index == 0 {
                                    theme::text()
                                } else {
                                    theme::muted()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_chars(line, 2000))
                                            .font(theme::mono_font(11.5))
                                            .color(color),
                                    )
                                    .wrap(),
                                );
                            }
                            if let Some(output) = output {
                                let preview = truncate_chars(output.trim_end(), 1800);
                                if !preview.is_empty() {
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(preview)
                                                .font(theme::mono_font(11.0))
                                                .color(if *is_error {
                                                    theme::danger()
                                                } else {
                                                    theme::muted()
                                                }),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                        });
                }
            }
        });
}

fn parse_exit_code(output: &str) -> Option<i32> {
    let start = output.rfind("[exit code ")?;
    let rest = &output[start + "[exit code ".len()..];
    let end = rest.find(']')?;
    rest[..end].trim().parse().ok()
}

fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs_f32();
    if secs < 0.05 {
        "<0.1 s".into()
    } else if secs < 60.0 {
        format!("{secs:.1} s")
    } else {
        format!("{} m", (secs / 60.0).floor() as u64)
    }
}

/// A tool restored from a saved session has no real elapsed duration. Never
/// fall back to `started.elapsed()` for it: `started` is only "when this
/// process restored the item", so a completed card would appear to keep
/// ticking. Only freshly measured durations are shown, and never while running.
fn tool_duration_label(running: bool, elapsed: Option<Duration>) -> Option<String> {
    if running {
        None
    } else {
        elapsed.map(format_duration)
    }
}

fn draw_notice(ui: &mut Ui, text: &str) {
    let is_error = text.starts_with("错误") || text.starts_with("Error");
    let color = if is_error {
        theme::danger()
    } else {
        theme::warn()
    };
    egui::Frame::none()
        .fill(theme::alpha(color, 12))
        .stroke(Stroke::new(1.0_f32, theme::alpha(color, 65)))
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::symmetric(9.0, 6.0))
        .show(ui, |ui| {
            // Notices are app/agent status text (never raw user or terminal
            // data). Exact static notices can be covered by the app dictionary;
            // dynamically generated English text passes through unchanged.
            ui.add(egui::Label::new(RichText::new(text).size(11.5).color(color)).wrap());
        });
}

/// Display label for the composer's thinking-effort choices. The core enum's
/// `label()` is shared with Settings, where `Off` is shown as "关闭" (which the
/// common dictionary maps to "Close"); the AI panel needs "Off" instead.
fn reasoning_effort_label(effort: ReasoningEffort) -> &'static str {
    match (i18n::language(), effort) {
        (UiLanguage::En, ReasoningEffort::Off) => "Off",
        _ => effort.label(),
    }
}

/// Suffix for a target-terminal row that is currently unavailable. Chinese
/// sits directly against the endpoint with full-width brackets; English needs
/// a leading space and ASCII brackets.
fn unavailable_suffix(available: bool) -> String {
    if available {
        String::new()
    } else if i18n::language() == UiLanguage::En {
        format!(" {}", i18n::tr("（不可用）"))
    } else {
        "（不可用）".to_string()
    }
}

/// Header label of the multi-select target-terminal picker.
fn target_terminal_label(selected: &[TerminalTargetChoice]) -> String {
    if selected.is_empty() {
        i18n::tr("目标终端 · 未选择").to_string()
    } else if selected.len() <= 2 {
        format!(
            "{}{}",
            i18n::tr("目标终端 · "),
            selected
                .iter()
                .map(|choice| choice.term_id.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        )
    } else {
        format!(
            "{}{} {}",
            i18n::tr("目标终端 · "),
            selected.len(),
            i18n::tr("个已选")
        )
    }
}

fn target_terminal_hover(selected: &[TerminalTargetChoice]) -> String {
    if selected.is_empty() {
        return i18n::tr(
            "尚未选择目标终端：Agent 现在无法读取或执行终端命令。点击选择一台或多台已连接终端。",
        )
        .to_string();
    }
    target_terminal_hover_in(i18n::language(), selected)
}

fn target_terminal_hover_in(lang: UiLanguage, selected: &[TerminalTargetChoice]) -> String {
    let entries = selected
        .iter()
        .map(|choice| format!("{} · {}", choice.term_id, choice.title))
        .collect::<Vec<_>>();
    match lang {
        UiLanguage::En => format!(
            "Selected: {}\nSwitching UI tabs does not change the targets; they cannot be changed while a task is running.",
            entries.join(", ")
        ),
        UiLanguage::ZhCn => format!(
            "已选择：{}\n切换界面标签页不会改变目标；任务运行期间不能修改。",
            entries.join("、")
        ),
    }
}

fn referenced_selections(count: usize) -> String {
    referenced_selections_in(i18n::language(), count)
}

fn referenced_selections_in(lang: UiLanguage, count: usize) -> String {
    match lang {
        UiLanguage::En => format!(
            "Referenced {count} terminal {}",
            if count == 1 { "selection" } else { "selections" }
        ),
        UiLanguage::ZhCn => format!("已引用 {count} 段终端选区"),
    }
}

fn lines_and_chars(lines: usize, chars: usize) -> String {
    lines_and_chars_in(i18n::language(), lines, chars)
}

fn lines_and_chars_in(lang: UiLanguage, lines: usize, chars: usize) -> String {
    match lang {
        UiLanguage::En => format!(
            "{lines} {} · {chars} {}",
            if lines == 1 { "line" } else { "lines" },
            if chars == 1 { "char" } else { "chars" },
        ),
        UiLanguage::ZhCn => format!("{lines} 行 · {chars} 字符"),
    }
}

/// One-line heading above a user-message reference card, e.g.
/// `引用 1 · 1 行 · 57 字符` / `Reference 1 · 1 line · 57 chars`.
fn reference_heading_label(index: usize, lines: usize, chars: usize) -> String {
    format!(
        "{} {index} · {}",
        i18n::tr("引用"),
        lines_and_chars(lines, chars)
    )
}

fn assistant_round_label(round: usize, tools_used: usize) -> String {
    assistant_round_label_in(i18n::language(), round, tools_used)
}

fn assistant_round_label_in(lang: UiLanguage, round: usize, tools_used: usize) -> String {
    match lang {
        UiLanguage::En => {
            if tools_used > 0 {
                format!("AGENT · Round {round} · Tools used: {tools_used}")
            } else {
                format!("AGENT · Round {round}")
            }
        }
        UiLanguage::ZhCn => {
            if tools_used > 0 {
                format!("AGENT · 第 {round} 轮 · 已用工具 {tools_used} 次")
            } else {
                format!("AGENT · 第 {round} 轮")
            }
        }
    }
}

/// Human-readable target for `terminal_read` argument lines.
fn read_active_terminal_lines(n: u64) -> String {
    read_active_terminal_lines_in(i18n::language(), n)
}

fn read_active_terminal_lines_in(lang: UiLanguage, n: u64) -> String {
    match lang {
        UiLanguage::En => format!("Read the last {n} lines of the active terminal"),
        UiLanguage::ZhCn => format!("读取活动终端最近 {n} 行"),
    }
}

/// Context-compaction result banner. The Chinese wording is kept byte-for-byte
/// for the default language; English gets its own complete sentence order.
fn compaction_done_notice(lang: UiLanguage, before_tokens: usize, after_tokens: usize) -> String {
    match lang {
        UiLanguage::En => format!(
            "-------------------------Context compacted------------------\nContext estimate: {before_tokens} → {after_tokens} tokens (earlier turns were replaced by an automatic summary; recent work can continue)"
        ),
        UiLanguage::ZhCn => format!(
            "-------------------------上下文已压缩------------------\n上下文估算：{before_tokens} → {after_tokens} tokens（较早对话已替换为自动摘要，最近任务可继续）"
        ),
    }
}

fn compaction_failed_notice(lang: UiLanguage, before_tokens: usize, message: &str) -> String {
    match lang {
        UiLanguage::En => format!(
            "--------------Context compaction failed-----------------\nAbout {before_tokens} tokens before compaction: {message}"
        ),
        UiLanguage::ZhCn => format!(
            "--------------上下文压缩失败-----------------\n压缩前约 {before_tokens} tokens：{message}"
        ),
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut result: String = text.chars().take(max).collect();
        result.push('…');
        result
    }
}

#[cfg(test)]
mod context_usage_tests {
    use super::*;

    #[test]
    fn provider_usage_overrides_local_estimate_and_new_input_clears_it() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.context_window = 32_768;
        let (used, reported) = panel.context_used_tokens();
        assert!(!reported);
        assert_eq!(used, 800, "initial fixed prompt/tools allowance");

        panel.handle_event(AgentEvent::Usage {
            prompt_tokens: 300,
            completion_tokens: 50,
            total_tokens: 350,
        });
        let (used, reported) = panel.context_used_tokens();
        assert!(reported);
        assert_eq!(used, 350);

        panel.push_user_with_references("hello".into(), Vec::new());
        let (used, reported) = panel.context_used_tokens();
        assert!(!reported, "new input needs a fresh usage report");
        assert!(used > 800);
    }

    #[test]
    fn missing_total_uses_prompt_plus_completion() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.handle_event(AgentEvent::Usage {
            prompt_tokens: 120,
            completion_tokens: 30,
            total_tokens: 0,
        });
        let (used, reported) = panel.context_used_tokens();
        assert!(reported);
        assert_eq!(used, 150);
    }

    #[test]
    fn target_terminal_label_lists_multiple_selected_terminal_ids() {
        let choice = |term_id: &str| TerminalTargetChoice {
            term_id: term_id.into(),
            title: "demo".into(),
            endpoint: "127.0.0.1:2222".into(),
            selected: true,
            available: true,
        };
        assert!(target_terminal_label(&[choice("T01")]).contains("T01"));
        let two = target_terminal_label(&[choice("T01"), choice("T02")]);
        assert!(two.contains("T01 / T02"), "unexpected label: {two}");
        let many = target_terminal_label(&[
            choice("T01"),
            choice("T02"),
            choice("T03"),
            choice("T04"),
        ]);
        assert!(many.contains('4'), "unexpected label: {many}");
    }

    #[test]
    fn restored_completed_tool_has_no_fabricated_or_ticking_duration() {
        // Restored session items have no measured duration; `started` is just
        // the restore instant, so it must never be rendered as elapsed time.
        assert_eq!(tool_duration_label(false, None), None);
        assert_eq!(tool_duration_label(true, None), None);
        assert_eq!(
            tool_duration_label(false, Some(Duration::from_millis(8_100))),
            Some("8.1 s".to_string())
        );
        assert_eq!(
            tool_duration_label(false, Some(Duration::from_millis(20))),
            Some("<0.1 s".to_string())
        );
    }

    #[test]
    fn compaction_events_replace_progress_banner_and_reset_usage() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.handle_event(AgentEvent::ContextCompactionStarted {
            before_tokens: 26_000,
            context_window: 32_768,
        });
        assert!(panel.items.iter().any(|item| {
            matches!(item, AgentItem::Notice(text) if text.contains("正在压缩上下文"))
        }));
        assert_eq!(panel.status_line.as_deref(), Some("正在压缩上下文…"));

        panel.handle_event(AgentEvent::ContextCompacted {
            before_tokens: 26_000,
            after_tokens: 2_300,
            context_window: 32_768,
        });
        let notices: Vec<&str> = panel
            .items
            .iter()
            .filter_map(|item| match item {
                AgentItem::Notice(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            notices.len(),
            1,
            "placeholder must be replaced, not duplicated"
        );
        assert!(notices[0].starts_with("-------------------------上下文已压缩------------------"));
        assert!(notices[0].contains("26000 → 2300 tokens"));
        assert_eq!(panel.context_used_tokens(), (2_300, false));

        panel.handle_event(AgentEvent::Usage {
            prompt_tokens: 500,
            completion_tokens: 20,
            total_tokens: 520,
        });
        assert_eq!(panel.context_used_tokens(), (520, true));

        panel.handle_event(AgentEvent::ContextCompactionStarted {
            before_tokens: 30_000,
            context_window: 32_768,
        });
        panel.reset_chat();
        assert!(panel.items.is_empty());
        assert!(panel.context_used_tokens().0 < 1000);
    }
}

#[cfg(test)]
mod i18n_text_tests {
    use super::*;

    #[test]
    fn dynamic_reference_and_round_labels_use_english_word_order() {
        assert_eq!(lines_and_chars_in(UiLanguage::ZhCn, 1, 57), "1 行 · 57 字符");
        assert_eq!(lines_and_chars_in(UiLanguage::En, 1, 57), "1 line · 57 chars");
        assert_eq!(lines_and_chars_in(UiLanguage::En, 2, 3), "2 lines · 3 chars");
        assert_eq!(
            referenced_selections_in(UiLanguage::ZhCn, 2),
            "已引用 2 段终端选区"
        );
        assert_eq!(
            referenced_selections_in(UiLanguage::En, 1),
            "Referenced 1 terminal selection"
        );
        assert_eq!(
            referenced_selections_in(UiLanguage::En, 2),
            "Referenced 2 terminal selections"
        );
        assert_eq!(
            assistant_round_label_in(UiLanguage::ZhCn, 2, 0),
            "AGENT · 第 2 轮"
        );
        assert_eq!(
            assistant_round_label_in(UiLanguage::ZhCn, 2, 3),
            "AGENT · 第 2 轮 · 已用工具 3 次"
        );
        assert_eq!(
            assistant_round_label_in(UiLanguage::En, 2, 0),
            "AGENT · Round 2"
        );
        assert_eq!(
            assistant_round_label_in(UiLanguage::En, 2, 3),
            "AGENT · Round 2 · Tools used: 3"
        );
        assert_eq!(
            read_active_terminal_lines_in(UiLanguage::ZhCn, 120),
            "读取活动终端最近 120 行"
        );
        assert_eq!(
            read_active_terminal_lines_in(UiLanguage::En, 120),
            "Read the last 120 lines of the active terminal"
        );
    }

    #[test]
    fn compaction_notices_keep_chinese_default_and_english_generated() {
        let zh = compaction_done_notice(UiLanguage::ZhCn, 26_000, 2_300);
        assert!(zh.starts_with("-------------------------上下文已压缩------------------"));
        assert!(zh.contains("上下文估算：26000 → 2300 tokens"));
        let en = compaction_done_notice(UiLanguage::En, 26_000, 2_300);
        assert!(en.starts_with("-------------------------Context compacted------------------"));
        assert!(en.contains("Context estimate: 26000 → 2300 tokens"));
        assert!(!en.contains("上下文"));

        let zh_failed = compaction_failed_notice(UiLanguage::ZhCn, 26_000, "timeout");
        assert!(zh_failed.contains("上下文压缩失败"));
        assert!(zh_failed.contains("压缩前约 26000 tokens：timeout"));
        let en_failed = compaction_failed_notice(UiLanguage::En, 26_000, "timeout");
        assert!(en_failed.contains("Context compaction failed"));
        assert!(en_failed.contains("About 26000 tokens before compaction: timeout"));
        assert!(!en_failed.contains("上下文"));
    }

    #[test]
    fn target_terminal_hover_english_joins_with_commas() {
        let selected = vec![
            TerminalTargetChoice {
                term_id: "T01".into(),
                title: "web".into(),
                endpoint: "host:22".into(),
                selected: true,
                available: true,
            },
            TerminalTargetChoice {
                term_id: "T02".into(),
                title: "db".into(),
                endpoint: "host:22".into(),
                selected: true,
                available: true,
            },
        ];
        let en = target_terminal_hover_in(UiLanguage::En, &selected);
        assert!(en.starts_with("Selected: T01 · web, T02 · db"));
        assert!(en.contains("Switching UI tabs does not change the targets"));
        let zh = target_terminal_hover_in(UiLanguage::ZhCn, &selected);
        assert!(zh.starts_with("已选择：T01 · web、T02 · db"));
    }
}

#[cfg(test)]
mod english_render_audit {
    use super::*;
    use eframe::egui::{self, RawInput};
    use rs_shell_core::config::{TerminalFont, UiFont};

    fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_text(shape, out);
                }
            }
            _ => {}
        }
    }

    fn render(panel: &mut AiPanel, width: f32) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, UiFont::System, TerminalFont::Consolas);
        let mut texts = Vec::new();
        let mut input = RawInput::default();
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0)));
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(width);
                let _ = panel.draw(ui);
            });
        });
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    #[ignore = "manual English render audit; mutates the process-wide language"]
    fn english_render_contains_no_untranslated_chinese_ui_text() {
        i18n::set_language(UiLanguage::En);
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.status = AgentStatus::Ready;
        panel.model = "deepseek-flash".into();
        panel.model_choices = vec![
            "deepseek-flash".into(),
            "deepseek-v4-pro".into(),
            "a".into(),
            "b".into(),
            "c".into(),
        ];
        panel.deepseek = true;
        panel.context_window = 32_768;
        panel.terminal_targets = vec![TerminalTargetChoice {
            term_id: "T01".into(),
            title: "web".into(),
            endpoint: "10.0.0.5:22".into(),
            selected: true,
            available: true,
        }];

        let mut all = Vec::new();
        all.extend(render(&mut panel, 394.0)); // empty state

        panel.push_user_with_references(
            "hello".into(),
            vec![AiReference::terminal_selection("error line".into())],
        );
        panel.handle_event(AgentEvent::AssistantStart);
        panel.handle_event(AgentEvent::TextDelta("Hi there".into()));
        panel.handle_event(AgentEvent::ToolStart {
            id: "1".into(),
            name: "terminal_execute".into(),
            args: serde_json::json!({"command": "ls", "reason": "check"}),
        });
        panel.handle_event(AgentEvent::ToolEnd {
            id: "1".into(),
            name: "terminal_execute".into(),
            output: "[exit code 0] ok".into(),
            is_error: false,
        });
        panel.handle_event(AgentEvent::AgentSettled { aborted: false });
        panel.push_notice("Notice text");
        panel.handle_event(AgentEvent::ContextCompactionStarted {
            before_tokens: 26_000,
            context_window: 32_768,
        });
        panel.handle_event(AgentEvent::ContextCompacted {
            before_tokens: 26_000,
            after_tokens: 2_300,
            context_window: 32_768,
        });
        all.extend(render(&mut panel, 394.0));

        for (menu, name) in [
            (ComposerMenu::Directory, "directory"),
            (ComposerMenu::Terminal, "terminal"),
            (ComposerMenu::Model, "model"),
        ] {
            panel.composer_menu = Some(menu);
            let texts = render(&mut panel, 394.0);
            println!("--- menu {name}: {} texts", texts.len());
            all.extend(texts);
        }

        panel.status = AgentStatus::Failed("kernel stopped".into());
        all.extend(render(&mut panel, 394.0));

        let chinese: Vec<String> = all
            .iter()
            .filter(|text| {
                text.chars()
                    .any(|ch| matches!(ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF))
            })
            .cloned()
            .collect();
        i18n::set_language(UiLanguage::ZhCn);
        println!("CHINESE TEXTS: {chinese:#?}");
        assert!(
            chinese.is_empty(),
            "untranslated UI text rendered in English mode: {chinese:#?}"
        );
    }

    #[test]
    fn artifact_markdown_headings_are_level_aware_and_plain_text_unchanged() {
        assert_eq!(markdown_heading("# 部署 Nginx"), Some((1, "部署 Nginx")));
        assert_eq!(markdown_heading("###  检查清单"), Some((3, "检查清单")));
        assert_eq!(markdown_heading("####### too deep"), None);
        assert_eq!(markdown_heading("普通段落"), None);
        assert_eq!(markdown_heading("#"), None);
    }

    #[test]
    fn chat_markdown_list_items_keep_nesting_and_markers() {
        assert_eq!(
            markdown_list_item("- 第一项"),
            Some((0, "•".to_string(), "第一项"))
        );
        assert_eq!(
            markdown_list_item("  - 子项"),
            Some((1, "•".to_string(), "子项"))
        );
        assert_eq!(
            markdown_list_item("1. 更新软件包"),
            Some((0, "1.".to_string(), "更新软件包"))
        );
        assert_eq!(
            markdown_list_item("  12) 编号项"),
            Some((1, "12)".to_string(), "编号项"))
        );
        assert_eq!(
            markdown_list_item("- [x] 已确认"),
            Some((0, "☑".to_string(), "已确认"))
        );
        assert_eq!(markdown_list_item("普通段落"), None);
    }

    #[test]
    fn chat_markdown_tables_require_a_separator_row() {
        assert!(is_markdown_table_separator("| --- | --- |"));
        assert!(is_markdown_table_separator("|:---|---:|"));
        assert_eq!(
            parse_markdown_table_row("| 类型 | 条目 |"),
            Some(vec!["类型".to_string(), "条目".to_string()])
        );
        assert!(!is_markdown_table_separator("| 不是分隔行 |"));
    }

    #[test]
    fn busy_composer_renders_interrupt_queue_and_pending_rows() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.status = AgentStatus::Ready;
        panel.model = "deepseek-flash".into();
        panel.push_user_with_references("开始部署".into(), vec![]);
        panel.handle_event(AgentEvent::AssistantStart);
        panel.handle_event(AgentEvent::TextDelta("working".into()));
        panel.input = "先别装 k3s，先检查磁盘".into();
        panel.queued.push(QueuedPrompt {
            text: "做完这个再做 B".into(),
            references: Vec::new(),
        });

        let texts = render(&mut panel, 394.0);
        let joined = texts.join("\n");
        assert!(joined.contains("AI 工作中"), "{joined}");
        assert!(joined.contains("AI 正在运行"), "{joined}");
        assert!(joined.contains("插话"), "{joined}");
        assert!(joined.contains("排队"), "{joined}");
        assert!(joined.contains("Enter 插话（AI 收到并继续）"), "{joined}");
        assert!(joined.contains("排队中"), "{joined}");
        assert!(joined.contains("做完这个再做 B"), "{joined}");
    }

    #[test]
    fn terminal_permission_maps_readonly_command_mode() {
        assert_eq!(
            TerminalPermission::from_config(AgentMode::ReadOnlyCommand, true, false),
            TerminalPermission::ReadOnlyCommand
        );
        assert_eq!(TerminalPermission::ReadOnlyCommand.label(), "只读命令");
    }

    #[test]
    fn streaming_thinking_shows_tail_and_full_length() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.status = AgentStatus::Ready;
        panel.model = "glm-5".into();
        panel.deepseek = true;
        panel.push_user_with_references("排查问题".into(), vec![]);
        panel.handle_event(AgentEvent::AssistantStart);
        let long_thinking = format!("开头内容{}结尾标记XYZ", "分析".repeat(200));
        panel.handle_event(AgentEvent::ThinkingDelta(long_thinking));

        let texts = render(&mut panel, 394.0);
        let joined = texts.join("\n");
        assert!(joined.contains("思考过程"), "{joined}");
        assert!(joined.contains("结尾标记XYZ"), "full thinking should be rendered: {joined}");
        assert!(joined.contains("AI 工作中"), "{joined}");
    }

    #[test]
    fn reset_chat_drops_queued_messages() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.queued.push(QueuedPrompt {
            text: "after this".into(),
            references: Vec::new(),
        });
        panel.reset_chat();
        assert!(panel.queued.is_empty());
    }

    #[test]
    fn editing_a_queued_prompt_moves_it_back_into_the_composer() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.busy = true;
        panel.input = "still typing".into();
        panel
            .references
            .push(AiReference::terminal_selection("old reference".into()));
        panel.queued.push(QueuedPrompt {
            text: "first".into(),
            references: Vec::new(),
        });
        panel.queued.push(QueuedPrompt {
            text: "second".into(),
            references: Vec::new(),
        });

        panel.edit_queued(1);

        assert_eq!(panel.queued.len(), 1);
        assert_eq!(panel.queued[0].text, "first");
        assert_eq!(panel.input, "second");
        assert!(panel.input_focus_pending);
        assert!(
            panel.references.is_empty(),
            "editing replaces the composer attachments with the queued message's own"
        );
    }

    #[test]
    fn enumeration_commas_give_epaint_line_break_points() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, UiFont::System, TerminalFont::Consolas);
        let mut input = RawInput::default();
        input.screen_rect = Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1200.0, 900.0),
        ));
        let _ = ctx.run(input, |_| {});
        let raw = "bin、sbin、etc、usr、lib、var、home、opt、srv、mnt、media、run、tmp（drwxrwxrwt）";
        let mut job = egui::text::LayoutJob::single_section(
            breakable_plain(raw),
            egui::TextFormat {
                font_id: FontId::proportional(11.9),
                color: theme::text(),
                ..Default::default()
            },
        );
        job.wrap.max_width = 280.0;
        job.wrap.break_anywhere = false;
        let galley = ctx.fonts(|fonts| fonts.layout_job(job));
        let rows: Vec<String> = galley.rows.iter().map(|row| row.text()).collect();
        assert!(rows.len() > 1, "fixture must wrap: {rows:?}");
        for row in &rows[..rows.len() - 1] {
            let trimmed = row.trim_end_matches('\u{200A}');
            assert!(
                trimmed.ends_with('、') || trimmed.ends_with('）'),
                "row broke inside a token: {row:?}"
            );
        }
        assert!(
            rows.iter().any(|row| row.contains("mnt、")),
            "a short token must stay whole: {rows:?}"
        );
        assert!(
            !rows.iter().any(|row| row.ends_with('m') || row.starts_with("nt")),
            "tokens must not be split mid-word: {rows:?}"
        );
    }

    #[test]
    fn transcript_fingerprint_changes_when_new_output_arrives() {
        let mut panel = AiPanel::new(AgentMode::ReadOnly);
        panel.status = AgentStatus::Ready;
        let empty = panel.transcript_fingerprint();
        panel.push_user_with_references("排查磁盘".into(), vec![]);
        let with_user = panel.transcript_fingerprint();
        assert_ne!(empty, with_user, "a new user message is new output");
        panel.handle_event(AgentEvent::AssistantStart);
        panel.handle_event(AgentEvent::TextDelta("第一段".into()));
        let first_delta = panel.transcript_fingerprint();
        assert_ne!(with_user, first_delta, "streamed text is new output");
        assert_eq!(
            first_delta,
            panel.transcript_fingerprint(),
            "an idle frame without new output must not keep scrolling"
        );
        panel.handle_event(AgentEvent::TextDelta("第二段".into()));
        assert_ne!(
            first_delta,
            panel.transcript_fingerprint(),
            "more streamed text is new output"
        );
        panel.handle_event(AgentEvent::ToolStart {
            id: "t1".into(),
            name: "terminal_read".into(),
            args: serde_json::json!({"lines": 10}),
        });
        let with_tool = panel.transcript_fingerprint();
        assert_ne!(
            first_delta,
            with_tool,
            "a new tool card is new output"
        );
        panel.handle_event(AgentEvent::ToolEnd {
            id: "t1".into(),
            name: "terminal_read".into(),
            output: "disk usage".into(),
            is_error: false,
        });
        assert_ne!(
            with_tool,
            panel.transcript_fingerprint(),
            "a tool result is new output"
        );
    }

    /// Reproduces the chat ScrollArea rules: stick-to-bottom, force the end on
    /// new output, and allow scrolling up between outputs.
    #[test]
    fn new_output_forces_scroll_back_to_the_newest_row() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, UiFont::System, TerminalFont::Consolas);
        let mut rows = 40usize;
        let mut frame = 0usize;
        let mut render = |ctx: &egui::Context,
                          rows: usize,
                          new_output: bool,
                          wheel_up: bool|
         -> (f32, f32) {
            let mut input = RawInput::default();
            input.screen_rect = Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(800.0, 700.0),
            ));
            input.time = Some(frame as f64 / 60.0);
            if wheel_up {
                input
                    .events
                    .push(egui::Event::PointerMoved(Pos2::new(300.0, 100.0)));
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, 4.0),
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut seen = (0.0f32, 0.0f32);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut area = egui::ScrollArea::vertical()
                        .id_salt("auto-scroll-test")
                        .stick_to_bottom(true)
                        .max_height(200.0)
                        .min_scrolled_height(200.0)
                        .auto_shrink([false, false]);
                    if new_output {
                        area = area.vertical_scroll_offset(1_000_000.0);
                    }
                    let shown = area.show(ui, |ui| {
                        for row in 0..rows {
                            ui.label(format!("chat row {row} with enough text to take height"));
                        }
                    });
                    seen = (
                        shown.state.offset.y,
                        (shown.content_size.y - shown.inner_rect.height()).max(0.0),
                    );
                });
            });
            frame += 1;
            seen
        };

        let (offset0, max0) = render(&ctx, rows, true, false);
        assert!(max0 > 100.0, "fixture must overflow: max={max0}");
        assert!(
            (offset0 - max0).abs() < 1.0,
            "initial transcript should show the newest row: offset={offset0} max={max0}"
        );

        // The user scrolls up with the wheel to read older rows. egui smooths
        // wheel input over several frames.
        let mut offset = offset0;
        for wheel in 0..40 {
            let (next, _) = render(&ctx, rows, false, wheel == 0);
            offset = next;
            if offset < max0 - 60.0 {
                break;
            }
        }
        assert!(
            offset < max0 - 40.0,
            "wheel input must scroll up: offset={offset} max={max0}"
        );
        // Let egui's smoothed wheel momentum settle; without new output the
        // reader must stay where they scrolled.
        let mut settled = offset;
        for _ in 0..80 {
            let (next, _) = render(&ctx, rows, false, false);
            if (next - settled).abs() < 0.05 {
                settled = next;
                break;
            }
            settled = next;
        }
        assert!(
            settled < max0 - 40.0,
            "no new output must not snap the reader back: settled={settled} max={max0}"
        );

        // New output arrives while the user is scrolled up.
        rows += 1;
        let (new_offset, new_max) = render(&ctx, rows, true, false);
        assert!(new_max > max0, "content must grow: {new_max} vs {max0}");
        assert!(
            (new_offset - new_max).abs() < 1.0,
            "new output must force the viewport back to the newest row: offset={new_offset} max={new_max}"
        );
        let (idle, _) = render(&ctx, rows, false, false);
        assert!(
            (idle - new_max).abs() < 1.0,
            "idle frames after new output stay at the end: idle={idle} max={new_max}"
        );
    }
}
