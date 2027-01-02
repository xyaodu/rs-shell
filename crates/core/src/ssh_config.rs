//! Import hosts from an OpenSSH client config (`~/.ssh/config`) text.
//!
//! This is a pure text parser: it never reads the filesystem, never follows
//! `Include`, and never loads private key material. `identity_file` is only
//! a path reference for the caller to use (or ignore) later.
//!
//! ## Semantics (deliberate simplifications of OpenSSH)
//!
//! * `Host` lines may list several aliases; each concrete alias becomes one
//!   [`ImportedHost`]. Patterns containing `*` or `?` are not hosts.
//! * A block whose patterns are all wildcards (e.g. `Host *`,
//!   `Host *.internal`), and the global preamble before the first `Host`,
//!   act as *defaults*: a concrete host inherits fields it does not set
//!   itself from matching wildcard blocks. Unlike OpenSSH's strict
//!   first-obtained-value rule across all blocks, a concrete `Host` block
//!   always wins over a wildcard block regardless of file order, so
//!   `Host *` works as defaults whether it appears first or last.
//! * When the same alias appears in several concrete `Host` blocks, the
//!   blocks are merged field by field and the *first* value obtained wins
//!   (this part matches OpenSSH). The same first-wins rule applies among
//!   matching wildcard blocks. Only the first `IdentityFile` is kept,
//!   even though OpenSSH would accumulate several.
//! * A negated pattern (`Host !bad *`) excludes matching aliases from that
//!   block entirely.
//! * `Match` blocks are skipped: their fields never apply to imported
//!   hosts. `Include` lines are ignored (not followed) so importing can
//!   never pull in files the user did not explicitly choose.
//! * Keywords are case-insensitive and may be separated from the value by
//!   whitespace, `=`, or both (`Port 22`, `Port=22`, `Port = 22`).
//!   `#` at the start of a line or preceded by whitespace starts a comment.
//! * Defaults when nothing sets a field: `host_name` is the alias itself,
//!   `user` is empty (caller decides), `port` is 22, `group` is empty
//!   (caller assigns an import group). An unparsable or out-of-range
//!   `Port` is ignored, falling back to an inherited value or 22.
//!   `ProxyJump none` means no jump host.
//! * `~` and `~/...` in `IdentityFile` are expanded against the home
//!   directory. `~user/...` and `%`-tokens are left untouched.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// One concrete host imported from an OpenSSH config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedHost {
    /// The `Host` alias as written (first spelling wins for duplicates).
    pub alias: String,
    /// `HostName`, or the alias itself when unset.
    pub host_name: String,
    /// `User`, or empty when unset.
    pub user: String,
    /// `Port`, defaulting to 22.
    pub port: u16,
    /// `IdentityFile` path (only a reference; key material is never read).
    pub identity_file: Option<String>,
    /// `ProxyJump` value, verbatim (may itself be an alias or `user@host`).
    pub proxy_jump: Option<String>,
    /// Import group; always empty from the parser, assigned by the caller.
    pub group: String,
}

/// Fields one block can contribute; `None` means "not set here".
#[derive(Debug, Default, Clone)]
struct BlockFields {
    host_name: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    identity_file: Option<String>,
    /// Outer `None` = unset; `Some(None)` = explicit `ProxyJump none`,
    /// which must override a wildcard default; `Some(Some(..))` = value.
    proxy_jump: Option<Option<String>>,
}

impl BlockFields {
    /// First value obtained wins, per field.
    fn absorb(&mut self, other: &BlockFields) {
        if self.host_name.is_none() {
            self.host_name = other.host_name.clone();
        }
        if self.user.is_none() {
            self.user = other.user.clone();
        }
        if self.port.is_none() {
            self.port = other.port;
        }
        if self.identity_file.is_none() {
            self.identity_file = other.identity_file.clone();
        }
        if self.proxy_jump.is_none() {
            self.proxy_jump = other.proxy_jump.clone();
        }
    }
}

/// One `Host` block (or the global preamble, with no patterns).
#[derive(Debug)]
struct Block {
    /// Patterns as written; empty for the global preamble.
    patterns: Vec<String>,
    fields: BlockFields,
    /// `Match` blocks and pattern-less `Host` lines: fields are dropped.
    discarded: bool,
}

impl Block {
    fn global() -> Self {
        Self {
            patterns: Vec::new(),
            fields: BlockFields::default(),
            discarded: false,
        }
    }
}

/// Parse OpenSSH config text, expanding `~` in `IdentityFile` against the
/// current user's home directory when one can be determined.
pub fn parse_ssh_config(text: &str) -> Vec<ImportedHost> {
    match dirs::home_dir() {
        Some(home) => parse_ssh_config_with_home(text, &home),
        None => parse_inner(text, None),
    }
}

/// Parse OpenSSH config text, expanding `~` / `~/...` in `IdentityFile`
/// against `home`.
pub fn parse_ssh_config_with_home(text: &str, home: &Path) -> Vec<ImportedHost> {
    parse_inner(text, Some(home))
}

fn parse_inner(text: &str, home: Option<&Path>) -> Vec<ImportedHost> {
    let blocks = parse_blocks(text);

    // Concrete aliases in order of first appearance. Alias matching is
    // case-insensitive (as in OpenSSH); the first spelling is kept.
    let mut aliases: Vec<String> = Vec::new();
    for block in &blocks {
        if block.discarded {
            continue;
        }
        for pattern in &block.patterns {
            if is_concrete(pattern) && !aliases.iter().any(|a| a.eq_ignore_ascii_case(pattern)) {
                aliases.push(pattern.clone());
            }
        }
    }

    aliases
        .into_iter()
        .map(|alias| {
            // Concrete blocks for this alias outrank wildcard/default
            // blocks; within each tier, file order and first-wins apply.
            let mut merged = BlockFields::default();
            for block in &blocks {
                if block.applies_concretely_to(&alias) {
                    merged.absorb(&block.fields);
                }
            }
            for block in &blocks {
                if block.applies_as_default_to(&alias) {
                    merged.absorb(&block.fields);
                }
            }

            ImportedHost {
                host_name: merged.host_name.unwrap_or_else(|| alias.clone()),
                user: merged.user.unwrap_or_default(),
                port: merged.port.unwrap_or(22),
                identity_file: merged.identity_file.map(|path| expand_home(&path, home)),
                proxy_jump: merged.proxy_jump.flatten(),
                group: String::new(),
                alias,
            }
        })
        .collect()
}

impl Block {
    /// True when this block names `alias` as a concrete pattern and no
    /// negated pattern excludes it.
    fn applies_concretely_to(&self, alias: &str) -> bool {
        !self.discarded
            && !self.is_excluded(alias)
            && self
                .patterns
                .iter()
                .any(|p| is_concrete(p) && p.eq_ignore_ascii_case(alias))
    }

    /// True when this block supplies defaults for `alias`: the global
    /// preamble, or a wildcard pattern matching the alias.
    fn applies_as_default_to(&self, alias: &str) -> bool {
        if self.discarded || self.is_excluded(alias) {
            return false;
        }
        if self.patterns.is_empty() {
            return true; // global preamble
        }
        // A block that names this alias concretely was already applied in
        // the concrete tier; do not apply it twice.
        if self
            .patterns
            .iter()
            .any(|p| is_concrete(p) && p.eq_ignore_ascii_case(alias))
        {
            return false;
        }
        self.patterns
            .iter()
            .any(|p| !p.starts_with('!') && is_wildcard(p) && glob_match(p, alias))
    }

    fn is_excluded(&self, alias: &str) -> bool {
        self.patterns.iter().any(|p| {
            p.strip_prefix('!')
                .is_some_and(|neg| glob_match(neg, alias))
        })
    }
}

/// A pattern that names one host: no wildcards, not a negation.
fn is_concrete(pattern: &str) -> bool {
    !pattern.starts_with('!') && !is_wildcard(pattern)
}

fn is_wildcard(pattern: &str) -> bool {
    pattern.contains('*') || pattern.contains('?')
}

/// Case-insensitive glob match supporting `*` (any run) and `?` (one char).
fn glob_match(pattern: &str, value: &str) -> bool {
    let pat: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let val: Vec<char> = value.chars().flat_map(char::to_lowercase).collect();
    // Classic two-pointer match with backtracking on the last `*`.
    let (mut p, mut v) = (0usize, 0usize);
    let (mut star, mut retry) = (usize::MAX, 0usize);
    while v < val.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == val[v]) {
            p += 1;
            v += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star = p;
            retry = v;
            p += 1;
        } else if star != usize::MAX {
            p = star + 1;
            retry += 1;
            v = retry;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == '*' {
        p += 1;
    }
    p == pat.len()
}

fn parse_blocks(text: &str) -> Vec<Block> {
    let mut blocks = vec![Block::global()];
    for raw_line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
        let line = strip_comment(raw_line);
        let Some((keyword, value)) = split_keyword(line) else {
            continue;
        };
        match keyword.to_ascii_lowercase().as_str() {
            "host" => {
                let patterns: Vec<String> = value.split_whitespace().map(str::to_string).collect();
                blocks.push(Block {
                    discarded: patterns.is_empty(),
                    patterns,
                    fields: BlockFields::default(),
                });
            }
            "match" => blocks.push(Block {
                patterns: Vec::new(),
                fields: BlockFields::default(),
                discarded: true,
            }),
            // Deliberately not followed: importing must not silently pull
            // in files the user did not choose.
            "include" => {}
            "hostname" => set_first_token(&mut current(&mut blocks).fields.host_name, value),
            "user" => set_first_token(&mut current(&mut blocks).fields.user, value),
            "port" => {
                let fields = &mut current(&mut blocks).fields;
                if fields.port.is_none() {
                    fields.port = first_token(value)
                        .and_then(|token| token.parse::<u16>().ok())
                        .filter(|port| *port != 0);
                }
            }
            "identityfile" => set_first(&mut current(&mut blocks).fields.identity_file, value),
            "proxyjump" => {
                let fields = &mut current(&mut blocks).fields;
                if fields.proxy_jump.is_none() {
                    if let Some(token) = first_token(value) {
                        fields.proxy_jump =
                            Some((!token.eq_ignore_ascii_case("none")).then(|| token.to_string()));
                    }
                }
            }
            _ => {} // Unknown/unsupported keywords are ignored.
        }
    }
    blocks
}

fn current(blocks: &mut [Block]) -> &mut Block {
    blocks.last_mut().expect("global block always present")
}

/// Set a field if unset (first value wins), keeping the whole value.
/// Used for `IdentityFile`, whose path may contain spaces; surrounding
/// quotes are removed.
fn set_first(slot: &mut Option<String>, value: &str) {
    if slot.is_none() {
        let value = unquote(value.trim());
        if !value.is_empty() {
            *slot = Some(value.to_string());
        }
    }
}

/// Set a single-token field (`HostName`, `User`) if unset.
fn set_first_token(slot: &mut Option<String>, value: &str) {
    if slot.is_none() {
        if let Some(token) = first_token(value) {
            *slot = Some(unquote(token).to_string());
        }
    }
}

fn first_token(value: &str) -> Option<&str> {
    value.split_whitespace().next()
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value)
}

/// Split `Keyword value`, `Keyword=value`, and `Keyword = value` lines.
/// Returns `None` for blank or keyword-less lines.
fn split_keyword(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let keyword_len = line
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(line.len());
    if keyword_len == 0 {
        return None;
    }
    let (keyword, rest) = line.split_at(keyword_len);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((keyword, rest.trim()))
}

/// Remove a trailing comment: `#` at line start or after whitespace,
/// ignoring `#` inside double quotes.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'"' => in_quotes = !in_quotes,
            b'#' if !in_quotes && (i == 0 || bytes[i - 1].is_ascii_whitespace()) => {
                return &line[..i];
            }
            _ => {}
        }
    }
    line
}

/// Expand `~` and `~/...` (also `~\...` on Windows-style paths) against
/// `home`. `~user/...` and paths without a known home are left as-is.
fn expand_home(path: &str, home: Option<&Path>) -> String {
    let Some(home) = home else {
        return path.to_string();
    };
    if path == "~" {
        return home.to_string_lossy().into_owned();
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        // Join with '/' explicitly: PathBuf::join would insert '\\' on
        // Windows, making the expanded path platform-dependent (and
        // mixed-separator when home itself uses '/'). '/' is accepted
        // by Windows APIs and keeps the stored path stable everywhere.
        let home = home.to_string_lossy();
        return format!("{}/{}", home.trim_end_matches(['/', '\\']), rest);
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn home() -> PathBuf {
        PathBuf::from("/home/tester")
    }

    fn parse(text: &str) -> Vec<ImportedHost> {
        parse_ssh_config_with_home(text, &home())
    }

    #[test]
    fn basic_host_with_all_fields() {
        let hosts = parse(
            "\
Host web
    HostName example.com
    User alice
    Port 2222
    IdentityFile ~/.ssh/id_web
    ProxyJump bastion
",
        );
        assert_eq!(hosts.len(), 1);
        let host = &hosts[0];
        assert_eq!(host.alias, "web");
        assert_eq!(host.host_name, "example.com");
        assert_eq!(host.user, "alice");
        assert_eq!(host.port, 2222);
        assert_eq!(
            host.identity_file.as_deref(),
            Some("/home/tester/.ssh/id_web")
        );
        assert_eq!(host.proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(host.group, "");
    }

    #[test]
    fn defaults_when_fields_unset() {
        let hosts = parse("Host db.internal\n");
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].host_name, "db.internal");
        assert_eq!(hosts[0].user, "");
        assert_eq!(hosts[0].port, 22);
        assert_eq!(hosts[0].identity_file, None);
        assert_eq!(hosts[0].proxy_jump, None);
    }

    #[test]
    fn multiple_aliases_share_block_fields() {
        let hosts = parse(
            "\
Host web web-alias
    HostName example.com
    User alice
",
        );
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "web");
        assert_eq!(hosts[1].alias, "web-alias");
        assert!(hosts.iter().all(|h| h.host_name == "example.com"));
        assert!(hosts.iter().all(|h| h.user == "alice"));
    }

    #[test]
    fn wildcard_block_supplies_defaults_specific_wins() {
        // `Host *` first: still only defaults, concrete values win.
        let hosts = parse(
            "\
Host *
    User default-user
    Port 2200
    IdentityFile ~/.ssh/id_default

Host web
    HostName example.com
    User alice
",
        );
        assert_eq!(hosts.len(), 1, "wildcard block is not a host");
        assert_eq!(hosts[0].user, "alice");
        assert_eq!(hosts[0].port, 2200);
        assert_eq!(
            hosts[0].identity_file.as_deref(),
            Some("/home/tester/.ssh/id_default")
        );
    }

    #[test]
    fn scoped_wildcard_only_applies_to_matching_aliases() {
        let hosts = parse(
            "\
Host *.internal
    User ops
    ProxyJump bastion

Host db.internal
Host public.example.com
",
        );
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].user, "ops");
        assert_eq!(hosts[0].proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(hosts[1].user, "");
        assert_eq!(hosts[1].proxy_jump, None);
    }

    #[test]
    fn global_preamble_supplies_defaults() {
        let hosts = parse(
            "\
User global-user
Port 2022

Host web
    HostName example.com
",
        );
        assert_eq!(hosts[0].user, "global-user");
        assert_eq!(hosts[0].port, 2022);
    }

    #[test]
    fn keywords_case_insensitive_equals_and_comments() {
        let hosts = parse(
            "\
# leading comment
HOST web   # trailing comment
    hostname=example.com
    USER = alice
    PoRt=2222
    identityfile ~/.ssh/id#not-a-comment
    ProxyJump = user@jump.example.com
",
        );
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].host_name, "example.com");
        assert_eq!(hosts[0].user, "alice");
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(
            hosts[0].identity_file.as_deref(),
            Some("/home/tester/.ssh/id#not-a-comment")
        );
        assert_eq!(
            hosts[0].proxy_jump.as_deref(),
            Some("user@jump.example.com")
        );
    }

    #[test]
    fn include_is_ignored_and_not_followed() {
        let hosts = parse(
            "\
Include ~/.ssh/config.d/*
Include /etc/ssh/ssh_config.d/*.conf

Host web
    HostName example.com
",
        );
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].alias, "web");
    }

    #[test]
    fn duplicate_alias_merges_first_value_wins() {
        let hosts = parse(
            "\
Host web
    HostName first.example.com
    User alice

Host other
    HostName other.example.com

Host web
    HostName second.example.com
    Port 2222
    IdentityFile ~/.ssh/id_web
",
        );
        assert_eq!(hosts.len(), 2);
        let web = &hosts[0];
        assert_eq!(web.alias, "web");
        assert_eq!(web.host_name, "first.example.com", "first wins");
        assert_eq!(web.user, "alice");
        assert_eq!(web.port, 2222, "later block fills unset fields");
        assert_eq!(
            web.identity_file.as_deref(),
            Some("/home/tester/.ssh/id_web")
        );
        assert_eq!(hosts[1].alias, "other");
    }

    #[test]
    fn tilde_expansion_variants() {
        let hosts = parse(
            "\
Host a
    IdentityFile ~
Host b
    IdentityFile ~other/.ssh/id
Host c
    IdentityFile /abs/path/id
Host d
    IdentityFile relative/id
",
        );
        assert_eq!(hosts[0].identity_file.as_deref(), Some("/home/tester"));
        assert_eq!(
            hosts[1].identity_file.as_deref(),
            Some("~other/.ssh/id"),
            "~user is left untouched"
        );
        assert_eq!(hosts[2].identity_file.as_deref(), Some("/abs/path/id"));
        assert_eq!(hosts[3].identity_file.as_deref(), Some("relative/id"));
    }

    #[test]
    fn quoted_identity_file_with_spaces() {
        let hosts = parse("Host web\n    IdentityFile \"~/.ssh/my key\"\n");
        assert_eq!(
            hosts[0].identity_file.as_deref(),
            Some("/home/tester/.ssh/my key")
        );
    }

    #[test]
    fn proxy_jump_none_and_invalid_port_fall_back() {
        let hosts = parse(
            "\
Host *
    Port 2200
    ProxyJump bastion

Host web
    Port not-a-port
    ProxyJump none

Host db
    Port 99999
",
        );
        // Invalid Port is ignored, so the wildcard default applies.
        assert_eq!(hosts[0].port, 2200);
        // `ProxyJump none` in the concrete block explicitly overrides
        // the wildcard default.
        assert_eq!(hosts[0].proxy_jump, None);
        assert_eq!(hosts[1].proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(hosts[1].port, 2200);
    }

    #[test]
    fn match_block_fields_do_not_apply() {
        let hosts = parse(
            "\
Host web
    HostName example.com

Match user alice
    User mallory
    Port 6666

Host db
    HostName db.example.com
",
        );
        assert_eq!(hosts.len(), 2);
        assert!(hosts.iter().all(|h| h.user.is_empty() && h.port == 22));
    }

    #[test]
    fn negated_pattern_excludes_from_defaults() {
        let hosts = parse(
            "\
Host !secret *.internal
    User ops

Host db.internal
Host secret
    HostName secret.example.com
",
        );
        assert_eq!(hosts[0].user, "ops");
        assert_eq!(hosts[1].user, "");
    }

    #[test]
    fn unknown_keywords_and_empty_input() {
        assert!(parse("").is_empty());
        assert!(parse("# only a comment\n\n").is_empty());
        let hosts = parse(
            "\
Host web
    ForwardAgent yes
    ServerAliveInterval 60
    HostName example.com
",
        );
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].host_name, "example.com");
    }

    #[test]
    fn question_mark_wildcard_is_not_a_host() {
        let hosts = parse(
            "\
Host web?
    User ops
Host web1
",
        );
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].alias, "web1");
        assert_eq!(hosts[0].user, "ops");
    }
}
