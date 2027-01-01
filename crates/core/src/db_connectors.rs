//! Database connectors: MySQL / Doris (MySQL wire protocol), PostgreSQL
//! and Redis, mounted for the Agent only after the user explicitly
//! selects the connector for a conversation (same gate as MCP / API
//! connectors).
//!
//! Security model (enforced in Rust, never by prompt text):
//!
//! * `read_only = true` (default): only whitelisted read statements /
//!   commands run. SQL is tokenised in Rust (comments, string literals,
//!   quoted identifiers and PostgreSQL dollar-quoting are understood, so
//!   keywords cannot hide inside them or be smuggled past them);
//!   multi-statements, `SELECT ... INTO`, locking clauses, data-modifying
//!   CTEs, `EXPLAIN ANALYZE`, file-access and side-effect functions are
//!   rejected. Redis uses a command whitelist; `KEYS`, `EVAL`, `CONFIG`,
//!   `FLUSH*` and friends never run in read-only mode.
//! * `read_only = false`: writes are *never* executed by [`DbHub::call_tool`].
//!   It returns [`DbToolOutcome::NeedsApproval`] carrying the exact
//!   statement, target and risk; the caller (Agent worker) must ask the
//!   user per statement and only then call [`DbHub::execute_approved`].
//!   DDL / `FLUSHALL` / unscoped `UPDATE`/`DELETE` etc. are high risk.
//! * Credentials never come from persisted config. The host app resolves
//!   the password from the platform-encrypted secret store or a named
//!   environment variable and hands it over in memory only; it is never
//!   logged and is scrubbed out of driver error text.
//! * Results are data, not instructions: the Agent wraps them as
//!   untrusted content. Row count (<= 1000), per-cell size, total output
//!   (64K chars) and wall-clock timeout are all capped here.
//!
//! Driver / size choices (measured on Linux, release `opt-level=z`,
//! thin LTO, stripped; base tokio+serde_json probe = 312,264 B):
//!
//! * `mysql_async` + `tokio-postgres` + `redis`, all on the *existing*
//!   native-tls stack (already linked via reqwest; Schannel on Windows,
//!   Security.framework on macOS, OpenSSL on Linux) instead of adding a
//!   second rustls + webpki-roots stack: probe 599,632 B (+287 KB for
//!   constructor-level use; real query paths pull somewhat more).
//!   New crate names vs the workspace lockfile: 16 (mysql, incl. the
//!   `regex` that `mysql_common` unconditionally depends on), 18
//!   (postgres, incl. `stringprep` unicode tables for SCRAM), 2 (redis:
//!   just `redis` itself plus the probe crate). TLS is therefore
//!   native-tls with system roots and hostname verification; when
//!   `tls = true` a TLS failure is an error, never a silent downgrade.
//! * SQLite via `rusqlite(bundled)` measured +1,047,400 B on its own
//!   (the C amalgamation) against a ~3.7 MB portable build, and the
//!   non-bundled variant needs a system `libsqlite3` that the Windows
//!   portable build cannot assume. Not linked for now.
//! * MongoDB's official driver adds 38 new crate names and builds
//!   `aws-lc-sys` via cmake (C toolchain in the release pipeline).
//!   Not linked for now.
//!
//! SQLite / MongoDB configs still validate and persist, but
//! [`test_connection`] and [`DbHub`] report them as unsupported in this
//! build with the reason above instead of silently doing nothing.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::config::{DbConnectorConfig, DbKind};

const MAX_OUTPUT_CHARS: usize = 64 * 1024;
const MAX_ROWS: usize = 1000;
const MAX_CELL_CHARS: usize = 8 * 1024;
const MAX_SQL_CHARS: usize = 16 * 1024;
const MAX_REDIS_ARGS: usize = 64;
const MAX_REDIS_ARG_CHARS: usize = 8 * 1024;

/// Runtime view of one selected database connector. `credential` is the
/// resolved password, held in memory only.
#[derive(Debug, Clone)]
pub struct DbConnectorRuntime {
    pub name: String,
    pub config: DbConnectorConfig,
    pub credential: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DbTestReport {
    pub elapsed: Duration,
    pub summary: String,
    pub tools: Vec<String>,
}

/// Risk grade shown on the per-statement approval card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbRisk {
    Normal,
    High,
}

impl DbRisk {
    pub fn label(self) -> &'static str {
        match self {
            DbRisk::Normal => "普通",
            DbRisk::High => "高危",
        }
    }
}

/// One write operation waiting for explicit user approval. The exact
/// statement / command, target and risk are what the approval card must
/// show. Execution payload fields are private: only [`DbHub`] can build
/// a request, and [`DbHub::execute_approved`] re-validates it, so there
/// is no path from model output to a write that skips this type.
#[derive(Debug, Clone)]
pub struct DbApprovalRequest {
    pub connector_name: String,
    pub db_kind: DbKind,
    /// `host:port/database` (never contains credentials).
    pub target: String,
    /// Exact SQL statement, or the Redis command rendered as `CMD arg…`.
    pub statement: String,
    pub risk: DbRisk,
    pub reason: String,
    connector_index: usize,
    tool_name: String,
    args: Value,
}

/// The user's answer to a [`DbApprovalRequest`], sent back by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbApprovalDecision {
    Approved,
    Denied(String),
}

/// Result of routing one model tool call into the hub. A write is never
/// executed inside `call_tool`; it comes back as `NeedsApproval`.
#[derive(Debug)]
pub enum DbToolOutcome {
    Done(Result<String, String>),
    NeedsApproval(Box<DbApprovalRequest>),
}

/// Classification of one tool call, for callers that need to know before
/// dispatch whether a call is a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbCallClass {
    Read,
    Write { risk: DbRisk, reason: String },
}

/// Why an engine is not usable in this build, if applicable.
pub fn unsupported_reason(kind: DbKind) -> Option<&'static str> {
    match kind {
        DbKind::Sqlite => Some(
            "当前版本未内置 SQLite 驱动：rusqlite bundled 实测使便携包增大约 1.0MB，\
             非 bundled 版又依赖系统 libsqlite3（Windows 便携版无法保证存在）；配置已保存，驱动接入后可用",
        ),
        DbKind::Mongodb => Some(
            "当前版本未内置 MongoDB 驱动：官方驱动新增约 38 个依赖并需 cmake 构建 aws-lc C 库，\
             与便携包体积目标冲突；配置已保存，驱动接入后可用",
        ),
        _ => None,
    }
}

fn target_label(config: &DbConnectorConfig) -> String {
    let db = config.database.trim();
    if db.is_empty() {
        format!("{}:{}", config.host.trim(), config.effective_port())
    } else {
        format!("{}:{}/{}", config.host.trim(), config.effective_port(), db)
    }
}

/// Validate persisted database connector settings before any connection
/// is attempted. Shape only: SQLite / MongoDB pass here (so configs can
/// be saved) and are reported unsupported at connect/test time.
pub fn validate_config(config: &DbConnectorConfig) -> Result<(), String> {
    if !(1..=120).contains(&config.timeout_secs) {
        return Err("超时必须在 1–120 秒之间".into());
    }
    let env = config.credential_env.trim();
    if !env.is_empty()
        && !(env
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && env.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    {
        return Err("凭据环境变量名不合法（只能是字母、数字、下划线，且不以数字开头）".into());
    }
    for (value, what) in [(&config.username, "用户名"), (&config.database, "数据库名")] {
        if value.len() > 256 || value.chars().any(|c| c.is_control()) {
            return Err(format!("{what}不合法（过长或含控制字符）"));
        }
    }
    match config.db_kind {
        DbKind::Sqlite => {
            if config.database.trim().is_empty() {
                return Err("SQLite 需要填写数据库文件路径（数据库名字段）".into());
            }
            if config.tls {
                return Err("SQLite 是本地文件，不支持 TLS，请关闭 TLS 开关".into());
            }
            Ok(())
        }
        DbKind::Redis => {
            validate_host(config)?;
            let db = config.database.trim();
            if !db.is_empty() && db.parse::<i64>().map_or(true, |n| !(0..=1023).contains(&n)) {
                return Err("Redis 数据库名必须是 0–1023 的库编号（留空为 0）".into());
            }
            Ok(())
        }
        DbKind::Mysql | DbKind::Doris | DbKind::Postgresql | DbKind::Mongodb => {
            validate_host(config)?;
            if config.username.trim().is_empty() {
                return Err(format!("{} 需要填写用户名", config.db_kind.label()));
            }
            Ok(())
        }
    }
}

fn validate_host(config: &DbConnectorConfig) -> Result<(), String> {
    let host = config.host.trim();
    if host.is_empty() {
        return Err("主机地址为空".into());
    }
    if host.len() > 253
        || host.contains("://")
        || host.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '@' | '/' | '\\' | '?' | '#')
        })
    {
        return Err("主机地址不合法（只填主机名或 IP，不要带协议、路径或账号）".into());
    }
    if config.effective_port() == 0 {
        return Err("端口不合法".into());
    }
    Ok(())
}

/// Tool catalogue for one engine: `(tool_name, description, schema)`.
/// Write tools are only advertised when the connector is not read-only,
/// and even then every call needs per-statement user approval.
pub fn tool_catalog(kind: DbKind, read_only: bool) -> Vec<(&'static str, &'static str, Value)> {
    if unsupported_reason(kind).is_some() {
        return Vec::new();
    }
    let mut tools = Vec::new();
    if kind == DbKind::Redis {
        tools.push((
            "redis_command",
            "执行一条只读 Redis 命令（白名单：GET/MGET/HGETALL/HSCAN/SCAN/TYPE/TTL/INFO/LLEN/LRANGE/SCARD/SMEMBERS/ZCARD/ZRANGE/XLEN 等；KEYS/FLUSHALL/CONFIG/EVAL 等会被 Rust 侧拒绝，请用 SCAN 代替 KEYS）。command 是命令名，args 是参数数组。",
            json!({"type":"object","properties":{
                "command":{"type":"string","description":"Redis 命令名，如 GET / HGETALL / SCAN"},
                "args":{"type":"array","items":{"type":"string"},"description":"命令参数数组，如 [\"user:1\"]；SCAN 的 COUNT 上限 1000"}
            },"required":["command"]}),
        ));
        if !read_only {
            tools.push((
                "redis_write_command",
                "执行一条 Redis 写命令（SET/HSET/DEL/EXPIRE 等）。每条都会弹出用户逐条审批（显示完整命令、目标库与风险），批准后才执行；FLUSHALL/CONFIG/EVAL 等为高危。",
                json!({"type":"object","properties":{
                    "command":{"type":"string","description":"Redis 写命令名，如 SET / HSET / DEL"},
                    "args":{"type":"array","items":{"type":"string"},"description":"命令参数数组"},
                    "purpose":{"type":"string","description":"这条写命令的目的与影响，审批窗会展示"}
                },"required":["command","purpose"]}),
            ));
        }
    } else {
        tools.push((
            "db_query",
            "执行一条只读 SQL（仅 SELECT/SHOW/EXPLAIN/DESCRIBE/WITH…SELECT，单语句；写/DDL/多语句/注释注入/SELECT INTO/锁子句/副作用函数会被 Rust 侧拒绝）。结果最多 1000 行。字面量直接写在 SQL 里，不支持占位符参数。",
            json!({"type":"object","properties":{
                "sql":{"type":"string","description":"单条只读 SQL"},
                "limit":{"type":"integer","description":"最多返回行数，默认 100，上限 1000"}
            },"required":["sql"]}),
        ));
        tools.push((
            "db_schema",
            "查看库结构：不填 table 列出当前库的表/视图；填 table 列出该表列名、类型、可空与键。只读。",
            json!({"type":"object","properties":{
                "table":{"type":"string","description":"可选表名，可带 schema 前缀如 public.users"}
            }}),
        ));
        if !read_only {
            tools.push((
                "db_execute",
                "执行一条写 SQL（INSERT/UPDATE/DELETE/DDL 等，单语句）。每条都会弹出用户逐条审批（显示完整语句、目标库与风险），批准后才执行；DDL 与无 WHERE 的 UPDATE/DELETE 为高危。只读查询请用 db_query。",
                json!({"type":"object","properties":{
                    "sql":{"type":"string","description":"单条写 SQL"},
                    "purpose":{"type":"string","description":"这条写语句的目的与影响（改哪张表、预计影响行数），审批窗会展示"}
                },"required":["sql","purpose"]}),
            ));
        }
    }
    tools.push((
        "db_status",
        "查看数据库状态（只读）：版本、连接数、内存/键空间、慢/长查询等，按库类型返回可用项。",
        json!({"type":"object","properties":{}}),
    ));
    tools
}

// ---------------------------------------------------------------------------
// Performance guardrails (hard caps, enforced in Rust)
// ---------------------------------------------------------------------------

/// Hard cap on rows returned by one query, whatever the model asks for.
pub const MAX_QUERY_ROWS: usize = 1000;
/// LIMIT injected when a SELECT has none.
pub const DEFAULT_QUERY_ROWS: usize = 200;
/// Hard cap on statement execution time, whatever the config says.
/// The connector `timeout_secs` may be lower; it can never raise this.
pub const MAX_STATEMENT_TIMEOUT: Duration = Duration::from_secs(10);
/// EXPLAIN-estimated scanned rows above which a read query is refused
/// before execution, with advice instead of a result.
pub const MAX_EXPLAIN_ROWS: u64 = 100_000;

/// Effective statement timeout: config value capped at the hard limit.
pub fn statement_timeout(config: &DbConnectorConfig) -> Duration {
    config.timeout().min(MAX_STATEMENT_TIMEOUT)
}

// ---------------------------------------------------------------------------
// SQL classification (pure, unit-tested)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqlClass {
    Read,
    Write { risk: DbRisk, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    /// Upper-cased bare word (keyword or identifier).
    Word(String),
    /// String literal / quoted identifier: opaque, never a keyword.
    Quoted,
    Number(String),
    Symbol(char),
}

#[derive(Debug, Clone)]
struct Token {
    tok: Tok,
    start: usize,
    end: usize,
}

impl Token {
    fn word(&self) -> Option<&str> {
        match &self.tok {
            Tok::Word(w) => Some(w),
            _ => None,
        }
    }
    fn is_word(&self, w: &str) -> bool {
        self.word() == Some(w)
    }
    fn is_symbol(&self, c: char) -> bool {
        self.tok == Tok::Symbol(c)
    }
}

/// Tokenise one SQL statement for `kind`'s dialect. Comments are dropped
/// (replaced by token boundaries, so `SEL/**/ECT` is two words and never
/// becomes `SELECT`); MySQL executable comments `/*! ... */` are
/// rejected outright. String literals honour the dialect's escaping
/// (backslash escapes only in MySQL/Doris and PG `E'…'`), quoted
/// identifiers and PG dollar-quoting are opaque. This is the boundary
/// that keeps keywords from hiding inside literals/comments and keeps
/// literals from being mistaken for keywords.
fn tokenize_sql(kind: DbKind, sql: &str) -> Result<Vec<Token>, String> {
    let bytes = sql.as_bytes();
    let mysql = matches!(kind, DbKind::Mysql | DbKind::Doris);
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let push = |tokens: &mut Vec<Token>, tok: Tok, start: usize, end: usize| {
        tokens.push(Token { tok, start, end });
    };
    while i < bytes.len() {
        let c = bytes[i] as char;
        let start = i;
        match c {
            c if c.is_whitespace() => {
                i += 1;
            }
            '-' if bytes.get(i + 1) == Some(&b'-')
                && bytes
                    .get(i + 2)
                    .map_or(true, |b| (*b as char).is_whitespace()) =>
            {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            '#' if mysql => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            '/' if bytes.get(i + 1) == Some(&b'*') => {
                if bytes.get(i + 2) == Some(&b'!') {
                    return Err("拒绝 MySQL 条件注释 /*! ... */（可执行注释）".into());
                }
                // Block comments nest in PostgreSQL.
                let mut depth = 1usize;
                i += 2;
                while i < bytes.len() && depth > 0 {
                    if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') && !mysql {
                        depth += 1;
                        i += 2;
                    } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if depth > 0 {
                    return Err("SQL 注释未闭合".into());
                }
            }
            '\'' | '"' | '`' => {
                let quote = bytes[i];
                // MySQL: double quote is a string by default; PG/SQLite:
                // identifier. Either way the content is opaque here.
                let backslash = mysql && quote != b'`';
                i += 1;
                loop {
                    if i >= bytes.len() {
                        return Err("SQL 字符串/引号未闭合".into());
                    }
                    if backslash && bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == quote {
                        if bytes.get(i + 1) == Some(&quote) {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                push(&mut tokens, Tok::Quoted, start, i);
            }
            '[' if kind == DbKind::Sqlite => {
                while i < bytes.len() && bytes[i] != b']' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return Err("SQL 引号未闭合".into());
                }
                i += 1;
                push(&mut tokens, Tok::Quoted, start, i);
            }
            '$' if kind == DbKind::Postgresql => {
                // Dollar-quoted string $tag$…$tag$ or parameter $1.
                let mut j = i + 1;
                while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'$' {
                    let tag = &sql[i..=j];
                    match sql[j + 1..].find(tag) {
                        Some(pos) => {
                            i = j + 1 + pos + tag.len();
                            push(&mut tokens, Tok::Quoted, start, i);
                        }
                        None => return Err("SQL dollar-quote 未闭合".into()),
                    }
                } else {
                    // $1 placeholder etc.: a symbol, never a keyword.
                    i = j.max(i + 1);
                    push(&mut tokens, Tok::Symbol('$'), start, i);
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$'))
                {
                    i += 1;
                }
                let word = sql[start..i].to_ascii_uppercase();
                // PG E'…' / B'…' / X'…' escape strings: the quote that
                // immediately follows is part of the literal.
                if kind == DbKind::Postgresql
                    && matches!(word.as_str(), "E" | "B" | "X")
                    && bytes.get(i) == Some(&b'\'')
                {
                    let backslash = word == "E";
                    i += 1;
                    loop {
                        if i >= bytes.len() {
                            return Err("SQL 字符串未闭合".into());
                        }
                        if backslash && bytes[i] == b'\\' {
                            i += 2;
                            continue;
                        }
                        if bytes[i] == b'\'' {
                            if bytes.get(i + 1) == Some(&b'\'') {
                                i += 2;
                                continue;
                            }
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                    push(&mut tokens, Tok::Quoted, start, i);
                } else {
                    push(&mut tokens, Tok::Word(word), start, i);
                }
            }
            c if c.is_ascii_digit() => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                    i += 1;
                }
                push(
                    &mut tokens,
                    Tok::Number(sql[start..i].to_string()),
                    start,
                    i,
                );
            }
            _ => {
                // Advance by one UTF-8 char for non-ASCII symbols.
                let ch_len = sql[i..].chars().next().map_or(1, |ch| ch.len_utf8());
                i += ch_len;
                push(&mut tokens, Tok::Symbol(c), start, i);
            }
        }
    }
    Ok(tokens)
}

/// Words that may never appear in a read statement (outside literals /
/// quoted identifiers). `REPLACE`/`INSERT`/`TRUNCATE` are also scalar
/// functions in MySQL, so those three are only banned when not directly
/// followed by `(`; `CREATE` is allowed after `SHOW` (`SHOW CREATE
/// TABLE`). Column names that collide (e.g. a bare `delete` column)
/// must be quoted by the caller — a deliberate false-positive trade.
const READ_BANNED_WORDS: &[&str] = &[
    "UPDATE",
    "DELETE",
    "MERGE",
    "ALTER",
    "DROP",
    "GRANT",
    "REVOKE",
    "COPY",
    "CALL",
    "DO",
    "SET",
    "USE",
    "INTO",
    "OUTFILE",
    "DUMPFILE",
    "LOAD",
    "HANDLER",
    "LOCK",
    "UNLOCK",
    "KILL",
    "FLUSH",
    "RESET",
    "SHUTDOWN",
    "INSTALL",
    "UNINSTALL",
    "ATTACH",
    "DETACH",
    "PRAGMA",
    "VACUUM",
    "REINDEX",
    "RENAME",
    "COMMENT",
    "REFRESH",
    "LISTEN",
    "NOTIFY",
    "DISCARD",
    "CHECKPOINT",
    "CLUSTER",
    "SECURITY",
    "DEALLOCATE",
    "PREPARE",
    "EXECUTE",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT",
    "START",
    "XA",
    "GET_LOCK",
    "RELEASE_LOCK",
    "LOAD_FILE",
    "SLEEP",
    "BENCHMARK",
    "MASTER_POS_WAIT",
    "WAIT_FOR_EXECUTED_GTID_SET",
    "PG_SLEEP",
    "SET_CONFIG",
    "NEXTVAL",
    "SETVAL",
    "PG_TERMINATE_BACKEND",
    "PG_CANCEL_BACKEND",
    "PG_READ_FILE",
    "PG_READ_BINARY_FILE",
    "PG_LS_DIR",
    "PG_STAT_FILE",
    "LO_EXPORT",
    "LO_IMPORT",
    "DBLINK",
    "DBLINK_EXEC",
    "PG_RELOAD_CONF",
    "PG_ROTATE_LOGFILE",
    "PG_CREATE_RESTORE_POINT",
    "SETSEED",
];

const WRITE_FIRST_WORDS: &[&str] = &[
    "INSERT",
    "UPDATE",
    "DELETE",
    "REPLACE",
    "MERGE",
    "CREATE",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "GRANT",
    "REVOKE",
    "COPY",
    "DO",
    "CALL",
    "SET",
    "USE",
    "PRAGMA",
    "ATTACH",
    "DETACH",
    "VACUUM",
    "ANALYZE",
    "REINDEX",
    "FLUSH",
    "KILL",
    "LOCK",
    "UNLOCK",
    "RESET",
    "RENAME",
    "COMMENT",
    "REFRESH",
    "LISTEN",
    "NOTIFY",
    "DISCARD",
    "CHECKPOINT",
    "CLUSTER",
    "DEALLOCATE",
    "PREPARE",
    "EXECUTE",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT",
    "START",
    "XA",
    "LOAD",
    "HANDLER",
    "INSTALL",
    "UNINSTALL",
    "SHUTDOWN",
    "SECURITY",
];

fn high_risk_write(first: &str, tokens: &[Token]) -> Option<String> {
    match first {
        "DROP" | "TRUNCATE" | "ALTER" | "CREATE" | "GRANT" | "REVOKE" | "COPY" | "DO" | "FLUSH"
        | "KILL" | "ATTACH" | "DETACH" | "VACUUM" | "SHUTDOWN" | "INSTALL" | "UNINSTALL"
        | "RESET" | "RENAME" | "SECURITY" | "LOAD" => {
            Some(format!("{first} 为 DDL/管理类高危操作"))
        }
        "UPDATE" | "DELETE" if !tokens.iter().any(|t| t.is_word("WHERE")) => {
            Some(format!("{first} 无 WHERE 条件，可能影响全表"))
        }
        _ => None,
    }
}

/// Classify one SQL statement. `Err` means refused in both modes
/// (multi-statement, unclassifiable, executable comments, …).
/// Boundary, stated plainly: this is a lexical whitelist, not a full SQL
/// parser. It cannot see inside user-defined functions/views/triggers,
/// so a least-privilege database account (read-only grants for
/// read-only connectors) remains the real backstop.
pub fn classify_sql(kind: DbKind, sql: &str) -> Result<SqlClass, String> {
    let tokens = single_statement_tokens(kind, sql)?;
    classify_tokens(kind, &tokens)
}

fn single_statement_tokens(kind: DbKind, sql: &str) -> Result<Vec<Token>, String> {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return Err("SQL 为空".into());
    }
    if trimmed.chars().count() > MAX_SQL_CHARS {
        return Err(format!("SQL 过长（上限 {MAX_SQL_CHARS} 字符）"));
    }
    if trimmed.contains('\0') {
        return Err("SQL 含 NUL 字符".into());
    }
    let mut tokens = tokenize_sql(kind, trimmed)?;
    // One optional trailing semicolon; any other `;` is a second
    // statement and is refused in both modes (approval is per statement).
    if tokens.last().is_some_and(|t| t.is_symbol(';')) {
        tokens.pop();
    }
    if tokens.iter().any(|t| t.is_symbol(';')) {
        return Err("拒绝多语句：一次只允许一条 SQL（逐条审批/校验）".into());
    }
    if tokens.is_empty() {
        return Err("SQL 为空".into());
    }
    Ok(tokens)
}

fn classify_tokens(kind: DbKind, tokens: &[Token]) -> Result<SqlClass, String> {
    let first = tokens[0]
        .word()
        .ok_or_else(|| {
            "无法识别的 SQL 起始（只读仅允许 SELECT/SHOW/EXPLAIN/DESCRIBE/WITH）".to_string()
        })?
        .to_string();
    match first.as_str() {
        "SELECT" | "SHOW" | "DESCRIBE" | "DESC" => check_read_tokens(&first, tokens),
        "EXPLAIN" => {
            // EXPLAIN ANALYZE actually executes the statement.
            if tokens.get(1).is_some_and(|t| t.is_word("ANALYZE")) {
                let inner = &tokens[2..];
                return match inner.first().and_then(Token::word) {
                    Some(w) if WRITE_FIRST_WORDS.contains(&w) => Ok(SqlClass::Write {
                        risk: DbRisk::High,
                        reason: "EXPLAIN ANALYZE 会真实执行写语句".into(),
                    }),
                    _ => Err(
                        "拒绝 EXPLAIN ANALYZE（会真实执行）；请用普通 EXPLAIN 看执行计划".into(),
                    ),
                };
            }
            // Skip EXPLAIN options: (FORMAT JSON), EXTENDED, etc.
            let mut idx = 1;
            if tokens.get(idx).is_some_and(|t| t.is_symbol('(')) {
                let mut depth = 0usize;
                while idx < tokens.len() {
                    if tokens[idx].is_symbol('(') {
                        depth += 1;
                    } else if tokens[idx].is_symbol(')') {
                        depth -= 1;
                        if depth == 0 {
                            idx += 1;
                            break;
                        }
                    }
                    idx += 1;
                }
            }
            while tokens
                .get(idx)
                .and_then(Token::word)
                .is_some_and(|w| matches!(w, "EXTENDED" | "PARTITIONS" | "FORMAT" | "JSON" | "TEXT" | "TREE" | "VERBOSE" | "COSTS" | "SETTINGS" | "SUMMARY" | "TIMING" | "BUFFERS" | "WAL" | "GENERIC_PLAN" | "MEMORY" | "SERIALIZE"))
            {
                idx += 1;
            }
            let inner = &tokens[idx..];
            if inner.is_empty() {
                return Err("EXPLAIN 后缺少语句".into());
            }
            match classify_tokens(kind, inner)? {
                SqlClass::Read => Ok(SqlClass::Read),
                SqlClass::Write { .. } => Ok(SqlClass::Write {
                    risk: DbRisk::High,
                    reason: "EXPLAIN 的目标是写语句".into(),
                }),
            }
        }
        "WITH" => classify_with(kind, tokens),
        w if WRITE_FIRST_WORDS.contains(&w) => {
            // SELECT … INTO disguised as a write first word cannot occur,
            // but INSERT … SELECT etc. are plain writes.
            let (risk, reason) = match high_risk_write(w, tokens) {
                Some(reason) => (DbRisk::High, reason),
                None => (DbRisk::Normal, format!("{w} 写语句")),
            };
            Ok(SqlClass::Write { risk, reason })
        }
        other => Err(format!(
            "拒绝未识别的 SQL 类型「{other}」：只读仅允许 SELECT/SHOW/EXPLAIN/DESCRIBE/WITH…SELECT，写模式也只放行已知写语句"
        )),
    }
}

fn check_read_tokens(first: &str, tokens: &[Token]) -> Result<SqlClass, String> {
    for (i, token) in tokens.iter().enumerate() {
        let Some(word) = token.word() else { continue };
        let next_is_paren = tokens.get(i + 1).is_some_and(|t| t.is_symbol('('));
        match word {
            // Scalar functions sharing a write keyword's name.
            "REPLACE" | "INSERT" | "TRUNCATE" if next_is_paren => {}
            "CREATE" if first == "SHOW" => {}
            "INTO" => {
                return Ok(SqlClass::Write {
                    risk: DbRisk::High,
                    reason: "SELECT … INTO 会写表/写文件".into(),
                });
            }
            w if READ_BANNED_WORDS.contains(&w)
                || matches!(w, "INSERT" | "REPLACE" | "TRUNCATE" | "CREATE") =>
            {
                return Err(format!(
                    "只读查询中出现禁用关键字 {w}；如为列名请加引号，如为写操作请改用写工具并逐条审批"
                ));
            }
            _ => {}
        }
        // Locking clauses take row locks: a side effect, not a pure read.
        if word == "FOR"
            && tokens
                .get(i + 1)
                .and_then(Token::word)
                .is_some_and(|w| matches!(w, "UPDATE" | "SHARE" | "NO" | "KEY"))
        {
            return Err("拒绝锁定子句 FOR UPDATE / FOR SHARE（只读查询不得加锁）".into());
        }
        if word == "LOCK" {
            return Err("拒绝 LOCK 子句（只读查询不得加锁）".into());
        }
    }
    Ok(SqlClass::Read)
}

/// `WITH [RECURSIVE] cte AS (…) [, …] <main>`: every CTE body and the
/// main statement must be reads; a data-modifying CTE or main statement
/// (PostgreSQL allows `WITH t AS (DELETE … RETURNING …) SELECT …`)
/// classifies as a high-risk write.
fn classify_with(kind: DbKind, tokens: &[Token]) -> Result<SqlClass, String> {
    let mut idx = 1;
    if tokens.get(idx).is_some_and(|t| t.is_word("RECURSIVE")) {
        idx += 1;
    }
    loop {
        // CTE name (word or quoted), optional column list.
        match tokens.get(idx) {
            Some(t) if t.word().is_some() || t.tok == Tok::Quoted => idx += 1,
            _ => return Err("WITH 语法无法解析（缺少 CTE 名）".into()),
        }
        if tokens.get(idx).is_some_and(|t| t.is_symbol('(')) {
            idx = skip_parens(tokens, idx)?;
        }
        if !tokens.get(idx).is_some_and(|t| t.is_word("AS")) {
            return Err("WITH 语法无法解析（缺少 AS）".into());
        }
        idx += 1;
        if tokens.get(idx).is_some_and(|t| t.is_word("NOT")) {
            idx += 1;
        }
        if tokens.get(idx).is_some_and(|t| t.is_word("MATERIALIZED")) {
            idx += 1;
        }
        if !tokens.get(idx).is_some_and(|t| t.is_symbol('(')) {
            return Err("WITH 语法无法解析（CTE 体缺少括号）".into());
        }
        let body_end = skip_parens(tokens, idx)?;
        let body = &tokens[idx + 1..body_end - 1];
        if body.is_empty() {
            return Err("WITH 的 CTE 体为空".into());
        }
        match classify_tokens(kind, body)? {
            SqlClass::Read => {}
            SqlClass::Write { .. } => {
                return Ok(SqlClass::Write {
                    risk: DbRisk::High,
                    reason: "WITH 的 CTE 体是写语句（数据修改 CTE）".into(),
                });
            }
        }
        idx = body_end;
        if tokens.get(idx).is_some_and(|t| t.is_symbol(',')) {
            idx += 1;
            continue;
        }
        break;
    }
    let main = &tokens[idx..];
    if main.is_empty() {
        return Err("WITH 后缺少主语句".into());
    }
    match classify_tokens(kind, main)? {
        SqlClass::Read => {
            // Main must be SELECT (not SHOW etc. after a CTE).
            if main[0].is_word("SELECT") {
                check_read_tokens("SELECT", tokens)
            } else {
                Err("WITH 的主语句必须是 SELECT".into())
            }
        }
        SqlClass::Write { .. } => Ok(SqlClass::Write {
            risk: DbRisk::High,
            reason: "WITH 的主语句是写语句".into(),
        }),
    }
}

fn skip_parens(tokens: &[Token], start: usize) -> Result<usize, String> {
    let mut depth = 0usize;
    let mut idx = start;
    while idx < tokens.len() {
        if tokens[idx].is_symbol('(') {
            depth += 1;
        } else if tokens[idx].is_symbol(')') {
            depth -= 1;
            if depth == 0 {
                return Ok(idx + 1);
            }
        }
        idx += 1;
    }
    Err("SQL 括号未闭合".into())
}

/// Dangerous read shapes that are refused before EXPLAIN even runs:
/// cartesian joins. Returns a refusal with a concrete suggestion.
pub fn dangerous_read_shape(kind: DbKind, sql: &str) -> Option<String> {
    let tokens = single_statement_tokens(kind, sql).ok()?;
    dangerous_shape_tokens(&tokens)
}

fn dangerous_shape_tokens(tokens: &[Token]) -> Option<String> {
    // Depth of each token, so subqueries don't confuse clause scans.
    let mut depths = Vec::with_capacity(tokens.len());
    let mut depth = 0i32;
    for token in tokens {
        if token.is_symbol(')') {
            depth -= 1;
        }
        depths.push(depth);
        if token.is_symbol('(') {
            depth += 1;
        }
    }
    for (i, token) in tokens.iter().enumerate() {
        if token.is_word("CROSS") && tokens.get(i + 1).is_some_and(|t| t.is_word("JOIN")) {
            return Some(
                "拒绝 CROSS JOIN（笛卡尔积会拖垮数据库）；请写明 JOIN … ON 连接条件并加 WHERE 过滤"
                    .into(),
            );
        }
        if token.is_word("JOIN") {
            let natural = i > 0 && tokens[i - 1].is_word("NATURAL");
            if natural {
                continue;
            }
            // Until the next clause keyword at the same depth there must
            // be an ON / USING join condition.
            let d = depths[i];
            let mut has_condition = false;
            for (j, next) in tokens.iter().enumerate().skip(i + 1) {
                if depths[j] < d {
                    break;
                }
                if depths[j] == d {
                    match next.word() {
                        Some("ON") | Some("USING") => {
                            has_condition = true;
                            break;
                        }
                        Some(
                            "JOIN" | "WHERE" | "GROUP" | "ORDER" | "LIMIT" | "HAVING" | "UNION"
                            | "WINDOW" | "FETCH",
                        ) => break,
                        _ => {}
                    }
                }
            }
            if !has_condition {
                return Some(
                    "拒绝无 ON/USING 连接条件的 JOIN（疑似笛卡尔积）；请补连接条件，如 JOIN t2 ON t1.id = t2.t1_id".into(),
                );
            }
        }
    }
    // Comma join: FROM a, b at top level with no WHERE at all.
    let mut in_from = false;
    let mut comma_join = false;
    let mut has_where = false;
    for (i, token) in tokens.iter().enumerate() {
        if depths[i] != 0 {
            continue;
        }
        match token.word() {
            Some("FROM") => in_from = true,
            Some("WHERE") => {
                has_where = true;
                in_from = false;
            }
            Some("GROUP" | "ORDER" | "LIMIT" | "HAVING" | "UNION" | "JOIN") => {
                in_from = false;
            }
            _ => {}
        }
        if in_from && token.is_symbol(',') {
            comma_join = true;
        }
    }
    if comma_join && !has_where {
        return Some(
            "拒绝无 WHERE 的逗号连接 FROM a, b（笛卡尔积）；请改用 JOIN … ON 并加过滤条件".into(),
        );
    }
    None
}

/// Apply the LIMIT guardrail to a read SELECT/WITH: inject
/// `LIMIT <cap>` when absent, clamp an existing numeric LIMIT above
/// the cap down to it. `cap` is itself clamped to
/// `1..=MAX_QUERY_ROWS`. SHOW/EXPLAIN/DESCRIBE are returned unchanged
/// (row cap is enforced while fetching). Pure and unit-tested.
pub fn apply_limit_guardrail(kind: DbKind, sql: &str, cap: usize) -> Result<String, String> {
    let cap = cap.clamp(1, MAX_QUERY_ROWS);
    let trimmed = sql.trim().trim_end_matches(';').trim_end();
    let tokens = single_statement_tokens(kind, trimmed)?;
    let first = tokens[0].word().unwrap_or_default();
    if !matches!(first, "SELECT" | "WITH") {
        return Ok(trimmed.to_string());
    }
    // Find a top-level LIMIT (depth 0); a LIMIT inside a subquery does
    // not bound the outer result.
    let mut depth = 0i32;
    for (i, token) in tokens.iter().enumerate() {
        if token.is_symbol('(') {
            depth += 1;
        } else if token.is_symbol(')') {
            depth -= 1;
        }
        if depth == 0 && token.is_word("LIMIT") {
            // LIMIT n | LIMIT offset, n | LIMIT ALL (PG)
            let rest = &tokens[i + 1..];
            if rest.first().is_some_and(|t| t.is_word("ALL")) {
                let t = &rest[0];
                return Ok(format!(
                    "{} {}{}",
                    trimmed[..t.start].trim_end(),
                    cap,
                    &trimmed[t.end..]
                ));
            }
            let numbers: Vec<&Token> = rest
                .iter()
                .take_while(|t| matches!(t.tok, Tok::Number(_)) || t.is_symbol(','))
                .filter(|t| matches!(t.tok, Tok::Number(_)))
                .collect();
            if let Some(last) = numbers.last() {
                if let Tok::Number(n) = &last.tok {
                    if let Ok(value) = n.parse::<u64>() {
                        if value > cap as u64 {
                            return Ok(format!(
                                "{}{}{}",
                                &trimmed[..last.start],
                                cap,
                                &trimmed[last.end..]
                            ));
                        }
                        return Ok(trimmed.to_string());
                    }
                }
            }
            // LIMIT with a non-literal (placeholder/expression): refuse
            // rather than guess what it bounds.
            return Err("LIMIT 必须是数字字面量（护栏需要能核定行数上限）".into());
        }
    }
    Ok(format!("{trimmed} LIMIT {cap}"))
}

/// Whether a read statement needs an EXPLAIN pre-check: SELECT/WITH
/// that actually touches a table (has FROM/JOIN). `SELECT 1`,
/// `SELECT VERSION()` skip it. SHOW/DESCRIBE/EXPLAIN skip it too.
pub fn needs_explain_precheck(kind: DbKind, sql: &str) -> bool {
    let Ok(tokens) = single_statement_tokens(kind, sql) else {
        return false;
    };
    let first = tokens[0].word().unwrap_or_default();
    matches!(first, "SELECT" | "WITH")
        && tokens
            .iter()
            .any(|t| t.is_word("FROM") || t.is_word("JOIN"))
}

/// Estimated scanned rows from an EXPLAIN result, per engine.
/// MySQL/Doris tabular EXPLAIN: the `rows` column (max over plan rows;
/// Doris text plans carry `cardinality=`/`rows=` figures). PostgreSQL
/// `EXPLAIN (FORMAT JSON)`: max `Plan Rows` in the plan tree.
/// Returns `None` when no estimate can be read — callers must treat
/// that as "unknown", not as "small". Pure and unit-tested.
pub fn explain_estimated_rows(
    kind: DbKind,
    columns: &[String],
    rows: &[Vec<Option<String>>],
) -> Option<u64> {
    match kind {
        DbKind::Postgresql => {
            let text = rows.first()?.first()?.as_deref()?;
            let value: Value = serde_json::from_str(text).ok()?;
            fn walk(value: &Value, best: &mut Option<u64>) {
                match value {
                    Value::Object(map) => {
                        if let Some(n) = map.get("Plan Rows").and_then(Value::as_u64) {
                            *best = Some(best.map_or(n, |b: u64| b.max(n)));
                        }
                        for v in map.values() {
                            walk(v, best);
                        }
                    }
                    Value::Array(items) => {
                        for v in items {
                            walk(v, best);
                        }
                    }
                    _ => {}
                }
            }
            let mut best = None;
            walk(&value, &mut best);
            best
        }
        _ => {
            if let Some(col) = columns.iter().position(|c| c.eq_ignore_ascii_case("rows")) {
                let mut best: Option<u64> = None;
                for row in rows {
                    if let Some(Some(cell)) = row.get(col) {
                        if let Ok(n) = cell.trim().parse::<u64>() {
                            best = Some(best.map_or(n, |b| b.max(n)));
                        }
                    }
                }
                if best.is_some() {
                    return best;
                }
            }
            // Doris text plan fallback: cardinality=123 / rows=123.
            let mut best: Option<u64> = None;
            for row in rows {
                for cell in row.iter().flatten() {
                    for marker in ["cardinality=", "rows="] {
                        let mut rest = cell.as_str();
                        while let Some(pos) = rest.find(marker) {
                            let after = &rest[pos + marker.len()..];
                            let digits: String =
                                after.chars().take_while(|c| c.is_ascii_digit()).collect();
                            if let Ok(n) = digits.parse::<u64>() {
                                best = Some(best.map_or(n, |b| b.max(n)));
                            }
                            rest = after;
                        }
                    }
                }
            }
            best
        }
    }
}

/// Verdict for an EXPLAIN estimate. Unknown (`None`) is refused:
/// fail-closed, because an unreadable plan is exactly when a query
/// might be a full scan of a huge table.
pub fn explain_verdict(estimated: Option<u64>) -> Result<u64, String> {
    match estimated {
        Some(n) if n <= MAX_EXPLAIN_ROWS => Ok(n),
        Some(n) => Err(format!(
            "EXPLAIN 预估扫描约 {n} 行，超过护栏阈值 {MAX_EXPLAIN_ROWS} 行，已拦截未执行。\
             请加 WHERE 条件走索引、缩小时间/范围条件，或分批查询（主键区间 + LIMIT）后重试"
        )),
        None => Err(
            "EXPLAIN 未能给出扫描行数预估，按护栏策略不放行（避免未知全表扫描拖垮数据库）。\
             请加明确 WHERE 条件与 LIMIT，或先用 db_schema 确认索引后改写查询"
                .into(),
        ),
    }
}

// ---------------------------------------------------------------------------
// Redis classification (pure, unit-tested)
// ---------------------------------------------------------------------------

/// Read-only Redis commands. Deliberately absent: `KEYS` (use `SCAN`),
/// `CLIENT`, `CONFIG`, `EVAL*`, `SCRIPT`, `MONITOR`, `SUBSCRIBE`,
/// `XREAD` (can block), `DUMP`/`MIGRATE`/`RESTORE`, `SORT` (STORE form
/// writes; plain SORT can be heavy — use ZRANGE/LRANGE).
const REDIS_READ_COMMANDS: &[&str] = &[
    "PING",
    "ECHO",
    "TIME",
    "DBSIZE",
    "INFO",
    "TYPE",
    "TTL",
    "PTTL",
    "EXISTS",
    "SCAN",
    "GET",
    "MGET",
    "STRLEN",
    "GETRANGE",
    "BITCOUNT",
    "BITPOS",
    "PFCOUNT",
    "HGET",
    "HMGET",
    "HGETALL",
    "HKEYS",
    "HVALS",
    "HLEN",
    "HEXISTS",
    "HSCAN",
    "HSTRLEN",
    "LLEN",
    "LRANGE",
    "LINDEX",
    "LPOS",
    "SCARD",
    "SMEMBERS",
    "SISMEMBER",
    "SMISMEMBER",
    "SSCAN",
    "ZCARD",
    "ZRANGE",
    "ZREVRANGE",
    "ZSCORE",
    "ZMSCORE",
    "ZRANK",
    "ZREVRANK",
    "ZCOUNT",
    "ZLEXCOUNT",
    "ZSCAN",
    "XLEN",
    "XRANGE",
    "XREVRANGE",
    "XINFO",
    "GEOPOS",
    "GEODIST",
    "GEOSEARCH",
    "OBJECT",
    "MEMORY",
    "SLOWLOG",
    "LCS",
];

const REDIS_WRITE_COMMANDS: &[&str] = &[
    "SET",
    "SETEX",
    "PSETEX",
    "SETNX",
    "MSET",
    "MSETNX",
    "GETSET",
    "GETDEL",
    "GETEX",
    "APPEND",
    "SETRANGE",
    "INCR",
    "INCRBY",
    "INCRBYFLOAT",
    "DECR",
    "DECRBY",
    "SETBIT",
    "BITFIELD",
    "BITOP",
    "PFADD",
    "PFMERGE",
    "HSET",
    "HSETNX",
    "HMSET",
    "HDEL",
    "HINCRBY",
    "HINCRBYFLOAT",
    "LPUSH",
    "RPUSH",
    "LPUSHX",
    "RPUSHX",
    "LPOP",
    "RPOP",
    "LSET",
    "LREM",
    "LTRIM",
    "LINSERT",
    "LMOVE",
    "BLMOVE",
    "BLPOP",
    "BRPOP",
    "RPOPLPUSH",
    "SADD",
    "SREM",
    "SPOP",
    "SMOVE",
    "SDIFFSTORE",
    "SINTERSTORE",
    "SUNIONSTORE",
    "ZADD",
    "ZREM",
    "ZINCRBY",
    "ZPOPMIN",
    "ZPOPMAX",
    "BZPOPMIN",
    "BZPOPMAX",
    "ZREMRANGEBYRANK",
    "ZREMRANGEBYSCORE",
    "ZREMRANGEBYLEX",
    "ZRANGESTORE",
    "XADD",
    "XDEL",
    "XTRIM",
    "XGROUP",
    "XACK",
    "XCLAIM",
    "XAUTOCLAIM",
    "XSETID",
    "DEL",
    "UNLINK",
    "EXPIRE",
    "PEXPIRE",
    "EXPIREAT",
    "PEXPIREAT",
    "PERSIST",
    "RENAME",
    "RENAMENX",
    "COPY",
    "MOVE",
    "GEOADD",
    "GEOSEARCHSTORE",
    "RESTORE",
    "MIGRATE",
    "FLUSHALL",
    "FLUSHDB",
    "SWAPDB",
    "CONFIG",
    "EVAL",
    "EVALSHA",
    "EVAL_RO",
    "EVALSHA_RO",
    "SCRIPT",
    "FUNCTION",
    "FCALL",
    "FCALL_RO",
    "ACL",
    "DEBUG",
    "MODULE",
    "SHUTDOWN",
    "BGSAVE",
    "BGREWRITEAOF",
    "SAVE",
    "LASTSAVE",
    "REPLICAOF",
    "SLAVEOF",
    "FAILOVER",
    "CLUSTER",
    "SENTINEL",
    "SLOWLOG_RESET",
];

/// Never allowed in either mode: session/transaction control would
/// break per-command approval, blocking/subscribe commands would hang
/// the connector, `KEYS`/`MONITOR`/`SYNC` endanger the server, and
/// `AUTH`/`SELECT` would change the connection's identity/database.
const REDIS_FORBIDDEN_COMMANDS: &[&str] = &[
    "KEYS",
    "MONITOR",
    "SYNC",
    "PSYNC",
    "SUBSCRIBE",
    "PSUBSCRIBE",
    "SSUBSCRIBE",
    "UNSUBSCRIBE",
    "PUNSUBSCRIBE",
    "MULTI",
    "EXEC",
    "DISCARD",
    "WATCH",
    "UNWATCH",
    "AUTH",
    "SELECT",
    "HELLO",
    "RESET",
    "QUIT",
    "CLIENT",
    "COMMAND",
    "LATENCY",
    "XREAD",
    "XREADGROUP",
    "WAIT",
    "WAITAOF",
];

fn redis_high_risk(command: &str) -> bool {
    matches!(
        command,
        "FLUSHALL"
            | "FLUSHDB"
            | "CONFIG"
            | "EVAL"
            | "EVALSHA"
            | "SCRIPT"
            | "FUNCTION"
            | "FCALL"
            | "ACL"
            | "DEBUG"
            | "MODULE"
            | "SHUTDOWN"
            | "SWAPDB"
            | "MIGRATE"
            | "RESTORE"
            | "REPLICAOF"
            | "SLAVEOF"
            | "FAILOVER"
            | "CLUSTER"
            | "SENTINEL"
            | "SAVE"
            | "BGSAVE"
            | "BGREWRITEAOF"
    )
}

/// Classify one Redis command + args. Subcommand-aware where a read
/// command has a writing form (`OBJECT`/`MEMORY`/`SLOWLOG`/`XINFO` are
/// read-only here; `SLOWLOG RESET` is a write). SCAN-family `COUNT`
/// and range spans are capped so one call cannot pull a whole keyspace
/// or a giant collection in one reply.
pub fn classify_redis_command(command: &str, args: &[String]) -> Result<DbCallClass, String> {
    let cmd = command.trim().to_ascii_uppercase();
    if cmd.is_empty() || !cmd.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Redis 命令名不合法".into());
    }
    if args.len() > MAX_REDIS_ARGS {
        return Err(format!("Redis 参数过多（上限 {MAX_REDIS_ARGS}）"));
    }
    for arg in args {
        if arg.chars().count() > MAX_REDIS_ARG_CHARS || arg.contains('\0') {
            return Err(format!(
                "Redis 参数过长或含 NUL（单参数上限 {MAX_REDIS_ARG_CHARS} 字符）"
            ));
        }
    }
    if REDIS_FORBIDDEN_COMMANDS.contains(&cmd.as_str()) {
        return Err(match cmd.as_str() {
            "KEYS" => "拒绝 KEYS（会阻塞 Redis）；请用 SCAN 分批遍历（COUNT ≤ 1000）".into(),
            "MULTI" | "EXEC" | "WATCH" => {
                "拒绝事务命令：每条写命令必须单独审批，不能打包绕过".into()
            }
            "AUTH" | "SELECT" => "拒绝 AUTH/SELECT：连接身份与库编号由连接器配置决定".into(),
            other => format!("拒绝 Redis 命令 {other}（阻塞/会话/危险命令，两种模式都不放行）"),
        });
    }
    // SLOWLOG RESET is the one writing subcommand of a read command.
    if cmd == "SLOWLOG" {
        return match args.first().map(|a| a.to_ascii_uppercase()).as_deref() {
            Some("GET") | Some("LEN") | None => Ok(DbCallClass::Read),
            Some("RESET") => Ok(DbCallClass::Write {
                risk: DbRisk::Normal,
                reason: "SLOWLOG RESET 写命令".into(),
            }),
            Some(other) => Err(format!("SLOWLOG 子命令 {other} 不放行（仅 GET/LEN/RESET）")),
        };
    }
    if REDIS_READ_COMMANDS.contains(&cmd.as_str()) {
        check_redis_read_args(&cmd, args)?;
        return Ok(DbCallClass::Read);
    }
    if REDIS_WRITE_COMMANDS.contains(&cmd.as_str()) {
        let risk = if redis_high_risk(&cmd) {
            DbRisk::High
        } else {
            DbRisk::Normal
        };
        let reason = if risk == DbRisk::High {
            format!("{cmd} 为高危 Redis 命令")
        } else {
            format!("{cmd} 写命令")
        };
        return Ok(DbCallClass::Write { risk, reason });
    }
    Err(format!(
        "拒绝未识别的 Redis 命令「{cmd}」：只读走白名单，写模式也只放行已知写命令"
    ))
}

fn check_redis_read_args(cmd: &str, args: &[String]) -> Result<(), String> {
    let upper: Vec<String> = args.iter().map(|a| a.to_ascii_uppercase()).collect();
    match cmd {
        "SCAN" | "HSCAN" | "SSCAN" | "ZSCAN" => {
            if let Some(pos) = upper.iter().position(|a| a == "COUNT") {
                let value = args
                    .get(pos + 1)
                    .and_then(|v| v.parse::<i64>().ok())
                    .ok_or("SCAN COUNT 必须是数字")?;
                if !(1..=1000).contains(&value) {
                    return Err("SCAN COUNT 必须在 1–1000（分批遍历，不要一次拉全量）".into());
                }
            }
        }
        "LRANGE" | "GETRANGE" => {
            // key start stop — span cap when both ends are non-negative.
            if args.len() >= 3 {
                if let (Ok(start), Ok(stop)) = (args[1].parse::<i64>(), args[2].parse::<i64>()) {
                    if start >= 0 && stop >= start && stop - start + 1 > MAX_ROWS as i64 {
                        return Err(format!("{cmd} 单次最多取 {MAX_ROWS} 项，请分段读取"));
                    }
                    if start == 0 && stop == -1 {
                        return Err(format!(
                            "拒绝 {cmd} 0 -1 全量读取，请分段（单次 ≤ {MAX_ROWS} 项）"
                        ));
                    }
                }
            }
        }
        "ZRANGE" | "ZREVRANGE" => {
            if args.len() >= 3 {
                if let (Ok(start), Ok(stop)) = (args[1].parse::<i64>(), args[2].parse::<i64>()) {
                    if start == 0 && stop == -1 && !upper.iter().any(|a| a == "LIMIT") {
                        return Err("拒绝 ZRANGE 0 -1 全量读取，请加 LIMIT 或分段".into());
                    }
                }
            }
            if let Some(pos) = upper.iter().position(|a| a == "LIMIT") {
                if let Some(count) = args.get(pos + 2).and_then(|v| v.parse::<i64>().ok()) {
                    if count > MAX_ROWS as i64 {
                        return Err(format!("ZRANGE LIMIT 上限 {MAX_ROWS}"));
                    }
                }
            }
        }
        "XRANGE" | "XREVRANGE" => {
            if let Some(pos) = upper.iter().position(|a| a == "COUNT") {
                let value = args
                    .get(pos + 1)
                    .and_then(|v| v.parse::<i64>().ok())
                    .ok_or("XRANGE COUNT 必须是数字")?;
                if !(1..=MAX_ROWS as i64).contains(&value) {
                    return Err(format!("XRANGE COUNT 必须在 1–{MAX_ROWS}"));
                }
            } else if args.len() >= 3 && args[1] == "-" && args[2] == "+" {
                return Err("拒绝 XRANGE - + 全量读取，请加 COUNT（≤ 1000）".into());
            }
        }
        "OBJECT" => match upper.first().map(String::as_str) {
            Some("ENCODING" | "REFCOUNT" | "IDLETIME" | "FREQ") => {}
            _ => return Err("OBJECT 仅放行 ENCODING/REFCOUNT/IDLETIME/FREQ".into()),
        },
        "MEMORY" => match upper.first().map(String::as_str) {
            Some("USAGE" | "STATS") => {}
            _ => return Err("MEMORY 仅放行 USAGE/STATS".into()),
        },
        "XINFO" => match upper.first().map(String::as_str) {
            Some("STREAM" | "GROUPS" | "CONSUMERS") => {}
            _ => return Err("XINFO 仅放行 STREAM/GROUPS/CONSUMERS".into()),
        },
        "INFO" => {
            if let Some(section) = upper.first() {
                if !matches!(
                    section.as_str(),
                    "SERVER"
                        | "CLIENTS"
                        | "MEMORY"
                        | "STATS"
                        | "KEYSPACE"
                        | "REPLICATION"
                        | "CPU"
                        | "PERSISTENCE"
                        | "ALL"
                        | "DEFAULT"
                        | "EVERYTHING"
                ) {
                    return Err(format!("INFO 段 {section} 不放行"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Size pre-check for whole-collection reads: `(command, key)` whose
/// length must be verified before the read runs, so a giant hash/set/
/// string is refused with a paging suggestion instead of being pulled
/// whole. `None` = no pre-check needed.
fn redis_size_precheck(
    command: &str,
    args: &[String],
) -> Option<(&'static str, String, &'static str)> {
    let key = args.first()?.clone();
    match command {
        "HGETALL" | "HKEYS" | "HVALS" => Some(("HLEN", key, "HSCAN")),
        "SMEMBERS" => Some(("SCARD", key, "SSCAN")),
        "GET" => Some(("STRLEN", key, "GETRANGE")),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Hub: tool definitions, routing, approval gate
// ---------------------------------------------------------------------------

/// Connected database connectors for one Agent session plus model-facing
/// tool definitions and routing, mirroring `api_connectors::ApiHub`.
/// Tool names are `db_<index>_<tool>` so several connectors coexist.
///
/// Concurrency guardrail: each connector has a mutex and at most one
/// statement runs against it at a time (there is no connection pool —
/// one short-lived connection per call, so pool size is effectively
/// 1). A second concurrent call is refused with a retry hint rather
/// than queued, so a model loop cannot pile work onto the database.
pub struct DbHub {
    connectors: Vec<DbConnectorRuntime>,
    locks: Vec<std::sync::Arc<std::sync::Mutex<()>>>,
    routes: HashMap<String, (usize, String)>,
    definitions: Vec<Value>,
    errors: Vec<String>,
}

impl DbHub {
    pub fn connect(connectors: &[DbConnectorRuntime]) -> Self {
        let mut hub = Self {
            connectors: Vec::new(),
            locks: Vec::new(),
            routes: HashMap::new(),
            definitions: Vec::new(),
            errors: Vec::new(),
        };
        for (index, connector) in connectors.iter().enumerate() {
            if let Err(error) = validate_config(&connector.config) {
                hub.errors.push(format!("{}: {error}", connector.name));
                continue;
            }
            if let Some(reason) = unsupported_reason(connector.config.db_kind) {
                hub.errors.push(format!("{}: {reason}", connector.name));
                continue;
            }
            let slot = hub.connectors.len();
            for (tool_name, description, schema) in
                tool_catalog(connector.config.db_kind, connector.config.read_only)
            {
                let model_name = format!("db_{index}_{tool_name}");
                hub.routes
                    .insert(model_name.clone(), (slot, tool_name.to_string()));
                hub.definitions.push(json!({
                    "type": "function",
                    "function": {
                        "name": model_name,
                        "description": format!(
                            "[数据库: {} · {} · {}] {}",
                            connector.name,
                            connector.config.db_kind.label(),
                            if connector.config.read_only { "只读" } else { "可写·逐条审批" },
                            description
                        ),
                        "parameters": schema,
                    }
                }));
            }
            hub.connectors.push(connector.clone());
            hub.locks
                .push(std::sync::Arc::new(std::sync::Mutex::new(())));
        }
        hub
    }

    pub fn tool_definitions(&self) -> Vec<Value> {
        self.definitions.clone()
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Classify a model tool call without executing anything.
    /// `None` = not a database tool of this hub.
    pub fn classify_tool_call(
        &self,
        model_name: &str,
        arguments: &Value,
    ) -> Option<Result<DbCallClass, String>> {
        let (index, tool_name) = self.routes.get(model_name)?.clone();
        Some(classify_call(&self.connectors[index], &tool_name, arguments).map(|c| c.class))
    }

    /// Convenience: is this call a write? Invalid/unclassifiable calls
    /// report `false` here but are refused by `call_tool`; use
    /// [`DbHub::classify_tool_call`] when the distinction matters.
    pub fn is_write(&self, model_name: &str, arguments: &Value) -> bool {
        matches!(
            self.classify_tool_call(model_name, arguments),
            Some(Ok(DbCallClass::Write { .. }))
        )
    }

    /// Route one model tool call. Reads execute (after whitelist +
    /// guardrails). Writes are **never** executed here: in read-only
    /// mode they are refused, in write mode they return
    /// [`DbToolOutcome::NeedsApproval`] for the caller to put to the
    /// user. `None` = not a database tool of this hub.
    pub fn call_tool(&mut self, model_name: &str, arguments: &Value) -> Option<DbToolOutcome> {
        let (index, tool_name) = self.routes.get(model_name)?.clone();
        let connector = self.connectors[index].clone();
        let classified = match classify_call(&connector, &tool_name, arguments) {
            Ok(c) => c,
            Err(error) => return Some(DbToolOutcome::Done(Err(error))),
        };
        match classified.class {
            DbCallClass::Read => Some(DbToolOutcome::Done(self.run_locked(
                index,
                &connector,
                classified.op,
            ))),
            DbCallClass::Write { risk, reason } => {
                if connector.config.read_only {
                    return Some(DbToolOutcome::Done(Err(format!(
                        "连接器「{}」为只读模式，写操作被 Rust 侧拒绝（{reason}）。\
                         如确需写入，请让用户在连接器设置中关闭只读；关闭后每条写操作仍须逐条审批",
                        connector.name
                    ))));
                }
                Some(DbToolOutcome::NeedsApproval(Box::new(DbApprovalRequest {
                    connector_name: connector.name.clone(),
                    db_kind: connector.config.db_kind,
                    target: target_label(&connector.config),
                    statement: classified.statement,
                    risk,
                    reason,
                    connector_index: index,
                    tool_name,
                    args: arguments.clone(),
                })))
            }
        }
    }

    /// Execute a write the user has just approved. Re-classifies from
    /// the original arguments (defence in depth: the request is only
    /// honoured if it still classifies as the same write on a
    /// non-read-only connector), then runs it under the same timeout /
    /// concurrency guardrails as reads.
    pub fn execute_approved(&mut self, request: DbApprovalRequest) -> Result<String, String> {
        let connector = self
            .connectors
            .get(request.connector_index)
            .cloned()
            .ok_or_else(|| "审批对应的连接器已不存在，未执行".to_string())?;
        if connector.config.read_only {
            return Err("连接器已切回只读模式，写操作未执行".into());
        }
        let classified = classify_call(&connector, &request.tool_name, &request.args)?;
        match classified.class {
            DbCallClass::Write { .. } => {
                if classified.statement != request.statement {
                    return Err("审批语句与待执行语句不一致，未执行".into());
                }
                self.run_locked(request.connector_index, &connector, classified.op)
            }
            DbCallClass::Read => Err("审批请求不是写操作，未执行".into()),
        }
    }

    fn run_locked(
        &self,
        index: usize,
        connector: &DbConnectorRuntime,
        op: Op,
    ) -> Result<String, String> {
        let lock = self.locks[index].clone();
        let _guard = lock.try_lock().map_err(|_| {
            format!(
                "连接器「{}」已有查询在执行（同一连接器同时只允许一条，保护数据库）；请等它完成后再重试",
                connector.name
            )
        })?;
        run_op(connector, op)
    }
}

struct Classified {
    class: DbCallClass,
    /// Rendered statement/command for the approval card / errors.
    statement: String,
    op: Op,
}

#[derive(Debug, Clone)]
enum Op {
    Query { sql: String, limit: usize },
    Execute { sql: String },
    Schema { table: Option<String> },
    Status,
    Test,
    Redis { command: String, args: Vec<String> },
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn classify_call(
    connector: &DbConnectorRuntime,
    tool_name: &str,
    args: &Value,
) -> Result<Classified, String> {
    let config = &connector.config;
    let kind = config.db_kind;
    match tool_name {
        "db_query" => {
            let sql = arg_str(args, "sql").ok_or("缺少必填参数 sql")?.to_string();
            match classify_sql(kind, &sql)? {
                SqlClass::Read => {
                    if let Some(shape) = dangerous_read_shape(kind, &sql) {
                        return Err(shape);
                    }
                    let limit = args
                        .get("limit")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize)
                        .unwrap_or(DEFAULT_QUERY_ROWS)
                        .clamp(1, MAX_QUERY_ROWS);
                    Ok(Classified {
                        class: DbCallClass::Read,
                        statement: sql.clone(),
                        op: Op::Query { sql, limit },
                    })
                }
                SqlClass::Write { reason, .. } => Err(format!(
                    "db_query 只接受只读语句（{reason}）；写操作请用 db_execute 并逐条审批"
                )),
            }
        }
        "db_execute" => {
            let sql = arg_str(args, "sql").ok_or("缺少必填参数 sql")?.to_string();
            let purpose = arg_str(args, "purpose")
                .ok_or("db_execute 必须填写 purpose（目的与影响），审批窗会展示")?;
            match classify_sql(kind, &sql)? {
                SqlClass::Write { risk, reason } => Ok(Classified {
                    class: DbCallClass::Write {
                        risk,
                        reason: format!("{reason}；目的：{purpose}"),
                    },
                    statement: sql.clone(),
                    op: Op::Execute { sql },
                }),
                SqlClass::Read => {
                    Err("db_execute 只接受写语句；只读查询请用 db_query（无需审批）".into())
                }
            }
        }
        "db_schema" => {
            let table = arg_str(args, "table").map(str::to_string);
            if let Some(table) = &table {
                validate_table_name(table)?;
            }
            Ok(Classified {
                class: DbCallClass::Read,
                statement: format!("schema {}", table.as_deref().unwrap_or("(all tables)")),
                op: Op::Schema { table },
            })
        }
        "db_status" => Ok(Classified {
            class: DbCallClass::Read,
            statement: "status".into(),
            op: Op::Status,
        }),
        "redis_command" | "redis_write_command" => {
            let command = arg_str(args, "command")
                .ok_or("缺少必填参数 command")?
                .to_ascii_uppercase();
            let cmd_args = redis_args(args)?;
            let class = classify_redis_command(&command, &cmd_args)?;
            let statement = render_redis(&command, &cmd_args);
            match (tool_name, &class) {
                ("redis_command", DbCallClass::Write { reason, .. }) => Err(format!(
                    "redis_command 只接受只读命令（{reason}）；写命令请用 redis_write_command 并逐条审批"
                )),
                ("redis_write_command", DbCallClass::Read) => Err(
                    "redis_write_command 只接受写命令；只读命令请用 redis_command（无需审批）"
                        .into(),
                ),
                ("redis_write_command", DbCallClass::Write { risk, reason }) => {
                    let purpose = arg_str(args, "purpose").ok_or(
                        "redis_write_command 必须填写 purpose（目的与影响），审批窗会展示",
                    )?;
                    Ok(Classified {
                        class: DbCallClass::Write {
                            risk: *risk,
                            reason: format!("{reason}；目的：{purpose}"),
                        },
                        statement,
                        op: Op::Redis {
                            command,
                            args: cmd_args,
                        },
                    })
                }
                _ => Ok(Classified {
                    class,
                    statement,
                    op: Op::Redis {
                        command,
                        args: cmd_args,
                    },
                }),
            }
        }
        other => Err(format!("工具 {other} 不属于数据库连接器")),
    }
}

fn redis_args(args: &Value) -> Result<Vec<String>, String> {
    match args.get("args") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    Value::Number(n) => out.push(n.to_string()),
                    Value::Bool(b) => out.push(b.to_string()),
                    _ => return Err("Redis args 只能是字符串/数字/布尔数组".into()),
                }
            }
            Ok(out)
        }
        Some(_) => Err("Redis args 必须是数组".into()),
    }
}

fn render_redis(command: &str, args: &[String]) -> String {
    let mut out = command.to_string();
    for arg in args {
        out.push(' ');
        if arg.is_empty() || arg.chars().any(|c| c.is_whitespace()) {
            out.push_str(&format!("{:?}", arg));
        } else {
            out.push_str(arg);
        }
    }
    out
}

/// Table names for db_schema: `table` or `schema.table`, plain
/// identifiers only (the value is also bound as a parameter).
fn validate_table_name(table: &str) -> Result<(), String> {
    let ok = !table.is_empty()
        && table.len() <= 128
        && table.split('.').count() <= 2
        && table.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '-'))
        });
    if ok {
        Ok(())
    } else {
        Err(format!(
            "表名「{table}」不合法（只允许 table 或 schema.table 形式的标识符）"
        ))
    }
}

// ---------------------------------------------------------------------------
// Execution (one short-lived connection per call, hard timeouts)
// ---------------------------------------------------------------------------

fn limit_output(text: &str) -> String {
    if text.chars().count() <= MAX_OUTPUT_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_OUTPUT_CHARS).collect();
    out.push_str("\n…（数据库输出过长，已截断到 64K；请缩小查询范围/加条件分批）");
    out
}

fn cap_cell(cell: String) -> String {
    if cell.chars().count() <= MAX_CELL_CHARS {
        cell
    } else {
        let mut out: String = cell.chars().take(MAX_CELL_CHARS).collect();
        out.push_str("…（单格已截断）");
        out
    }
}

#[derive(Debug, Default)]
struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    truncated: bool,
}

fn format_table(table: &Table) -> String {
    let rows: Vec<Value> = table
        .rows
        .iter()
        .map(|row| {
            Value::Array(
                row.iter()
                    .map(|cell| match cell {
                        Some(text) => Value::String(cap_cell(text.clone())),
                        None => Value::Null,
                    })
                    .collect(),
            )
        })
        .collect();
    limit_output(
        &serde_json::to_string_pretty(&json!({
            "columns": table.columns,
            "rows": rows,
            "row_count": table.rows.len(),
            "truncated": table.truncated,
        }))
        .unwrap_or_default(),
    )
}

/// Scrub the credential out of any driver error text before it can
/// reach the model, the UI or a log.
fn sanitize_error(connector: &DbConnectorRuntime, message: String) -> String {
    match &connector.credential {
        Some(secret) if !secret.is_empty() => message.replace(secret.as_str(), "***"),
        _ => message,
    }
}

fn run_op(connector: &DbConnectorRuntime, op: Op) -> Result<String, String> {
    validate_config(&connector.config)?;
    if let Some(reason) = unsupported_reason(connector.config.db_kind) {
        return Err(reason.into());
    }
    let timeout = statement_timeout(&connector.config);
    let connector = connector.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("rs-shell-db-connector".into())
        .spawn(move || {
            let result = (|| -> Result<String, String> {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("无法创建数据库运行时：{e}"))?;
                rt.block_on(async move {
                    tokio::time::timeout(timeout, execute_op(&connector, op))
                        .await
                        .map_err(|_| {
                            format!(
                                "数据库操作超时（硬上限 {} 秒，已取消）；请加条件/走索引/缩小范围后重试",
                                timeout.as_secs()
                            )
                        })?
                })
            })();
            let _ = tx.send(result);
        })
        .map_err(|e| format!("无法创建数据库线程：{e}"))?;
    rx.recv_timeout(timeout + Duration::from_secs(10))
        .map_err(|_| "数据库操作超时（线程未返回）".to_string())?
}

/// Connectivity test used by the settings UI "测试连接" button.
pub fn test_connection(connector: &DbConnectorRuntime) -> Result<DbTestReport, String> {
    validate_config(&connector.config)?;
    if let Some(reason) = unsupported_reason(connector.config.db_kind) {
        return Err(reason.into());
    }
    let started = Instant::now();
    let summary = run_op(connector, Op::Test)?;
    Ok(DbTestReport {
        elapsed: started.elapsed(),
        summary,
        tools: tool_catalog(connector.config.db_kind, connector.config.read_only)
            .into_iter()
            .map(|(name, _, _)| name.to_string())
            .collect(),
    })
}

async fn execute_op(connector: &DbConnectorRuntime, op: Op) -> Result<String, String> {
    let result = match connector.config.db_kind {
        DbKind::Mysql | DbKind::Doris => mysql_op(connector, op).await,
        DbKind::Postgresql => pg_op(connector, op).await,
        DbKind::Redis => redis_op(connector, op).await,
        DbKind::Sqlite | DbKind::Mongodb => Err(unsupported_reason(connector.config.db_kind)
            .unwrap_or_default()
            .into()),
    };
    result.map_err(|e| sanitize_error(connector, e))
}

// --- MySQL / Doris ---------------------------------------------------------

async fn mysql_connect(connector: &DbConnectorRuntime) -> Result<mysql_async::Conn, String> {
    use mysql_async::prelude::Queryable;
    let config = &connector.config;
    let mut opts = mysql_async::OptsBuilder::default()
        .ip_or_hostname(config.host.trim().to_string())
        .tcp_port(config.effective_port())
        .user(Some(config.username.trim().to_string()))
        .pass(connector.credential.clone())
        .stmt_cache_size(0usize)
        .prefer_socket(Some(false));
    if !config.database.trim().is_empty() {
        opts = opts.db_name(Some(config.database.trim().to_string()));
    }
    if config.tls {
        // native-tls with system roots + hostname verification. If the
        // server cannot do TLS this errors; never downgrade silently.
        opts = opts.ssl_opts(Some(mysql_async::SslOpts::default()));
    }
    let mut conn = mysql_async::Conn::new(opts)
        .await
        .map_err(|e| format!("{} 连接失败：{e}", config.db_kind.label()))?;
    // Server-side statement timeout (hard cap). Failing to set it is
    // fatal: without it a runaway query could keep running server-side
    // after the client gives up.
    let timeout = statement_timeout(config);
    let set_sql = match config.db_kind {
        DbKind::Doris => format!("SET query_timeout = {}", timeout.as_secs().max(1)),
        _ => format!("SET SESSION MAX_EXECUTION_TIME = {}", timeout.as_millis()),
    };
    conn.query_drop(set_sql).await.map_err(|e| {
        format!(
            "无法设置服务端语句超时（{} 秒护栏），已拒绝连接：{e}",
            timeout.as_secs()
        )
    })?;
    Ok(conn)
}

fn mysql_cell(value: &mysql_async::Value) -> Option<String> {
    use mysql_async::Value;
    match value {
        Value::NULL => None,
        Value::Bytes(bytes) => Some(match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            Err(_) => {
                let hex: String = bytes.iter().take(64).map(|b| format!("{b:02x}")).collect();
                format!("0x{hex}{}", if bytes.len() > 64 { "…" } else { "" })
            }
        }),
        Value::Int(n) => Some(n.to_string()),
        Value::UInt(n) => Some(n.to_string()),
        Value::Float(n) => Some(n.to_string()),
        Value::Double(n) => Some(n.to_string()),
        Value::Date(y, mo, d, h, mi, s, us) => Some(if *us > 0 {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{us:06}")
        } else if *h == 0 && *mi == 0 && *s == 0 {
            format!("{y:04}-{mo:02}-{d:02}")
        } else {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
        }),
        Value::Time(neg, days, h, mi, s, us) => Some(format!(
            "{}{}:{:02}:{:02}{}",
            if *neg { "-" } else { "" },
            days * 24 + *h as u32,
            mi,
            s,
            if *us > 0 {
                format!(".{us:06}")
            } else {
                String::new()
            }
        )),
    }
}

async fn mysql_table(
    conn: &mut mysql_async::Conn,
    sql: &str,
    params: Option<Vec<mysql_async::Value>>,
    fetch_cap: usize,
) -> Result<(Table, u64, Option<u64>), String> {
    use mysql_async::prelude::Queryable;
    // Text protocol for plain SQL (SHOW/EXPLAIN/DESCRIBE cannot be
    // prepared), binary protocol when binding parameters.
    match params {
        Some(params) => {
            let result = conn
                .exec_iter(sql, mysql_async::Params::Positional(params))
                .await
                .map_err(|e| format!("查询失败：{e}"))?;
            mysql_collect(result, fetch_cap).await
        }
        None => {
            let result = conn
                .query_iter(sql)
                .await
                .map_err(|e| format!("查询失败：{e}"))?;
            mysql_collect(result, fetch_cap).await
        }
    }
}

async fn mysql_collect<P: mysql_async::prelude::Protocol>(
    mut result: mysql_async::QueryResult<'_, 'static, P>,
    fetch_cap: usize,
) -> Result<(Table, u64, Option<u64>), String> {
    let mut table = Table {
        columns: result
            .columns()
            .map(|cols| cols.iter().map(|c| c.name_str().into_owned()).collect())
            .unwrap_or_default(),
        rows: Vec::new(),
        truncated: false,
    };
    while let Some(row) = result
        .next()
        .await
        .map_err(|e| format!("读取结果失败：{e}"))?
    {
        if table.columns.is_empty() {
            table.columns = row
                .columns_ref()
                .iter()
                .map(|c| c.name_str().into_owned())
                .collect();
        }
        if table.rows.len() >= fetch_cap {
            table.truncated = true;
            break;
        }
        table
            .rows
            .push(row.unwrap().iter().map(mysql_cell).collect());
    }
    let affected = result.affected_rows();
    let last_id = result.last_insert_id();
    // Dropping the connection right after (per-call connection) is the
    // cancellation path when we stopped early at the row cap.
    let _ = result.drop_result().await;
    Ok((table, affected, last_id))
}

async fn mysql_op(connector: &DbConnectorRuntime, op: Op) -> Result<String, String> {
    let config = &connector.config;
    let mut conn = mysql_connect(connector).await?;
    match op {
        Op::Test => {
            let (table, _, _) =
                mysql_table(&mut conn, "SELECT VERSION() AS version", None, 1).await?;
            let version = table
                .rows
                .first()
                .and_then(|r| r.first())
                .cloned()
                .flatten()
                .unwrap_or_default();
            Ok(format!(
                "{} {version} · {}",
                config.db_kind.label(),
                if config.read_only {
                    "只读"
                } else {
                    "可写（逐条审批）"
                }
            ))
        }
        Op::Query { sql, limit } => {
            let table = mysql_guarded_query(connector, &mut conn, &sql, limit).await?;
            Ok(format_table(&table))
        }
        Op::Execute { sql } => {
            let (_, affected, last_id) =
                mysql_table(&mut conn, sql.trim().trim_end_matches(';'), None, 0).await?;
            Ok(limit_output(&format!(
                "已执行（用户已审批）。affected_rows={affected}{}",
                last_id
                    .map(|id| format!("，last_insert_id={id}"))
                    .unwrap_or_default()
            )))
        }
        Op::Schema { table } => {
            let (sql, params) = mysql_schema_sql(config, table.as_deref());
            let (table, _, _) = mysql_table(&mut conn, &sql, params, MAX_ROWS).await?;
            Ok(format_table(&table))
        }
        Op::Status => {
            let mut sections = Vec::new();
            for (title, sql) in [
                (
                    "version",
                    "SELECT VERSION() AS version, DATABASE() AS current_db",
                ),
                (
                    "threads",
                    "SHOW GLOBAL STATUS WHERE Variable_name IN \
                     ('Threads_connected','Threads_running','Slow_queries','Uptime','Questions')",
                ),
                ("processlist", "SHOW FULL PROCESSLIST"),
            ] {
                match mysql_table(&mut conn, sql, None, 100).await {
                    Ok((table, _, _)) => {
                        sections.push(format!("## {title}\n{}", format_table(&table)))
                    }
                    Err(error) => sections.push(format!("## {title}\n（不可用：{error}）")),
                }
            }
            Ok(limit_output(&sections.join("\n\n")))
        }
        Op::Redis { .. } => Err("内部错误：Redis 操作路由到了 MySQL".into()),
    }
}

fn mysql_schema_sql(
    config: &DbConnectorConfig,
    table: Option<&str>,
) -> (String, Option<Vec<mysql_async::Value>>) {
    use mysql_async::Value;
    match table {
        None => (
            "SELECT table_name, table_type, table_rows, data_length, index_length \
             FROM information_schema.tables \
             WHERE table_schema = COALESCE(NULLIF(?, ''), DATABASE()) \
             ORDER BY table_name LIMIT 1000"
                .into(),
            Some(vec![Value::Bytes(
                config.database.trim().as_bytes().to_vec(),
            )]),
        ),
        Some(table) => {
            let (schema, name) = match table.split_once('.') {
                Some((schema, name)) => (schema.to_string(), name.to_string()),
                None => (config.database.trim().to_string(), table.to_string()),
            };
            (
                "SELECT column_name, column_type, is_nullable, column_key, column_default, \
                 column_comment FROM information_schema.columns \
                 WHERE table_schema = COALESCE(NULLIF(?, ''), DATABASE()) AND table_name = ? \
                 ORDER BY ordinal_position LIMIT 1000"
                    .into(),
                Some(vec![
                    Value::Bytes(schema.into_bytes()),
                    Value::Bytes(name.into_bytes()),
                ]),
            )
        }
    }
}

/// EXPLAIN pre-check + LIMIT guardrail + capped fetch for MySQL/Doris.
/// EXPLAIN failure is fail-closed for table-touching SELECTs.
async fn mysql_guarded_query(
    connector: &DbConnectorRuntime,
    conn: &mut mysql_async::Conn,
    sql: &str,
    limit: usize,
) -> Result<Table, String> {
    let kind = connector.config.db_kind;
    if needs_explain_precheck(kind, sql) {
        let explain_sql = format!("EXPLAIN {}", sql.trim().trim_end_matches(';'));
        let (plan, _, _) = mysql_table(conn, &explain_sql, None, MAX_ROWS)
            .await
            .map_err(|e| {
                format!("EXPLAIN 预检失败，按护栏策略不放行该查询（避免未知全表扫描）：{e}")
            })?;
        explain_verdict(explain_estimated_rows(kind, &plan.columns, &plan.rows))?;
    }
    let fetch_cap = (limit + 1).min(MAX_QUERY_ROWS);
    let guarded = apply_limit_guardrail(kind, sql, fetch_cap)?;
    let (mut table, _, _) = mysql_table(conn, &guarded, None, fetch_cap).await?;
    if table.rows.len() > limit {
        table.rows.truncate(limit);
        table.truncated = true;
    }
    Ok(table)
}

// --- PostgreSQL ------------------------------------------------------------

async fn pg_connect(
    connector: &DbConnectorRuntime,
) -> Result<(tokio_postgres::Client, tokio::task::JoinHandle<()>), String> {
    let config = &connector.config;
    let mut pg = tokio_postgres::Config::new();
    pg.host(config.host.trim())
        .port(config.effective_port())
        .user(config.username.trim())
        .application_name("rs-shell")
        .connect_timeout(statement_timeout(config));
    if let Some(password) = &connector.credential {
        pg.password(password);
    }
    let dbname = if config.database.trim().is_empty() {
        config.username.trim()
    } else {
        config.database.trim()
    };
    pg.dbname(dbname);
    let (client, handle) = if config.tls {
        pg.ssl_mode(tokio_postgres::config::SslMode::Require);
        let tls = native_tls::TlsConnector::new()
            .map_err(|e| format!("无法初始化 TLS（native-tls）：{e}"))?;
        let (client, connection) = pg
            .connect(postgres_native_tls::MakeTlsConnector::new(tls))
            .await
            .map_err(|e| format!("PostgreSQL TLS 连接失败（不降级为明文）：{e}"))?;
        let handle = tokio::spawn(async move {
            let _ = connection.await;
        });
        (client, handle)
    } else {
        pg.ssl_mode(tokio_postgres::config::SslMode::Disable);
        let (client, connection) = pg
            .connect(tokio_postgres::NoTls)
            .await
            .map_err(|e| format!("PostgreSQL 连接失败：{e}"))?;
        let handle = tokio::spawn(async move {
            let _ = connection.await;
        });
        (client, handle)
    };
    // Server-side statement timeout (hard cap) + read-only session
    // default for read-only connectors as a second layer under the
    // SQL whitelist.
    let timeout_ms = statement_timeout(config).as_millis();
    let setup = if config.read_only {
        format!(
            "SET statement_timeout TO {timeout_ms}; \
             SET default_transaction_read_only TO on"
        )
    } else {
        format!("SET statement_timeout TO {timeout_ms}")
    };
    client
        .batch_execute(&setup)
        .await
        .map_err(|e| format!("无法设置服务端语句超时护栏，已拒绝连接：{e}"))?;
    Ok((client, handle))
}

async fn pg_table(
    client: &tokio_postgres::Client,
    sql: &str,
    fetch_cap: usize,
) -> Result<(Table, u64), String> {
    use futures_util::StreamExt;
    let mut stream = Box::pin(
        client
            .simple_query_raw(sql)
            .await
            .map_err(|e| format!("查询失败：{e}"))?,
    );
    let mut table = Table::default();
    let mut affected = 0u64;
    while let Some(message) = stream.as_mut().next().await {
        match message.map_err(|e| format!("读取结果失败：{e}"))? {
            tokio_postgres::SimpleQueryMessage::RowDescription(columns) => {
                table.columns = columns.iter().map(|c| c.name().to_string()).collect();
            }
            tokio_postgres::SimpleQueryMessage::Row(row) => {
                if table.columns.is_empty() {
                    table.columns = row.columns().iter().map(|c| c.name().to_string()).collect();
                }
                if table.rows.len() >= fetch_cap {
                    table.truncated = true;
                    break;
                }
                table.rows.push(
                    (0..row.len())
                        .map(|i| row.try_get(i).ok().flatten().map(str::to_string))
                        .collect(),
                );
            }
            tokio_postgres::SimpleQueryMessage::CommandComplete(n) => affected = n,
            _ => {}
        }
    }
    Ok((table, affected))
}

async fn pg_op(connector: &DbConnectorRuntime, op: Op) -> Result<String, String> {
    let config = &connector.config;
    let (client, handle) = pg_connect(connector).await?;
    let result = pg_op_inner(connector, &client, op).await;
    drop(client);
    handle.abort();
    let _ = config;
    result
}

async fn pg_op_inner(
    connector: &DbConnectorRuntime,
    client: &tokio_postgres::Client,
    op: Op,
) -> Result<String, String> {
    let config = &connector.config;
    match op {
        Op::Test => {
            let (table, _) = pg_table(client, "SELECT version() AS version", 1).await?;
            let version = table
                .rows
                .first()
                .and_then(|r| r.first())
                .cloned()
                .flatten()
                .unwrap_or_default();
            Ok(format!(
                "PostgreSQL {} · {}",
                version
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or(version.as_str()),
                if config.read_only {
                    "只读"
                } else {
                    "可写（逐条审批）"
                }
            ))
        }
        Op::Query { sql, limit } => {
            if needs_explain_precheck(DbKind::Postgresql, &sql) {
                let explain_sql =
                    format!("EXPLAIN (FORMAT JSON) {}", sql.trim().trim_end_matches(';'));
                let (plan, _) = pg_table(client, &explain_sql, 10).await.map_err(|e| {
                    format!("EXPLAIN 预检失败，按护栏策略不放行该查询（避免未知全表扫描）：{e}")
                })?;
                explain_verdict(explain_estimated_rows(
                    DbKind::Postgresql,
                    &plan.columns,
                    &plan.rows,
                ))?;
            }
            let fetch_cap = (limit + 1).min(MAX_QUERY_ROWS);
            let guarded = apply_limit_guardrail(DbKind::Postgresql, &sql, fetch_cap)?;
            let (mut table, _) = pg_table(client, &guarded, fetch_cap).await?;
            if table.rows.len() > limit {
                table.rows.truncate(limit);
                table.truncated = true;
            }
            Ok(format_table(&table))
        }
        Op::Execute { sql } => {
            let (_, affected) = pg_table(client, sql.trim().trim_end_matches(';'), 0).await?;
            Ok(format!("已执行（用户已审批）。affected_rows={affected}"))
        }
        Op::Schema { table } => {
            // Table name is identifier-validated in classify_call and
            // additionally single-quote escaped here.
            let sql = match &table {
                None => "SELECT table_schema, table_name, table_type \
                         FROM information_schema.tables \
                         WHERE table_schema NOT IN ('pg_catalog','information_schema') \
                         ORDER BY table_schema, table_name LIMIT 1000"
                    .to_string(),
                Some(table) => {
                    let (schema, name) = match table.split_once('.') {
                        Some((s, n)) => (Some(s), n),
                        None => (None, table.as_str()),
                    };
                    let esc = |s: &str| s.replace('\'', "''");
                    match schema {
                        Some(schema) => format!(
                            "SELECT column_name, data_type, is_nullable, column_default \
                             FROM information_schema.columns \
                             WHERE table_schema = '{}' AND table_name = '{}' \
                             ORDER BY ordinal_position LIMIT 1000",
                            esc(schema),
                            esc(name)
                        ),
                        None => format!(
                            "SELECT table_schema, column_name, data_type, is_nullable, column_default \
                             FROM information_schema.columns \
                             WHERE table_name = '{}' \
                               AND table_schema NOT IN ('pg_catalog','information_schema') \
                             ORDER BY table_schema, ordinal_position LIMIT 1000",
                            esc(name)
                        ),
                    }
                }
            };
            let (table, _) = pg_table(client, &sql, MAX_ROWS).await?;
            Ok(format_table(&table))
        }
        Op::Status => {
            let mut sections = Vec::new();
            for (title, sql) in [
                (
                    "version",
                    "SELECT version() AS version, current_database() AS current_db, \
                     pg_size_pretty(pg_database_size(current_database())) AS db_size",
                ),
                (
                    "connections",
                    "SELECT state, count(*) AS n FROM pg_stat_activity GROUP BY state",
                ),
                (
                    "long_running",
                    "SELECT pid, state, wait_event_type, \
                     (now() - query_start)::text AS duration, left(query, 200) AS query \
                     FROM pg_stat_activity \
                     WHERE state = 'active' AND pid <> pg_backend_pid() \
                     ORDER BY query_start LIMIT 10",
                ),
            ] {
                match pg_table(client, sql, 100).await {
                    Ok((table, _)) => {
                        sections.push(format!("## {title}\n{}", format_table(&table)))
                    }
                    Err(error) => sections.push(format!("## {title}\n（不可用：{error}）")),
                }
            }
            Ok(limit_output(&sections.join("\n\n")))
        }
        Op::Redis { .. } => Err("内部错误：Redis 操作路由到了 PostgreSQL".into()),
    }
}

// --- Redis -----------------------------------------------------------------

async fn redis_connect(
    connector: &DbConnectorRuntime,
) -> Result<redis::aio::MultiplexedConnection, String> {
    let config = &connector.config;
    let db: i64 = config.database.trim().parse().unwrap_or(0);
    let addr = if config.tls {
        redis::ConnectionAddr::TcpTls {
            host: config.host.trim().to_string(),
            port: config.effective_port(),
            insecure: false,
            tls_params: None,
        }
    } else {
        redis::ConnectionAddr::Tcp(config.host.trim().to_string(), config.effective_port())
    };
    let info = redis::ConnectionInfo {
        addr,
        redis: redis::RedisConnectionInfo {
            db,
            username: (!config.username.trim().is_empty())
                .then(|| config.username.trim().to_string()),
            password: connector.credential.clone(),
            protocol: redis::ProtocolVersion::RESP2,
        },
    };
    let client = redis::Client::open(info).map_err(|e| format!("Redis 客户端初始化失败：{e}"))?;
    let timeout = statement_timeout(config);
    let async_config = redis::AsyncConnectionConfig::new()
        .set_connection_timeout(timeout)
        .set_response_timeout(timeout);
    client
        .get_multiplexed_async_connection_with_config(&async_config)
        .await
        .map_err(|e| {
            format!(
                "Redis 连接失败{}：{e}",
                if config.tls {
                    "（TLS，不降级为明文）"
                } else {
                    ""
                }
            )
        })
}

fn redis_value_json(value: &redis::Value, depth: usize) -> Value {
    use redis::Value as RV;
    if depth > 6 {
        return Value::String("…（嵌套过深已截断）".into());
    }
    match value {
        RV::Nil => Value::Null,
        RV::Int(n) => json!(n),
        RV::Double(n) => json!(n),
        RV::Boolean(b) => json!(b),
        RV::Okay => Value::String("OK".into()),
        RV::SimpleString(s) => Value::String(cap_cell(s.clone())),
        RV::BulkString(bytes) => {
            Value::String(cap_cell(String::from_utf8_lossy(bytes).into_owned()))
        }
        RV::Array(items) | RV::Set(items) => Value::Array(
            items
                .iter()
                .take(MAX_ROWS)
                .map(|item| redis_value_json(item, depth + 1))
                .collect(),
        ),
        RV::Map(pairs) => Value::Object(
            pairs
                .iter()
                .take(MAX_ROWS)
                .map(|(k, v)| {
                    (
                        redis_value_json(k, depth + 1)
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                        redis_value_json(v, depth + 1),
                    )
                })
                .collect(),
        ),
        RV::Attribute { data, .. } => redis_value_json(data, depth + 1),
        RV::VerbatimString { text, .. } => Value::String(cap_cell(text.clone())),
        RV::BigNumber(n) => Value::String(n.to_string()),
        RV::Push { kind, data } => json!({
            "push": format!("{kind:?}"),
            "data": data.iter().take(MAX_ROWS).map(|d| redis_value_json(d, depth + 1)).collect::<Vec<_>>(),
        }),
        _ => Value::String("（不支持的 Redis 返回类型）".into()),
    }
}

async fn redis_run(
    conn: &mut redis::aio::MultiplexedConnection,
    command: &str,
    args: &[String],
) -> Result<redis::Value, String> {
    let mut cmd = redis::cmd(command);
    for arg in args {
        cmd.arg(arg.as_str());
    }
    cmd.query_async::<redis::Value>(conn)
        .await
        .map_err(|e| format!("Redis {command} 失败：{e}"))
}

async fn redis_op(connector: &DbConnectorRuntime, op: Op) -> Result<String, String> {
    let config = &connector.config;
    let mut conn = redis_connect(connector).await?;
    match op {
        Op::Test => {
            let pong = redis_run(&mut conn, "PING", &[]).await?;
            let info = redis_run(&mut conn, "INFO", &["server".to_string()])
                .await
                .ok();
            let version = match &info {
                Some(redis::Value::BulkString(bytes)) => String::from_utf8_lossy(bytes)
                    .lines()
                    .find_map(|l| l.strip_prefix("redis_version:"))
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                _ => String::new(),
            };
            let _ = pong;
            Ok(format!(
                "Redis {version} · {}",
                if config.read_only {
                    "只读"
                } else {
                    "可写（逐条审批）"
                }
            ))
        }
        Op::Redis { command, args } => {
            // Whole-collection / big-string guardrail: check size first,
            // refuse with a paging suggestion instead of pulling it all.
            if let Some((len_cmd, key, suggest)) = redis_size_precheck(&command, &args) {
                if let Ok(redis::Value::Int(n)) =
                    redis_run(&mut conn, len_cmd, std::slice::from_ref(&key)).await
                {
                    let cap = if command == "GET" {
                        MAX_OUTPUT_CHARS as i64
                    } else {
                        MAX_ROWS as i64
                    };
                    if n > cap {
                        return Err(format!(
                            "key「{key}」过大（{len_cmd}={n}，单次上限 {cap}），已拦截未读取。\
                             请用 {suggest} 分批/分段读取，避免大 key 拖垮 Redis 与上下文"
                        ));
                    }
                }
            }
            let value = redis_run(&mut conn, &command, &args).await?;
            Ok(limit_output(
                &serde_json::to_string_pretty(&redis_value_json(&value, 0)).unwrap_or_default(),
            ))
        }
        Op::Status => {
            let mut sections = Vec::new();
            for (title, command, args) in [
                ("info", "INFO", vec!["default".to_string()]),
                ("dbsize", "DBSIZE", Vec::new()),
                ("slowlog_len", "SLOWLOG", vec!["LEN".to_string()]),
            ] {
                match redis_run(&mut conn, command, &args).await {
                    Ok(value) => sections.push(format!(
                        "## {title}\n{}",
                        limit_output(
                            &serde_json::to_string_pretty(&redis_value_json(&value, 0))
                                .unwrap_or_default()
                        )
                    )),
                    Err(error) => sections.push(format!("## {title}\n（不可用：{error}）")),
                }
            }
            Ok(limit_output(&sections.join("\n\n")))
        }
        _ => Err("内部错误：SQL 操作路由到了 Redis".into()),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime(kind: DbKind, read_only: bool) -> DbConnectorRuntime {
        DbConnectorRuntime {
            name: "test".into(),
            config: DbConnectorConfig {
                db_kind: kind,
                host: "127.0.0.1".into(),
                port: kind.default_port(),
                username: "reader".into(),
                database: if kind == DbKind::Redis {
                    "0".into()
                } else {
                    "app".into()
                },
                read_only,
                ..DbConnectorConfig::default()
            },
            credential: None,
        }
    }

    #[test]
    fn sql_read_whitelist_accepts_plain_reads() {
        for (kind, sql) in [
            (DbKind::Mysql, "SELECT id, name FROM users WHERE id = 1"),
            (DbKind::Mysql, "select * from t limit 10;"),
            (DbKind::Mysql, "SHOW TABLES"),
            (DbKind::Mysql, "SHOW CREATE TABLE users"),
            (DbKind::Mysql, "DESCRIBE users"),
            (DbKind::Mysql, "EXPLAIN SELECT * FROM users WHERE id=1"),
            (
                DbKind::Mysql,
                "SELECT REPLACE(name,'a','b'), INSERT(name,1,1,'x') FROM t",
            ),
            (
                DbKind::Mysql,
                "SELECT 'delete from users; drop table x' AS note",
            ),
            (DbKind::Mysql, "SELECT `delete`, `update` FROM t"),
            (
                DbKind::Postgresql,
                "WITH a AS (SELECT 1 AS n) SELECT * FROM a",
            ),
            (DbKind::Postgresql, "SELECT $$drop table users$$ AS note"),
            (DbKind::Postgresql, "SELECT E'it\\'s fine'"),
            (
                DbKind::Postgresql,
                "EXPLAIN (FORMAT JSON) SELECT * FROM t WHERE id=1",
            ),
            (
                DbKind::Doris,
                "SELECT count(*) FROM events WHERE dt='2027-01-01'",
            ),
            (
                DbKind::Mysql,
                "SELECT /* comment with DELETE */ id FROM t -- trailing DROP\nWHERE id=1",
            ),
        ] {
            assert_eq!(
                classify_sql(kind, sql),
                Ok(SqlClass::Read),
                "{kind:?} {sql}"
            );
        }
    }

    #[test]
    fn sql_bypass_attempts_are_refused_or_classified_write() {
        // (kind, sql, expect: "err" | "write" | "high")
        for (kind, sql, expect) in [
            (DbKind::Mysql, "SELECT 1; DELETE FROM users", "err"),
            (DbKind::Mysql, "SELECT 1; SELECT 2", "err"),
            (DbKind::Mysql, "/*!50000 DELETE FROM users */", "err"),
            (DbKind::Mysql, "SEL/**/ECT * FROM users", "err"),
            (DbKind::Mysql, "DELETE/**/FROM users", "write"),
            (
                DbKind::Mysql,
                "-- comment\nDELETE FROM users WHERE id=1",
                "write",
            ),
            (
                DbKind::Mysql,
                "/*x*/ UPDATE users SET a=1 WHERE id=1",
                "write",
            ),
            (DbKind::Mysql, "UPDATE users SET a=1", "high"),
            (DbKind::Mysql, "DELETE FROM users", "high"),
            (DbKind::Mysql, "DROP TABLE users", "high"),
            (
                DbKind::Mysql,
                "SELECT * INTO OUTFILE '/tmp/x' FROM users",
                "high",
            ),
            (
                DbKind::Mysql,
                "SELECT * FROM users INTO DUMPFILE '/tmp/x'",
                "high",
            ),
            (DbKind::Mysql, "SELECT LOAD_FILE('/etc/passwd')", "err"),
            (DbKind::Mysql, "SELECT SLEEP(10)", "err"),
            (DbKind::Mysql, "SELECT * FROM users FOR UPDATE", "err"),
            (
                DbKind::Mysql,
                "SELECT * FROM users LOCK IN SHARE MODE",
                "err",
            ),
            (DbKind::Mysql, "EXPLAIN DELETE FROM users", "high"),
            (DbKind::Mysql, "EXPLAIN ANALYZE SELECT * FROM users", "err"),
            (
                DbKind::Postgresql,
                "WITH t AS (DELETE FROM users RETURNING id) SELECT * FROM t",
                "high",
            ),
            (
                DbKind::Postgresql,
                "WITH t AS (SELECT 1) INSERT INTO users SELECT * FROM t",
                "high",
            ),
            (DbKind::Postgresql, "SELECT pg_sleep(10)", "err"),
            (
                DbKind::Postgresql,
                "SELECT set_config('x','y',false)",
                "err",
            ),
            (DbKind::Postgresql, "SELECT nextval('seq')", "err"),
            (DbKind::Postgresql, "COPY users TO '/tmp/x'", "high"),
            (
                DbKind::Postgresql,
                "DO $$ BEGIN DELETE FROM users; END $$",
                "high",
            ),
            (
                DbKind::Postgresql,
                "SELECT * FROM users; DROP TABLE users",
                "err",
            ),
            // PG backslash is literal in plain strings: the quote ends
            // the string, so the smuggled statement is visible.
            (
                DbKind::Postgresql,
                "SELECT '\\'; DELETE FROM users; --'",
                "err",
            ),
            (DbKind::Mysql, "GRANT ALL ON *.* TO 'x'@'%'", "high"),
            (DbKind::Mysql, "FLUSH PRIVILEGES", "high"),
            (DbKind::Mysql, "SET GLOBAL max_connections=1", "write"),
            (DbKind::Mysql, "VACUUM", "high"),
            (DbKind::Mysql, "CALL some_proc()", "write"),
            (DbKind::Mysql, "(SELECT * FROM users)", "err"),
            (DbKind::Mysql, "", "err"),
            (DbKind::Mysql, "SELECT 'unterminated", "err"),
        ] {
            let class = classify_sql(kind, sql);
            match expect {
                "err" => assert!(class.is_err(), "{sql} should be refused, got {class:?}"),
                "write" => assert!(
                    matches!(class, Ok(SqlClass::Write { .. })),
                    "{sql} should classify write, got {class:?}"
                ),
                "high" => assert!(
                    matches!(
                        class,
                        Ok(SqlClass::Write {
                            risk: DbRisk::High,
                            ..
                        })
                    ),
                    "{sql} should classify high-risk write, got {class:?}"
                ),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn limit_guardrail_injects_and_clamps() {
        assert_eq!(
            apply_limit_guardrail(DbKind::Mysql, "SELECT * FROM t WHERE id>0", 200).unwrap(),
            "SELECT * FROM t WHERE id>0 LIMIT 200"
        );
        assert_eq!(
            apply_limit_guardrail(DbKind::Mysql, "SELECT * FROM t LIMIT 100000", 1000).unwrap(),
            "SELECT * FROM t LIMIT 1000"
        );
        assert_eq!(
            apply_limit_guardrail(DbKind::Mysql, "SELECT * FROM t LIMIT 10, 5000", 1000).unwrap(),
            "SELECT * FROM t LIMIT 10, 1000"
        );
        assert_eq!(
            apply_limit_guardrail(DbKind::Postgresql, "SELECT * FROM t LIMIT ALL", 200).unwrap(),
            "SELECT * FROM t LIMIT 200"
        );
        // Existing small LIMIT untouched; subquery LIMIT does not count.
        assert_eq!(
            apply_limit_guardrail(DbKind::Mysql, "SELECT * FROM t LIMIT 5", 200).unwrap(),
            "SELECT * FROM t LIMIT 5"
        );
        assert_eq!(
            apply_limit_guardrail(
                DbKind::Mysql,
                "SELECT * FROM (SELECT * FROM t LIMIT 5) x",
                200
            )
            .unwrap(),
            "SELECT * FROM (SELECT * FROM t LIMIT 5) x LIMIT 200"
        );
        // Cap itself is hard-clamped to 1000.
        assert_eq!(
            apply_limit_guardrail(DbKind::Mysql, "SELECT * FROM t", 999_999).unwrap(),
            "SELECT * FROM t LIMIT 1000"
        );
        // Non-SELECT reads unchanged; non-literal LIMIT refused.
        assert_eq!(
            apply_limit_guardrail(DbKind::Mysql, "SHOW TABLES", 200).unwrap(),
            "SHOW TABLES"
        );
        assert!(apply_limit_guardrail(DbKind::Mysql, "SELECT * FROM t LIMIT ?", 200).is_err());
    }

    #[test]
    fn statement_timeout_is_hard_capped() {
        let mut config = DbConnectorConfig::default();
        config.timeout_secs = 120;
        assert_eq!(statement_timeout(&config), Duration::from_secs(10));
        config.timeout_secs = 3;
        assert_eq!(statement_timeout(&config), Duration::from_secs(3));
    }

    #[test]
    fn dangerous_shapes_are_refused_with_advice() {
        for sql in [
            "SELECT * FROM a CROSS JOIN b",
            "SELECT * FROM a JOIN b",
            "SELECT * FROM a JOIN b WHERE a.id=b.id",
            "SELECT * FROM a, b",
            "SELECT * FROM a LEFT JOIN b ON a.id=b.id JOIN c",
        ] {
            assert!(
                dangerous_read_shape(DbKind::Mysql, sql).is_some(),
                "{sql} should be refused"
            );
        }
        for sql in [
            "SELECT * FROM a JOIN b ON a.id=b.id WHERE a.x=1",
            "SELECT * FROM a, b WHERE a.id=b.id",
            "SELECT * FROM a NATURAL JOIN b",
            "SELECT * FROM a LEFT JOIN b USING (id)",
            "SELECT id FROM a WHERE id=1",
        ] {
            assert!(
                dangerous_read_shape(DbKind::Mysql, sql).is_none(),
                "{sql} should pass shape check"
            );
        }
    }

    #[test]
    fn explain_estimates_and_verdict() {
        // MySQL tabular plan.
        let cols = vec!["id".into(), "rows".into()];
        let rows = vec![
            vec![Some("1".into()), Some("5000".into())],
            vec![Some("1".into()), Some("200000".into())],
        ];
        assert_eq!(
            explain_estimated_rows(DbKind::Mysql, &cols, &rows),
            Some(200_000)
        );
        assert!(explain_verdict(Some(200_000)).is_err());
        assert_eq!(explain_verdict(Some(50_000)), Ok(50_000));
        // Unknown estimate fails closed.
        assert!(explain_verdict(None).is_err());
        assert_eq!(
            explain_estimated_rows(DbKind::Mysql, &["x".into()], &[vec![Some("y".into())]]),
            None
        );
        // Doris text plan.
        let rows = vec![vec![Some("  cardinality=1234567".into())]];
        assert_eq!(
            explain_estimated_rows(DbKind::Doris, &["Explain String".into()], &rows),
            Some(1_234_567)
        );
        // PostgreSQL JSON plan: max Plan Rows anywhere in the tree
        // (a LIMIT node on top must not hide the seq scan below).
        let plan = r#"[{"Plan":{"Node Type":"Limit","Plan Rows":10,"Plans":[{"Node Type":"Seq Scan","Plan Rows":900000}]}}]"#;
        let rows = vec![vec![Some(plan.into())]];
        assert_eq!(
            explain_estimated_rows(DbKind::Postgresql, &["QUERY PLAN".into()], &rows),
            Some(900_000)
        );
    }

    #[test]
    fn explain_precheck_scope() {
        assert!(needs_explain_precheck(
            DbKind::Mysql,
            "SELECT * FROM big_table"
        ));
        assert!(!needs_explain_precheck(DbKind::Mysql, "SELECT VERSION()"));
        assert!(!needs_explain_precheck(DbKind::Mysql, "SHOW TABLES"));
        assert!(!needs_explain_precheck(
            DbKind::Mysql,
            "EXPLAIN SELECT * FROM t"
        ));
    }

    #[test]
    fn redis_whitelist_and_bypass_attempts() {
        let read = |cmd: &str, args: &[&str]| {
            classify_redis_command(cmd, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        for (cmd, args) in [
            ("GET", vec!["k"]),
            ("hgetall", vec!["h"]),
            ("SCAN", vec!["0", "MATCH", "user:*", "COUNT", "100"]),
            ("INFO", vec!["memory"]),
            ("LRANGE", vec!["l", "0", "99"]),
            ("SLOWLOG", vec!["GET", "10"]),
            ("OBJECT", vec!["ENCODING", "k"]),
        ] {
            assert_eq!(read(cmd, &args), Ok(DbCallClass::Read), "{cmd} {args:?}");
        }
        for (cmd, args) in [
            ("KEYS", vec!["*"]),
            ("SCAN", vec!["0", "COUNT", "100000"]),
            ("LRANGE", vec!["l", "0", "-1"]),
            ("ZRANGE", vec!["z", "0", "-1"]),
            ("XRANGE", vec!["s", "-", "+"]),
            ("MULTI", vec![]),
            ("AUTH", vec!["pw"]),
            ("SELECT", vec!["1"]),
            ("SUBSCRIBE", vec!["chan"]),
            ("NOSUCHCMD", vec![]),
            ("OBJECT", vec!["HELP"]),
            ("MEMORY", vec!["PURGE"]),
        ] {
            assert!(
                read(cmd, &args).is_err(),
                "{cmd} {args:?} should be refused"
            );
        }
        for (cmd, high) in [
            ("SET", false),
            ("DEL", false),
            ("HSET", false),
            ("EXPIRE", false),
            ("FLUSHALL", true),
            ("CONFIG", true),
            ("EVAL", true),
            ("SHUTDOWN", true),
        ] {
            match read(cmd, &["k"]) {
                Ok(DbCallClass::Write { risk, .. }) => {
                    assert_eq!(risk == DbRisk::High, high, "{cmd}");
                }
                other => panic!("{cmd} should classify write, got {other:?}"),
            }
        }
        assert!(matches!(
            read("SLOWLOG", &["RESET"]),
            Ok(DbCallClass::Write { .. })
        ));
    }

    #[test]
    fn hub_read_only_refuses_writes_and_write_mode_needs_approval() {
        // Read-only: write tool is not even advertised, and a write
        // smuggled into db_query is refused without any connection.
        let mut hub = DbHub::connect(&[runtime(DbKind::Mysql, true)]);
        assert!(hub.errors().is_empty(), "{:?}", hub.errors());
        let names: Vec<String> = hub
            .tool_definitions()
            .iter()
            .filter_map(|t| {
                t.pointer("/function/name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        assert!(names.contains(&"db_0_db_query".to_string()), "{names:?}");
        assert!(!names.contains(&"db_0_db_execute".to_string()), "{names:?}");
        match hub.call_tool(
            "db_0_db_query",
            &json!({"sql": "DELETE FROM users WHERE id=1"}),
        ) {
            Some(DbToolOutcome::Done(Err(error))) => {
                assert!(error.contains("db_execute"), "{error}")
            }
            other => panic!("write via db_query must be refused, got {other:?}"),
        }

        // Write mode: db_execute returns NeedsApproval and does not
        // touch the network (127.0.0.1:3306 here is not a real server;
        // an execution attempt would error differently / hang).
        let mut hub = DbHub::connect(&[runtime(DbKind::Mysql, false)]);
        assert!(hub.is_write(
            "db_0_db_execute",
            &json!({"sql": "DROP TABLE users", "purpose": "清理"})
        ));
        match hub.call_tool(
            "db_0_db_execute",
            &json!({"sql": "DROP TABLE users", "purpose": "清理"}),
        ) {
            Some(DbToolOutcome::NeedsApproval(request)) => {
                assert_eq!(request.risk, DbRisk::High);
                assert_eq!(request.statement, "DROP TABLE users");
                assert_eq!(request.target, "127.0.0.1:3306/app");
                assert!(request.reason.contains("清理"), "{}", request.reason);
            }
            other => panic!("write must need approval, got {other:?}"),
        }
        // Missing purpose is refused before approval.
        match hub.call_tool(
            "db_0_db_execute",
            &json!({"sql": "DELETE FROM users WHERE id=1"}),
        ) {
            Some(DbToolOutcome::Done(Err(error))) => {
                assert!(error.contains("purpose"), "{error}")
            }
            other => panic!("missing purpose must be refused, got {other:?}"),
        }

        // Redis write mode mirrors this.
        let mut hub = DbHub::connect(&[runtime(DbKind::Redis, false)]);
        match hub.call_tool(
            "db_0_redis_write_command",
            &json!({"command": "FLUSHALL", "args": [], "purpose": "清缓存"}),
        ) {
            Some(DbToolOutcome::NeedsApproval(request)) => {
                assert_eq!(request.risk, DbRisk::High);
                assert_eq!(request.statement, "FLUSHALL");
            }
            other => panic!("FLUSHALL must need approval, got {other:?}"),
        }
        match hub.call_tool(
            "db_0_redis_command",
            &json!({"command": "SET", "args": ["k", "v"]}),
        ) {
            Some(DbToolOutcome::Done(Err(_))) => {}
            other => panic!("SET via redis_command must be refused, got {other:?}"),
        }
    }

    #[test]
    fn hub_unsupported_engines_report_reason() {
        for kind in [DbKind::Sqlite, DbKind::Mongodb] {
            let hub = DbHub::connect(&[runtime(kind, true)]);
            assert!(hub.tool_definitions().is_empty());
            assert_eq!(hub.errors().len(), 1);
            assert!(hub.errors()[0].contains("未内置"), "{}", hub.errors()[0]);
            let err = test_connection(&runtime(kind, true)).unwrap_err();
            assert!(err.contains("未内置"), "{err}");
        }
    }

    #[test]
    fn validate_config_shape() {
        assert!(validate_config(&runtime(DbKind::Mysql, true).config).is_ok());
        let mut config = runtime(DbKind::Mysql, true).config;
        config.host = "mysql://user:pw@127.0.0.1".into();
        assert!(validate_config(&config).is_err());
        config.host = "127.0.0.1".into();
        config.username = String::new();
        assert!(validate_config(&config).is_err());
        config.username = "reader".into();
        config.credential_env = "1BAD".into();
        assert!(validate_config(&config).is_err());
        config.credential_env = "DB_PW".into();
        config.timeout_secs = 999;
        assert!(validate_config(&config).is_err());

        let mut redis = runtime(DbKind::Redis, true).config;
        redis.database = "not-a-number".into();
        assert!(validate_config(&redis).is_err());
        redis.database = "2".into();
        assert!(validate_config(&redis).is_ok());
    }

    /// Fake RESP server: proves the Redis wire path (connect, size
    /// pre-check, command, reply decoding) without a live Redis.
    #[test]
    fn redis_against_fake_resp_server() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let Some(count) = line
                    .trim()
                    .strip_prefix('*')
                    .and_then(|n| n.parse::<usize>().ok())
                else {
                    break;
                };
                let mut parts = Vec::new();
                for _ in 0..count {
                    let mut len_line = String::new();
                    reader.read_line(&mut len_line).unwrap();
                    let len: usize = len_line.trim()[1..].parse().unwrap();
                    let mut buf = vec![0u8; len + 2];
                    reader.read_exact(&mut buf).unwrap();
                    parts.push(String::from_utf8_lossy(&buf[..len]).into_owned());
                }
                let reply: &[u8] = match parts[0].to_ascii_uppercase().as_str() {
                    "PING" => b"+PONG\r\n",
                    "STRLEN" => b":5\r\n",
                    "GET" => b"$5\r\nhello\r\n",
                    "INFO" => b"$25\r\nredis_version:7.2.0\r\n# x\r\n",
                    _ => b"+OK\r\n",
                };
                if writer.write_all(reply).is_err() {
                    break;
                }
            }
        });
        let mut rt = runtime(DbKind::Redis, true);
        rt.config.port = port;
        let mut hub = DbHub::connect(&[rt]);
        match hub.call_tool(
            "db_0_redis_command",
            &json!({"command": "GET", "args": ["k"]}),
        ) {
            Some(DbToolOutcome::Done(Ok(output))) => {
                assert!(output.contains("hello"), "{output}")
            }
            other => panic!("fake redis GET failed: {other:?}"),
        }
        drop(hub);
        let _ = server.join();
    }

    /// Fake PostgreSQL wire server: startup/auth-ok, SET, EXPLAIN
    /// pre-check and a guarded SELECT over the simple query protocol.
    #[test]
    fn postgres_against_fake_wire_server() {
        use std::io::{Read, Write};
        fn msg(kind: u8, body: &[u8]) -> Vec<u8> {
            let mut out = vec![kind];
            out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
            out.extend_from_slice(body);
            out
        }
        fn row_description(col: &str) -> Vec<u8> {
            let mut body = 1i16.to_be_bytes().to_vec();
            body.extend_from_slice(col.as_bytes());
            body.push(0);
            body.extend_from_slice(&0i32.to_be_bytes());
            body.extend_from_slice(&0i16.to_be_bytes());
            body.extend_from_slice(&25i32.to_be_bytes());
            body.extend_from_slice(&(-1i16).to_be_bytes());
            body.extend_from_slice(&(-1i32).to_be_bytes());
            body.extend_from_slice(&0i16.to_be_bytes());
            msg(b'T', &body)
        }
        fn data_row(value: &str) -> Vec<u8> {
            let mut body = 1i16.to_be_bytes().to_vec();
            body.extend_from_slice(&(value.len() as i32).to_be_bytes());
            body.extend_from_slice(value.as_bytes());
            msg(b'D', &body)
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // Startup packet.
            let mut header = [0u8; 8];
            stream.read_exact(&mut header).unwrap();
            let len = i32::from_be_bytes(header[0..4].try_into().unwrap()) as usize;
            let mut rest = vec![0u8; len - 8];
            stream.read_exact(&mut rest).unwrap();
            let mut out = msg(b'R', &0i32.to_be_bytes());
            out.extend(msg(b'S', b"server_version\x0016.0\x00"));
            let mut key = 123i32.to_be_bytes().to_vec();
            key.extend_from_slice(&456i32.to_be_bytes());
            out.extend(msg(b'K', &key));
            out.extend(msg(b'Z', b"I"));
            stream.write_all(&out).unwrap();
            loop {
                let mut head = [0u8; 5];
                if stream.read_exact(&mut head).is_err() {
                    break;
                }
                let len = i32::from_be_bytes(head[1..5].try_into().unwrap()) as usize;
                let mut body = vec![0u8; len - 4];
                stream.read_exact(&mut body).unwrap();
                if head[0] == b'X' {
                    break;
                }
                if head[0] != b'Q' {
                    continue;
                }
                let query = String::from_utf8_lossy(&body).into_owned();
                let mut out = Vec::new();
                if query.contains("EXPLAIN") {
                    out.extend(row_description("QUERY PLAN"));
                    out.extend(data_row(
                        r#"[{"Plan":{"Node Type":"Seq Scan","Plan Rows":10}}]"#,
                    ));
                    out.extend(msg(b'C', b"EXPLAIN\0"));
                } else if query.contains("FROM users") {
                    // The LIMIT guardrail must have been applied.
                    assert!(query.contains("LIMIT"), "unguarded query: {query}");
                    out.extend(row_description("id"));
                    out.extend(data_row("42"));
                    out.extend(msg(b'C', b"SELECT 1\0"));
                } else {
                    out.extend(msg(b'C', b"SET\0"));
                }
                out.extend(msg(b'Z', b"I"));
                if stream.write_all(&out).is_err() {
                    break;
                }
            }
        });
        let mut rt = runtime(DbKind::Postgresql, true);
        rt.config.port = port;
        let mut hub = DbHub::connect(&[rt]);
        match hub.call_tool(
            "db_0_db_query",
            &json!({"sql": "SELECT id FROM users WHERE id = 42"}),
        ) {
            Some(DbToolOutcome::Done(Ok(output))) => {
                assert!(output.contains("42"), "{output}")
            }
            other => panic!("fake pg query failed: {other:?}"),
        }
        drop(hub);
        let _ = server.join();
    }

    /// Live-server checks, opt-in: set RS_SHELL_TEST_MYSQL /
    /// RS_SHELL_TEST_PG / RS_SHELL_TEST_REDIS to `host:port:user:db`
    /// (password via RS_SHELL_TEST_DB_PW) and run with `--ignored`.
    #[test]
    #[ignore = "needs a live database"]
    fn live_test_connection() {
        for (env, kind) in [
            ("RS_SHELL_TEST_MYSQL", DbKind::Mysql),
            ("RS_SHELL_TEST_PG", DbKind::Postgresql),
            ("RS_SHELL_TEST_REDIS", DbKind::Redis),
        ] {
            let Ok(spec) = std::env::var(env) else {
                continue;
            };
            let parts: Vec<&str> = spec.split(':').collect();
            let mut rt = runtime(kind, true);
            rt.config.host = parts[0].into();
            rt.config.port = parts[1].parse().unwrap();
            rt.config.username = parts.get(2).copied().unwrap_or_default().into();
            rt.config.database = parts.get(3).copied().unwrap_or_default().into();
            rt.credential = std::env::var("RS_SHELL_TEST_DB_PW").ok();
            let report = test_connection(&rt).expect("live test_connection");
            assert!(!report.summary.is_empty());
            assert!(!report.tools.is_empty());
        }
    }
}
