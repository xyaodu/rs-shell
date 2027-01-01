//! Read-only API connectors: cloud-native (Kubernetes), Prometheus, Loki,
//! Tempo, Docker and GitHub.
//!
//! A connector is only reachable after the user explicitly selects it for a
//! conversation (same gate as MCP connectors). Every tool here is a GET
//! query; there is deliberately no write/delete path, and the resource /
//! name arguments are validated in Rust before any request is built, so
//! model output cannot smuggle arbitrary API paths. Responses are data,
//! not instructions: the Agent wraps them as untrusted content.
//!
//! Credentials never come from persisted config. The host app resolves the
//! token/password from the platform-encrypted secret store or a named
//! environment variable and hands it over in memory only.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::config::{ApiAuthKind, ApiConnectorConfig, ApiServiceKind};

const MAX_OUTPUT_CHARS: usize = 64 * 1024;
const MAX_LIMIT: u64 = 1000;

/// Runtime view of one selected API connector. `credential` is the resolved
/// bearer token or basic-auth password, held in memory only.
#[derive(Debug, Clone)]
pub struct ApiConnectorRuntime {
    pub name: String,
    pub config: ApiConnectorConfig,
    pub credential: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ApiTestReport {
    pub elapsed: Duration,
    pub summary: String,
    pub tools: Vec<String>,
}

/// Tool catalogue for one service: `(tool_name, description, input_schema)`.
/// Names are service-prefixed; the hub adds the connector index so several
/// connectors of the same service can coexist.
pub fn tool_catalog(service: ApiServiceKind) -> Vec<(&'static str, &'static str, Value)> {
    match service {
        ApiServiceKind::Prometheus => vec![
            (
                "prom_query",
                "Prometheus 即时查询（PromQL）。只读。",
                json!({"type":"object","properties":{
                    "query":{"type":"string","description":"PromQL 表达式"},
                    "time":{"type":"string","description":"可选，RFC3339 时间或 Unix 秒；留空为当前时间"}
                },"required":["query"]}),
            ),
            (
                "prom_query_range",
                "Prometheus 区间查询（PromQL）。只读。",
                json!({"type":"object","properties":{
                    "query":{"type":"string","description":"PromQL 表达式"},
                    "start":{"type":"string","description":"起始时间，RFC3339 或 Unix 秒"},
                    "end":{"type":"string","description":"结束时间，RFC3339 或 Unix 秒"},
                    "step":{"type":"string","description":"步长，如 30s / 1m / 5m"}
                },"required":["query","start","end","step"]}),
            ),
            (
                "prom_alerts",
                "查看 Prometheus 当前告警。只读。",
                json!({"type":"object","properties":{}}),
            ),
            (
                "prom_targets",
                "查看 Prometheus 抓取目标状态。只读。",
                json!({"type":"object","properties":{}}),
            ),
        ],
        ApiServiceKind::Loki => vec![
            (
                "loki_query_range",
                "Loki 日志区间查询（LogQL）。只读。",
                json!({"type":"object","properties":{
                    "query":{"type":"string","description":"LogQL 表达式，如 {app=\"api\"} |= \"error\""},
                    "start":{"type":"string","description":"可选，RFC3339 或 Unix 纳秒/秒；留空为 1 小时前"},
                    "end":{"type":"string","description":"可选，RFC3339 或 Unix 纳秒/秒；留空为当前时间"},
                    "limit":{"type":"integer","description":"最多返回条数，默认 100，上限 1000"},
                    "direction":{"type":"string","enum":["backward","forward"],"description":"默认 backward（最新在前）"}
                },"required":["query"]}),
            ),
            (
                "loki_labels",
                "列出 Loki 标签名。只读。",
                json!({"type":"object","properties":{}}),
            ),
            (
                "loki_label_values",
                "列出 Loki 某个标签的取值。只读。",
                json!({"type":"object","properties":{
                    "label":{"type":"string","description":"标签名"}
                },"required":["label"]}),
            ),
        ],
        ApiServiceKind::Tempo => vec![
            (
                "tempo_search",
                "Tempo 链路搜索（TraceQL 或标签条件）。只读。",
                json!({"type":"object","properties":{
                    "q":{"type":"string","description":"可选，TraceQL 表达式"},
                    "tags":{"type":"string","description":"可选，logfmt 风格标签条件，如 service.name=api"},
                    "limit":{"type":"integer","description":"最多返回条数，默认 20，上限 1000"},
                    "start":{"type":"integer","description":"可选，起始 Unix 秒"},
                    "end":{"type":"integer","description":"可选，结束 Unix 秒"}
                }}),
            ),
            (
                "tempo_trace",
                "按 trace ID 获取 Tempo 完整链路。只读。",
                json!({"type":"object","properties":{
                    "trace_id":{"type":"string","description":"十六进制 trace ID"}
                },"required":["trace_id"]}),
            ),
            (
                "tempo_tags",
                "列出 Tempo 可搜索标签。只读。",
                json!({"type":"object","properties":{}}),
            ),
        ],
        ApiServiceKind::CloudNative => vec![
            (
                "k8s_list_resources",
                "列出 Kubernetes 资源（只读）：pods / deployments / services / nodes / namespaces / events。",
                json!({"type":"object","properties":{
                    "kind":{"type":"string","enum":["pods","deployments","services","nodes","namespaces","events"]},
                    "namespace":{"type":"string","description":"可选命名空间；留空用连接器默认命名空间，再留空为全部（集群级资源忽略）"},
                    "label_selector":{"type":"string","description":"可选标签选择器，如 app=api"},
                    "limit":{"type":"integer","description":"最多返回条数，默认 100，上限 1000"}
                },"required":["kind"]}),
            ),
            (
                "k8s_get_resource",
                "获取单个 Kubernetes 资源详情（只读）。",
                json!({"type":"object","properties":{
                    "kind":{"type":"string","enum":["pods","deployments","services","nodes","namespaces"]},
                    "name":{"type":"string","description":"资源名"},
                    "namespace":{"type":"string","description":"命名空间级资源必填；留空用连接器默认命名空间"}
                },"required":["kind","name"]}),
            ),
            (
                "k8s_pod_logs",
                "读取 Pod 日志尾部（只读）。",
                json!({"type":"object","properties":{
                    "namespace":{"type":"string","description":"命名空间；留空用连接器默认命名空间"},
                    "pod":{"type":"string","description":"Pod 名"},
                    "container":{"type":"string","description":"可选容器名"},
                    "tail_lines":{"type":"integer","description":"尾部行数，默认 200，上限 2000"}
                },"required":["pod"]}),
            ),
        ],
        ApiServiceKind::Docker => vec![
            (
                "docker_list_containers",
                "列出 Docker 容器（只读）。all=true 时包含已停止的容器。",
                json!({"type":"object","properties":{
                    "all":{"type":"boolean","description":"是否包含已停止的容器，默认 false（仅运行中）"}
                }}),
            ),
            (
                "docker_container_inspect",
                "查看单个 Docker 容器详情（只读）：状态、镜像、挂载、网络、重启次数等。",
                json!({"type":"object","properties":{
                    "id":{"type":"string","description":"容器 ID（可为短 ID）或容器名"}
                },"required":["id"]}),
            ),
            (
                "docker_container_logs",
                "读取 Docker 容器日志尾部（stdout+stderr，只读）。",
                json!({"type":"object","properties":{
                    "id":{"type":"string","description":"容器 ID（可为短 ID）或容器名"},
                    "tail":{"type":"integer","description":"尾部行数，默认 200，上限 2000"}
                },"required":["id"]}),
            ),
            (
                "docker_info",
                "查看 Docker Engine 系统信息（只读）：版本、容器/镜像计数、存储驱动等。",
                json!({"type":"object","properties":{}}),
            ),
            (
                "docker_list_images",
                "列出 Docker 本地镜像（只读）。",
                json!({"type":"object","properties":{}}),
            ),
        ],
        ApiServiceKind::GitHub => vec![
            (
                "github_list_repos",
                "列出 GitHub 仓库（只读）。填 owner 查该用户/组织的公开仓库；留空查当前凭据账号的仓库（需已配置凭据）。",
                json!({"type":"object","properties":{
                    "owner":{"type":"string","description":"可选，GitHub 用户名或组织名；留空为当前账号"},
                    "limit":{"type":"integer","description":"最多返回条数，默认 30，上限 100"}
                }}),
            ),
            (
                "github_list_issues",
                "列出 GitHub 仓库的 Issue（只读；GitHub 接口同时包含 Pull Request，可看 pull_request 字段区分）。",
                json!({"type":"object","properties":{
                    "owner":{"type":"string","description":"仓库所有者（用户名或组织名）"},
                    "repo":{"type":"string","description":"仓库名"},
                    "state":{"type":"string","enum":["open","closed","all"],"description":"默认 open"},
                    "limit":{"type":"integer","description":"最多返回条数，默认 30，上限 100"}
                },"required":["owner","repo"]}),
            ),
            (
                "github_list_workflow_runs",
                "列出 GitHub 仓库的 Actions 工作流运行记录（只读，最新在前）。",
                json!({"type":"object","properties":{
                    "owner":{"type":"string","description":"仓库所有者（用户名或组织名）"},
                    "repo":{"type":"string","description":"仓库名"},
                    "limit":{"type":"integer","description":"最多返回条数，默认 30，上限 100"}
                },"required":["owner","repo"]}),
            ),
            (
                "github_get_repo",
                "查看单个 GitHub 仓库详情（只读）：默认分支、可见性、星标、语言、最近推送等。",
                json!({"type":"object","properties":{
                    "owner":{"type":"string","description":"仓库所有者（用户名或组织名）"},
                    "repo":{"type":"string","description":"仓库名"}
                },"required":["owner","repo"]}),
            ),
        ],
    }
}

/// Connected API connectors for one Agent session plus model-facing tool
/// definitions and routing, mirroring `mcp::McpHub`.
pub struct ApiHub {
    connectors: Vec<ApiConnectorRuntime>,
    routes: HashMap<String, (usize, String)>,
    definitions: Vec<Value>,
    errors: Vec<String>,
}

impl ApiHub {
    pub fn connect(connectors: &[ApiConnectorRuntime]) -> Self {
        let mut hub = Self {
            connectors: Vec::new(),
            routes: HashMap::new(),
            definitions: Vec::new(),
            errors: Vec::new(),
        };
        for (index, connector) in connectors.iter().enumerate() {
            if let Err(error) = validate_config(&connector.config) {
                hub.errors.push(format!("{}: {error}", connector.name));
                continue;
            }
            for (tool_name, description, schema) in tool_catalog(connector.config.service) {
                let model_name = format!("api_{index}_{tool_name}");
                hub.routes.insert(
                    model_name.clone(),
                    (hub.connectors.len(), tool_name.to_string()),
                );
                hub.definitions.push(json!({
                    "type": "function",
                    "function": {
                        "name": model_name,
                        "description": format!(
                            "[API: {} · {} · 只读] {}",
                            connector.name,
                            connector.config.service.label(),
                            description
                        ),
                        "parameters": schema,
                    }
                }));
            }
            hub.connectors.push(connector.clone());
        }
        hub
    }

    pub fn tool_definitions(&self) -> Vec<Value> {
        self.definitions.clone()
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    pub fn call_tool(
        &mut self,
        model_name: &str,
        arguments: &Value,
    ) -> Option<Result<String, String>> {
        let (index, tool_name) = self.routes.get(model_name)?.clone();
        let connector = self.connectors[index].clone();
        Some(call_api_tool(&connector, &tool_name, arguments))
    }
}

/// Validate persisted API connector settings before any request is built.
/// Rejects non-http(s) URLs and URLs with embedded credentials (secrets
/// must come from the secret store / environment, not the URL).
pub fn validate_config(config: &ApiConnectorConfig) -> Result<(), String> {
    let base = config.base_url.trim();
    if base.is_empty() {
        return Err("API 地址为空".into());
    }
    let lower = base.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err("API 地址必须以 http:// 或 https:// 开头".into());
    }
    let after_scheme = base.split("://").nth(1).unwrap_or_default();
    let authority = after_scheme.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Err("API 地址不得内嵌账号密码；请使用认证方式 + 加密保存的凭据或环境变量".into());
    }
    if authority.trim().is_empty() {
        return Err("API 地址缺少主机名".into());
    }
    if config.auth == ApiAuthKind::Basic && config.username.trim().is_empty() {
        return Err("Basic 认证需要填写用户名".into());
    }
    Ok(())
}

fn normalized_base(config: &ApiConnectorConfig) -> String {
    let mut base = config.base_url.trim().trim_end_matches('/').to_string();
    // Accept a pasted API root and strip it back to the service root so the
    // fixed paths below do not double up.
    for suffix in ["/api/v1", "/loki/api/v1"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.trim_end_matches('/').to_string();
            break;
        }
    }
    base
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn query_string(params: &[(&str, String)]) -> String {
    let pairs: Vec<String> = params
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect();
    if pairs.is_empty() {
        String::new()
    } else {
        format!("?{}", pairs.join("&"))
    }
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    arg_str(args, key).ok_or_else(|| format!("缺少必填参数 {key}"))
}

fn arg_limit(args: &Value, key: &str, default: u64, max: u64) -> u64 {
    args.get(key)
        .and_then(Value::as_u64)
        .unwrap_or(default)
        .clamp(1, max)
}

/// Kubernetes names / namespaces: DNS subdomain-ish, no path separators.
fn validate_k8s_name(value: &str, what: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value.len() <= 253
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && value
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(format!("{what}「{value}」不是合法的 Kubernetes 名称"))
    }
}

fn validate_label(value: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(format!("标签名「{value}」不合法"))
    }
}

fn validate_trace_id(value: &str) -> Result<(), String> {
    let ok = (16..=32).contains(&value.len()) && value.chars().all(|c| c.is_ascii_hexdigit());
    if ok {
        Ok(())
    } else {
        Err(format!("trace_id「{value}」不是合法的十六进制 ID"))
    }
}

/// Docker container ID (hex, possibly shortened) or container name.
/// Names are `[a-zA-Z0-9][a-zA-Z0-9_.-]*`; anything with a path
/// separator, percent-encoding, whitespace or a `..` segment is rejected
/// here so the value can only ever occupy one fixed path segment.
fn validate_container_id(value: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && !value.contains("..")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(format!("容器 ID/名称「{value}」不合法"))
    }
}

/// GitHub owner (user or organization login): alphanumerics and single
/// hyphens, never starting/ending with a hyphen, at most 39 chars.
fn validate_github_owner(value: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value.len() <= 39
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && value
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && !value.contains("--");
    if ok {
        Ok(())
    } else {
        Err(format!("GitHub owner「{value}」不合法"))
    }
}

/// GitHub repository name: `[A-Za-z0-9._-]`, at most 100 chars. A leading
/// dot is allowed (e.g. `.github`), but `.` / `..` / any `..` run and
/// path separators are rejected.
fn validate_github_repo(value: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value.len() <= 100
        && value != "."
        && !value.contains("..")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
        && value.chars().any(|c| c.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(format!("GitHub 仓库名「{value}」不合法"))
    }
}

fn github_owner_repo(args: &Value) -> Result<(&str, &str), String> {
    let owner = required_str(args, "owner")?;
    validate_github_owner(owner)?;
    let repo = required_str(args, "repo")?;
    validate_github_repo(repo)?;
    Ok((owner, repo))
}

/// Build the request path+query for a tool call. Pure and unit-tested:
/// every model-supplied value is validated or percent-encoded here, and
/// only fixed read-only endpoints can result.
pub fn build_request_path(
    config: &ApiConnectorConfig,
    tool_name: &str,
    args: &Value,
) -> Result<String, String> {
    match (config.service, tool_name) {
        (ApiServiceKind::Prometheus, "prom_query") => Ok(format!(
            "/api/v1/query{}",
            query_string(&[
                ("query", required_str(args, "query")?.to_string()),
                (
                    "time",
                    arg_str(args, "time").unwrap_or_default().to_string()
                ),
            ])
        )),
        (ApiServiceKind::Prometheus, "prom_query_range") => Ok(format!(
            "/api/v1/query_range{}",
            query_string(&[
                ("query", required_str(args, "query")?.to_string()),
                ("start", required_str(args, "start")?.to_string()),
                ("end", required_str(args, "end")?.to_string()),
                ("step", required_str(args, "step")?.to_string()),
            ])
        )),
        (ApiServiceKind::Prometheus, "prom_alerts") => Ok("/api/v1/alerts".into()),
        (ApiServiceKind::Prometheus, "prom_targets") => Ok("/api/v1/targets".into()),
        (ApiServiceKind::Loki, "loki_query_range") => {
            let direction = arg_str(args, "direction").unwrap_or("backward");
            if direction != "backward" && direction != "forward" {
                return Err("direction 只能是 backward 或 forward".into());
            }
            Ok(format!(
                "/loki/api/v1/query_range{}",
                query_string(&[
                    ("query", required_str(args, "query")?.to_string()),
                    (
                        "start",
                        arg_str(args, "start").unwrap_or_default().to_string()
                    ),
                    ("end", arg_str(args, "end").unwrap_or_default().to_string()),
                    (
                        "limit",
                        arg_limit(args, "limit", 100, MAX_LIMIT).to_string()
                    ),
                    ("direction", direction.to_string()),
                ])
            ))
        }
        (ApiServiceKind::Loki, "loki_labels") => Ok("/loki/api/v1/labels".into()),
        (ApiServiceKind::Loki, "loki_label_values") => {
            let label = required_str(args, "label")?;
            validate_label(label)?;
            Ok(format!(
                "/loki/api/v1/label/{}/values",
                percent_encode(label)
            ))
        }
        (ApiServiceKind::Tempo, "tempo_search") => Ok(format!(
            "/api/search{}",
            query_string(&[
                ("q", arg_str(args, "q").unwrap_or_default().to_string()),
                (
                    "tags",
                    arg_str(args, "tags").unwrap_or_default().to_string()
                ),
                ("limit", arg_limit(args, "limit", 20, MAX_LIMIT).to_string()),
                (
                    "start",
                    args.get("start")
                        .and_then(Value::as_u64)
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                ),
                (
                    "end",
                    args.get("end")
                        .and_then(Value::as_u64)
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                ),
            ])
        )),
        (ApiServiceKind::Tempo, "tempo_trace") => {
            let trace_id = required_str(args, "trace_id")?;
            validate_trace_id(trace_id)?;
            Ok(format!("/api/traces/{}", percent_encode(trace_id)))
        }
        (ApiServiceKind::Tempo, "tempo_tags") => Ok("/api/search/tags".into()),
        (ApiServiceKind::CloudNative, "k8s_list_resources") => {
            let kind = required_str(args, "kind")?;
            let namespace = arg_str(args, "namespace")
                .map(str::to_string)
                .unwrap_or_else(|| config.namespace.trim().to_string());
            let collection = k8s_collection_path(kind, &namespace)?;
            Ok(format!(
                "{collection}{}",
                query_string(&[
                    (
                        "labelSelector",
                        arg_str(args, "label_selector")
                            .unwrap_or_default()
                            .to_string(),
                    ),
                    (
                        "limit",
                        arg_limit(args, "limit", 100, MAX_LIMIT).to_string()
                    ),
                ])
            ))
        }
        (ApiServiceKind::CloudNative, "k8s_get_resource") => {
            let kind = required_str(args, "kind")?;
            let name = required_str(args, "name")?;
            validate_k8s_name(name, "资源名")?;
            let namespace = arg_str(args, "namespace")
                .map(str::to_string)
                .unwrap_or_else(|| config.namespace.trim().to_string());
            let collection = k8s_collection_path(kind, &namespace)?;
            Ok(format!("{collection}/{}", percent_encode(name)))
        }
        (ApiServiceKind::CloudNative, "k8s_pod_logs") => {
            let pod = required_str(args, "pod")?;
            validate_k8s_name(pod, "Pod 名")?;
            let namespace = arg_str(args, "namespace")
                .map(str::to_string)
                .unwrap_or_else(|| config.namespace.trim().to_string());
            if namespace.is_empty() {
                return Err("读取 Pod 日志需要命名空间（参数或连接器默认命名空间）".into());
            }
            validate_k8s_name(&namespace, "命名空间")?;
            let container = arg_str(args, "container").unwrap_or_default();
            if !container.is_empty() {
                validate_k8s_name(container, "容器名")?;
            }
            Ok(format!(
                "/api/v1/namespaces/{}/pods/{}/log{}",
                percent_encode(&namespace),
                percent_encode(pod),
                query_string(&[
                    ("container", container.to_string()),
                    (
                        "tailLines",
                        arg_limit(args, "tail_lines", 200, 2000).to_string(),
                    ),
                ])
            ))
        }
        (ApiServiceKind::Docker, "docker_list_containers") => {
            // `all` must be a real boolean when present; strings like
            // "true&filters=..." can never reach the query string.
            let all = match args.get("all") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err("all 只能是布尔值 true 或 false".into()),
            };
            Ok(format!(
                "/containers/json{}",
                query_string(&[("all", all.to_string())])
            ))
        }
        (ApiServiceKind::Docker, "docker_container_inspect") => {
            let id = required_str(args, "id")?;
            validate_container_id(id)?;
            Ok(format!("/containers/{}/json", percent_encode(id)))
        }
        (ApiServiceKind::Docker, "docker_container_logs") => {
            let id = required_str(args, "id")?;
            validate_container_id(id)?;
            Ok(format!(
                "/containers/{}/logs{}",
                percent_encode(id),
                query_string(&[
                    ("stdout", "1".to_string()),
                    ("stderr", "1".to_string()),
                    ("tail", arg_limit(args, "tail", 200, 2000).to_string()),
                ])
            ))
        }
        (ApiServiceKind::Docker, "docker_info") => Ok("/info".into()),
        (ApiServiceKind::Docker, "docker_list_images") => Ok("/images/json".into()),
        (ApiServiceKind::GitHub, "github_list_repos") => {
            let per_page = arg_limit(args, "limit", 30, 100).to_string();
            match arg_str(args, "owner") {
                Some(owner) => {
                    validate_github_owner(owner)?;
                    Ok(format!(
                        "/users/{}/repos{}",
                        percent_encode(owner),
                        query_string(&[("per_page", per_page)])
                    ))
                }
                None => Ok(format!(
                    "/user/repos{}",
                    query_string(&[("per_page", per_page)])
                )),
            }
        }
        (ApiServiceKind::GitHub, "github_list_issues") => {
            let (owner, repo) = github_owner_repo(args)?;
            let state = arg_str(args, "state").unwrap_or("open");
            if !matches!(state, "open" | "closed" | "all") {
                return Err("state 只能是 open、closed 或 all".into());
            }
            Ok(format!(
                "/repos/{}/{}/issues{}",
                percent_encode(owner),
                percent_encode(repo),
                query_string(&[
                    ("state", state.to_string()),
                    ("per_page", arg_limit(args, "limit", 30, 100).to_string()),
                ])
            ))
        }
        (ApiServiceKind::GitHub, "github_list_workflow_runs") => {
            let (owner, repo) = github_owner_repo(args)?;
            Ok(format!(
                "/repos/{}/{}/actions/runs{}",
                percent_encode(owner),
                percent_encode(repo),
                query_string(&[("per_page", arg_limit(args, "limit", 30, 100).to_string(),)])
            ))
        }
        (ApiServiceKind::GitHub, "github_get_repo") => {
            let (owner, repo) = github_owner_repo(args)?;
            Ok(format!(
                "/repos/{}/{}",
                percent_encode(owner),
                percent_encode(repo)
            ))
        }
        _ => Err(format!(
            "工具 {tool_name} 不属于 {} 连接器",
            config.service.label()
        )),
    }
}

fn k8s_collection_path(kind: &str, namespace: &str) -> Result<String, String> {
    let namespaced = |plural: &str| -> Result<String, String> {
        if namespace.is_empty() {
            Ok(format!("/api/v1/{plural}"))
        } else {
            validate_k8s_name(namespace, "命名空间")?;
            Ok(format!(
                "/api/v1/namespaces/{}/{plural}",
                percent_encode(namespace)
            ))
        }
    };
    match kind {
        "pods" => namespaced("pods"),
        "services" => namespaced("services"),
        "events" => namespaced("events"),
        "deployments" => {
            if namespace.is_empty() {
                Ok("/apis/apps/v1/deployments".into())
            } else {
                validate_k8s_name(namespace, "命名空间")?;
                Ok(format!(
                    "/apis/apps/v1/namespaces/{}/deployments",
                    percent_encode(namespace)
                ))
            }
        }
        "nodes" => Ok("/api/v1/nodes".into()),
        "namespaces" => Ok("/api/v1/namespaces".into()),
        _ => Err(format!("不支持的资源类型 {kind}")),
    }
}

fn health_path(service: ApiServiceKind) -> &'static str {
    match service {
        ApiServiceKind::CloudNative => "/version",
        ApiServiceKind::Prometheus => "/api/v1/status/buildinfo",
        ApiServiceKind::Loki => "/ready",
        ApiServiceKind::Tempo => "/ready",
        ApiServiceKind::Docker => "/version",
        // `/rate_limit` does not consume quota and also answers without
        // credentials, so public-repo-only setups still test cleanly.
        ApiServiceKind::GitHub => "/rate_limit",
    }
}

fn http_get_bytes(connector: &ApiConnectorRuntime, path: &str) -> Result<Vec<u8>, String> {
    let config = &connector.config;
    validate_config(config)?;
    let url = format!("{}{}", normalized_base(config), path);
    let timeout = config.timeout();
    let auth = config.auth;
    let username = config.username.trim().to_string();
    let credential = connector.credential.clone();
    let ca_cert_path = config.ca_cert_path.trim().to_string();
    let insecure = config.insecure_skip_verify;
    let service = config.service;
    let service_label = service.label();

    // reqwest is async-only in this workspace; run each request on a
    // short-lived thread with its own runtime (same pattern as MCP HTTP).
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("rs-shell-api-connector".into())
        .spawn(move || {
            let result = (|| -> Result<Vec<u8>, String> {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("无法创建 HTTP 运行时：{e}"))?;
                rt.block_on(async move {
                    let mut builder = reqwest::Client::builder()
                        .connect_timeout(Duration::from_secs(15).min(timeout))
                        .timeout(timeout)
                        .danger_accept_invalid_certs(insecure);
                    if !ca_cert_path.is_empty() {
                        let pem = std::fs::read(&ca_cert_path)
                            .map_err(|e| format!("无法读取 CA 证书 {ca_cert_path}：{e}"))?;
                        let cert = reqwest::Certificate::from_pem(&pem)
                            .map_err(|e| format!("CA 证书格式无效：{e}"))?;
                        builder = builder.add_root_certificate(cert);
                    }
                    let client = builder
                        .build()
                        .map_err(|e| format!("无法初始化 HTTP 客户端：{e}"))?;
                    // GitHub requires a User-Agent and versioned Accept
                    // header; other services keep the generic JSON Accept.
                    let mut request = client.get(&url);
                    request = if service == ApiServiceKind::GitHub {
                        request
                            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                            .header(reqwest::header::USER_AGENT, "rs-shell")
                            .header("X-GitHub-Api-Version", "2022-11-28")
                    } else {
                        request.header(reqwest::header::ACCEPT, "application/json, text/plain")
                    };
                    match auth {
                        ApiAuthKind::None => {}
                        ApiAuthKind::Bearer => {
                            let token = credential
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| {
                                    "Bearer 认证未配置凭据（加密保存或环境变量）".to_string()
                                })?;
                            request = request.bearer_auth(token);
                        }
                        ApiAuthKind::Basic => {
                            let password = credential.as_deref().unwrap_or_default();
                            request = request.basic_auth(&username, Some(password));
                        }
                    }
                    let response = request
                        .send()
                        .await
                        .map_err(|e| format!("{service_label} 请求失败：{e}"))?;
                    let status = response.status();
                    let bytes = response
                        .bytes()
                        .await
                        .map_err(|e| format!("读取 {service_label} 响应失败：{e}"))?;
                    if !status.is_success() {
                        let snippet: String = String::from_utf8_lossy(&bytes)
                            .replace(['\r', '\n'], " ")
                            .trim()
                            .chars()
                            .take(300)
                            .collect();
                        return Err(if snippet.is_empty() {
                            format!("{service_label} 返回 HTTP {}", status.as_u16())
                        } else {
                            format!("{service_label} 返回 HTTP {}：{snippet}", status.as_u16())
                        });
                    }
                    Ok(bytes.to_vec())
                })
            })();
            let _ = tx.send(result);
        })
        .map_err(|e| format!("无法创建 API 请求线程：{e}"))?;
    rx.recv_timeout(timeout + Duration::from_secs(10))
        .map_err(|_| format!("{service_label} 请求超时"))?
}

fn http_get(connector: &ApiConnectorRuntime, path: &str) -> Result<String, String> {
    let bytes = http_get_bytes(connector, path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Docker multiplexes stdout/stderr into 8-byte-header frames when the
/// container has no TTY. Strip the frame headers when the whole payload
/// parses as frames; otherwise return the payload unchanged (TTY
/// containers return raw text). Pure and unit-tested.
fn demux_docker_logs(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while !rest.is_empty() {
        if rest.len() < 8 || rest[0] > 2 || rest[1..4] != [0, 0, 0] {
            return bytes.to_vec();
        }
        let len = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        if rest.len() - 8 < len {
            return bytes.to_vec();
        }
        out.extend_from_slice(&rest[8..8 + len]);
        rest = &rest[8 + len..];
    }
    out
}

fn limit_output(text: &str) -> String {
    if text.chars().count() <= MAX_OUTPUT_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_OUTPUT_CHARS).collect();
    out.push_str("\n…（API 输出过长，已截断；请缩小查询范围）");
    out
}

fn pretty_json(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string()),
        Err(_) => text.to_string(),
    }
}

/// Execute one read-only API tool call.
pub fn call_api_tool(
    connector: &ApiConnectorRuntime,
    tool_name: &str,
    args: &Value,
) -> Result<String, String> {
    let path = build_request_path(&connector.config, tool_name, args)?;
    let bytes = http_get_bytes(connector, &path)?;
    let bytes = if tool_name == "docker_container_logs" {
        demux_docker_logs(&bytes)
    } else {
        bytes
    };
    let text = String::from_utf8_lossy(&bytes);
    Ok(limit_output(&pretty_json(&text)))
}

/// Connectivity test used by the settings UI "测试连接" button.
pub fn test_connection(connector: &ApiConnectorRuntime) -> Result<ApiTestReport, String> {
    validate_config(&connector.config)?;
    let started = Instant::now();
    let text = http_get(connector, health_path(connector.config.service))?;
    let elapsed = started.elapsed();
    let summary = match connector.config.service {
        ApiServiceKind::CloudNative => {
            let version = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    v.get("gitVersion")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            if version.is_empty() {
                "Kubernetes API 可达".to_string()
            } else {
                format!("Kubernetes {version}")
            }
        }
        ApiServiceKind::Prometheus => {
            let version = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    v.pointer("/data/version")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            if version.is_empty() {
                "Prometheus 可达".to_string()
            } else {
                format!("Prometheus {version}")
            }
        }
        ApiServiceKind::Loki => "Loki 就绪".to_string(),
        ApiServiceKind::Tempo => "Tempo 就绪".to_string(),
        ApiServiceKind::Docker => {
            let version = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.get("Version").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            if version.is_empty() {
                "Docker Engine 可达".to_string()
            } else {
                format!("Docker Engine {version}")
            }
        }
        ApiServiceKind::GitHub => {
            let remaining = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    let core = v.pointer("/resources/core")?;
                    let remaining = core.get("remaining")?.as_u64()?;
                    let limit = core.get("limit")?.as_u64()?;
                    Some(format!("GitHub API 可达（配额剩余 {remaining}/{limit}）"))
                })
                .unwrap_or_default();
            if remaining.is_empty() {
                "GitHub API 可达".to_string()
            } else {
                remaining
            }
        }
    };
    Ok(ApiTestReport {
        elapsed,
        summary,
        tools: tool_catalog(connector.config.service)
            .into_iter()
            .map(|(name, _, _)| name.to_string())
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(service: ApiServiceKind) -> ApiConnectorConfig {
        ApiConnectorConfig {
            service,
            base_url: service.default_base_url().to_string(),
            ..ApiConnectorConfig::default()
        }
    }

    #[test]
    fn validate_config_rejects_embedded_credentials_and_bad_schemes() {
        let mut cfg = config(ApiServiceKind::Prometheus);
        assert!(validate_config(&cfg).is_ok());
        cfg.base_url = "ftp://127.0.0.1:9090".into();
        assert!(validate_config(&cfg).is_err());
        cfg.base_url = "http://user:pass@127.0.0.1:9090".into();
        assert!(validate_config(&cfg).is_err());
        cfg.base_url = "  ".into();
        assert!(validate_config(&cfg).is_err());
        cfg.base_url = "http://127.0.0.1:9090".into();
        cfg.auth = ApiAuthKind::Basic;
        assert!(validate_config(&cfg).is_err(), "basic needs a username");
        cfg.username = "ops".into();
        assert!(validate_config(&cfg).is_ok());
    }

    #[test]
    fn request_paths_encode_queries_and_clamp_limits() {
        let prom = config(ApiServiceKind::Prometheus);
        let path = build_request_path(
            &prom,
            "prom_query",
            &json!({"query": "sum(rate(http_requests_total[5m]))"}),
        )
        .unwrap();
        assert!(
            path.starts_with("/api/v1/query?query=sum%28rate%28"),
            "{path}"
        );
        assert!(build_request_path(&prom, "prom_query", &json!({})).is_err());
        assert!(build_request_path(&prom, "loki_labels", &json!({})).is_err());

        let loki = config(ApiServiceKind::Loki);
        let path = build_request_path(
            &loki,
            "loki_query_range",
            &json!({"query": "{app=\"api\"}", "limit": 99999}),
        )
        .unwrap();
        assert!(path.contains("limit=1000"), "{path}");
        assert!(build_request_path(
            &loki,
            "loki_query_range",
            &json!({"query": "x", "direction": "sideways"})
        )
        .is_err());
        assert!(
            build_request_path(&loki, "loki_label_values", &json!({"label": "../etc"})).is_err()
        );
    }

    #[test]
    fn k8s_paths_validate_names_and_namespaces() {
        let mut k8s = config(ApiServiceKind::CloudNative);
        k8s.namespace = "prod".into();
        assert_eq!(
            build_request_path(&k8s, "k8s_list_resources", &json!({"kind": "pods"})).unwrap(),
            "/api/v1/namespaces/prod/pods?limit=100"
        );
        assert_eq!(
            build_request_path(&k8s, "k8s_list_resources", &json!({"kind": "nodes"})).unwrap(),
            "/api/v1/nodes?limit=100"
        );
        assert_eq!(
            build_request_path(
                &k8s,
                "k8s_get_resource",
                &json!({"kind": "deployments", "name": "api"})
            )
            .unwrap(),
            "/apis/apps/v1/namespaces/prod/deployments/api"
        );
        // Path traversal / arbitrary API paths must be rejected in Rust.
        for bad in ["../secrets", "a/b", "UPPER", "-x", ""] {
            assert!(
                build_request_path(
                    &k8s,
                    "k8s_get_resource",
                    &json!({"kind": "pods", "name": bad})
                )
                .is_err(),
                "name {bad:?} must be rejected"
            );
        }
        assert!(
            build_request_path(&k8s, "k8s_list_resources", &json!({"kind": "secrets"})).is_err()
        );
        let logs = build_request_path(
            &k8s,
            "k8s_pod_logs",
            &json!({"pod": "api-abc", "tail_lines": 99999}),
        )
        .unwrap();
        assert!(logs.contains("tailLines=2000"), "{logs}");
    }

    #[test]
    fn tempo_trace_id_is_validated() {
        let tempo = config(ApiServiceKind::Tempo);
        assert_eq!(
            build_request_path(
                &tempo,
                "tempo_trace",
                &json!({"trace_id": "0123456789abcdef"})
            )
            .unwrap(),
            "/api/traces/0123456789abcdef"
        );
        assert!(
            build_request_path(&tempo, "tempo_trace", &json!({"trace_id": "../../admin"})).is_err()
        );
    }

    #[test]
    fn docker_paths_validate_ids_and_clamp_tail() {
        let docker = config(ApiServiceKind::Docker);
        assert_eq!(
            build_request_path(&docker, "docker_list_containers", &json!({})).unwrap(),
            "/containers/json?all=false"
        );
        assert_eq!(
            build_request_path(&docker, "docker_list_containers", &json!({"all": true})).unwrap(),
            "/containers/json?all=true"
        );
        assert!(build_request_path(
            &docker,
            "docker_list_containers",
            &json!({"all": "true&filters=x"})
        )
        .is_err());
        assert_eq!(
            build_request_path(
                &docker,
                "docker_container_inspect",
                &json!({"id": "a1b2c3d4e5f6"})
            )
            .unwrap(),
            "/containers/a1b2c3d4e5f6/json"
        );
        assert_eq!(
            build_request_path(
                &docker,
                "docker_container_logs",
                &json!({"id": "web-1", "tail": 99999})
            )
            .unwrap(),
            "/containers/web-1/logs?stdout=1&stderr=1&tail=2000"
        );
        assert_eq!(
            build_request_path(&docker, "docker_info", &json!({})).unwrap(),
            "/info"
        );
        assert_eq!(
            build_request_path(&docker, "docker_list_images", &json!({})).unwrap(),
            "/images/json"
        );
        // Path traversal / arbitrary Engine endpoints must be rejected.
        for bad in [
            "../containers/create",
            "a/b",
            "..",
            ".",
            "-web",
            "web name",
            "web%2f..",
            "web?all=1",
            "web#x",
            "",
        ] {
            assert!(
                build_request_path(&docker, "docker_container_inspect", &json!({"id": bad}))
                    .is_err(),
                "container id {bad:?} must be rejected"
            );
            assert!(
                build_request_path(&docker, "docker_container_logs", &json!({"id": bad})).is_err(),
                "container id {bad:?} must be rejected for logs"
            );
        }
        // No write endpoints exist in the catalogue at all.
        assert!(build_request_path(&docker, "docker_container_start", &json!({})).is_err());
    }

    #[test]
    fn github_paths_validate_owner_and_repo() {
        let github = config(ApiServiceKind::GitHub);
        assert_eq!(
            build_request_path(&github, "github_list_repos", &json!({})).unwrap(),
            "/user/repos?per_page=30"
        );
        assert_eq!(
            build_request_path(
                &github,
                "github_list_repos",
                &json!({"owner": "xyaodu", "limit": 9999})
            )
            .unwrap(),
            "/users/xyaodu/repos?per_page=100"
        );
        assert_eq!(
            build_request_path(
                &github,
                "github_list_issues",
                &json!({"owner": "xyaodu", "repo": "rs-shell"})
            )
            .unwrap(),
            "/repos/xyaodu/rs-shell/issues?state=open&per_page=30"
        );
        assert_eq!(
            build_request_path(
                &github,
                "github_list_workflow_runs",
                &json!({"owner": "xyaodu", "repo": "rs-shell", "limit": 5})
            )
            .unwrap(),
            "/repos/xyaodu/rs-shell/actions/runs?per_page=5"
        );
        assert_eq!(
            build_request_path(
                &github,
                "github_get_repo",
                &json!({"owner": "xyaodu", "repo": ".github"})
            )
            .unwrap(),
            "/repos/xyaodu/.github"
        );
        assert!(build_request_path(
            &github,
            "github_list_issues",
            &json!({"owner": "xyaodu", "repo": "rs-shell", "state": "merged"})
        )
        .is_err());
        for bad_owner in ["../x", "a/b", "-x", "x-", "a--b", "a_b", "a b", ""] {
            assert!(
                build_request_path(
                    &github,
                    "github_get_repo",
                    &json!({"owner": bad_owner, "repo": "rs-shell"})
                )
                .is_err(),
                "owner {bad_owner:?} must be rejected"
            );
        }
        for bad_repo in ["../x", "a/b", "..", ".", "a..b", "a b", "a?x=1", ""] {
            assert!(
                build_request_path(
                    &github,
                    "github_get_repo",
                    &json!({"owner": "xyaodu", "repo": bad_repo})
                )
                .is_err(),
                "repo {bad_repo:?} must be rejected"
            );
        }
        // Cross-service tools stay rejected.
        assert!(build_request_path(&github, "docker_info", &json!({})).is_err());
    }

    #[test]
    fn catalogues_include_docker_and_github_tools() {
        let names = |service| {
            tool_catalog(service)
                .into_iter()
                .map(|(name, _, _)| name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(ApiServiceKind::Docker),
            [
                "docker_list_containers",
                "docker_container_inspect",
                "docker_container_logs",
                "docker_info",
                "docker_list_images",
            ]
        );
        assert_eq!(
            names(ApiServiceKind::GitHub),
            [
                "github_list_repos",
                "github_list_issues",
                "github_list_workflow_runs",
                "github_get_repo",
            ]
        );
        assert_eq!(health_path(ApiServiceKind::Docker), "/version");
        assert_eq!(health_path(ApiServiceKind::GitHub), "/rate_limit");
    }

    #[test]
    fn docker_log_frames_are_demultiplexed() {
        let frame = |stream: u8, payload: &[u8]| {
            let mut out = vec![stream, 0, 0, 0];
            out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            out.extend_from_slice(payload);
            out
        };
        let mut payload = frame(1, b"hello\n");
        payload.extend(frame(2, b"oops\n"));
        assert_eq!(demux_docker_logs(&payload), b"hello\noops\n");
        // Raw TTY output passes through untouched.
        assert_eq!(demux_docker_logs(b"plain log\n"), b"plain log\n");
        assert_eq!(demux_docker_logs(b""), b"");
    }

    #[test]
    fn hub_names_tools_per_connector_and_reports_bad_configs() {
        let good = ApiConnectorRuntime {
            name: "监控".into(),
            config: config(ApiServiceKind::Prometheus),
            credential: None,
        };
        let mut bad_cfg = config(ApiServiceKind::Loki);
        bad_cfg.base_url = "not-a-url".into();
        let bad = ApiConnectorRuntime {
            name: "坏日志".into(),
            config: bad_cfg,
            credential: None,
        };
        let hub = ApiHub::connect(&[good, bad]);
        assert_eq!(hub.errors().len(), 1);
        let names: Vec<String> = hub
            .tool_definitions()
            .iter()
            .filter_map(|t| {
                t.pointer("/function/name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        assert!(names.contains(&"api_0_prom_query".to_string()), "{names:?}");
        assert!(names.iter().all(|n| n.starts_with("api_0_")), "{names:?}");
    }
}
