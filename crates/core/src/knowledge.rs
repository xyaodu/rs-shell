//! Local lexical knowledge base, inspired by Zleap-AI/SAG-Wiki (MIT).
//!
//! This is an intentionally small rs-shell-native baseline: original files
//! stay where they are, indexing and retrieval are entirely local and do NOT
//! call an LLM, every result keeps source path + line range + content hash,
//! and selected excerpts are only handed to an Agent after an explicit user
//! action in the UI. PDF/Office OCR, SAG2 graph expansion and Q&A are not yet
//! implemented here.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const KNOWLEDGE_INDEX_VERSION: u32 = 1;
pub const MAX_KNOWLEDGE_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_KNOWLEDGE_FILES: usize = 4000;
pub const KNOWLEDGE_CHUNK_CHARS: usize = 1200;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeChunk {
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeDocument {
    pub path: String,
    pub title: String,
    pub modified: u64,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub chunks: Vec<KnowledgeChunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeIndex {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub roots: Vec<String>,
    #[serde(default)]
    pub documents: Vec<KnowledgeDocument>,
    #[serde(default)]
    pub indexed_at: u64,
}

impl KnowledgeIndex {
    pub fn chunk_count(&self) -> usize {
        self.documents
            .iter()
            .map(|document| document.chunks.len())
            .sum()
    }

    /// Read-only lexical search. No LLM, no embeddings and no network calls.
    pub fn search(&self, query: &str, limit: usize) -> Vec<KnowledgeHit> {
        let terms = query_terms(query);
        if terms.is_empty() || limit == 0 {
            return Vec::new();
        }
        let phrase = normalized(query);
        let mut hits = Vec::new();
        for document in &self.documents {
            for (chunk_index, chunk) in document.chunks.iter().enumerate() {
                let lower = normalized(&chunk.text);
                let mut score = 0.0_f32;
                for term in &terms {
                    let occurrences = lower.matches(term).count() as f32;
                    if occurrences > 0.0 {
                        let weight = 1.0 + (term.chars().count() as f32 * 0.3);
                        score += occurrences * weight;
                    }
                }
                if !phrase.is_empty() && lower.contains(&phrase) {
                    score += 8.0 + phrase.chars().count() as f32;
                }
                if score <= 0.0 {
                    continue;
                }
                hits.push(KnowledgeHit {
                    document_index: 0,
                    chunk_index,
                    path: document.path.clone(),
                    title: document.title.clone(),
                    start_line: chunk.start_line,
                    end_line: chunk.end_line,
                    sha256: document.sha256.clone(),
                    snippet: make_snippet(&chunk.text, &terms),
                    score,
                    text: chunk.text.clone(),
                });
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| a.start_line.cmp(&b.start_line))
        });
        hits.truncate(limit);
        for (index, hit) in hits.iter_mut().enumerate() {
            if let Some((doc_index, _)) = self
                .documents
                .iter()
                .enumerate()
                .find(|(_, doc)| doc.path == hit.path)
            {
                hit.document_index = doc_index;
            } else {
                hit.document_index = index;
            }
        }
        hits
    }
}

#[derive(Debug, Clone)]
pub struct KnowledgeHit {
    pub document_index: usize,
    pub chunk_index: usize,
    pub path: String,
    pub title: String,
    pub start_line: usize,
    pub end_line: usize,
    pub sha256: String,
    pub snippet: String,
    pub score: f32,
    pub text: String,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn file_hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn normalized(text: &str) -> String {
    text.to_lowercase()
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn query_terms(query: &str) -> Vec<String> {
    let lower = normalized(query);
    let mut terms = Vec::new();
    let mut ascii_run = String::new();
    let mut cjk_run: Vec<char> = Vec::new();
    let flush_ascii = |run: &mut String, terms: &mut Vec<String>| {
        if run.chars().count() >= 2 {
            terms.push(std::mem::take(run));
        } else {
            run.clear();
        }
    };
    let flush_cjk = |run: &mut Vec<char>, terms: &mut Vec<String>| {
        if run.len() >= 2 {
            terms.push(run.iter().collect::<String>());
            for pair in run.windows(2) {
                terms.push(pair.iter().collect::<String>());
            }
        }
        run.clear();
    };
    for ch in lower.chars() {
        if ch.is_alphanumeric() && !is_cjk(ch) {
            flush_cjk(&mut cjk_run, &mut terms);
            ascii_run.push(ch);
        } else if is_cjk(ch) {
            flush_ascii(&mut ascii_run, &mut terms);
            cjk_run.push(ch);
        } else {
            flush_ascii(&mut ascii_run, &mut terms);
            flush_cjk(&mut cjk_run, &mut terms);
        }
    }
    flush_ascii(&mut ascii_run, &mut terms);
    flush_cjk(&mut cjk_run, &mut terms);
    terms.sort();
    terms.dedup();
    terms
}

fn make_snippet(text: &str, terms: &[String]) -> String {
    let lower = normalized(text);
    let byte_pos = terms
        .iter()
        .filter_map(|term| lower.find(term))
        .min()
        .unwrap_or(0);
    let char_pos = lower[..byte_pos].chars().count();
    let chars: Vec<char> = text.chars().collect();
    let start = char_pos.saturating_sub(40).min(chars.len());
    let end = (start + 220).min(chars.len());
    let mut snippet: String = chars[start..end].iter().collect();
    snippet = snippet.replace(['\r', '\n'], " ");
    let mut out = snippet.trim().to_string();
    if start > 0 {
        out.insert(0, '…');
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

fn skipped_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with('.') {
        return true;
    }
    if matches!(
        lower.as_str(),
        ".env"
            | "id_rsa"
            | "id_ed25519"
            | "authorized_keys"
            | "known_hosts"
            | "credentials"
            | ".npmrc"
            | ".pypirc"
            | "secrets.json"
    ) {
        return true;
    }
    let secret_name = lower.contains("credential")
        || lower.contains("secret")
        || lower.contains("password")
        || lower.contains("private_key")
        || lower.contains("api_key")
        || lower.contains("api-key")
        || lower.contains("access_key")
        || lower.contains("access-key");
    if secret_name {
        return true;
    }
    matches!(
        lower.rsplit('.').next().unwrap_or(""),
        "pem" | "key" | "p12" | "pfx" | "jks" | "keystore" | "kdbx" | "gpg" | "pgp"
    )
}

fn supported_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "md" | "markdown"
            | "txt"
            | "rst"
            | "adoc"
            | "log"
            | "json"
            | "jsonl"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "conf"
            | "cfg"
            | "rs"
            | "py"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "go"
            | "java"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "hpp"
            | "cs"
            | "sh"
            | "bash"
            | "zsh"
            | "ps1"
            | "sql"
            | "csv"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "xml"
    )
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>, budget: &mut usize) {
    if *budget == 0 || !root.is_dir() {
        return;
    }
    let Ok(read) = std::fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if *budget == 0 {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if skipped_name(&name) {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            if matches!(
                name.to_ascii_lowercase().as_str(),
                "node_modules" | "target" | "dist" | "build" | ".git" | ".tools"
            ) {
                continue;
            }
            collect_files(&path, out, budget);
        } else if file_type.is_file() && supported_extension(&path) {
            *budget -= 1;
            out.push(path);
        }
    }
}

fn split_long_line(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    chars
        .chunks(KNOWLEDGE_CHUNK_CHARS)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

fn chunk_text(text: &str) -> Vec<KnowledgeChunk> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut start_line = 1usize;
    let mut end_line = 1usize;
    let push =
        |chunks: &mut Vec<KnowledgeChunk>, current: &mut String, start: usize, end: usize| {
            let clean = current.trim_end();
            if !clean.trim().is_empty() {
                chunks.push(KnowledgeChunk {
                    start_line: start,
                    end_line: end,
                    text: clean.to_string(),
                });
            }
            current.clear();
        };
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        if line.chars().count() > KNOWLEDGE_CHUNK_CHARS * 2 {
            push(&mut chunks, &mut current, start_line, end_line);
            for piece in split_long_line(line) {
                chunks.push(KnowledgeChunk {
                    start_line: line_no,
                    end_line: line_no,
                    text: piece,
                });
            }
            continue;
        }
        let next_len = current.chars().count() + line.chars().count() + 1;
        if !current.is_empty() && next_len > KNOWLEDGE_CHUNK_CHARS {
            push(&mut chunks, &mut current, start_line, end_line);
        }
        if current.is_empty() {
            start_line = line_no;
        }
        current.push_str(line);
        current.push('\n');
        end_line = line_no;
    }
    push(&mut chunks, &mut current, start_line, end_line);
    chunks
}

fn document_title(path: &Path, text: &str) -> String {
    if let Some(heading) = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("# ").map(str::trim))
        .filter(|heading| !heading.is_empty())
    {
        return heading.chars().take(120).collect();
    }
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// Rebuild the whole local index from scratch. Deterministic, bounded and
/// offline: it never follows symlinks and skips secret-like names.
pub fn build_index(roots: &[String]) -> KnowledgeIndex {
    let mut files = Vec::new();
    let mut budget = MAX_KNOWLEDGE_FILES;
    for root in roots {
        collect_files(Path::new(root), &mut files, &mut budget);
    }
    let mut seen = std::collections::BTreeSet::new();
    files.retain(|path| {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        seen.insert(key)
    });
    files.sort();
    let mut documents = Vec::new();
    for path in files {
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if metadata.len() > MAX_KNOWLEDGE_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let chunks = chunk_text(&text);
        if chunks.is_empty() {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        documents.push(KnowledgeDocument {
            path: path.to_string_lossy().to_string(),
            title: document_title(&path, &text),
            modified,
            size: metadata.len(),
            sha256: file_hash(&bytes),
            chunks,
        });
    }
    KnowledgeIndex {
        version: KNOWLEDGE_INDEX_VERSION,
        roots: roots.to_vec(),
        documents,
        indexed_at: now_unix_secs(),
    }
}

/// Verify that a citation still points at the exact bytes that were indexed.
/// False means the source changed or disappeared and must be re-indexed.
pub fn verify_document(document: &KnowledgeDocument) -> bool {
    std::fs::read(&document.path)
        .ok()
        .map(|bytes| file_hash(&bytes) == document.sha256)
        .unwrap_or(false)
}

pub fn load_index(path: &Path) -> KnowledgeIndex {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|index: &KnowledgeIndex| index.version == KNOWLEDGE_INDEX_VERSION)
        .unwrap_or_default()
}

pub fn save_index(path: &Path, index: &KnowledgeIndex) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(index).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rs-shell-knowledge-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn index_is_local_filtered_and_cited_with_line_numbers() {
        let root = tmp("index");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(
            root.join("docs").join("nginx.md"),
            "# Nginx 部署\n\n配置监听 80 端口。\n使用 systemctl 管理 nginx。\n",
        )
        .unwrap();
        std::fs::write(root.join(".env"), "API_KEY=super-secret").unwrap();
        std::fs::write(root.join("credentials.json"), "{\"password\":\"x\"}").unwrap();
        std::fs::write(root.join("private.pem"), "not a real key").unwrap();
        std::fs::write(root.join("binary.bin"), [0u8, 1, 2, 3]).unwrap();
        let index = build_index(&[root.to_string_lossy().to_string()]);
        assert_eq!(index.documents.len(), 1);
        assert!(index.documents[0].path.ends_with("nginx.md"));
        let document = &index.documents[0];
        assert_eq!(document.title, "Nginx 部署");
        assert_eq!(document.chunks[0].start_line, 1);
        assert!(verify_document(document));
        let hits = index.search("配置 nginx", 10);
        assert!(!hits.is_empty());
        assert!(hits[0].text.contains("配置监听"));
        assert_eq!(hits[0].path, document.path);
        assert!(hits[0].start_line >= 1);
        assert_eq!(hits[0].sha256, document.sha256);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn verify_document_detects_changed_source_and_rollback_restores_it() {
        let root = tmp("verify");
        let file = root.join("note.md");
        std::fs::write(&file, "# Note\n\noriginal text\n").unwrap();
        let index = build_index(&[root.to_string_lossy().to_string()]);
        let doc = &index.documents[0];
        assert!(verify_document(doc));
        std::fs::write(&file, "# Note\n\nchanged text\n").unwrap();
        assert!(!verify_document(doc));
        let rebuilt = build_index(&[root.to_string_lossy().to_string()]);
        assert!(verify_document(&rebuilt.documents[0]));
        assert!(rebuilt.search("changed", 5).len() == 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn chunking_keeps_line_ranges_and_caps_long_lines() {
        let long = format!("{}\n", "a".repeat(3000));
        let text = format!("# T\n\n{}\n{}\n", "x".repeat(1300), long);
        let chunks = chunk_text(&text);
        assert!(chunks.len() >= 3);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.start_line <= chunk.end_line));
        assert!(chunks
            .iter()
            .any(|chunk| chunk.text.chars().count() <= KNOWLEDGE_CHUNK_CHARS));
        assert!(chunks.iter().any(|chunk| chunk.start_line >= 4));
    }
}
