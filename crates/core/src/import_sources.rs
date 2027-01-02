//! Import SSH hosts from other clients' session stores.
//!
//! Supported sources: Xshell (`.xsh` files / Sessions folder), FinalShell
//! (`conn` folder of JSON files / single JSON), MobaXterm (`.mxtsessions`),
//! PuTTY (`.reg` registry export) and Tabby (`config.yaml`).
//!
//! Safety rules, shared by every parser:
//!
//! * Stored passwords are **never** decrypted or returned. When a source
//!   record carries a non-empty password field, [`ExternalImportedHost::
//!   needs_password`] is set so the UI can ask the user to re-enter it.
//! * Private keys are referenced by path only; key material is never read.
//! * A single input file is capped at 4 MiB and the result at 2000 hosts.
//! * Directory recursion never follows symlinks, so an import folder cannot
//!   pull in files from outside itself.
//! * Entries without a host are skipped; an unparsable/out-of-range port
//!   falls back to 22. Nothing here panics on malformed input.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Which client's session store to import from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSourceKind {
    Xshell,
    FinalShell,
    MobaXterm,
    Putty,
    Tabby,
}

impl ImportSourceKind {
    /// File extensions picked up when `path` is a directory.
    fn extensions(self) -> &'static [&'static str] {
        match self {
            ImportSourceKind::Xshell => &["xsh"],
            ImportSourceKind::FinalShell => &["json"],
            ImportSourceKind::MobaXterm => &["mxtsessions"],
            ImportSourceKind::Putty => &["reg"],
            ImportSourceKind::Tabby => &["yaml", "yml"],
        }
    }

    fn label(self) -> &'static str {
        match self {
            ImportSourceKind::Xshell => "Xshell 会话（.xsh）",
            ImportSourceKind::FinalShell => "FinalShell 连接（.json）",
            ImportSourceKind::MobaXterm => "MobaXterm 会话（.mxtsessions）",
            ImportSourceKind::Putty => "PuTTY 注册表导出（.reg）",
            ImportSourceKind::Tabby => "Tabby 配置（config.yaml）",
        }
    }
}

/// One SSH host imported from another client's session store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalImportedHost {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Private key path reference only; the key file is never read.
    pub identity_file: Option<String>,
    /// Folder/group the session lived in, `/`-joined when nested; may be empty.
    pub group: String,
    /// The source record had a stored password we deliberately did not
    /// decrypt (or the profile authenticates by password): the user has to
    /// supply the password again after import.
    pub needs_password: bool,
}

/// Per-file size cap.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Cap on the number of hosts one import returns.
const MAX_HOSTS: usize = 2000;
/// Directory recursion depth cap (symlinks are skipped, so this is a belt
/// on top of braces against pathological trees).
const MAX_DEPTH: usize = 16;
/// Cap on files considered in one directory import.
const MAX_FILES: usize = 10_000;

/// Parse `path` as a session store of the given kind.
///
/// `path` may be a single file for every kind. For Xshell it may be the
/// Sessions folder and for FinalShell the `conn` folder; directories are
/// also accepted for the other kinds and scanned recursively for files
/// with the matching extension (symlinks are skipped).
///
/// Returns `Err` with a human-readable message when the path cannot be
/// read or contains no importable SSH connection.
pub fn parse_external_import(
    kind: ImportSourceKind,
    path: &Path,
) -> Result<Vec<ExternalImportedHost>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("无法访问路径 {}：{e}", path.display()))?;
    let mut hosts: Vec<ExternalImportedHost> = Vec::new();
    let mut first_error: Option<String> = None;

    if meta.is_dir() {
        let files = collect_files(path, kind.extensions())?;
        if files.is_empty() {
            return Err(format!(
                "在 {} 中未找到{}文件，未找到可导入的 SSH 连接",
                path.display(),
                kind.label()
            ));
        }
        if kind == ImportSourceKind::FinalShell {
            // Folder records live in their own JSON files and hosts point
            // at them by `parent_id`, so objects from every file must be
            // gathered before groups can be resolved.
            let mut objects = Vec::new();
            for file in &files {
                match read_file_text(file)
                    .and_then(|text| parse_finalshell_objects(&text, &relative_group(path, file)))
                {
                    Ok(mut objs) => objects.append(&mut objs),
                    Err(e) => {
                        if first_error.is_none() {
                            first_error = Some(e);
                        }
                    }
                }
            }
            hosts = finalshell_hosts(&objects);
        } else {
            for file in &files {
                match read_file_text(file) {
                    Ok(text) => {
                        let name = file_stem(file);
                        let group = relative_group(path, file);
                        hosts.extend(parse_text_for_kind(kind, &text, &name, &group));
                    }
                    Err(e) => {
                        if first_error.is_none() {
                            first_error = Some(e);
                        }
                    }
                }
                if hosts.len() >= MAX_HOSTS {
                    break;
                }
            }
        }
    } else if meta.is_file() {
        let text = read_file_text(path)?;
        hosts = match kind {
            ImportSourceKind::FinalShell => parse_finalshell_text(&text, "")?,
            _ => parse_text_for_kind(kind, &text, &file_stem(path), ""),
        };
    } else {
        return Err(format!("路径 {} 既不是文件也不是目录", path.display()));
    }

    hosts.truncate(MAX_HOSTS);
    if hosts.is_empty() {
        return Err(match first_error {
            Some(e) => format!("未找到可导入的 SSH 连接（{e}）"),
            None => format!(
                "未找到可导入的 SSH 连接：{} 中没有可解析的 {} 条目",
                path.display(),
                kind.label()
            ),
        });
    }
    Ok(hosts)
}

/// Dispatch to the per-format pure-text parser. `name`/`group` are the
/// file-derived fallbacks (Xshell takes both from the file system).
fn parse_text_for_kind(
    kind: ImportSourceKind,
    text: &str,
    name: &str,
    group: &str,
) -> Vec<ExternalImportedHost> {
    match kind {
        ImportSourceKind::Xshell => parse_xshell_text(text, name, group),
        ImportSourceKind::FinalShell => parse_finalshell_text(text, group).unwrap_or_default(),
        ImportSourceKind::MobaXterm => parse_mobaxterm_text(text),
        ImportSourceKind::Putty => parse_putty_text(text),
        ImportSourceKind::Tabby => parse_tabby_text(text),
    }
}

/// Recursively collect files with one of `extensions` under `root`,
/// sorted by path. Symlinked files and directories are skipped.
fn collect_files(root: &Path, extensions: &[&str]) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let read_dir =
            fs::read_dir(&dir).map_err(|e| format!("无法读取目录 {}：{e}", dir.display()))?;
        let mut entries: Vec<_> = read_dir.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let file_type = match entry.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if file_type.is_symlink() {
                continue;
            }
            let entry_path = entry.path();
            if file_type.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((entry_path, depth + 1));
                }
            } else if file_type.is_file() && has_extension(&entry_path, extensions) {
                out.push(entry_path);
                if out.len() >= MAX_FILES {
                    out.sort();
                    return Ok(out);
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => extensions.iter().any(|want| ext.eq_ignore_ascii_case(want)),
        None => false,
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Group implied by a file's location: its parent directory relative to
/// the import root, `/`-joined (`""` for files directly in the root).
fn relative_group(root: &Path, file: &Path) -> String {
    let Some(parent) = file.parent() else {
        return String::new();
    };
    let Ok(rel) = parent.strip_prefix(root) else {
        return String::new();
    };
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Read one file (size-capped) and decode it to text.
fn read_file_text(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("无法访问文件 {}：{e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "文件 {} 过大（{} 字节，超过 4 MiB 上限），已跳过",
            path.display(),
            meta.len()
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("无法读取文件 {}：{e}", path.display()))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "文件 {} 过大（超过 4 MiB 上限），已跳过",
            path.display()
        ));
    }
    Ok(decode_text(&bytes))
}

/// Decode session-store bytes. PuTTY `.reg` exports and some Xshell files
/// are UTF-16; MobaXterm writes Windows-1252. UTF-8 is tried first, then
/// UTF-16 (BOM or NUL-pattern heuristic), then Windows-1252 so that
/// non-ASCII names degrade gracefully instead of becoming replacement
/// characters. Host/user/port fields are ASCII in practice either way.
fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false);
    }
    // NUL-pattern heuristic for BOM-less UTF-16 (common for .reg files
    // re-saved by other tools).
    let sample = &bytes[..bytes.len().min(1024)];
    if sample.len() >= 16 {
        let zeros_even = sample.iter().step_by(2).filter(|b| **b == 0).count();
        let zeros_odd = sample
            .iter()
            .skip(1)
            .step_by(2)
            .filter(|b| **b == 0)
            .count();
        let pairs = sample.len() / 2;
        if zeros_odd * 4 > pairs && zeros_even * 16 < pairs {
            return decode_utf16(bytes, true);
        }
        if zeros_even * 4 > pairs && zeros_odd * 16 < pairs {
            return decode_utf16(bytes, false);
        }
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| cp1252_char(*b)).collect(),
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// Windows-1252 byte to char (the 0x80..=0x9F range differs from Latin-1).
fn cp1252_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[(byte - 0x80) as usize],
        _ => byte as char,
    }
}

/// Trim fields, drop host-less entries, fall back to the host as the name.
#[allow(clippy::too_many_arguments)]
fn make_host(
    name: &str,
    host: &str,
    port: u16,
    user: &str,
    identity_file: Option<String>,
    group: &str,
    needs_password: bool,
) -> Option<ExternalImportedHost> {
    let host = host.trim().to_string();
    if host.is_empty() {
        return None;
    }
    let name = name.trim();
    Some(ExternalImportedHost {
        name: if name.is_empty() {
            host.clone()
        } else {
            name.to_string()
        },
        host,
        port,
        user: user.trim().to_string(),
        identity_file: identity_file
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty()),
        group: group.trim().trim_matches('/').trim().to_string(),
        needs_password,
    })
}

/// Parse a port, falling back to 22 when missing/invalid/out of range.
fn parse_port_str(raw: Option<&str>) -> u16 {
    let Some(raw) = raw else { return 22 };
    let raw = raw.trim();
    // Tolerate "22.0" style values some JSON/YAML writers produce.
    let raw = raw.strip_suffix(".0").unwrap_or(raw);
    match raw.parse::<u32>() {
        Ok(p) if (1..=65535).contains(&p) => p as u16,
        _ => 22,
    }
}

/// Strip one layer of surrounding quotes and unescape `\"` / `\\`
/// (registry string values escape backslashes in Windows paths).
fn clean_value(raw: &str) -> String {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some(next @ ('"' | '\\')) => out.push(next),
                    Some(next) => {
                        out.push('\\');
                        out.push(next);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out.trim().to_string()
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        raw[1..raw.len() - 1].trim().to_string()
    } else {
        raw.to_string()
    }
}

// ---------------------------------------------------------------------------
// Minimal INI reader shared by Xshell, MobaXterm and PuTTY (.reg) files.
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct IniSection {
    name: String,
    entries: Vec<(String, String)>,
}

impl IniSection {
    /// First non-empty value among `keys` (key priority beats file order),
    /// matched case-insensitively.
    fn get(&self, keys: &[&str]) -> Option<&str> {
        for key in keys {
            for (entry_key, entry_value) in &self.entries {
                if entry_key.eq_ignore_ascii_case(key) && !entry_value.trim().is_empty() {
                    return Some(entry_value);
                }
            }
        }
        None
    }
}

fn parse_ini(text: &str) -> Vec<IniSection> {
    let mut sections: Vec<IniSection> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{FEFF}').trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if let Some(end) = line.rfind(']') {
                sections.push(IniSection {
                    name: line[1..end].trim().to_string(),
                    entries: Vec::new(),
                });
                continue;
            }
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if sections.is_empty() {
            sections.push(IniSection::default());
        }
        let key = clean_value(key);
        if key.is_empty() {
            continue;
        }
        if let Some(section) = sections.last_mut() {
            section.entries.push((key, value.trim().to_string()));
        }
    }
    sections
}

/// Look up `keys` in the preferred sections first, then in any other
/// section whose name contains none of `exclude` (upper-case substrings).
/// Returns the cleaned, non-empty value.
fn ini_find(
    sections: &[IniSection],
    preferred: &[&str],
    keys: &[&str],
    exclude: &[&str],
) -> Option<String> {
    for section in sections {
        if preferred
            .iter()
            .any(|name| section.name.eq_ignore_ascii_case(name))
        {
            if let Some(value) = section.get(keys) {
                let cleaned = clean_value(value);
                if !cleaned.is_empty() {
                    return Some(cleaned);
                }
            }
        }
    }
    for section in sections {
        if preferred
            .iter()
            .any(|name| section.name.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let upper = section.name.to_ascii_uppercase();
        if exclude.iter().any(|bad| upper.contains(bad)) {
            continue;
        }
        if let Some(value) = section.get(keys) {
            let cleaned = clean_value(value);
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Xshell (.xsh, INI). Name/group come from the file system: the file stem
// is the session name, the sub-folder under Sessions is the group.
// ---------------------------------------------------------------------------

/// Parse one `.xsh` file's text. Returns at most one host; non-SSH
/// sessions (Telnet/Serial/…) and host-less files yield an empty vec.
pub(crate) fn parse_xshell_text(text: &str, name: &str, group: &str) -> Vec<ExternalImportedHost> {
    let sections = parse_ini(text);
    // [CONNECTION] Protocol=SSH / TELNET / SERIAL / …
    if let Some(protocol) = ini_find(&sections, &["CONNECTION"], &["Protocol"], &[]) {
        let protocol = protocol.to_ascii_lowercase();
        if !protocol.starts_with("ssh") && !protocol.starts_with("sftp") {
            return Vec::new();
        }
    }
    let Some(host) = ini_find(
        &sections,
        &["CONNECTION"],
        &["Host", "HostName", "Address"],
        &["FTP", "PROXY", "SERIAL"],
    ) else {
        return Vec::new();
    };
    let port = parse_port_str(
        ini_find(
            &sections,
            &["CONNECTION"],
            &["Port"],
            &["FTP", "PROXY", "SERIAL"],
        )
        .as_deref(),
    );
    let auth_sections = ["CONNECTION:AUTHENTICATION", "AUTHENTICATION"];
    let user = ini_find(
        &sections,
        &auth_sections,
        &["UserName", "User", "LoginName"],
        &["FTP", "PROXY"],
    )
    .unwrap_or_default();
    // Key reference only. `UserKey` is the name of a key in Xshell's own
    // key store as often as it is a path; it is passed through as-is for
    // the UI/user to resolve, never opened here.
    let identity_file = ini_find(
        &sections,
        &auth_sections,
        &[
            "PublicKeyFile",
            "PrivateKeyFile",
            "IdentityFile",
            "KeyFile",
            "UserKeyFile",
            "KeyPath",
            "UserKey",
        ],
        &["FTP", "PROXY"],
    );
    // The stored password is encrypted with a machine/user-bound scheme;
    // we never attempt to decrypt it, we only flag that one existed.
    let needs_password = ini_find(
        &sections,
        &auth_sections,
        &["Password", "Passphrase"],
        &["FTP", "PROXY"],
    )
    .is_some();
    make_host(
        name,
        &host,
        port,
        &user,
        identity_file,
        group,
        needs_password,
    )
    .into_iter()
    .collect()
}

// ---------------------------------------------------------------------------
// FinalShell (JSON). The `conn` folder holds one JSON file per connection
// and per folder; hosts reference folders by `parent_id`. Single files may
// hold one object, an array, or a wrapper object with a list inside.
// Field-name variants from other exporters are accepted best-effort.
// ---------------------------------------------------------------------------

/// One raw FinalShell JSON object plus the group implied by its folder.
struct FinalObject {
    value: serde_json::Value,
    fallback_group: String,
}

/// Parse one FinalShell JSON text (object, array, or wrapper).
pub(crate) fn parse_finalshell_text(
    text: &str,
    fallback_group: &str,
) -> Result<Vec<ExternalImportedHost>, String> {
    let objects = parse_finalshell_objects(text, fallback_group)?;
    Ok(finalshell_hosts(&objects))
}

fn parse_finalshell_objects(text: &str, fallback_group: &str) -> Result<Vec<FinalObject>, String> {
    let value: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{FEFF}'))
        .map_err(|e| format!("FinalShell JSON 解析失败：{e}"))?;
    let mut objects = Vec::new();
    collect_final_objects(&value, fallback_group, &mut objects, 0);
    Ok(objects)
}

/// Gather every object that looks like a connection or folder record,
/// descending into common container keys (`children`, `connections`, …)
/// and, for wrapper maps, into object values.
fn collect_final_objects(
    value: &serde_json::Value,
    fallback_group: &str,
    out: &mut Vec<FinalObject>,
    depth: usize,
) {
    if depth > 8 || out.len() >= MAX_FILES {
        return;
    }
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                collect_final_objects(item, fallback_group, out, depth + 1);
            }
        }
        serde_json::Value::Object(map) => {
            let looks_like_record = json_get(
                map,
                &[
                    "host",
                    "hostname",
                    "host_name",
                    "address",
                    "ip",
                    "name",
                    "id",
                    "parent_id",
                    "user_name",
                ],
            )
            .is_some();
            if looks_like_record {
                out.push(FinalObject {
                    value: value.clone(),
                    fallback_group: fallback_group.to_string(),
                });
            }
            let mut descended = false;
            for key in [
                "children",
                "connections",
                "data",
                "list",
                "items",
                "hosts",
                "sessions",
                "conn",
                "profiles",
            ] {
                if let Some(inner) = json_get(map, &[key]) {
                    if inner.is_array() || inner.is_object() {
                        descended = true;
                        collect_final_objects(inner, fallback_group, out, depth + 1);
                    }
                }
            }
            if !looks_like_record && !descended {
                // Wrapper map of id -> record.
                for inner in map.values() {
                    if inner.is_object() || inner.is_array() {
                        collect_final_objects(inner, fallback_group, out, depth + 1);
                    }
                }
            }
        }
        _ => {}
    }
}

fn json_get<'a>(
    map: &'a serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<&'a serde_json::Value> {
    for key in keys {
        for (entry_key, entry_value) in map {
            if entry_key.eq_ignore_ascii_case(key) {
                return Some(entry_value);
            }
        }
    }
    None
}

/// String-ish field: non-empty trimmed string, or a number rendered plain.
fn json_str(map: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<String> {
    match json_get(map, keys) {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn json_port(map: &serde_json::Map<String, serde_json::Value>) -> u16 {
    match json_get(map, &["port", "ssh_port", "server_port"]) {
        Some(serde_json::Value::Number(n)) => match n.as_u64() {
            Some(p) if (1..=65535).contains(&p) => p as u16,
            _ => 22,
        },
        Some(serde_json::Value::String(s)) => parse_port_str(Some(s)),
        _ => 22,
    }
}

/// True when a password-ish field holds a non-empty string. The value is
/// never read beyond this emptiness check.
fn json_has_password(map: &serde_json::Map<String, serde_json::Value>) -> bool {
    matches!(
        json_get(map, &["password", "passwd", "pass", "pwd"]),
        Some(serde_json::Value::String(s)) if !s.trim().is_empty()
    )
}

fn is_root_id(id: &str) -> bool {
    matches!(id.trim(), "" | "root" | "0" | "-1" | "null")
}

/// Heuristic: does this look like an opaque id (GUID / long hex) rather
/// than a human group name? Unresolved ids must not become group names.
fn looks_like_opaque_id(value: &str) -> bool {
    let value = value.trim();
    value.len() >= 24
        && value
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-' || c == '_')
}

fn finalshell_hosts(objects: &[FinalObject]) -> Vec<ExternalImportedHost> {
    // id -> folder name / parent id, for resolving `parent_id` chains.
    let mut id_name: HashMap<String, String> = HashMap::new();
    let mut id_parent: HashMap<String, String> = HashMap::new();
    for object in objects {
        let Some(map) = object.value.as_object() else {
            continue;
        };
        if let Some(id) = json_str(map, &["id", "_id", "uuid"]) {
            if let Some(name) = json_str(map, &["name", "title", "label"]) {
                id_name.entry(id.clone()).or_insert(name);
            }
            if let Some(parent) = json_str(map, &["parent_id", "parentid", "folder_id"]) {
                id_parent.entry(id).or_insert(parent);
            }
        }
    }
    let resolve_chain = |start: &str| -> Option<String> {
        let mut names: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut current = start.trim().to_string();
        while !is_root_id(&current) && seen.insert(current.clone()) && names.len() < 10 {
            match id_name.get(&current) {
                Some(name) => names.push(name.clone()),
                None => break,
            }
            match id_parent.get(&current) {
                Some(parent) => current = parent.clone(),
                None => break,
            }
        }
        if names.is_empty() {
            None
        } else {
            names.reverse();
            Some(names.join("/"))
        }
    };

    let mut hosts = Vec::new();
    for object in objects {
        let Some(map) = object.value.as_object() else {
            continue;
        };
        // Folder/group records have no host; they only fed the id map.
        let Some(host) = json_str(
            map,
            &[
                "host",
                "hostname",
                "host_name",
                "address",
                "ip",
                "server_host",
                "remote_host",
                "server",
            ],
        ) else {
            continue;
        };
        if let Some(protocol) = json_str(map, &["protocol"]) {
            let protocol = protocol.to_ascii_lowercase();
            if !protocol.starts_with("ssh") && !protocol.starts_with("sftp") {
                continue;
            }
        }
        if let Some(kind) = json_str(map, &["type", "conn_type", "connection_type"]) {
            let kind = kind.to_ascii_lowercase();
            if matches!(kind.as_str(), "folder" | "group" | "directory") {
                continue;
            }
        }
        let name = json_str(
            map,
            &["name", "title", "label", "session_name", "conn_name"],
        )
        .unwrap_or_default();
        let user = json_str(
            map,
            &[
                "user_name",
                "username",
                "user",
                "login_name",
                "login",
                "account",
            ],
        )
        .unwrap_or_default();
        // `secret_key_id` references FinalShell's own key store and is not
        // a path, so only path-shaped fields count as identity files.
        let identity_file = json_str(
            map,
            &[
                "identity_file",
                "identityfile",
                "private_key_file",
                "private_key_path",
                "key_file",
                "key_path",
                "keyfile",
                "secret_key_path",
            ],
        );
        let group =
            finalshell_group(map, &resolve_chain).unwrap_or_else(|| object.fallback_group.clone());
        if let Some(host) = make_host(
            &name,
            &host,
            json_port(map),
            &user,
            identity_file,
            &group,
            json_has_password(map),
        ) {
            hosts.push(host);
            if hosts.len() >= MAX_HOSTS {
                break;
            }
        }
    }
    hosts
}

/// Group for one FinalShell record: explicit group fields first (a string
/// name, an id resolvable via the folder map, or a `{name}`/`{id}`
/// object), then the `parent_id` chain.
fn finalshell_group(
    map: &serde_json::Map<String, serde_json::Value>,
    resolve_chain: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    if let Some(value) = json_get(
        map,
        &[
            "group_name",
            "group",
            "folder_name",
            "folder",
            "category",
            "parent_name",
        ],
    ) {
        match value {
            serde_json::Value::String(s) if !s.trim().is_empty() => {
                let s = s.trim();
                if let Some(resolved) = resolve_chain(s) {
                    return Some(resolved);
                }
                if !looks_like_opaque_id(s) && !is_root_id(s) {
                    return Some(s.to_string());
                }
            }
            serde_json::Value::Object(inner) => {
                if let Some(name) = json_str(inner, &["name", "title"]) {
                    return Some(name);
                }
                if let Some(id) = json_str(inner, &["id", "_id"]) {
                    if let Some(resolved) = resolve_chain(&id) {
                        return Some(resolved);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(parent_id) = json_str(map, &["parent_id", "parentid", "folder_id", "group_id"]) {
        if let Some(resolved) = resolve_chain(&parent_id) {
            return Some(resolved);
        }
    }
    // A bare `parent` that is not an id is most likely a folder name.
    if let Some(parent) = json_str(map, &["parent"]) {
        if let Some(resolved) = resolve_chain(&parent) {
            return Some(resolved);
        }
        if !looks_like_opaque_id(&parent) && !is_root_id(&parent) {
            return Some(parent);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// MobaXterm (.mxtsessions, INI). Each `[Bookmarks…]` section is a folder
// (`SubRep=` is its path) and each other entry is one session:
//   name=#<icon>#<type>%<host>%<port>%<user>%…
// where type 0 is SSH (1 = Telnet, 4 = RDP, …). Passwords live in
// MobaXterm's credential store, not in this file.
// ---------------------------------------------------------------------------

/// Parse a `.mxtsessions` text. Unparsable and non-SSH entries are skipped.
pub(crate) fn parse_mobaxterm_text(text: &str) -> Vec<ExternalImportedHost> {
    let mut hosts = Vec::new();
    for section in parse_ini(text) {
        let group = match section.get(&["SubRep"]) {
            Some(sub_rep) => clean_value(sub_rep).replace('\\', "/"),
            None => {
                let name = section.name.trim();
                if name.is_empty() || name.to_ascii_lowercase().starts_with("bookmarks") {
                    String::new()
                } else {
                    name.to_string()
                }
            }
        };
        for (name, value) in &section.entries {
            if name.eq_ignore_ascii_case("SubRep") || name.eq_ignore_ascii_case("ImgNum") {
                continue;
            }
            if let Some(host) = parse_moba_entry(name, value, &group) {
                hosts.push(host);
                if hosts.len() >= MAX_HOSTS {
                    return hosts;
                }
            }
        }
    }
    hosts
}

fn parse_moba_entry(name: &str, value: &str, group: &str) -> Option<ExternalImportedHost> {
    // Values may carry a leading command (`; logout #109#0%…`); the
    // session record itself starts at the first '#'.
    let value = value.trim();
    let start = value.find('#')?;
    let rest = &value[start + 1..];
    let settings_start = rest.find('#')? + 1;
    let fields: Vec<&str> = rest[settings_start..].split('%').collect();
    if fields.is_empty() {
        return None;
    }
    // `<type>%<host>%<port>%<user>` when the first field is a small type
    // code; tolerate records written without the type field.
    let (host, port_raw, user_raw, tail_start) = match fields[0].trim().parse::<u32>() {
        Ok(session_type) if fields[0].trim().len() <= 2 && fields.len() >= 2 => {
            if session_type != 0 {
                return None; // Telnet/RDP/VNC/… are not SSH hosts.
            }
            (fields[1], fields.get(2).copied(), fields.get(3).copied(), 4)
        }
        _ => (fields[0], fields.get(1).copied(), fields.get(2).copied(), 3),
    };
    let mut host = clean_value(host);
    let mut user = user_raw.map(clean_value).unwrap_or_default();
    if user == "<default>" || user == "<none>" {
        user.clear();
    }
    // Some bookmarks embed the login as user@host with an empty user field.
    if user.is_empty() {
        if let Some((embedded_user, embedded_host)) = host.rsplit_once('@') {
            if !embedded_user.is_empty() && !embedded_host.is_empty() {
                user = embedded_user.to_string();
                host = embedded_host.to_string();
            }
        }
    }
    // Best-effort private key path: scan the trailing fields for something
    // that looks like a key file. Only the path is kept, never read.
    let identity_file = fields.iter().skip(tail_start).find_map(|field| {
        let candidate = clean_value(field.split('#').next().unwrap_or(""));
        let lower = candidate.to_ascii_lowercase();
        let looks_like_key = lower.ends_with(".pem")
            || lower.ends_with(".ppk")
            || lower.ends_with(".key")
            || lower.ends_with(".pri")
            || lower.contains("/.ssh/")
            || lower.contains("\\.ssh\\")
            || lower
                .rsplit(['/', '\\'])
                .next()
                .is_some_and(|base| base.starts_with("id_"));
        if looks_like_key && !candidate.is_empty() {
            Some(candidate)
        } else {
            None
        }
    });
    make_host(
        name,
        &host,
        parse_port_str(port_raw),
        &user,
        identity_file,
        group,
        false,
    )
}

// ---------------------------------------------------------------------------
// PuTTY (.reg export). Sessions live under
//   [HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\<name>]
// with the name percent-encoded. PuTTY never stores passwords, so
// `needs_password` is always false here.
// ---------------------------------------------------------------------------

/// Parse a PuTTY `.reg` export text.
pub(crate) fn parse_putty_text(text: &str) -> Vec<ExternalImportedHost> {
    let mut hosts = Vec::new();
    for section in parse_ini(text) {
        let Some(host) = section.get(&["HostName", "Host"]) else {
            continue;
        };
        let host = clean_value(host);
        if host.is_empty() {
            continue;
        }
        if let Some(protocol) = section.get(&["Protocol"]) {
            if !clean_value(protocol).eq_ignore_ascii_case("ssh") {
                continue;
            }
        }
        let name = percent_decode(putty_session_name(&section.name));
        if name.eq_ignore_ascii_case("Default Settings") {
            continue;
        }
        let mut user = section
            .get(&["UserName", "User"])
            .map(clean_value)
            .unwrap_or_default();
        let mut host = host;
        if user.is_empty() {
            if let Some((embedded_user, embedded_host)) = host.rsplit_once('@') {
                if !embedded_user.is_empty() && !embedded_host.is_empty() {
                    user = embedded_user.to_string();
                    host = embedded_host.to_string();
                }
            }
        }
        let port = putty_port(section.get(&["PortNumber", "Port"]));
        let identity_file = section
            .get(&["PublicKeyFile", "PrivateKeyFile", "IdentityFile"])
            .map(clean_value);
        if let Some(host) = make_host(&name, &host, port, &user, identity_file, "", false) {
            hosts.push(host);
            if hosts.len() >= MAX_HOSTS {
                break;
            }
        }
    }
    hosts
}

/// Session name component of a registry section path: whatever follows
/// `Sessions\`, else the last path component.
fn putty_session_name(section_name: &str) -> &str {
    let lower = section_name.to_ascii_lowercase();
    if let Some(pos) = lower.rfind("sessions\\") {
        let name = &section_name[pos + "sessions\\".len()..];
        if !name.is_empty() {
            return name;
        }
    }
    section_name
        .rsplit('\\')
        .next()
        .unwrap_or(section_name)
        .trim()
}

/// `"PortNumber"=dword:00000016` is hexadecimal; a quoted/plain number is
/// decimal. Invalid values fall back to 22.
fn putty_port(raw: Option<&str>) -> u16 {
    let Some(raw) = raw else { return 22 };
    let raw = raw.trim();
    if raw.len() > 6 && raw[..6].eq_ignore_ascii_case("dword:") {
        return match u32::from_str_radix(raw[6..].trim(), 16) {
            Ok(p) if (1..=65535).contains(&p) => p as u16,
            _ => 22,
        };
    }
    parse_port_str(Some(&clean_value(raw)))
}

/// Percent-decode (`%20` etc.) as UTF-8, lossily. `+` stays literal:
/// PuTTY encodes spaces as `%20`, not `+`.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

// ---------------------------------------------------------------------------
// Tabby (config.yaml). No serde_yaml in the workspace, so this is a small
// YAML-subset reader: indentation maps/lists, quoted and plain scalars,
// flow maps/lists, block scalars, comments and anchors (ignored). That
// covers Tabby's own config writer output; exotic YAML degrades to
// skipped entries instead of errors.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Yaml {
    Scalar(String),
    List(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl Yaml {
    fn get(&self, key: &str) -> Option<&Yaml> {
        match self {
            Yaml::Map(entries) => entries
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_scalar(&self) -> Option<&str> {
        match self {
            Yaml::Scalar(s) if !s.trim().is_empty() => Some(s.trim()),
            _ => None,
        }
    }

    fn as_list(&self) -> &[Yaml] {
        match self {
            Yaml::List(items) => items,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone)]
struct YamlLine {
    indent: usize,
    content: String,
}

fn parse_yaml(text: &str) -> Yaml {
    let mut lines: Vec<YamlLine> = Vec::new();
    for raw in text.lines() {
        // Tabby writes spaces; expand tabs so hand-edited files still parse.
        let expanded = raw.replace('\t', "  ");
        let stripped = strip_yaml_comment(&expanded);
        let content = stripped.trim();
        if content.is_empty() || content == "---" || content == "..." {
            continue;
        }
        let indent = stripped.len() - stripped.trim_start().len();
        lines.push(YamlLine {
            indent,
            content: content.to_string(),
        });
    }
    if lines.is_empty() {
        return Yaml::Scalar(String::new());
    }
    let mut pos = 0;
    let indent = lines[0].indent;
    parse_yaml_block(&mut lines, &mut pos, indent, 0)
}

fn is_yaml_dash(content: &str) -> bool {
    content == "-" || content.starts_with("- ")
}

fn parse_yaml_block(
    lines: &mut Vec<YamlLine>,
    pos: &mut usize,
    indent: usize,
    depth: usize,
) -> Yaml {
    if *pos >= lines.len() || lines[*pos].indent < indent || depth > 32 {
        return Yaml::Scalar(String::new());
    }
    if is_yaml_dash(&lines[*pos].content) {
        let mut items = Vec::new();
        while *pos < lines.len()
            && lines[*pos].indent == indent
            && is_yaml_dash(&lines[*pos].content)
        {
            let content = lines[*pos].content.clone();
            let after_dash = &content[1..];
            let spaces = after_dash.len() - after_dash.trim_start().len();
            let rest = after_dash.trim();
            if rest.is_empty() {
                *pos += 1;
                if *pos < lines.len() && lines[*pos].indent > indent {
                    let nested_indent = lines[*pos].indent;
                    items.push(parse_yaml_block(lines, pos, nested_indent, depth + 1));
                } else {
                    items.push(Yaml::Scalar(String::new()));
                }
            } else {
                // Rewrite `- name: x` as a virtual line aligned with the
                // keys that follow it, then parse the item as a block.
                let virtual_indent = indent + 1 + spaces;
                lines[*pos] = YamlLine {
                    indent: virtual_indent,
                    content: rest.to_string(),
                };
                items.push(parse_yaml_block(lines, pos, virtual_indent, depth + 1));
            }
        }
        return Yaml::List(items);
    }
    if split_yaml_key(&lines[*pos].content).is_some() {
        let mut entries: Vec<(String, Yaml)> = Vec::new();
        while *pos < lines.len() && lines[*pos].indent == indent {
            let Some((key, value)) = split_yaml_key(&lines[*pos].content) else {
                break;
            };
            *pos += 1;
            let value = if value.is_empty() {
                if *pos < lines.len() && lines[*pos].indent > indent {
                    let nested_indent = lines[*pos].indent;
                    parse_yaml_block(lines, pos, nested_indent, depth + 1)
                } else if *pos < lines.len()
                    && lines[*pos].indent == indent
                    && is_yaml_dash(&lines[*pos].content)
                {
                    // YAML allows a block list at the key's own indent.
                    parse_yaml_block(lines, pos, indent, depth + 1)
                } else {
                    Yaml::Scalar(String::new())
                }
            } else if is_block_scalar_header(&value) {
                let folded = value.starts_with('>');
                let mut parts: Vec<String> = Vec::new();
                while *pos < lines.len() && lines[*pos].indent > indent {
                    parts.push(lines[*pos].content.clone());
                    *pos += 1;
                }
                Yaml::Scalar(parts.join(if folded { " " } else { "\n" }))
            } else {
                parse_yaml_flow_or_scalar(&value, depth + 1)
            };
            entries.push((key, value));
        }
        return Yaml::Map(entries);
    }
    // Plain scalar, absorbing deeper-indented continuation lines.
    let mut scalar = lines[*pos].content.clone();
    *pos += 1;
    while *pos < lines.len() && lines[*pos].indent > indent {
        scalar.push(' ');
        scalar.push_str(&lines[*pos].content);
        *pos += 1;
    }
    Yaml::Scalar(clean_yaml_scalar(&scalar))
}

fn is_block_scalar_header(value: &str) -> bool {
    let value = value.trim();
    (value.starts_with('|') || value.starts_with('>'))
        && value[1..]
            .chars()
            .all(|c| c == '+' || c == '-' || c.is_ascii_digit())
}

/// Split `key: value` / `key:` at the first colon that is followed by a
/// space or end-of-line, outside quotes and flow collections.
fn split_yaml_key(content: &str) -> Option<(String, String)> {
    let bytes = content.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut flow_depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'{' | b'[' if !in_single && !in_double => flow_depth += 1,
            b'}' | b']' if !in_single && !in_double => flow_depth -= 1,
            b':' if !in_single
                && !in_double
                && flow_depth == 0
                && (i + 1 == bytes.len() || bytes[i + 1] == b' ') =>
            {
                let key = clean_yaml_scalar(content[..i].trim());
                if key.is_empty() {
                    return None;
                }
                return Some((key, content[i + 1..].trim().to_string()));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Parse a flow map/list or plain scalar value.
fn parse_yaml_flow_or_scalar(raw: &str, depth: usize) -> Yaml {
    let raw = raw.trim();
    if depth > 32 {
        return Yaml::Scalar(String::new());
    }
    // Anchors (`&name value`) are dropped; aliases (`*name`) cannot be
    // resolved by this subset reader and become empty.
    let raw = if let Some(rest) = raw.strip_prefix('&') {
        match rest.split_once(char::is_whitespace) {
            Some((_, value)) => value.trim(),
            None => "",
        }
    } else if raw.starts_with('*') {
        ""
    } else {
        raw
    };
    if raw.starts_with('{') && raw.ends_with('}') && raw.len() >= 2 {
        let inner = &raw[1..raw.len() - 1];
        let mut entries = Vec::new();
        for part in split_yaml_top_level(inner) {
            if let Some((key, value)) = split_yaml_key(part.trim()) {
                entries.push((key, parse_yaml_flow_or_scalar(&value, depth + 1)));
            }
        }
        return Yaml::Map(entries);
    }
    if raw.starts_with('[') && raw.ends_with(']') && raw.len() >= 2 {
        let inner = &raw[1..raw.len() - 1];
        if inner.trim().is_empty() {
            return Yaml::List(Vec::new());
        }
        return Yaml::List(
            split_yaml_top_level(inner)
                .iter()
                .map(|part| parse_yaml_flow_or_scalar(part, depth + 1))
                .collect(),
        );
    }
    Yaml::Scalar(clean_yaml_scalar(raw))
}

/// Split on commas that are not inside quotes or nested flow collections.
fn split_yaml_top_level(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0i32;
    for c in raw.chars() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                current.push(c);
            }
            '"' if !in_single => {
                in_double = !in_double;
                current.push(c);
            }
            '{' | '[' if !in_single && !in_double => {
                depth += 1;
                current.push(c);
            }
            '}' | ']' if !in_single && !in_double => {
                depth -= 1;
                current.push(c);
            }
            ',' if !in_single && !in_double && depth == 0 => {
                parts.push(current.trim().to_string());
                current = String::new();
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

fn strip_yaml_comment(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => {
                // Skip escaped quotes inside double-quoted scalars.
                if i == 0 || bytes[i - 1] != b'\\' {
                    in_double = !in_double;
                }
            }
            b'#' if !in_single && !in_double && (i == 0 || bytes[i - 1] == b' ') => {
                return line[..i].trim_end().to_string();
            }
            _ => {}
        }
        i += 1;
    }
    line.to_string()
}

fn clean_yaml_scalar(raw: &str) -> String {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        return raw[1..raw.len() - 1].replace("''", "'");
    }
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some(next) => out.push(next),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    if matches!(raw, "null" | "Null" | "NULL" | "~") {
        return String::new();
    }
    raw.to_string()
}

/// Parse Tabby's `config.yaml`: `profiles` entries with `type: ssh`,
/// resolving `group` ids through the top-level `groups` list.
pub(crate) fn parse_tabby_text(text: &str) -> Vec<ExternalImportedHost> {
    let root = parse_yaml(text);
    // Tabby stores the group *id* on the profile and the name in `groups`.
    let mut group_names: HashMap<String, String> = HashMap::new();
    if let Some(groups) = root.get("groups") {
        for group in groups.as_list() {
            if let (Some(id), Some(name)) = (
                group.get("id").and_then(Yaml::as_scalar),
                group.get("name").and_then(Yaml::as_scalar),
            ) {
                group_names.insert(id.to_string(), name.to_string());
            }
        }
    }
    let profiles: &[Yaml] = match root.get("profiles") {
        Some(profiles) => profiles.as_list(),
        None => root.as_list(),
    };
    let mut hosts = Vec::new();
    for profile in profiles {
        if let Some(profile_type) = profile.get("type").and_then(Yaml::as_scalar) {
            if !profile_type.eq_ignore_ascii_case("ssh") {
                continue;
            }
        }
        let options = profile.get("options").unwrap_or(profile);
        let Some(host) = ["host", "hostname", "address"]
            .iter()
            .find_map(|key| options.get(key).and_then(Yaml::as_scalar))
        else {
            continue;
        };
        let name = profile
            .get("name")
            .or_else(|| profile.get("title"))
            .and_then(Yaml::as_scalar)
            .unwrap_or("");
        let port = parse_port_str(options.get("port").and_then(Yaml::as_scalar));
        let user = ["user", "username", "user_name"]
            .iter()
            .find_map(|key| options.get(key).and_then(Yaml::as_scalar))
            .unwrap_or("");
        let identity_file = tabby_identity_file(options);
        let group = tabby_group(profile, &group_names);
        // Tabby keeps passwords in its vault, not config.yaml; a profile
        // set to password auth (or a stray password field) still means
        // the user must supply the password after import.
        let needs_password = options.get("password").and_then(Yaml::as_scalar).is_some()
            || profile.get("password").and_then(Yaml::as_scalar).is_some()
            || options
                .get("auth")
                .and_then(Yaml::as_scalar)
                .is_some_and(|auth| auth.eq_ignore_ascii_case("password"));
        if let Some(host) = make_host(
            name,
            host,
            port,
            user,
            identity_file,
            &group,
            needs_password,
        ) {
            hosts.push(host);
            if hosts.len() >= MAX_HOSTS {
                break;
            }
        }
    }
    hosts
}

fn tabby_identity_file(options: &Yaml) -> Option<String> {
    // Tabby's field is `privateKeys: [path, …]`; take the first entry.
    if let Some(keys) = options.get("privateKeys") {
        if let Some(first) = keys.as_list().iter().find_map(Yaml::as_scalar) {
            return Some(first.to_string());
        }
        if let Some(single) = keys.as_scalar() {
            return Some(single.to_string());
        }
    }
    [
        "privateKey",
        "identityFile",
        "identity_file",
        "keyFile",
        "private_key",
    ]
    .iter()
    .find_map(|key| options.get(key).and_then(Yaml::as_scalar))
    .map(str::to_string)
}

fn tabby_group(profile: &Yaml, group_names: &HashMap<String, String>) -> String {
    let Some(group) = ["group", "groupId", "group_id"]
        .iter()
        .find_map(|key| profile.get(key))
    else {
        return String::new();
    };
    if let Some(name) = group.get("name").and_then(Yaml::as_scalar) {
        return name.to_string();
    }
    let raw = group
        .as_scalar()
        .or_else(|| group.get("id").and_then(Yaml::as_scalar));
    match raw {
        Some(raw) => group_names
            .get(raw)
            .cloned()
            .unwrap_or_else(|| raw.to_string()),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Tests. Samples are synthetic; no real credentials anywhere.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "rs-shell-import-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // ---- Xshell ----

    #[test]
    fn xshell_parses_ssh_session_with_password_flag() {
        let text = "\
[SessionInfo]
Version=7.1
[CONNECTION]
Protocol=SSH
Host=192.0.2.10
Port=2222
[CONNECTION:AUTHENTICATION]
UserName=alice
Password=ENCRYPTEDBLOB
PublicKeyFile=C:\\Users\\alice\\.ssh\\id_ed25519
";
        let hosts = parse_xshell_text(text, "web-server", "Production");
        assert_eq!(hosts.len(), 1);
        let host = &hosts[0];
        assert_eq!(host.name, "web-server");
        assert_eq!(host.host, "192.0.2.10");
        assert_eq!(host.port, 2222);
        assert_eq!(host.user, "alice");
        assert_eq!(
            host.identity_file.as_deref(),
            Some("C:\\Users\\alice\\.ssh\\id_ed25519")
        );
        assert_eq!(host.group, "Production");
        assert!(host.needs_password);
    }

    #[test]
    fn xshell_skips_non_ssh_hostless_and_garbage() {
        let telnet = "[CONNECTION]\nProtocol=TELNET\nHost=192.0.2.11\nPort=23\n";
        assert!(parse_xshell_text(telnet, "t", "").is_empty());
        let hostless = "[CONNECTION]\nProtocol=SSH\nHost=\nPort=22\n";
        assert!(parse_xshell_text(hostless, "h", "").is_empty());
        assert!(parse_xshell_text("not an ini file at all", "g", "").is_empty());
        assert!(parse_xshell_text("", "e", "").is_empty());
        // Key-only session: no stored password, invalid port falls back.
        let key_only = "\
[CONNECTION]
Protocol=SSH
Host=key.example.com
Port=bogus
[CONNECTION:AUTHENTICATION]
UserName=bob
Password=
UserKey=id_rsa
";
        let hosts = parse_xshell_text(key_only, "keybox", "");
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].port, 22);
        assert_eq!(hosts[0].identity_file.as_deref(), Some("id_rsa"));
        assert!(!hosts[0].needs_password);
    }

    #[test]
    fn xshell_directory_recursion_group_and_symlink_skip() {
        let root = temp_dir("xshell");
        let sessions = root.join("Sessions");
        fs::create_dir_all(sessions.join("prod")).unwrap();
        fs::write(
            sessions.join("prod").join("web.xsh"),
            "[CONNECTION]\nProtocol=SSH\nHost=192.0.2.12\n[CONNECTION:AUTHENTICATION]\nUserName=alice\n",
        )
        .unwrap();
        fs::write(
            sessions.join("top.xsh"),
            "[CONNECTION]\nProtocol=SSH\nHost=top.example.com\nPort=2200\n",
        )
        .unwrap();
        fs::write(sessions.join("notes.txt"), "Host=ignored.example.com").unwrap();
        #[cfg(unix)]
        {
            let outside = root.join("outside.xsh");
            fs::write(
                &outside,
                "[CONNECTION]\nProtocol=SSH\nHost=outside.example.com\n",
            )
            .unwrap();
            std::os::unix::fs::symlink(&outside, sessions.join("linked.xsh")).unwrap();
            std::os::unix::fs::symlink(&root, sessions.join("loop")).unwrap();
        }
        let hosts = parse_external_import(ImportSourceKind::Xshell, &sessions).unwrap();
        assert_eq!(hosts.len(), 2);
        assert!(hosts.iter().all(|h| h.host != "outside.example.com"));
        let web = hosts.iter().find(|h| h.name == "web").unwrap();
        assert_eq!(web.group, "prod");
        assert_eq!(web.user, "alice");
        assert!(!web.needs_password);
        let top = hosts.iter().find(|h| h.name == "top").unwrap();
        assert_eq!(top.group, "");
        assert_eq!(top.port, 2200);
        // Single file form.
        let single = parse_external_import(
            ImportSourceKind::Xshell,
            &sessions.join("prod").join("web.xsh"),
        )
        .unwrap();
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].name, "web");
        let _ = fs::remove_dir_all(&root);
    }

    // ---- FinalShell ----

    #[test]
    fn finalshell_array_with_folder_parent_id() {
        let text = r#"[
            {"id":"folder1","name":"Production","parent_id":"root"},
            {"id":"h1","name":"web","host":"192.0.2.20","port":2200,
             "user_name":"bob","password":"ciphertext","parent_id":"folder1"},
            {"id":"h2","name":"db","host":"db.example.com","port":"22",
             "user":"carol","parent_id":"folder1"}
        ]"#;
        let hosts = parse_finalshell_text(text, "").unwrap();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].name, "web");
        assert_eq!(hosts[0].group, "Production");
        assert_eq!(hosts[0].port, 2200);
        assert_eq!(hosts[0].user, "bob");
        assert!(hosts[0].needs_password);
        assert_eq!(hosts[1].group, "Production");
        assert!(!hosts[1].needs_password);
    }

    #[test]
    fn finalshell_single_object_variants_and_invalid_json() {
        // Wrapper object + field-name variants + explicit group name.
        let text = r#"{"connections":[
            {"name":"ops-box","hostname":"ops.example.com","port":"2222",
             "username":"dave","group":"Ops","key_file":"/home/dave/.ssh/id_ed25519",
             "password":""}
        ]}"#;
        let hosts = parse_finalshell_text(text, "").unwrap();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].host, "ops.example.com");
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(hosts[0].user, "dave");
        assert_eq!(hosts[0].group, "Ops");
        assert_eq!(
            hosts[0].identity_file.as_deref(),
            Some("/home/dave/.ssh/id_ed25519")
        );
        assert!(!hosts[0].needs_password);
        // Bare single object.
        let single = r#"{"name":"solo","host":"solo.example.com","user_name":"erin"}"#;
        let hosts = parse_finalshell_text(single, "Fallback").unwrap();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].group, "Fallback");
        assert_eq!(hosts[0].port, 22);
        // Abnormal input.
        assert!(parse_finalshell_text("{not json", "").is_err());
        assert!(parse_finalshell_text("[]", "").unwrap().is_empty());
        assert!(parse_finalshell_text("{}", "").unwrap().is_empty());
        assert!(parse_finalshell_text(r#"[{"name":"folder only"}]"#, "")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn finalshell_directory_resolves_folder_files() {
        let root = temp_dir("finalshell");
        let conn = root.join("conn");
        fs::create_dir_all(&conn).unwrap();
        fs::write(
            conn.join("folder.json"),
            r#"{"id":"f1","name":"Ops","parent_id":"root"}"#,
        )
        .unwrap();
        fs::write(
            conn.join("host.json"),
            r#"{"id":"h1","name":"jump","host":"jump.example.com","port":22,
                "user_name":"frank","password":"ciphertext","parent_id":"f1"}"#,
        )
        .unwrap();
        // A broken sibling file must not sink the whole import.
        fs::write(conn.join("broken.json"), "{oops").unwrap();
        let hosts = parse_external_import(ImportSourceKind::FinalShell, &conn).unwrap();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].group, "Ops");
        assert!(hosts[0].needs_password);
        let _ = fs::remove_dir_all(&root);
    }

    // ---- MobaXterm ----

    #[test]
    fn mobaxterm_parses_bookmarks_groups_and_skips_non_ssh() {
        let text = "\
[Bookmarks]
SubRep=
ImgNum=42
root-server=#109#0%192.0.2.30%22%root%%-1%-1%%%%%0%0%0
telnet-box=#98#1%192.0.2.31%23%%%
rdp-box=#91#4%192.0.2.32%3389%admin%
[Bookmarks_1]
SubRep=Production\\Web
ImgNum=41
inline=#109#0%dave@192.0.2.33%2222%%0%0%0
defaulted=#109#0%192.0.2.34%notaport%<default>%%0
";
        let hosts = parse_mobaxterm_text(text);
        assert_eq!(hosts.len(), 3);
        assert_eq!(hosts[0].name, "root-server");
        assert_eq!(hosts[0].group, "");
        assert_eq!(hosts[0].user, "root");
        assert!(!hosts[0].needs_password);
        assert_eq!(hosts[1].name, "inline");
        assert_eq!(hosts[1].host, "192.0.2.33");
        assert_eq!(hosts[1].user, "dave");
        assert_eq!(hosts[1].port, 2222);
        assert_eq!(hosts[1].group, "Production/Web");
        assert_eq!(hosts[2].port, 22);
        assert_eq!(hosts[2].user, "");
    }

    #[test]
    fn mobaxterm_garbage_empty_and_host_cap() {
        assert!(parse_mobaxterm_text("").is_empty());
        assert!(parse_mobaxterm_text("[Bookmarks]\nSubRep=\nImgNum=42\n").is_empty());
        let broken = "[Bookmarks]\nbroken=not-a-session\nnohost=#109#0%%22%root%\n";
        assert!(parse_mobaxterm_text(broken).is_empty());
        // Result is capped at MAX_HOSTS.
        let mut text = String::from("[Bookmarks]\nSubRep=\nImgNum=42\n");
        for i in 0..(MAX_HOSTS + 500) {
            text.push_str(&format!("h{i}=#109#0%host{i}.example.com%22%root%\n"));
        }
        assert_eq!(parse_mobaxterm_text(&text).len(), MAX_HOSTS);
    }

    // ---- PuTTY ----

    #[test]
    fn putty_parses_reg_export() {
        let text = r#"Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\My%20Server]
"HostName"="192.0.2.40"
"PortNumber"=dword:000008ae
"UserName"="erin"
"PublicKeyFile"="C:\\Users\\erin\\.ssh\\id.ppk"
"Protocol"="ssh"
"#;
        let hosts = parse_putty_text(text);
        assert_eq!(hosts.len(), 1);
        let host = &hosts[0];
        assert_eq!(host.name, "My Server");
        assert_eq!(host.host, "192.0.2.40");
        assert_eq!(host.port, 2222);
        assert_eq!(host.user, "erin");
        assert_eq!(
            host.identity_file.as_deref(),
            Some("C:\\Users\\erin\\.ssh\\id.ppk")
        );
        assert!(!host.needs_password);
    }

    #[test]
    fn putty_skips_non_ssh_defaults_and_garbage() {
        let text = r#"Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\telnet-box]
"HostName"="192.0.2.41"
"Protocol"="telnet"

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Default%20Settings]
"HostName"="defaults.example.com"

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\no-host]
"UserName"="nobody"
"#;
        assert!(parse_putty_text(text).is_empty());
        assert!(parse_putty_text("").is_empty());
        assert!(parse_putty_text("random text\nwith no sections").is_empty());
    }

    #[test]
    fn putty_utf16_reg_file_via_top_level() {
        let root = temp_dir("putty");
        let text = "Windows Registry Editor Version 5.00\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\utf16-box]\r\n\
            \"HostName\"=\"utf16.example.com\"\r\n\
            \"PortNumber\"=dword:00000016\r\n\
            \"UserName\"=\"frank\"\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let file = root.join("putty.reg");
        fs::write(&file, bytes).unwrap();
        let hosts = parse_external_import(ImportSourceKind::Putty, &file).unwrap();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].name, "utf16-box");
        assert_eq!(hosts[0].port, 22);
        assert!(!hosts[0].needs_password);
        let _ = fs::remove_dir_all(&root);
    }

    // ---- Tabby ----

    #[test]
    fn tabby_parses_ssh_profiles_and_groups() {
        let text = "\
version: 3
groups:
  - id: grp-prod
    name: Production
profiles:
  - name: web-1
    type: ssh
    group: grp-prod
    options:
      host: 192.0.2.50
      port: 2201
      user: frank
      auth: privateKey
      privateKeys:
        - /home/frank/.ssh/id_ed25519
  - name: db-1
    type: ssh
    group: Staging
    options:
      host: db.example.com
      user: grace
      auth: password
  - name: local
    type: local
    options:
      command: /bin/bash
  - name: serial-thing
    type: serial
    options:
      host: should-skip.example.com
";
        let hosts = parse_tabby_text(text);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].name, "web-1");
        assert_eq!(hosts[0].group, "Production");
        assert_eq!(hosts[0].port, 2201);
        assert_eq!(
            hosts[0].identity_file.as_deref(),
            Some("/home/frank/.ssh/id_ed25519")
        );
        assert!(!hosts[0].needs_password);
        assert_eq!(hosts[1].name, "db-1");
        assert_eq!(hosts[1].group, "Staging");
        assert_eq!(hosts[1].port, 22);
        assert!(hosts[1].needs_password);
    }

    #[test]
    fn tabby_flow_style_and_garbage() {
        let flow = "profiles: [{name: flow, type: ssh, options: \
                    {host: flow.example.com, port: 2222, user: heidi}}]\n";
        let hosts = parse_tabby_text(flow);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].host, "flow.example.com");
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(hosts[0].user, "heidi");
        assert!(!hosts[0].needs_password);
        assert!(parse_tabby_text("").is_empty());
        assert!(parse_tabby_text("profiles: []\n").is_empty());
        assert!(parse_tabby_text("::: not yaml [[[\n").is_empty());
        assert!(parse_tabby_text("profiles:\n  - name: no-host\n    type: ssh\n").is_empty());
    }

    // ---- Top-level errors and limits ----

    #[test]
    fn top_level_errors_are_readable() {
        let missing = Path::new("/nonexistent/rs-shell-import-test");
        let err = parse_external_import(ImportSourceKind::Tabby, missing).unwrap_err();
        assert!(err.contains("无法访问"), "{err}");

        let root = temp_dir("errors");
        let empty = root.join("config.yaml");
        fs::write(&empty, "profiles: []\n").unwrap();
        let err = parse_external_import(ImportSourceKind::Tabby, &empty).unwrap_err();
        assert!(err.contains("未找到可导入"), "{err}");

        let oversized = root.join("big.xsh");
        fs::write(&oversized, vec![b'a'; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        let err = parse_external_import(ImportSourceKind::Xshell, &oversized).unwrap_err();
        assert!(err.contains("过大"), "{err}");

        let empty_dir = root.join("empty-sessions");
        fs::create_dir_all(&empty_dir).unwrap();
        let err = parse_external_import(ImportSourceKind::Xshell, &empty_dir).unwrap_err();
        assert!(err.contains("未找到"), "{err}");
        let _ = fs::remove_dir_all(&root);
    }
}
