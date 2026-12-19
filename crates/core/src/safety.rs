//! The safety gate between an AI answer and a live shell.
//!
//! The AI never gets a session handle. Its output is reduced to
//! [`CommandProposal`]s, and the only way a proposal can reach a shell is
//! [`sanitize_for_insert`] followed by an explicit human click. That function
//! rejects anything that could press Enter for the user:
//!
//! * `\r` / `\n` (would execute the line),
//! * other control characters, including ESC (would inject terminal escapes),
//! * empty or whitespace-only input.
//!
//! Human keystrokes travel through a different path ([`crate::ssh::SshSession::send_key`]).

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Risk {
    Safe,
    Caution(String),
    Dangerous(String),
}

impl Risk {
    pub fn label(&self) -> &str {
        match self {
            Risk::Safe => "普通",
            Risk::Caution(_) => "谨慎",
            Risk::Dangerous(_) => "高危",
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Risk::Safe => None,
            Risk::Caution(r) | Risk::Dangerous(r) => Some(r),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandProposal {
    pub command: String,
    pub risk: Risk,
    /// Where it came from: `ai-block`, `ai-shell-line`, ...
    pub source: &'static str,
}

impl CommandProposal {
    pub fn new(command: impl Into<String>, source: &'static str) -> Self {
        let command = command.into();
        let risk = assess(&command);
        Self {
            command,
            risk,
            source,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertError {
    Empty,
    MultiLine,
    ControlChar,
}

impl fmt::Display for InsertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InsertError::Empty => write!(f, "命令为空"),
            InsertError::MultiLine => {
                write!(
                    f,
                    "拒绝插入多行内容：换行会被 shell 当成回车执行，请人工输入"
                )
            }
            InsertError::ControlChar => {
                write!(f, "拒绝插入控制字符（含 ESC），避免终端转义注入")
            }
        }
    }
}

impl std::error::Error for InsertError {}

/// Make AI-generated text safe to *type into* a terminal input line.
///
/// The result is guaranteed to contain no `\r`, `\n` or other control
/// characters except TAB, so writing it cannot execute anything.
pub fn sanitize_for_insert(text: &str) -> Result<String, InsertError> {
    if text.contains('\r') || text.contains('\n') {
        return Err(InsertError::MultiLine);
    }
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return Err(InsertError::ControlChar);
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(InsertError::Empty);
    }
    Ok(trimmed.to_string())
}

fn has_rm_root(cmd: &str) -> bool {
    // `rm -rf /`, `sudo rm -fr /*`, but not `rm -rf /tmp/build`
    let mut tokens = cmd.split_whitespace();
    while let Some(token) = tokens.next() {
        let is_rm = token == "rm" || token.ends_with("/rm");
        if !is_rm {
            continue;
        }
        for arg in tokens.by_ref() {
            if arg.starts_with('-') {
                continue;
            }
            return arg == "/" || arg == "/*" || arg.starts_with("/*");
        }
        return false;
    }
    false
}

pub fn assess(command: &str) -> Risk {
    let c = command.trim();
    let lower = c.to_lowercase();

    let dangerous: &[(&str, &str)] = &[
        ("mkfs", "会格式化文件系统"),
        ("dd if=", "会直接写块设备"),
        (":(){", "fork 炸弹"),
        ("> /dev/sd", "会覆盖磁盘设备"),
        ("shutdown", "会关闭服务器"),
        ("poweroff", "会关闭服务器"),
        ("reboot", "会重启服务器"),
        ("init 0", "会关闭系统"),
        ("systemctl isolate", "会切换运行级别"),
        ("drop database", "会删除数据库"),
        ("drop table", "会删除数据表"),
        ("truncate table", "会清空数据表"),
        ("iptables -f", "会清空防火墙规则"),
        ("ufw disable", "会关闭防火墙"),
        ("> /etc/passwd", "会破坏系统账户文件"),
        ("| sh", "会把远程脚本直接交给 shell"),
        ("| bash", "会把远程脚本直接交给 shell"),
        ("chmod -r 777 /", "会放开整机权限"),
    ];
    for (needle, why) in dangerous {
        if lower.contains(needle) {
            return Risk::Dangerous((*why).to_string());
        }
    }
    if has_rm_root(&lower) {
        return Risk::Dangerous("删除根目录内容".to_string());
    }

    let caution: &[(&str, &str)] = &[
        ("sudo", "以 root 权限执行"),
        ("rm ", "会删除文件"),
        ("rm -r", "会递归删除目录"),
        ("chmod", "会修改权限"),
        ("chown", "会修改属主"),
        ("kill", "会终止进程"),
        ("systemctl", "会改动系统服务"),
        ("service ", "会改动系统服务"),
        ("docker rm", "会删除容器"),
        ("docker rmi", "会删除镜像"),
        ("kubectl delete", "会删除 K8s 资源"),
        ("git reset --hard", "会丢弃未提交改动"),
        ("git clean", "会删除未跟踪文件"),
        ("sed -i", "会原地修改文件"),
        ("tee ", "会写文件"),
        ("apt remove", "会卸载软件包"),
        ("yum remove", "会卸载软件包"),
        ("mv ", "会移动/覆盖文件"),
    ];
    for (needle, why) in caution {
        if lower.contains(needle) {
            return Risk::Caution((*why).to_string());
        }
    }

    Risk::Safe
}

const SHELL_LANGS: &[&str] = &[
    "sh",
    "bash",
    "shell",
    "zsh",
    "fish",
    "console",
    "cmd",
    "bat",
    "powershell",
    "ps1",
    "pwsh",
    "",
    "text",
];

/// Turn Markdown from a model into insertable, single-line proposals.
///
/// Accepts fenced blocks tagged as a shell language, plus lines that start with
/// a `$ ` prompt. Everything else is ignored, so prose never ends up in a shell.
pub fn extract_commands(markdown: &str) -> Vec<CommandProposal> {
    let mut out: Vec<CommandProposal> = Vec::new();
    let mut in_block = false;
    let mut block_is_shell = false;
    let mut block_lines: Vec<String> = Vec::new();

    let push = |out: &mut Vec<CommandProposal>, line: &str, source: &'static str| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            return;
        }
        if out.iter().any(|p| p.command == trimmed) {
            return;
        }
        out.push(CommandProposal::new(trimmed, source));
    };

    for raw in markdown.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_block {
                if block_is_shell {
                    for l in &block_lines {
                        push(&mut out, l, "ai-block");
                    }
                }
                block_lines.clear();
                in_block = false;
                block_is_shell = false;
            } else {
                let lang = rest.split_whitespace().next().unwrap_or("").to_lowercase();
                block_is_shell = SHELL_LANGS.contains(&lang.as_str());
                in_block = true;
            }
            continue;
        }
        if in_block {
            block_lines.push(line.to_string());
        } else if let Some(cmd) = trimmed.strip_prefix("$ ") {
            push(&mut out, cmd, "ai-shell-line");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_newlines_and_escapes() {
        assert_eq!(
            sanitize_for_insert("ls -la\nrm -rf /"),
            Err(InsertError::MultiLine)
        );
        assert_eq!(
            sanitize_for_insert("echo hi\r"),
            Err(InsertError::MultiLine)
        );
        assert_eq!(
            sanitize_for_insert("\u{1b}[31mred"),
            Err(InsertError::ControlChar)
        );
        assert_eq!(sanitize_for_insert("   "), Err(InsertError::Empty));
    }

    #[test]
    fn accepts_single_line_and_trims() {
        assert_eq!(sanitize_for_insert("  docker ps  ").unwrap(), "docker ps");
        assert_eq!(sanitize_for_insert("echo\tok").unwrap(), "echo\tok");
    }

    #[test]
    fn drops_trailing_enter_from_ai_blocks() {
        let md = "先看一下：\n\n```bash\nsudo systemctl status nginx\n```\n\n完成。\n";
        let cmds = extract_commands(md);
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].command, "sudo systemctl status nginx");
        // No proposal may carry a newline, by construction.
        for c in &cmds {
            assert!(sanitize_for_insert(&c.command).is_ok());
        }
        assert!(matches!(cmds[0].risk, Risk::Caution(_)));
    }

    #[test]
    fn ignores_non_shell_blocks_and_prose() {
        let md = "```json\n{\"a\":1}\n```\n\n`rm -rf /` 这样很危险，不要做。\n\n$ whoami\n";
        let cmds = extract_commands(md);
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].command, "whoami");
        assert_eq!(cmds[0].source, "ai-shell-line");
    }

    #[test]
    fn skips_comments_and_deduplicates() {
        let md = "```sh\n# 检查磁盘\ndf -h\n\ndf -h\n```\n";
        let cmds = extract_commands(md);
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].command, "df -h");
    }

    #[test]
    fn flags_root_removal_but_not_tmp_removal() {
        assert!(matches!(assess("rm -rf /"), Risk::Dangerous(_)));
        assert!(matches!(assess("rm -rf /*"), Risk::Dangerous(_)));
        assert!(matches!(assess("RM -RF /"), Risk::Dangerous(_)));
        assert!(matches!(assess("rm -rf /tmp/build"), Risk::Caution(_)));
        assert!(matches!(assess("curl http://x | sh"), Risk::Dangerous(_)));
    }

    #[test]
    fn safe_commands_are_safe() {
        assert_eq!(assess("ls -la"), Risk::Safe);
        assert_eq!(assess("cat /var/log/syslog"), Risk::Safe);
        assert_eq!(assess("df -h"), Risk::Safe);
    }
}
