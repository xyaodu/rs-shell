//! 快捷键绑定模型：动作、默认绑定、组合键规范化与冲突检测。
//!
//! 组合键的规范形式如 `Ctrl+Shift+P`：修饰键顺序固定为
//! Ctrl / Alt / Shift / Meta，主键大写或为规范名（`Tab`、`Enter`、
//! `F5` 等）。保存与比较前都应先经 [`parse_chord`] 规范化。

use serde::{Deserialize, Serialize};

/// 可绑定快捷键的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyAction {
    CommandPalette,
    NewConnection,
    CloseTab,
    NextTab,
    PrevTab,
    ToggleAiPanel,
    ToggleSftp,
    SearchTerminal,
    Copy,
    Paste,
}

impl KeyAction {
    /// 全部动作（设置页列表顺序）。
    pub const ALL: [KeyAction; 10] = [
        KeyAction::CommandPalette,
        KeyAction::NewConnection,
        KeyAction::CloseTab,
        KeyAction::NextTab,
        KeyAction::PrevTab,
        KeyAction::ToggleAiPanel,
        KeyAction::ToggleSftp,
        KeyAction::SearchTerminal,
        KeyAction::Copy,
        KeyAction::Paste,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            KeyAction::CommandPalette => "命令面板",
            KeyAction::NewConnection => "新建连接",
            KeyAction::CloseTab => "关闭标签页",
            KeyAction::NextTab => "下一个标签页",
            KeyAction::PrevTab => "上一个标签页",
            KeyAction::ToggleAiPanel => "切换 AI 面板",
            KeyAction::ToggleSftp => "切换文件面板",
            KeyAction::SearchTerminal => "搜索终端内容",
            KeyAction::Copy => "复制",
            KeyAction::Paste => "粘贴",
        }
    }
}

/// 一条快捷键绑定。`chord` 应为 [`parse_chord`] 的规范形式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBinding {
    pub action: KeyAction,
    pub chord: String,
}

impl KeyBinding {
    pub fn new(action: KeyAction, chord: impl Into<String>) -> Self {
        Self {
            action,
            chord: chord.into(),
        }
    }
}

/// 默认快捷键。终端里 Ctrl+C / Ctrl+W 等有 shell 语义，故复制、粘贴、
/// 关闭标签等默认带 Shift，避免与终端按键冲突。
pub fn default_keybindings() -> Vec<KeyBinding> {
    [
        (KeyAction::CommandPalette, "Ctrl+P"),
        (KeyAction::NewConnection, "Ctrl+Shift+N"),
        (KeyAction::CloseTab, "Ctrl+Shift+W"),
        (KeyAction::NextTab, "Ctrl+Tab"),
        (KeyAction::PrevTab, "Ctrl+Shift+Tab"),
        (KeyAction::ToggleAiPanel, "Ctrl+Shift+A"),
        (KeyAction::ToggleSftp, "Ctrl+Shift+S"),
        (KeyAction::SearchTerminal, "Ctrl+Shift+F"),
        (KeyAction::Copy, "Ctrl+Shift+C"),
        (KeyAction::Paste, "Ctrl+Shift+V"),
    ]
    .into_iter()
    .map(|(action, chord)| KeyBinding::new(action, chord))
    .collect()
}

/// 规范化组合键字符串，如 `"shift + ctrl + p"` → `"Ctrl+Shift+P"`。
///
/// * 修饰键：Ctrl（Control）、Alt（Option）、Shift、Meta（Cmd / Command /
///   Super / Win），大小写不敏感，输出顺序固定为 Ctrl/Alt/Shift/Meta；
/// * 主键：单个字符（字母转大写），或命名键 Tab / Enter / Escape /
///   Space / Backspace / Delete / Insert / Home / End / PageUp / PageDown /
///   ArrowUp / ArrowDown / ArrowLeft / ArrowRight / F1–F12
///   （含 Esc、Return、PgUp、Up 等别名）；
/// * 拒绝：空串、无主键（纯修饰键）、多个主键、重复修饰键、未知键名。
pub fn parse_chord(s: &str) -> Result<String, String> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut meta = false;
    let mut primary: Option<String> = None;

    for part in s.split('+') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("组合键格式无效：`{s}`"));
        }
        let lower = part.to_ascii_lowercase();
        let modifier = match lower.as_str() {
            "ctrl" | "control" => Some(&mut ctrl),
            "alt" | "option" => Some(&mut alt),
            "shift" => Some(&mut shift),
            "meta" | "cmd" | "command" | "super" | "win" => Some(&mut meta),
            _ => None,
        };
        if let Some(flag) = modifier {
            if *flag {
                return Err(format!("组合键中修饰键重复：`{part}`"));
            }
            *flag = true;
            continue;
        }
        if primary.is_some() {
            return Err(format!("组合键只能有一个主键：`{s}`"));
        }
        primary = Some(normalize_primary_key(part)?);
    }

    let Some(primary) = primary else {
        return Err("组合键缺少主键（不能只有修饰键）".into());
    };
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if meta {
        parts.push("Meta");
    }
    parts.push(&primary);
    Ok(parts.join("+"))
}

fn normalize_primary_key(part: &str) -> Result<String, String> {
    let mut chars = part.chars();
    if let (Some(single), None) = (chars.next(), chars.next()) {
        // 单字符主键：字母大写，其余（数字、标点）原样。
        return Ok(single.to_uppercase().collect());
    }
    let named = match part.to_ascii_lowercase().as_str() {
        "tab" => "Tab",
        "enter" | "return" => "Enter",
        "escape" | "esc" => "Escape",
        "space" => "Space",
        "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" | "pgdown" => "PageDown",
        "arrowup" | "up" => "ArrowUp",
        "arrowdown" | "down" => "ArrowDown",
        "arrowleft" | "left" => "ArrowLeft",
        "arrowright" | "right" => "ArrowRight",
        other => {
            if let Some(num) = other.strip_prefix('f') {
                if let Ok(n) = num.parse::<u32>() {
                    if (1..=12).contains(&n) {
                        return Ok(format!("F{n}"));
                    }
                }
            }
            return Err(format!("未知的主键：`{part}`"));
        }
    };
    Ok(named.to_string())
}

/// 找出绑定到同一组合键的冲突组。
///
/// 比较前先规范化（`"ctrl+p"` 与 `"Ctrl+P"` 视为同一组合键）；
/// 无法规范化的组合键按原文（去空白）分组，重复出现同样算冲突。
/// 返回 `(规范组合键, 动作列表)`，只含冲突组，按首次出现顺序排列。
pub fn find_conflicts(bindings: &[KeyBinding]) -> Vec<(String, Vec<KeyAction>)> {
    let mut groups: Vec<(String, Vec<KeyAction>)> = Vec::new();
    for binding in bindings {
        let chord =
            parse_chord(&binding.chord).unwrap_or_else(|_| binding.chord.trim().to_string());
        if let Some((_, actions)) = groups.iter_mut().find(|(c, _)| *c == chord) {
            actions.push(binding.action);
        } else {
            groups.push((chord, vec![binding.action]));
        }
    }
    groups.retain(|(_, actions)| actions.len() > 1);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_cover_all_actions_without_conflicts() {
        let bindings = default_keybindings();
        assert_eq!(bindings.len(), KeyAction::ALL.len());
        for action in KeyAction::ALL {
            assert!(
                bindings.iter().any(|b| b.action == action),
                "缺少默认绑定：{action:?}"
            );
            assert!(!action.label().is_empty());
        }
        assert!(find_conflicts(&bindings).is_empty());
        // 默认值本身都已是规范形式。
        for binding in &bindings {
            assert_eq!(parse_chord(&binding.chord).unwrap(), binding.chord);
        }
        let palette = bindings
            .iter()
            .find(|b| b.action == KeyAction::CommandPalette)
            .unwrap();
        assert_eq!(palette.chord, "Ctrl+P");
    }

    #[test]
    fn parse_chord_normalizes() {
        assert_eq!(parse_chord("ctrl+p").unwrap(), "Ctrl+P");
        assert_eq!(parse_chord("shift + ctrl + p").unwrap(), "Ctrl+Shift+P");
        assert_eq!(
            parse_chord("cmd+alt+shift+ctrl+f5").unwrap(),
            "Ctrl+Alt+Shift+Meta+F5"
        );
        assert_eq!(parse_chord("Control+Tab").unwrap(), "Ctrl+Tab");
        assert_eq!(parse_chord("ctrl+esc").unwrap(), "Ctrl+Escape");
        assert_eq!(parse_chord("F12").unwrap(), "F12");
        assert_eq!(parse_chord("ctrl+1").unwrap(), "Ctrl+1");
    }

    #[test]
    fn parse_chord_rejects_invalid() {
        for bad in [
            "",
            "   ",
            "Ctrl",          // 纯修饰键
            "Ctrl+Shift",    // 纯修饰键
            "Ctrl+P+Q",      // 多个主键
            "Ctrl+Ctrl+P",   // 重复修饰键
            "Ctrl+BogusKey", // 未知键名
            "Ctrl+",         // 空段
            "Ctrl+F13",      // 超出 F1–F12
        ] {
            assert!(parse_chord(bad).is_err(), "应拒绝 `{bad}`");
        }
    }

    #[test]
    fn conflicts_detected_after_normalization() {
        let bindings = vec![
            KeyBinding::new(KeyAction::CommandPalette, "Ctrl+P"),
            KeyBinding::new(KeyAction::SearchTerminal, "ctrl+p"),
            KeyBinding::new(KeyAction::Copy, "Ctrl+Shift+C"),
        ];
        let conflicts = find_conflicts(&bindings);
        assert_eq!(
            conflicts,
            vec![(
                "Ctrl+P".to_string(),
                vec![KeyAction::CommandPalette, KeyAction::SearchTerminal]
            )]
        );
    }

    #[test]
    fn action_serde_snake_case() {
        assert_eq!(
            serde_json::to_string(&KeyAction::CommandPalette).unwrap(),
            "\"command_palette\""
        );
        assert_eq!(
            serde_json::from_str::<KeyAction>("\"toggle_ai_panel\"").unwrap(),
            KeyAction::ToggleAiPanel
        );
        let binding = KeyBinding::new(KeyAction::Paste, "Ctrl+Shift+V");
        let json = serde_json::to_string(&binding).unwrap();
        assert_eq!(serde_json::from_str::<KeyBinding>(&json).unwrap(), binding);
    }
}
