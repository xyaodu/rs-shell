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

/// Validate that a command is a safe, single-line read-only diagnostic command
/// allowed in `ReadOnlyCommand` mode. Enforced strictly in Rust (not by prompt).
///
/// Conservative allowlist: rejects shell chaining (`;`, `&&`, `||`, `&`),
/// redirections (`>`, `<`), command substitution (`` ` ``, `$(`), subshells
/// (`(...)`), unknown wrappers (`sudo`, `sh`, `bash`, `env`, `xargs`, `awk`,
/// `sed`, `python`, `perl`, `node`, etc.), and mutating subcommands/flags.
pub fn check_readonly_command(command: &str) -> Result<(), String> {
    let clean = sanitize_for_insert(command).map_err(|e| e.to_string())?;
    let risk = assess(&clean);
    if let Risk::Dangerous(why) = risk {
        return Err(format!("命令风险等级为「高危」：{why}"));
    }
    let stages = split_readonly_pipeline(&clean)?;
    for stage in stages {
        let tokens = tokenize_readonly_stage(&stage)?;
        if tokens.is_empty() {
            return Err("管道中存在空命令".into());
        }
        check_readonly_stage_tokens(&tokens)?;
    }
    Ok(())
}

/// Split a single-line command on unquoted `|` while rejecting shell chaining,
/// redirections, subshells, and command substitution.
fn split_readonly_pipeline(cmd: &str) -> Result<Vec<String>, String> {
    let mut stages = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            current.push(ch);
            i += 1;
            continue;
        }
        if in_double {
            if ch == '\\' {
                if let Some(escaped) = next {
                    current.push(ch);
                    current.push(escaped);
                    i += 2;
                    continue;
                }
                return Err("不支持行尾反斜杠转义".into());
            }
            if ch == '`' {
                return Err("禁止反引号命令替换".into());
            }
            if ch == '$' && (next == Some('(') || next == Some('{')) {
                return Err("禁止命令替换或变量展开".into());
            }
            if ch == '"' {
                in_double = false;
            }
            current.push(ch);
            i += 1;
            continue;
        }
        // Outside quotes.
        match ch {
            '\'' => {
                in_single = true;
                current.push(ch);
            }
            '"' => {
                in_double = true;
                current.push(ch);
            }
            '\\' => {
                if let Some(escaped) = next {
                    current.push(ch);
                    current.push(escaped);
                    i += 2;
                    continue;
                }
                return Err("不支持行尾反斜杠转义".into());
            }
            ';' => return Err("禁止使用 `;` 串联多条命令".into()),
            '&' => return Err("禁止使用 `&` / `&&` 后台执行或串联命令".into()),
            '>' => return Err("禁止使用 `>` 输出重定向（可能写入或覆盖文件）".into()),
            '<' => return Err("禁止使用 `<` 输入重定向".into()),
            '`' => return Err("禁止反引号命令替换".into()),
            '(' | ')' => return Err("禁止子 shell `(...)`".into()),
            '$' if next == Some('(') || next == Some('{') => {
                return Err("禁止命令替换或变量展开".into());
            }
            '|' => {
                if next == Some('|') {
                    return Err("禁止使用 `||` 条件串联命令".into());
                }
                let trimmed = current.trim();
                if trimmed.is_empty() {
                    return Err("管道中存在空命令".into());
                }
                stages.push(trimmed.to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
        i += 1;
    }
    if in_single || in_double {
        return Err("存在未闭合的引号".into());
    }
    let trimmed = current.trim();
    if trimmed.is_empty() {
        return Err("管道末尾存在空命令".into());
    }
    stages.push(trimmed.to_string());
    Ok(stages)
}

fn tokenize_readonly_stage(stage: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = stage.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    current.push(escaped);
                } else {
                    return Err("不支持行尾反斜杠转义".into());
                }
            } else if ch == '"' {
                in_double = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                in_token = true;
            }
            '"' => {
                in_double = true;
                in_token = true;
            }
            '\\' => {
                in_token = true;
                if let Some(escaped) = chars.next() {
                    current.push(escaped);
                } else {
                    return Err("不支持行尾反斜杠转义".into());
                }
            }
            c if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            _ => {
                in_token = true;
                current.push(ch);
            }
        }
    }
    if in_single || in_double {
        return Err("存在未闭合的引号".into());
    }
    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

fn is_safe_env_assignment(token: &str) -> bool {
    let Some((key, value)) = token.split_once('=') else {
        return false;
    };
    matches!(key, "LC_ALL" | "LANG" | "LANGUAGE" | "TZ" | "NO_COLOR" | "SYSTEMD_PAGER" | "PAGER")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '+'))
}

fn normalize_readonly_cmd_name(raw: &str) -> Result<&str, String> {
    if let Some(name) = raw.strip_prefix("/usr/bin/") {
        if !name.contains('/') {
            return Ok(name);
        }
    } else if let Some(name) = raw.strip_prefix("/bin/") {
        if !name.contains('/') {
            return Ok(name);
        }
    } else if let Some(name) = raw.strip_prefix("/usr/sbin/") {
        if !name.contains('/') {
            return Ok(name);
        }
    } else if let Some(name) = raw.strip_prefix("/sbin/") {
        if !name.contains('/') {
            return Ok(name);
        }
    } else if !raw.contains('/') {
        return Ok(raw);
    }
    Err(format!("只读命令模式不支持直接执行路径 `{raw}`"))
}

fn first_non_flag<'a>(args: &'a [String]) -> Option<&'a str> {
    args.iter()
        .find(|arg| !arg.starts_with('-'))
        .map(String::as_str)
}

fn check_readonly_stage_tokens(tokens: &[String]) -> Result<(), String> {
    let mut idx = 0;
    while idx < tokens.len() && is_safe_env_assignment(&tokens[idx]) {
        idx += 1;
    }
    let Some(raw_cmd) = tokens.get(idx) else {
        return Err("缺少命令名".into());
    };
    let cmd = normalize_readonly_cmd_name(raw_cmd)?;
    let args = &tokens[idx + 1..];

    // Pure read-only inspection & text-processing commands.
    const PURE_READONLY: &[&str] = &[
        "uname", "hostname", "uptime", "whoami", "id", "groups", "w", "who", "last", "lastlog",
        "date", "lscpu", "lsblk", "lsusb", "lspci", "free", "df", "du", "vmstat", "iostat",
        "mpstat", "sar", "nproc", "arch", "getconf", "locale", "lsb_release", "printenv", "ls",
        "ll", "dir", "stat", "file", "pwd", "realpath", "readlink", "basename", "dirname", "cat",
        "nl", "wc", "cut", "tr", "fold", "column", "diff", "cmp", "comm", "md5sum", "sha1sum",
        "sha256sum", "sha512sum", "cksum", "strings", "hexdump", "od", "xxd", "grep", "egrep",
        "fgrep", "rg", "zgrep", "zcat", "which", "whereis", "type", "ps", "pgrep", "pidof",
        "pstree", "ss", "netstat", "traceroute", "tracepath", "dig", "nslookup", "host", "getent",
        "findmnt", "sestatus", "getenforce", "aa-status", "lsmod", "modinfo", "echo", "printf",
    ];
    if PURE_READONLY.contains(&cmd) {
        return Ok(());
    }

    match cmd {
        "head" | "tail" => {
            for arg in args {
                if matches!(arg.as_str(), "-f" | "-F" | "--follow" | "--follow=name" | "--follow=descriptor")
                    || (cmd == "tail" && arg.starts_with("--follow"))
                {
                    return Err("只读命令模式禁止 `tail -f` 持续跟踪（会阻塞终端）".into());
                }
            }
            Ok(())
        }
        "sort" => {
            for arg in args {
                if arg == "-o" || arg.starts_with("-o") && arg.len() > 2 && !arg.starts_with("--")
                    || arg == "--output"
                    || arg.starts_with("--output=")
                {
                    return Err("只读命令模式禁止 `sort -o` 写文件".into());
                }
            }
            Ok(())
        }
        "uniq" => {
            let positional = args.iter().filter(|a| !a.starts_with('-')).count();
            if positional > 1 {
                return Err("只读命令模式禁止 `uniq` 指定输出文件".into());
            }
            Ok(())
        }
        "find" => {
            for arg in args {
                let lower = arg.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir" | "-fls" | "-fprint" | "-fprint0" | "-fprintf"
                ) {
                    return Err(format!("只读命令模式禁止 `find {arg}`"));
                }
            }
            Ok(())
        }
        "dmesg" => {
            for arg in args {
                if matches!(arg.as_str(), "-c" | "-C" | "--clear" | "--read-clear" | "-n" | "--console-level")
                    || arg.starts_with("--console-level=")
                {
                    return Err(format!("只读命令模式禁止 `dmesg {arg}`"));
                }
            }
            Ok(())
        }
        "top" => {
            let has_batch = args
                .iter()
                .any(|a| a == "-b" || (a.starts_with('-') && !a.starts_with("--") && a.contains('b')));
            if !has_batch {
                return Err("只读命令模式要求 `top` 使用批处理参数 `-b`（例如 `top -b -n 1`）".into());
            }
            Ok(())
        }
        "ping" | "ping6" => {
            let has_count = args.iter().any(|a| a == "-c" || (a.starts_with("-c") && a.len() > 2));
            if !has_count {
                return Err("只读命令模式要求 `ping` 使用 `-c` 限制次数（例如 `ping -c 3 host`）".into());
            }
            Ok(())
        }
        "systemctl" => {
            let Some(sub) = first_non_flag(args) else {
                return Ok(());
            };
            if matches!(
                sub,
                "status"
                    | "is-active"
                    | "is-enabled"
                    | "is-failed"
                    | "list-units"
                    | "list-unit-files"
                    | "list-timers"
                    | "list-sockets"
                    | "list-dependencies"
                    | "show"
                    | "cat"
                    | "get-default"
            ) {
                Ok(())
            } else {
                Err(format!("只读命令模式禁止 `systemctl {sub}`"))
            }
        }
        "service" => {
            if args.iter().any(|a| a == "--status-all")
                || args.get(1).map(String::as_str) == Some("status")
            {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `service <name> status` 或 `service --status-all`".into())
            }
        }
        "journalctl" => {
            for arg in args {
                if arg.starts_with("--vacuum")
                    || matches!(
                        arg.as_str(),
                        "--rotate" | "--flush" | "--sync" | "--relinquish-var" | "--new-id128" | "-f" | "--follow"
                    )
                {
                    return Err(format!("只读命令模式禁止 `journalctl {arg}`"));
                }
            }
            Ok(())
        }
        "chkconfig" => {
            if args.iter().any(|a| a == "--list") {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `chkconfig --list`".into())
            }
        }
        "supervisorctl" => {
            if first_non_flag(args) == Some("status") {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `supervisorctl status`".into())
            }
        }
        "hostnamectl" | "timedatectl" => match first_non_flag(args) {
            None | Some("status") => Ok(()),
            Some(sub) => Err(format!("只读命令模式禁止 `{cmd} {sub}`")),
        },
        "ip" => {
            for arg in args {
                if matches!(
                    arg.as_str(),
                    "add" | "del" | "delete" | "set" | "change" | "replace" | "flush" | "restore" | "batch" | "up" | "down"
                ) {
                    return Err(format!("只读命令模式禁止 `ip ... {arg}`"));
                }
            }
            match first_non_flag(args) {
                None
                | Some("addr" | "address" | "a" | "link" | "l" | "route" | "r" | "neigh" | "n" | "rule") => Ok(()),
                Some(sub) => Err(format!("只读命令模式不允许 `ip {sub}`")),
            }
        }
        "ifconfig" => {
            for arg in args {
                if matches!(arg.as_str(), "up" | "down" | "add" | "del" | "netmask" | "broadcast" | "mtu")
                    || arg.contains('.')
                {
                    return Err(format!("只读命令模式禁止修改网卡配置 `ifconfig {arg}`"));
                }
            }
            Ok(())
        }
        "route" => {
            for arg in args {
                if matches!(arg.as_str(), "add" | "del" | "delete" | "flush") {
                    return Err(format!("只读命令模式禁止 `route {arg}`"));
                }
            }
            Ok(())
        }
        "arp" => {
            for arg in args {
                if matches!(arg.as_str(), "-d" | "-s" | "-S" | "-f" | "-D") {
                    return Err(format!("只读命令模式禁止 `arp {arg}`"));
                }
            }
            Ok(())
        }
        "iptables" | "ip6tables" => {
            let mut has_list = false;
            for arg in args {
                if matches!(
                    arg.as_str(),
                    "-F" | "-D" | "-A" | "-I" | "-R" | "-N" | "-X" | "-P" | "-Z" | "-E"
                        | "--flush" | "--delete" | "--append" | "--insert" | "--replace"
                        | "--zero" | "--new-chain" | "--delete-chain" | "--policy"
                ) {
                    return Err(format!("只读命令模式禁止 `{cmd} {arg}`"));
                }
                if matches!(arg.as_str(), "-L" | "-S" | "--list" | "--list-rules") {
                    has_list = true;
                }
            }
            if has_list {
                Ok(())
            } else {
                Err(format!("只读命令模式仅允许 `{cmd} -L` 或 `{cmd} -S` 查看规则"))
            }
        }
        "ufw" => {
            if first_non_flag(args) == Some("status") {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `ufw status`".into())
            }
        }
        "firewall-cmd" => {
            if args.iter().any(|a| {
                a == "--state"
                    || a.starts_with("--list-")
                    || a.starts_with("--get-")
            }) && !args.iter().any(|a| {
                a.starts_with("--add-")
                    || a.starts_with("--remove-")
                    || a.starts_with("--set-")
                    || a == "--reload"
                    || a == "--complete-reload"
            }) {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `firewall-cmd --state / --list-* / --get-*`".into())
            }
        }
        "nmcli" => {
            let pos: Vec<&str> = args
                .iter()
                .filter(|a| !a.starts_with('-'))
                .map(String::as_str)
                .collect();
            match pos.as_slice() {
                ["general", "status"]
                | ["device", "status"]
                | ["device", "show", ..]
                | ["connection", "show", ..] => Ok(()),
                _ => Err("只读命令模式仅允许 `nmcli` 的 status / show 查询".into()),
            }
        }
        "docker" | "podman" => {
            let pos: Vec<&str> = args
                .iter()
                .filter(|a| !a.starts_with('-'))
                .map(String::as_str)
                .collect();
            let allowed = match pos.as_slice() {
                ["ps" | "images" | "info" | "version" | "logs" | "inspect" | "top" | "port", ..] => {
                    !args.iter().any(|a| a == "-f" || a == "--follow")
                }
                ["stats", ..] => args.iter().any(|a| a == "--no-stream"),
                ["network" | "volume", "ls" | "list" | "inspect", ..] => true,
                ["compose", "ps" | "logs" | "ls" | "config", ..] => {
                    !args.iter().any(|a| a == "-f" || a == "--follow")
                }
                _ => false,
            };
            if allowed {
                Ok(())
            } else {
                Err(format!("只读命令模式不允许 `{cmd}` 的该子命令或跟随参数"))
            }
        }
        "kubectl" => match first_non_flag(args) {
            Some("get" | "describe" | "logs" | "top" | "version" | "cluster-info" | "api-resources" | "api-versions" | "explain")
                if !args.iter().any(|a| a == "-f" || a == "--follow" || a == "-w" || a == "--watch") =>
            {
                Ok(())
            }
            _ => Err("只读命令模式仅允许 `kubectl` 的非阻塞只读查询（get/describe/logs/top 等）".into()),
        },
        "nginx" => {
            if !args.is_empty() && args.iter().all(|a| matches!(a.as_str(), "-t" | "-T" | "-v" | "-V" | "-q")) {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `nginx -t / -T / -v / -V`".into())
            }
        }
        "apachectl" | "httpd" => {
            if !args.is_empty() && args.iter().all(|a| matches!(a.as_str(), "-t" | "-S" | "-M" | "-v" | "-V")) {
                Ok(())
            } else {
                Err(format!("只读命令模式仅允许 `{cmd} -t / -S / -M / -v / -V`"))
            }
        }
        "php" => {
            if !args.is_empty() && args.iter().all(|a| matches!(a.as_str(), "-v" | "-m" | "--ini" | "--version")) {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `php -v / -m / --ini`".into())
            }
        }
        "node" | "python" | "python3" | "java" | "go" | "rustc" | "cargo" => {
            if args.len() == 1 && matches!(args[0].as_str(), "-v" | "-V" | "--version" | "version") {
                Ok(())
            } else {
                Err(format!("只读命令模式仅允许 `{cmd} --version` 查看版本，禁止运行脚本"))
            }
        }
        "git" => {
            let Some(sub) = first_non_flag(args) else {
                return Err("只读命令模式需要明确的 `git` 只读子命令".into());
            };
            let allowed = match sub {
                "status" | "log" | "diff" | "show" | "rev-parse" | "describe" => true,
                "branch" => !args.iter().any(|a| matches!(a.as_str(), "-d" | "-D" | "-m" | "-M" | "-c" | "-C" | "--delete" | "--move" | "--copy")),
                "tag" => args.len() == 1 || args.iter().any(|a| a == "-l" || a == "--list"),
                "remote" => args.iter().all(|a| matches!(a.as_str(), "remote" | "-v" | "--verbose" | "show" | "get-url") || !a.starts_with('-'))
                    && !args.iter().any(|a| matches!(a.as_str(), "add" | "remove" | "rm" | "rename" | "set-url" | "prune")),
                "config" => args.iter().any(|a| matches!(a.as_str(), "--list" | "-l" | "--get" | "--get-all")),
                _ => false,
            };
            if allowed {
                Ok(())
            } else {
                Err(format!("只读命令模式禁止 `git {sub}`"))
            }
        }
        "rpm" => {
            if args.iter().any(|a| a.starts_with("-q") || a == "--query") {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `rpm -q*` 查询".into())
            }
        }
        "dpkg" => {
            if args.iter().any(|a| matches!(a.as_str(), "-l" | "-s" | "-L" | "-S" | "--list" | "--status" | "--listfiles" | "--search")) {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `dpkg -l / -s / -L / -S` 查询".into())
            }
        }
        "apt" | "apt-cache" => match first_non_flag(args) {
            Some("list" | "show" | "policy" | "search" | "depends" | "rdepends") => Ok(()),
            _ => Err(format!("只读命令模式仅允许 `{cmd}` 的 list/show/search/policy 查询")),
        },
        "yum" | "dnf" => match first_non_flag(args) {
            Some("list" | "info" | "search" | "repolist" | "check-update" | "provides" | "deplist") => Ok(()),
            _ => Err(format!("只读命令模式仅允许 `{cmd}` 的 list/info/search/repolist 查询")),
        },
        "sysctl" => {
            if args.iter().any(|a| matches!(a.as_str(), "-w" | "--write" | "-p" | "--load" | "--system") || a.contains('=')) {
                Err("只读命令模式禁止修改内核参数 `sysctl`".into())
            } else {
                Ok(())
            }
        }
        "crontab" => {
            if args.iter().any(|a| a == "-l") && !args.iter().any(|a| matches!(a.as_str(), "-e" | "-r" | "-i")) {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `crontab -l`".into())
            }
        }
        "mount" => {
            if args.is_empty() || (args.len() == 1 && args[0] == "-l") {
                Ok(())
            } else {
                Err("只读命令模式仅允许无参数 `mount` 查看挂载".into())
            }
        }
        "swapon" => {
            if args.iter().any(|a| a == "--show" || a == "-s" || a == "--summary") {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `swapon --show`".into())
            }
        }
        "ulimit" => {
            if args.iter().all(|a| a == "-a") {
                Ok(())
            } else {
                Err("只读命令模式仅允许 `ulimit -a`".into())
            }
        }
        _ => Err(format!("只读命令模式不允许执行 `{cmd}`（请改用「逐条审批」或手动执行）")),
    }
}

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

    #[test]
    fn readonly_command_accepts_safe_inspection_and_pipelines() {
        for cmd in [
            "ls -la /etc/nginx",
            "df -h",
            "free -m",
            "uname -a",
            "ps aux | grep nginx | head -n 20",
            "cat /etc/os-release | grep -E 'NAME|VERSION'",
            "LC_ALL=C systemctl status nginx --no-pager",
            "journalctl -u nginx -n 50 --no-pager",
            "ss -tulpn",
            "ip addr show",
            "iptables -L -n",
            "docker ps -a",
            "docker stats --no-stream",
            "nginx -t",
            "find /var/log -maxdepth 2 -name '*.log'",
            "top -b -n 1",
            "ping -c 3 127.0.0.1",
            "git status",
            "crontab -l",
            "sysctl -a",
        ] {
            assert!(
                check_readonly_command(cmd).is_ok(),
                "expected readonly ok for `{cmd}`, got {:?}",
                check_readonly_command(cmd)
            );
        }
    }

    #[test]
    fn readonly_command_rejects_writes_chaining_and_bypasses() {
        for cmd in [
            "rm -rf /tmp/foo",
            "echo hi > /tmp/a",
            "cat /etc/passwd >> /tmp/a",
            "ls; reboot",
            "ls && rm foo",
            "ls || id",
            "echo $(whoami)",
            "echo `id`",
            "echo \"$(id)\"",
            "cat /etc/passwd | tee /tmp/x",
            "cat /etc/passwd | bash",
            "sudo ls",
            "find /tmp -delete",
            "find /tmp -exec id {} \\;",
            "systemctl restart nginx",
            "ip addr add 1.2.3.4/24 dev eth0",
            "iptables -F",
            "docker rm abc",
            "docker stats",
            "tail -f /var/log/syslog",
            "top",
            "ping 127.0.0.1",
            "awk 'BEGIN{system(\"id\")}'",
            "python3 -c 'print(1)'",
            "sed -i 's/a/b/' file",
            "sysctl -w vm.swappiness=10",
            "crontab -e",
            "mount /dev/sdb1 /mnt",
            "sort -o /tmp/out /etc/hosts",
            "uniq /etc/hosts /tmp/out",
        ] {
            assert!(
                check_readonly_command(cmd).is_err(),
                "expected readonly rejection for `{cmd}`"
            );
        }
    }
}
