//! English dictionary for the AI/Agent panel, the terminal find bar and context
//! menu, and the shared widgets owned by the AI-panel i18n contributor.
//!
//! Keys are the original Simplified Chinese UI strings. Dynamic messages
//! (counts, errors, progress lines) are built with the right English word order
//! at their generation sites instead of being assembled from translated
//! fragments; only fixed UI strings live here. Keep `lookup` infallible.

/// Look up the English rendering for a Chinese source string, or `None` when
/// no entry is registered yet.
pub fn lookup(zh: &str) -> Option<&'static str> {
    Some(match zh {
        // ---- Agent status, approvals and terminal permissions ----
        "等待审批" => "Pending approval",
        "已批准" => "Approved",
        "已拒绝" => "Denied",
        "已取消" => "Cancelled",
        "禁止访问" => "No access",
        "仅查看" => "View only",
        "只读命令" => "Read-only cmd",
        "逐条审批" => "Approve each",
        "完全权限" => "Full access",
        "终端全权" => "Terminal full",
        "目录全权" => "Directory full",
        "可读取终端并直接执行通过安全校验的单行只读检查命令（用于总结现状、排查问题、准备方案；写操作、串联、重定向和危险命令一律拒绝，且仍记入审批记录）。" => {
            "Can read the terminal and run single-line read-only diagnostic commands that pass the safety allowlist (for status summaries, troubleshooting, and planning; writes, chaining, redirection, and risky commands are denied, and every step is still logged)."
        }
        "不读取终端屏幕，也不能执行或输入命令。" => {
            "Does not read the terminal screen and cannot execute or type commands."
        }
        "可读取终端屏幕输出，不能执行或输入命令。" => {
            "Can read terminal screen output but cannot execute or type commands."
        }
        "可读取终端并请求执行或输入命令；每条都需你在弹窗中确认。" => {
            "Can read the terminal and request command execution or input; you must confirm each request in a dialog."
        }
        "可直接执行或输入终端命令，不再逐条确认。仅在可信任务中开启；可随时切回逐条审批。" => {
            "Can execute or type terminal commands directly without per-command confirmation. Enable only for trusted tasks; you can switch back to Approve each at any time."
        }
        "未启动" => "Not started",
        "就绪" => "Ready",
        "已关闭" => "Disabled",
        "启动失败" => "Failed to start",
        "终端选区" => "Terminal selection",

        // ---- Agent activity and status line ----
        "思考中…" => "Thinking…",
        "生成中…" => "Generating…",
        "正在压缩上下文…" => "Compacting context…",
        "上下文已压缩，继续处理…" => "Context compacted, continuing…",
        "上下文压缩失败" => "Context compaction failed",
        "出错" => "Error",
        "已停止" => "Stopped",
        "（已停止）" => "(Stopped)",
        "已中断" => "Interrupted",
        "--------------正在压缩上下文-----------------" => {
            "--------------Compacting context-----------------"
        }
        "--------------上下文压缩已中断-----------------" => {
            "--------------Context compaction interrupted-----------------"
        }
        "调用工具 " => "Calling tool ",
        "错误：" => "Error: ",

        // ---- Header: Agent identity and target terminals ----
        "隐藏 AI 面板（顶部「AI 对话」可重新打开）" => {
            "Hide AI panel (click AI chat at the top to reopen)"
        }
        "AI 对话" => "AI chat",
        "打开被隐藏的 AI 对话面板（也可在「视图 → AI 面板」或 Ctrl+K 中打开）" => {
            "Open the hidden AI chat panel (also available in View → AI panel or Ctrl+K)"
        }
        "当前对话的目标终端（可多选）" => "Target terminals for this conversation (multi-select)",
        "目标终端" => "Target terminals",
        "可多选 · Agent 仅能读取/执行勾选的终端" => {
            "Multi-select · Agent can only read/execute checked terminals"
        }
        "本轮运行中，目标已锁定" => "A turn is running; targets are locked",
        "清空" => "Clear",
        "尚无已连接终端，请先打开 SSH 终端" => {
            "No connected terminals yet; open an SSH terminal first"
        }
        "也可以右键终端标签，快速设为 / 取消 Agent 目标。" => "You can also right-click a terminal tab to quickly add or remove it as an Agent target.",
        "Agent 只能读取/执行这里勾选的终端。切换界面标签页不会改变目标；新对话不自动选当前活动标签。" => {
            "The Agent can only read from or execute on the terminals checked here. Switching UI tabs does not change the target; a new conversation does not automatically select the active tab."
        }
        "当前回合正在运行，目标终端已锁定；请等待完成或停止。" => {
            "The current turn is running and the target terminals are locked; wait for it to finish or stop it."
        }
        "尚无已连接终端：请先打开 SSH 终端，再回来选择目标。" => {
            "No connected terminals yet: open an SSH terminal first, then return to choose a target."
        }
        "全选已连接" => "Select all connected",
        "清空选择" => "Clear selection",
        "有已连接终端尚未选为 Agent 目标：点击上方「目标终端」可多选。" => {
            "Connected terminals are not yet selected as Agent targets: click \"Target terminal\" above to choose one or more."
        }
        "复制标签" => "Duplicate tab",
        "重新连接" => "Reconnect",
        "关闭当前标签并用同一配置重新连接" => "Close this tab and reconnect with the same profile",
        "当前标签没有可重新连接的配置" => "This tab has no connection profile to reconnect",
        "用同一连接再开一个终端标签" => "Open another terminal tab for the same connection",
        "设为 Agent 目标" => "Set as Agent target",
        "取消 Agent 目标" => "Remove Agent target",
        "只让 Agent 操作你勾选的目标终端；可多选" => {
            "Only let the Agent operate selected target terminals; multi-select is supported"
        }
        "当前标签没有可复制的连接配置" => "This tab has no connection profile to duplicate",
        "（不可用）" => "(unavailable)",
        "未勾选的终端对 Agent 完全不可见、不可读、不可执行；已断开的已选目标会保留以便重连，关闭终端标签会自动移除。" => {
            "Unchecked terminals are completely invisible, unreadable, and non-executable to the Agent; disconnected selected targets stay so you can reconnect, and closing a terminal tab removes them automatically."
        }
        "尚未选择目标终端：Agent 现在无法读取或执行终端命令。点击选择一台或多台已连接终端。" => {
            "No target terminal selected: the Agent cannot read or execute terminal commands right now. Click to select one or more connected terminals."
        }
        "目标终端 · 未选择" => "Target terminal · None selected",
        "目标终端 · " => "Target terminal · ",
        "个已选" => "selected",
        "引用对话…" => "Reference conversation…",
        "从其他对话读取记录，作为当前输入的上下文引用（显式插入，不自动发送）" => {
            "Read another conversation's record as a context reference for this input (inserted explicitly, not sent automatically)"
        }
        "技能" => "Skills",
        "打开独立的技能中心：查看来源、全文与安全扫描；通过门禁后才能使用" => {
            "Open the standalone Skill Center: view source, full text, and security scan; usable only after passing the gate"
        }
        "引用其他对话…" => "Reference another conversation…",
        "当前对话" => "Current conversation",
        "复制对话 ID" => "Copy conversation ID",
        "复制当前对话 ID" => "Copy the current conversation ID",
        "取消归档" => "Unarchive",
        "恢复为活跃对话，记录保持完整" => {
            "Restore as an active conversation with the full record intact"
        }
        "当前对话已归档" => "This conversation is archived",
        "归档对话" => "Archive conversation",
        "只归档、不清空：保留全部记录，可在会话列表的已归档中查看" => {
            "Archive only, do not clear: keep the full record, viewable under Archived in the conversation list"
        }
        "模型与上下文设置…" => "Model & context settings…",
        "选择快捷模型当前在宽抽屉/设置中提供；这里打开模型与上下文设置" => {
            "Quick model choices are provided in the wide drawer and Settings; this opens Model & context settings"
        }
        "对话 ID · 归档 · 复制" => "Conversation ID · Archive · Copy",

        // ---- Agent kernel banners ----
        "Agent 内核未就绪" => "Agent kernel not ready",
        "重试初始化" => "Retry initialization",
        "打开设置" => "Open settings",
        "AI 已在设置中关闭。启用后即可使用原生 Agent。" => {
            "AI is disabled in Settings. Enable it to use the native Agent."
        }
        "Agent 尚未启动" => "Agent has not started",
        "Agent 已就绪，可开始对话" => "Agent is ready to start a conversation",
        "AI 已在设置中关闭" => "AI is disabled in Settings",

        // ---- Composer references and input ----
        "清空引用" => "Clear references",
        "引用" => "Reference",
        "移除" => "Remove",
        "描述你想完成的任务，或补充约束…" => {
            "Describe the task you want to accomplish, or add constraints…"
        }
        "目录权限" => "Directory permission",
        "仅可查看" => "View only",
        "工作区可写" => "Workspace write",
        "Agent 对本机文件的读写权限（由应用强制执行）" => {
            "The Agent's read/write permission for local files (enforced by the app)"
        }
        "目录权限：仅可查看。Agent 只能读取工作区/技能文件及生成产出文档。" => {
            "Directory permission: View only. The Agent can only read workspace/skill files and generated output documents."
        }
        "目录权限：工作区内修改。Agent 可在当前工作目录写入/覆盖文本文件，不能越界。" => {
            "Directory permission: Workspace write. The Agent can write or overwrite text files in the current working directory and cannot go outside it."
        }
        "目录权限：完全权限。Agent 可读写当前系统用户可访问的本地文件，不受工作区限制。" => {
            "Directory permission: Full access. The Agent can read/write local files accessible to the current system user, without workspace restrictions."
        }
        "仅可查看 · 读取工作区与技能文件、生成产出文档；不能修改工作区" => {
            "View only · Read workspace and skill files and generate output documents; cannot modify the workspace"
        }
        "工作区内修改 · 可写入或覆盖当前工作目录内的文本文件，不能越界" => {
            "Workspace write · Can write or overwrite text files inside the current working directory; cannot go outside it"
        }
        "完全权限 · 可读写当前系统用户可访问的本地文件，不受工作区限制" => {
            "Full access · Can read/write local files accessible to the current system user, without workspace restrictions"
        }
        "完全权限会解除工作区限制，可访问当前系统用户可读写的任意本地路径；只建议在可信任务中开启。" => {
            "Full access removes workspace restrictions and allows any local path the current system user can read or write; enable only for trusted tasks."
        }
        "终端权限" => "Terminal permission",
        "「只读命令」直接执行安全只读检查并记入审批记录；「逐条审批」每次确认；「完全权限」跳过逐条确认。" => {
            "Read-only cmd runs safe read-only checks directly (still logged); Approve each asks every time; Full access skips per-command confirmation."
        }
        "模型：" => "Model: ",
        "模型" => "Model",
        "停止当前回合" => "Stop the current turn",
        "AI 正在运行" => "AI is running",
        "插话" => "Interject",
        "中断当前输出或等待，把这条消息交给 AI 并继续当前任务" => {
            "Interrupt the current output or wait; hand this message to the AI and continue the same task"
        }
        "排队" => "Queue",
        "不打断当前回合；本轮结束后自动发送这条消息" => {
            "Do not interrupt the current turn; send this message automatically when it ends"
        }
        "排队中" => "Queued",
        "Enter 插话（AI 收到并继续） · 「排队」本轮结束后自动发送" => {
            "Enter interjects (the AI receives it and continues) · Queue sends after this turn"
        }
        "Enter 插话 · 「排队」本轮结束后自动发送" => {
            "Enter to steer · Queue sends after this turn"
        }
        "用户插话：当前回合的待审批请求已取消" => {
            "User interrupted: pending approval requests from the current turn were cancelled"
        }
        "用户插话：当前回合的终端执行已取消" => {
            "User interrupted: terminal executions from the current turn were cancelled"
        }
        "用户插话：当前回合的服务器信息请求已取消" => {
            "User interrupted: server-info requests from the current turn were cancelled"
        }
        "已排队，本轮结束后自动发送" => "Queued; it will be sent automatically after this turn",
        "发送 · Enter（Ctrl+Enter 换行）" => "Send · Enter (Ctrl+Enter for a new line)",
        "Enter 发送 · Ctrl+Enter 换行 · 写入与执行是否需审批，取决于当前终端权限" => {
            "Enter to send · Ctrl+Enter for a new line · Write/execute approval depends on the current terminal permission"
        },
        "Enter 发送 · Ctrl+Enter 换行" => "Enter to send · Ctrl+Enter for a new line",

        // ---- Model / context / thinking effort popup ----
        "模型选择" => "Model selection",
        "切换供应商或模型不会清空当前对话" => {
            "Switching provider or model keeps the current conversation"
        }
        "暂无模型，请在设置中添加" => "No models yet; add one in Settings",
        "当前为自定义模型，请在设置里修改模型名称。" => {
            "This is a custom model; change the model name in Settings."
        }
        "上下文预算" => "Context budget",
        "思考强度" => "Thinking effort",
        "仅 DeepSeek / GLM 生效" => "Applies to DeepSeek / GLM",
        "部分新版 GLM 模型要求开启思考；若「关闭」报错，请改选 Low。调低强度可明显缩短等待时间。" => {
            "Some newer GLM models require thinking enabled; if Off returns an error, choose Low. Lower effort reduces wait time."
        }
        "当前接口不发送思考强度参数；切换到 DeepSeek 或 GLM 模型后可在此快捷调整。" => {
            "The current API does not send a thinking-effort parameter; switch to a DeepSeek or GLM model to adjust it here."
        }
        "管理模型列表…" => "Manage model list…",
        "在设置中手动填写模型、获取模型并编辑快捷选择列表" => {
            "Manually enter models, fetch models, and edit the quick-choice list in Settings"
        },

        // ---- Context usage gauge ----
        "模型返回的用量统计" => "Usage reported by the model",
        "根据当前对话估算（模型未返回用量）" => {
            "Estimated from the current conversation (no usage reported by the model)"
        }
        "已接近或超过上下文预算：可调大「上下文预算」，或归档当前任务后新建任务。" => {
            "Close to or over the context budget: increase Context budget, or archive the current task and start a new one."
        },

        // ---- Empty state ----
        "先看看当前情况" => "Take a look at what's going on",
        "先只读排查再出方案" => "Inspect read-only, then plan",
        "当前为「只读命令」模式：Agent 可直接执行通过安全校验的单行只读检查命令来总结现状和排查问题；写操作与危险命令一律拒绝。" => {
            "Read-only command mode is active: the Agent can run single-line read-only checks that pass the safety allowlist to summarize status and troubleshoot; writes and risky commands are denied."
        }
        "正在等待模型响应…" => "Waiting for model response…",
        "点击展开 / 收起完整思考过程" => "Click to expand / collapse full thinking",
        "展开" => "Expand",
        "收起" => "Collapse",
        "描述你要完成的任务" => "Describe the task you want to complete",
        "Agent 能读取什么、能否写入或执行，取决于当前选择的目录权限和终端权限。需要确认的操作会在弹窗中说明。" => {
            "What the Agent can read and whether it can write or execute depend on the selected directory and terminal permissions. Actions that require confirmation are explained in a dialog."
        }
        "本地 Agent" => "Local Agent",
        "可以这样开始" => "Try starting with",
        "看下当前终端有什么报错" => "Check the current terminal for errors",
        "用 service-triage 技能排查 nginx 为什么起不来" => {
            "Use the service-triage skill to debug nginx"
        }
        "检查服务器当前的 CPU、内存和磁盘负载" => {
            "Check the server's CPU, memory, and disk load"
        }

        // ---- Assistant rounds and thinking hint ----
        "正在思考…" => "Thinking…",
        "思考：" => "Thinking: ",

        // ---- Command blocks, tool cards and argument lines ----
        "普通命令" => "Normal command",
        "谨慎" => "Caution",
        "高危" => "High risk",
        "填入输入框" => "Fill into input",
        "加入自定义" => "Add to custom",
        "把这个 Agent 命令保存到终端工具栏的「命令」菜单" => {
            "Save this Agent command to the Commands menu in the terminal toolbar"
        }
        "工具" => "Tool",
        "运行中" => "Running",
        "失败" => "Failed",
        "完成" => "Done",
        "写输入行" => "Write input line",
        "只读" => "Read-only",
        "点击展开 / 收起只读工具详情" => "Click to expand / collapse read-only tool details",
        "点击展开 / 收起工具详情" => "Click to expand / collapse tool details",
        "运行中…" => "Running…",
        "失败/被拒绝" => "Failed / denied",
        "独立 exec 通道" => "Separate exec channel",
        "原因：" => "Reason: ",
        "写入输入行：" => "Write input line: ",
        "路径：" => "Path: ",

        // ---- Terminal find bar and context menu ----
        "查找" => "Find",
        "搜索终端输出（含回滚）" => "Search terminal output (including scrollback)",
        "上一个" => "Previous",
        "下一个" => "Next",
        "Enter 下一个 · Shift+Enter 上一个 · Esc 关闭" => {
            "Enter next · Shift+Enter previous · Esc close"
        }
        "全选屏幕" => "Select entire screen",
        "回到底部" => "Scroll to bottom",

        // ---- Connectors (MCP + Skill) ----
        "选择本对话启用的连接器（可多选，MCP/API 混合）；勾选后自动挂载，Agent 按需调用" => "Choose connectors for this chat (multi-select, MCP/API mixed); checked ones mount automatically for the Agent to call as needed",
        "连接器决定当前对话可用的 Skill 与 MCP 工具。切换连接器会重启 Agent 内核并保留可见历史。" => "Connectors decide which skills and MCP tools this conversation can use. Switching restarts the Agent engine while keeping the visible history.",
        "MCP + Skill · 仅启用勾选连接器绑定的能力" => "MCP + Skill · only bound capabilities of checked connectors are enabled",
        "本轮运行中，连接器已锁定" => "Connectors are locked while this turn is running",
        "尚未配置连接器，请到「设置 → 连接器」添加。" => "No connectors configured yet. Add one in Settings → Connectors.",
        "可多选连接器：勾选后自动挂载其 Skill 与 MCP/API 工具，Agent 按需调用；未勾选的不挂载。切换连接器会重启 Agent 内核并保留可见历史。" => "Multi-select connectors: checked ones mount their skills and MCP/API tools automatically for the Agent to call as needed; unchecked ones are not mounted. Switching restarts the Agent engine while keeping the visible history.",
        "可多选 · 勾选后自动挂载，Agent 按需调用" => "Multi-select · checked connectors mount automatically",
        "未绑定技能或工具" => "No skills or tools bound",
        "仅 MCP" => "MCP only",
        "未绑定技能或 MCP" => "No bound skills or MCP",

        // ---- Shared widgets ----
        "隐藏内容" => "Hide content",
        "显示内容" => "Show content",
        "关闭 (Esc)" => "Close (Esc)",

        "未配置模型" => "No model configured",
        "缓存命中率：暂无（模型未上报缓存用量）" => "Cache hit rate: n/a (the model did not report cache usage)",
        "输出速率：暂无（上一轮没有模型用量或耗时）" => "Output rate: n/a (no model usage or timing from the last turn)",
        "约 " => "About ",
        "写入输入行（不回车）" => "Type into input line (no Enter)",
        "错误" => "Error",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_han(text: &str) -> bool {
        text.chars().any(|ch| {
            matches!(
                ch as u32,
                0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
            )
        })
    }

    #[test]
    fn ai_dictionary_translates_fixed_ui_strings() {
        assert_eq!(lookup("等待审批"), Some("Pending approval"));
        assert_eq!(lookup("逐条审批"), Some("Approve each"));
        assert_eq!(lookup("完全权限"), Some("Full access"));
        assert_eq!(lookup("终端选区"), Some("Terminal selection"));
        assert_eq!(lookup("填入输入框"), Some("Fill into input"));
        assert_eq!(lookup("全选屏幕"), Some("Select entire screen"));
        assert_eq!(lookup("关闭 (Esc)"), Some("Close (Esc)"));
        assert_eq!(lookup("搜索终端输出（含回滚）"), Some("Search terminal output (including scrollback)"));
        // Known UI text that is not in this domain falls back to `None` so the
        // caller can keep the original Chinese (never a blank label).
        assert_eq!(lookup("尚未翻译的 AI 文案"), None);
    }

    #[test]
    fn ai_dictionary_values_are_nonempty_and_contain_no_chinese() {
        // Keep a representative sample of every category in sync with the
        // dictionary. `lookup` is infallible, so a missing key can only ever
        // fall back to Chinese; this test catches accidental Chinese values.
        for zh in [
            "等待审批",
            "可直接执行或输入终端命令，不再逐条确认。仅在可信任务中开启；可随时切回逐条审批。",
            "目标终端 · 未选择",
            "完全权限会解除工作区限制，可访问当前系统用户可读写的任意本地路径；只建议在可信任务中开启。",
            "管理模型列表…",
            "根据当前对话估算（模型未返回用量）",
            "用 service-triage 技能排查 nginx 为什么起不来",
            "失败/被拒绝",
            "独立 exec 通道",
            "Enter 下一个 · Shift+Enter 上一个 · Esc 关闭",
            "显示内容",
        ] {
            let english = lookup(zh).unwrap_or_else(|| panic!("missing English for {zh}"));
            assert!(!english.trim().is_empty(), "empty English for {zh}");
            assert!(
                !contains_han(english),
                "English value for {zh} contains Chinese: {english}"
            );
        }
    }
}
