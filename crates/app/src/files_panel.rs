//! Remote-only SFTP tree browser + text editor.
//!
//! The view is rooted at `/` (a remote file-tree layout):
//! sub-directories are loaded lazily and expand inline. There is no local
//! directory pane. Files dragged from Explorer are uploaded into the current
//! target directory; downloads always go to the configured download folder.
//! Double-clicking (or using the context menu "打开") a text file opens the
//! remote preview/editor. Saving writes back through SFTP and verifies the
//! remote copy before reporting success.

use crate::i18n::{self, RichText};
use crate::theme;
use crate::widgets::{self, Btn};
use chrono::{Local, TimeZone};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Margin, Pos2, Rect, Response, Rounding, Sense,
    Stroke, Ui, Vec2,
};
use rs_shell_core::config::UiLanguage;
use rs_shell_core::monitor::format_bytes;
use rs_shell_core::sftp::{join_remote, parent_remote, RemoteEntry, SftpClient, SftpEvent};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const ROW_HEIGHT: f32 = 27.0;
const TABLE_HEADER_HEIGHT: f32 = 23.0;
const FOOTER_HEIGHT: f32 = 27.0;
const INDENT: f32 = 15.0;
const TRANSFER_ROW_HEIGHT: f32 = 34.0;

fn is_english() -> bool {
    i18n::language() == UiLanguage::En
}

/// English count phrase with the correct singular/plural noun.
fn count_phrase(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

/// Summary shown in the footer after a batch upload request.
fn upload_summary(uploaded: usize, rejected: usize, target_dir: &str, english: bool) -> String {
    if english {
        if uploaded > 0 && rejected > 0 {
            format!(
                "Queued {} to {target_dir}; skipped {}",
                count_phrase(uploaded, "upload task", "upload tasks"),
                count_phrase(
                    rejected,
                    "folder or unreadable item",
                    "folders or unreadable items"
                )
            )
        } else if uploaded > 0 {
            format!(
                "Queued {} → {target_dir}",
                count_phrase(uploaded, "upload task", "upload tasks")
            )
        } else {
            "Nothing uploaded: folders cannot be uploaded yet.".to_string()
        }
    } else if uploaded > 0 && rejected > 0 {
        format!("已加入 {uploaded} 个上传任务到 {target_dir}；忽略 {rejected} 个目录或不可读项")
    } else if uploaded > 0 {
        format!("已加入 {uploaded} 个上传任务 → {target_dir}")
    } else {
        "未上传：暂不支持上传文件夹。".to_string()
    }
}

/// Text of the inline delete confirmation bar.
fn delete_confirm_text(name: &str, is_dir: bool, english: bool) -> String {
    if english {
        if is_dir {
            format!("Delete remote folder '{name}'? (Empty folders only)")
        } else {
            format!("Delete remote file '{name}'?")
        }
    } else {
        format!(
            "确认删除远端{}「{}」？{}",
            if is_dir { "文件夹" } else { "文件" },
            name,
            if is_dir { "（仅空目录）" } else { "" }
        )
    }
}

/// Metadata line shown above the editor: line count, byte count and save hint.
fn editor_stats_text(lines: usize, bytes: usize, english: bool) -> String {
    if english {
        format!(
            "{} · {} · Saving overwrites the file of the same name on the server",
            count_phrase(lines, "line", "lines"),
            count_phrase(bytes, "byte", "bytes")
        )
    } else {
        format!("{lines} 行 · {bytes} 字节 · 保存会直接覆盖服务器上的同名文件")
    }
}

/// Header line of the transfer queue.
fn transfer_summary(running: usize, done: usize, failed: usize, english: bool) -> String {
    if english {
        let mut counts = format!("Transfers  {running} running · {done} done");
        if failed > 0 {
            counts.push_str(&format!(" · {failed} failed"));
        }
        counts
    } else {
        let mut counts = format!("传输  {running} 进行中 · {done} 完成");
        if failed > 0 {
            counts.push_str(&format!(" · {failed} 失败"));
        }
        counts
    }
}

/// Translate the fixed notices emitted by `rs_shell_core::sftp` at the UI
/// boundary. Raw backend errors and every interpolated path/file name stay
/// verbatim; only the known Chinese wrappers are rewritten.
fn localize_sftp_text(message: &str, english: bool) -> String {
    if !english {
        return message.to_string();
    }
    match message {
        "文件超过 512 KiB，暂不支持在文本编辑器中打开" => {
            return "Files larger than 512 KiB cannot be opened in the text editor yet".to_string()
        }
        "这看起来是二进制文件，不能作为文本编辑" => {
            return "This looks like a binary file and cannot be edited as text".to_string()
        }
        "文件不是有效的 UTF-8 文本，不能作为文本编辑" => {
            return "The file is not valid UTF-8 text and cannot be edited as text".to_string()
        }
        "待保存内容过大，已拒绝写入" => {
            return "The content to save is too large; the write was refused".to_string()
        }
        "保存后读回的内容与编辑器不一致，文件可能未生效" => {
            return "The content read back after saving does not match the editor; the file may not have taken effect"
                .to_string()
        }
        _ => {}
    }
    for (zh, en) in [
        (
            "无法读取远端文件信息：",
            "Could not read remote file metadata: ",
        ),
        ("无法读取远端文件：", "Could not read the remote file: "),
        (
            "读取远端文件中途失败：",
            "Reading the remote file failed partway: ",
        ),
        (
            "无法打开远端文件用于写入：",
            "Could not open the remote file for writing: ",
        ),
        ("写入远端文件失败：", "Could not write the remote file: "),
        ("刷新远端文件失败：", "Could not flush the remote file: "),
        (
            "保存后无法重新打开文件验证：",
            "Could not reopen the file to verify the save: ",
        ),
        (
            "保存后读回失败：",
            "Reading back the file after saving failed: ",
        ),
        ("SFTP 不可用：", "SFTP is unavailable: "),
        (
            "无法创建本地临时目录：",
            "Could not create the local temp folder: ",
        ),
        (
            "无法创建本地临时文件：",
            "Could not create the local temp file: ",
        ),
        (
            "写入本地临时文件失败：",
            "Could not write the local temp file: ",
        ),
        (
            "无法读取本地临时文件：",
            "Could not read the local temp file: ",
        ),
        (
            "读取本地临时文件中途失败：",
            "Reading the local temp file failed partway: ",
        ),
        (
            "回传后无法验证远端文件：",
            "Could not verify the remote file after writing it back: ",
        ),
    ] {
        if let Some(rest) = message.strip_prefix(zh) {
            return format!("{en}{rest}");
        }
    }
    for (zh, en) in [
        ("已创建目录 ", "Created folder "),
        ("已删除文件 ", "Deleted file "),
        ("已删除目录 ", "Deleted folder "),
        ("已重命名 ", "Renamed "),
        ("已下载 ", "Downloaded "),
        ("已上传 ", "Uploaded "),
    ] {
        if let Some(rest) = message.strip_prefix(zh) {
            return format!("{en}{rest}");
        }
    }
    if let Some(start) = message.find("（断点续传自 ") {
        if message.ends_with('）') {
            let size = &message[start + "（断点续传自 ".len()..message.len() - '）'.len_utf8()];
            return format!("{} (resumed from {size})", &message[..start]);
        }
    }
    message.to_string()
}

#[derive(Clone)]
struct EditState {
    /// `Some(path)` for a rename; `None` for a new directory.
    rename_from: Option<String>,
    input: String,
}

#[derive(Clone)]
struct DeleteRequest {
    path: String,
    name: String,
    is_dir: bool,
}

struct Transfer {
    id: u64,
    name: String,
    dest: String,
    /// Local path (upload source / download destination), kept for retry.
    local: PathBuf,
    /// Remote path (upload destination / download source), kept for retry.
    remote: String,
    upload: bool,
    done: u64,
    total: u64,
    state: TransferState,
    speed_bps: f64,
    last_done: u64,
    last_at: Instant,
    started: Instant,
    elapsed: Option<Duration>,
}

enum TransferState {
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

/// Action clicked on a transfer queue row.
enum TransferAction {
    Pause(u64),
    Resume(u64),
    Cancel(u64),
    Retry(u64),
}

struct FileEditor {
    path: String,
    name: String,
    content: String,
    original: String,
    loaded: bool,
    loading: bool,
    saving: bool,
    error: Option<String>,
    notice: Option<String>,
    confirm_discard: bool,
}

impl FileEditor {
    fn dirty(&self) -> bool {
        self.loaded && self.content != self.original
    }
}

enum TreeRow {
    Entry(RemoteEntry, usize),
    Loading(usize),
}

enum TreeAction {
    Toggle(String),
    SelectRoot,
    SelectEntry(RemoteEntry),
    OpenFile(RemoteEntry),
    Download(RemoteEntry),
    Rename(RemoteEntry),
    Delete(RemoteEntry),
    SetUploadDir(String),
    CopyPath(String),
    NewFolder,
}

pub struct FilesPanel {
    /// Loaded directory listings keyed by an absolute remote path.
    dirs: HashMap<String, Vec<RemoteEntry>>,
    expanded: HashSet<String>,
    loading: HashSet<String>,
    selected: Option<String>,
    /// Directory where toolbar uploads / dropped files / new folders go.
    current_dir: String,
    remote_error: Option<String>,
    ready: bool,
    next_id: u64,
    transfers: Vec<Transfer>,
    edit: Option<EditState>,
    delete: Option<DeleteRequest>,
    message: Option<String>,
    download_dir: PathBuf,
    refresh_pending: bool,
    editor: Option<FileEditor>,
}

impl Default for FilesPanel {
    fn default() -> Self {
        Self {
            dirs: HashMap::new(),
            expanded: HashSet::new(),
            loading: HashSet::new(),
            selected: None,
            current_dir: "/".to_string(),
            remote_error: None,
            ready: false,
            next_id: 1,
            transfers: Vec::new(),
            edit: None,
            delete: None,
            message: None,
            download_dir: rs_shell_core::config::default_download_dir(),
            refresh_pending: false,
            editor: None,
        }
    }
}

impl FilesPanel {
    pub fn set_download_dir(&mut self, dir: PathBuf) {
        self.download_dir = dir;
    }

    pub fn editor_open(&self) -> bool {
        self.editor.is_some()
    }

    pub fn reset_connection(&mut self) {
        self.ready = false;
        self.dirs.clear();
        self.loading.clear();
        self.expanded.clear();
        self.selected = None;
        self.current_dir = "/".to_string();
        self.remote_error = None;
        self.edit = None;
        self.delete = None;
        if let Some(editor) = &mut self.editor {
            if editor.loading || editor.saving {
                editor.loading = false;
                editor.saving = false;
                editor.error = Some(i18n::tr("SFTP 连接已断开，操作未完成").into());
            }
        }
    }

    pub fn on_ready(&mut self, sftp: &SftpClient) {
        self.ready = true;
        self.remote_error = None;
        self.dirs.clear();
        self.loading.clear();
        self.expanded.clear();
        self.selected = None;
        self.current_dir = "/".to_string();
        // The tree is always rooted at `/`; the first level is expanded so the
        // server's top-level folders are visible immediately.
        self.expanded.insert("/".to_string());
        self.loading.insert("/".to_string());
        sftp.list("/");
    }

    /// Refresh the root and every directory the user currently has expanded.
    pub fn refresh(&mut self, sftp: Option<&SftpClient>) {
        let Some(sftp) = sftp else {
            return;
        };
        self.remote_error = None;
        let mut paths: Vec<String> = self.expanded.iter().cloned().collect();
        if !paths.iter().any(|path| path == "/") {
            paths.push("/".to_string());
        }
        paths.sort();
        paths.dedup();
        for path in paths {
            self.loading.insert(path.clone());
            sftp.list(path);
        }
    }

    pub fn handle_event(&mut self, event: SftpEvent) {
        match event {
            SftpEvent::Ready => {
                self.ready = true;
            }
            SftpEvent::Listed { path, entries } => {
                self.loading.remove(&path);
                if path == "/" {
                    self.expanded.insert("/".to_string());
                }
                self.dirs.insert(path, entries);
                self.remote_error = None;
            }
            SftpEvent::Progress {
                id,
                transferred,
                total,
            } => {
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) {
                    if total > 0 {
                        transfer.total = total;
                    }
                    transfer.done = transferred;
                    let now = Instant::now();
                    let elapsed = now.duration_since(transfer.last_at).as_secs_f64();
                    let delta = transferred.saturating_sub(transfer.last_done);
                    if elapsed >= 0.12 && delta > 0 {
                        transfer.speed_bps = delta as f64 / elapsed;
                        transfer.last_at = now;
                        transfer.last_done = transferred;
                    }
                }
            }
            SftpEvent::Finished { id, message } => {
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) {
                    transfer.state = TransferState::Done;
                    transfer.done = transfer.total.max(transfer.done);
                    transfer.elapsed = Some(transfer.started.elapsed());
                    if transfer.upload {
                        self.message = Some(if is_english() {
                            format!("Uploaded {}", transfer.name)
                        } else {
                            format!("已上传 {}", transfer.name)
                        });
                        self.refresh_pending = true;
                    } else {
                        self.message = Some(if is_english() {
                            format!("Downloaded to {}", transfer.dest)
                        } else {
                            format!("已下载到 {}", transfer.dest)
                        });
                    }
                } else {
                    // Directory operations reuse id 0.
                    self.message = Some(localize_sftp_text(&message, is_english()));
                }
            }
            SftpEvent::Cancelled {
                id,
                transferred,
                total,
            } => {
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) {
                    transfer.state = TransferState::Cancelled;
                    transfer.done = transferred;
                    if total > 0 {
                        transfer.total = total;
                    }
                    transfer.elapsed = Some(transfer.started.elapsed());
                    self.message = Some(if is_english() {
                        format!(
                            "Cancelled {}; the partial file is kept and Retry resumes it",
                            transfer.name
                        )
                    } else {
                        format!("已取消 {}；部分文件已保留，点重试可断点续传", transfer.name)
                    });
                }
            }
            SftpEvent::EditCopyReady { result, .. } => {
                // Core support only for now; the external-editor UI is not
                // wired up yet, so just surface failures.
                if let Err(error) = result {
                    self.message = Some(localize_sftp_text(&error, is_english()));
                }
            }
            SftpEvent::EditCopySaved { result, .. } => match result {
                Ok(_) => {
                    self.refresh_pending = true;
                }
                Err(error) => {
                    self.message = Some(localize_sftp_text(&error, is_english()));
                }
            },
            SftpEvent::FileText { path, result } => {
                if let Some(editor) = self.editor.as_mut() {
                    if editor.path == path {
                        editor.loading = false;
                        match result {
                            Ok(content) => {
                                editor.original = content.clone();
                                editor.content = content;
                                editor.loaded = true;
                                editor.error = None;
                            }
                            Err(error) => {
                                editor.loaded = false;
                                let error = localize_sftp_text(&error, is_english());
                                editor.error = Some(if is_english() {
                                    format!("Could not open file: {error}")
                                } else {
                                    format!("无法打开文件：{error}")
                                });
                            }
                        }
                    }
                }
            }
            SftpEvent::FileSaved { path, result } => {
                if let Some(editor) = self.editor.as_mut() {
                    if editor.path == path {
                        editor.saving = false;
                        match result {
                            Ok(bytes) => {
                                editor.original = editor.content.clone();
                                editor.notice = Some(if is_english() {
                                    format!(
                                        "Saved and written back to the server; read-back verified · {}",
                                        count_phrase(bytes as usize, "byte", "bytes")
                                    )
                                } else {
                                    format!("已保存并写回服务器，读回验证一致 · {bytes} 字节")
                                });
                                editor.error = None;
                                self.message = Some(if is_english() {
                                    format!("Saved {}", editor.name)
                                } else {
                                    format!("已保存 {}", editor.name)
                                });
                                self.refresh_pending = true;
                            }
                            Err(error) => {
                                editor.notice = None;
                                let error = localize_sftp_text(&error, is_english());
                                editor.error = Some(if is_english() {
                                    format!("Save did not take effect: {error}")
                                } else {
                                    format!("保存未生效：{error}")
                                });
                            }
                        }
                    }
                }
            }
            SftpEvent::Error(error) => {
                let error = localize_sftp_text(&error, is_english());
                self.remote_error = Some(error.clone());
                self.message = Some(error);
                self.loading.clear();
                for transfer in self.transfers.iter_mut() {
                    if matches!(
                        transfer.state,
                        TransferState::Running | TransferState::Paused
                    ) {
                        transfer.state = TransferState::Failed;
                        transfer.elapsed = Some(transfer.started.elapsed());
                    }
                }
            }
        }
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn selected_entry(&self) -> Option<RemoteEntry> {
        let path = self.selected.as_deref()?;
        if path == "/" {
            return None;
        }
        self.dirs
            .values()
            .flatten()
            .find(|entry| entry.path == path)
            .cloned()
    }

    fn select_entry(&mut self, entry: &RemoteEntry) {
        self.selected = Some(entry.path.clone());
        self.current_dir = if entry.is_dir {
            entry.path.clone()
        } else {
            parent_remote(&entry.path)
        };
    }

    fn toggle_dir(&mut self, sftp: Option<&SftpClient>, path: &str) {
        if self.expanded.contains(path) {
            self.expanded.remove(path);
            return;
        }
        self.expanded.insert(path.to_string());
        if !self.dirs.contains_key(path) && !self.loading.contains(path) {
            if let Some(sftp) = sftp {
                self.loading.insert(path.to_string());
                sftp.list(path);
            }
        }
    }

    fn open_editor(&mut self, sftp: Option<&SftpClient>, entry: &RemoteEntry) {
        let Some(sftp) = sftp else {
            self.message = Some(i18n::tr("SFTP 未连接，无法打开文件").into());
            return;
        };
        self.editor = Some(FileEditor {
            path: entry.path.clone(),
            name: entry.name.clone(),
            content: String::new(),
            original: String::new(),
            loaded: false,
            loading: true,
            saving: false,
            error: None,
            notice: None,
            confirm_discard: false,
        });
        self.selected = Some(entry.path.clone());
        self.current_dir = parent_remote(&entry.path);
        sftp.read_text(entry.path.clone());
    }

    pub fn upload_paths(&mut self, sftp: Option<&SftpClient>, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let Some(sftp) = sftp else {
            self.message = Some(i18n::tr("SFTP 未连接，无法上传").into());
            return;
        };
        if !self.ready {
            self.message = Some(i18n::tr("SFTP 正在连接，请稍后重试").into());
            return;
        }
        let target_dir = self.current_dir.clone();
        self.expanded.insert(target_dir.clone());
        let mut uploaded = 0usize;
        let mut rejected = 0usize;
        for path in paths {
            let Some(name) = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
            else {
                rejected += 1;
                continue;
            };
            let meta = match std::fs::metadata(path) {
                Ok(meta) => meta,
                Err(_) => {
                    rejected += 1;
                    continue;
                }
            };
            if meta.is_dir() {
                rejected += 1;
                continue;
            }
            let remote = join_remote(&target_dir, &name);
            let id = self.next_id();
            self.transfers.push(Transfer {
                id,
                name: name.clone(),
                dest: remote.clone(),
                local: path.clone(),
                remote: remote.clone(),
                upload: true,
                done: 0,
                total: meta.len(),
                state: TransferState::Running,
                speed_bps: 0.0,
                last_done: 0,
                last_at: Instant::now(),
                started: Instant::now(),
                elapsed: None,
            });
            sftp.upload(id, path.clone(), remote);
            uploaded += 1;
        }
        self.message = Some(upload_summary(
            uploaded,
            rejected,
            &target_dir,
            is_english(),
        ));
    }

    fn download_entry(&mut self, sftp: Option<&SftpClient>, entry: &RemoteEntry) {
        let Some(sftp) = sftp else {
            self.message = Some(i18n::tr("SFTP 未连接").into());
            return;
        };
        if entry.is_dir {
            self.message = Some(i18n::tr("暂不支持递归下载目录").into());
            return;
        }
        if let Err(error) = std::fs::create_dir_all(&self.download_dir) {
            self.message = Some(if is_english() {
                format!("Could not create the download folder: {error}")
            } else {
                format!("无法创建下载目录：{error}")
            });
            return;
        }
        let local = self.download_dir.join(&entry.name);
        let id = self.next_id();
        self.transfers.push(Transfer {
            id,
            name: entry.name.clone(),
            dest: local.display().to_string(),
            local: local.clone(),
            remote: entry.path.clone(),
            upload: false,
            done: 0,
            total: entry.size,
            state: TransferState::Running,
            speed_bps: 0.0,
            last_done: 0,
            last_at: Instant::now(),
            started: Instant::now(),
            elapsed: None,
        });
        sftp.download(id, entry.path.clone(), local);
        self.message = Some(if is_english() {
            format!(
                "Downloading {} → {}",
                entry.name,
                self.download_dir.display()
            )
        } else {
            format!("开始下载 {} → {}", entry.name, self.download_dir.display())
        });
    }

    fn confirm_edit(&mut self, sftp: Option<&SftpClient>) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        let name = edit.input.trim().to_string();
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\\')
        {
            self.message = Some(i18n::tr("名称不能为空，也不能包含路径分隔符").into());
            return;
        }
        let Some(sftp) = sftp else {
            self.message = Some(i18n::tr("SFTP 未连接").into());
            return;
        };
        match edit.rename_from.as_deref() {
            None => {
                let path = join_remote(&self.current_dir, &name);
                sftp.mkdir(path.clone());
                self.expanded.insert(self.current_dir.clone());
                self.selected = Some(path.clone());
                self.current_dir = path;
                self.message = Some(if is_english() {
                    format!("Requested new folder {name}")
                } else {
                    format!("已请求新建目录 {name}")
                });
                self.refresh(Some(sftp));
            }
            Some(from) => {
                let to = join_remote(&parent_remote(from), &name);
                sftp.rename(from.to_string(), to.clone());
                self.selected = Some(to);
                self.expanded.remove(from);
                self.dirs.remove(from);
                let prefix = format!("{from}/");
                self.expanded.retain(|path| !path.starts_with(&prefix));
                self.dirs.retain(|path, _| !path.starts_with(&prefix));
                self.message = Some(if is_english() {
                    format!("Renamed to {name}")
                } else {
                    format!("已重命名为 {name}")
                });
                self.refresh(Some(sftp));
            }
        }
    }

    fn confirm_delete(&mut self, sftp: Option<&SftpClient>) {
        let Some(request) = self.delete.take() else {
            return;
        };
        let Some(sftp) = sftp else {
            self.message = Some(i18n::tr("SFTP 未连接").into());
            return;
        };
        if request.is_dir {
            sftp.remove_dir(request.path.clone());
            let prefix = format!("{}/", request.path);
            self.expanded
                .retain(|path| path != &request.path && !path.starts_with(&prefix));
            self.dirs
                .retain(|path, _| path != &request.path && !path.starts_with(&prefix));
        } else {
            sftp.remove_file(request.path.clone());
        }
        if self.selected.as_deref() == Some(request.path.as_str()) {
            self.selected = None;
        }
        self.message = Some(if is_english() {
            format!("Requested deletion of {}", request.name)
        } else {
            format!("已请求删除 {}", request.name)
        });
        self.refresh(Some(sftp));
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        sftp: Option<&SftpClient>,
        show_display_toggle: bool,
    ) -> Option<bool> {
        self.draw_inner(ui, sftp, false, show_display_toggle)
    }

    pub fn draw_dock(&mut self, ui: &mut Ui, sftp: Option<&SftpClient>) -> Option<bool> {
        self.draw_inner(ui, sftp, true, true)
    }

    fn queue_height(&self, docked: bool, available_height: f32) -> f32 {
        if self.transfers.is_empty() {
            return 0.0;
        }
        // Queue grows with spare height but always leaves room for the
        // header, footer and at least a few file rows.
        let cap = if docked { 0.45 } else { 0.4 };
        let budget = (available_height * cap).max(30.0 + TRANSFER_ROW_HEIGHT);
        let shown = ((budget - 29.0) / TRANSFER_ROW_HEIGHT)
            .floor()
            .clamp(1.0, self.transfers.len() as f32);
        29.0 + shown * TRANSFER_ROW_HEIGHT
    }

    fn visible_rows(&self) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        if self.ready && self.expanded.contains("/") {
            let mut budget = 900usize;
            collect_tree_rows(&self.dirs, &self.expanded, "/", 1, &mut rows, &mut budget);
        }
        rows
    }

    fn draw_inner(
        &mut self,
        ui: &mut Ui,
        sftp: Option<&SftpClient>,
        docked: bool,
        show_display_toggle: bool,
    ) -> Option<bool> {
        if self.refresh_pending {
            self.refresh_pending = false;
            self.refresh(sftp);
        }
        let area_rect = ui.available_rect_before_wrap();
        let width = ui.available_width().max(200.0);
        let mut display_mode_change: Option<bool> = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(width);
            if let Some(next) = self.draw_toolbar(ui, sftp, width, docked, show_display_toggle) {
                display_mode_change = Some(next);
            }
            if self.edit.is_some() || self.delete.is_some() {
                self.draw_edit_bar(ui, sftp, width);
            }
            let queue_height = self.queue_height(docked, ui.available_height());
            // Keep a little vertical slack: egui's ScrollArea rounds content
            // height up by a row when scrollbars are involved. Without this
            // the footer can be pushed under the status bar in a short dock.
            let table_height =
                (ui.available_height() - TABLE_HEADER_HEIGHT - FOOTER_HEIGHT - queue_height - 6.0)
                    .max(40.0);
            file_header(ui, width);
            self.draw_table(ui, sftp, width, table_height);
            if queue_height > 0.0 {
                self.draw_queue(ui, sftp, width, queue_height);
            }
            self.draw_footer(ui, width);
        });

        // Drag-and-drop upload from Windows Explorer into the current target.
        let ctx = ui.ctx().clone();
        let pointer_over = ctx
            .pointer_latest_pos()
            .map(|pos| area_rect.contains(pos))
            .unwrap_or(true);
        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        if !dropped.is_empty() {
            ctx.input_mut(|input| input.raw.dropped_files.clear());
            if pointer_over {
                let paths: Vec<PathBuf> =
                    dropped.into_iter().filter_map(|file| file.path).collect();
                if paths.is_empty() {
                    self.message = Some(i18n::tr("未识别到本地文件路径").into());
                } else {
                    self.upload_paths(sftp, &paths);
                }
            }
        }
        let hovering_files = ctx.input(|input| !input.raw.hovered_files.is_empty());
        if hovering_files && pointer_over {
            let painter = ui.painter_at(area_rect);
            painter.rect_filled(area_rect, 0.0, theme::alpha(theme::accent(), 34));
            painter.rect_stroke(
                area_rect.shrink(1.0),
                0.0,
                Stroke::new(1.5_f32, theme::accent()),
            );
            painter.text(
                area_rect.center(),
                Align2::CENTER_CENTER,
                if is_english() {
                    format!("Drop to upload to {}", self.current_dir)
                } else {
                    format!("释放以上传到 {}", self.current_dir)
                },
                FontId::proportional(14.0),
                theme::accent_text(),
            );
        }
        display_mode_change
    }

    fn draw_toolbar(
        &mut self,
        ui: &mut Ui,
        sftp: Option<&SftpClient>,
        width: f32,
        docked: bool,
        show_display_toggle: bool,
    ) -> Option<bool> {
        let mut upload_picker = false;
        let mut download_clicked = false;
        let mut refresh_clicked = false;
        let mut new_dir_clicked = false;
        let mut rename_clicked = false;
        let mut delete_clicked = false;
        let mut copy_path: Option<String> = None;
        let mut open_download_folder = false;
        let mut display_mode_action: Option<bool> = None;
        let selected = self.selected_entry();
        let can_download = sftp.is_some()
            && self.ready
            && selected
                .as_ref()
                .map(|entry| !entry.is_dir)
                .unwrap_or(false);
        let has_selection = selected.is_some();
        let ready = self.ready && sftp.is_some();
        let current_dir = self.current_dir.clone();
        egui::Frame::none()
            .fill(theme::panel_alt())
            .inner_margin(Margin::symmetric(10.0, 5.0))
            .show(ui, |ui| {
                ui.set_width((width - 20.0).max(120.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let _ = widgets::dot(ui, if ready { theme::ok() } else { theme::faint() }, 2.1);
                    ui.label(
                        RichText::new("SFTP")
                            .font(theme::heading_font(11.0))
                            .color(theme::text_soft()),
                    );
                    let action_width = 156.0 + if show_display_toggle { 188.0 } else { 0.0 };
                    let path_width = (ui.available_width() - action_width).max(70.0);
                    egui::Frame::none()
                        .fill(theme::input_bg())
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::symmetric(7.0, 3.0))
                        .show(ui, |ui| {
                            ui.set_width((path_width - 14.0).max(40.0));
                            let shown = if current_dir == "/" {
                                i18n::tr("根目录 /").to_string()
                            } else if is_english() {
                                format!("Root /  ·  Upload to {current_dir}")
                            } else {
                                format!("根目录 /  ·  上传至 {current_dir}")
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(shown)
                                        .font(theme::mono_font(11.0))
                                        .color(theme::text_dim()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(if is_english() {
                                format!(
                                    "File tree rooted at / · Current upload target: {current_dir}"
                                )
                            } else {
                                format!("文件树以 / 为根 · 当前上传目标：{current_dir}")
                            });
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.menu_button(RichText::new("更多").size(11.0), |ui| {
                            if ui
                                .add_enabled(ready, egui::Button::new(i18n::tr("刷新")))
                                .clicked()
                            {
                                refresh_clicked = true;
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(ready, egui::Button::new(i18n::tr("新建文件夹")))
                                .clicked()
                            {
                                new_dir_clicked = true;
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    has_selection && ready,
                                    egui::Button::new(i18n::tr("重命名")),
                                )
                                .clicked()
                            {
                                rename_clicked = true;
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    has_selection && ready,
                                    egui::Button::new(i18n::tr("删除")),
                                )
                                .clicked()
                            {
                                delete_clicked = true;
                                ui.close_menu();
                            }
                            if let Some(entry) = &selected {
                                if ui.button(i18n::tr("复制远端路径")).clicked() {
                                    copy_path = Some(entry.path.clone());
                                    ui.close_menu();
                                }
                            }
                            ui.separator();
                            if ui.button(i18n::tr("打开下载文件夹")).clicked() {
                                open_download_folder = true;
                                ui.close_menu();
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(self.download_dir.display().to_string())
                                        .size(10.0)
                                        .color(theme::faint()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(self.download_dir.display().to_string());
                        });
                        if ui
                            .add_enabled_ui(can_download, |ui| {
                                widgets::small_button(ui, i18n::tr("下载"), Btn::Subtle)
                            })
                            .inner
                            .on_hover_text(i18n::tr("下载选中文件到默认下载文件夹"))
                            .on_disabled_hover_text(if ready {
                                i18n::tr("请先选择一个要下载的文件")
                            } else {
                                i18n::tr("请先连接 SFTP 并等待目录加载完成")
                            })
                            .clicked()
                        {
                            download_clicked = true;
                        }
                        if ui
                            .add_enabled_ui(ready, |ui| {
                                widgets::small_button(ui, i18n::tr("上传"), Btn::Subtle)
                            })
                            .inner
                            .on_hover_text(i18n::tr("把文件上传到当前目录 · 也可以直接拖入文件"))
                            .on_disabled_hover_text(i18n::tr("请先连接 SFTP 并等待目录加载完成"))
                            .clicked()
                        {
                            upload_picker = true;
                        }
                        if show_display_toggle {
                            let mut display_mode = if docked { 1usize } else { 0usize };
                            if widgets::segmented(
                                ui,
                                &mut display_mode,
                                &[
                                    (0usize, i18n::tr("独立文件页")),
                                    (1usize, i18n::tr("终端下方")),
                                ],
                            ) {
                                display_mode_action = Some(display_mode == 1);
                            }
                            ui.label(
                                RichText::new(i18n::tr("显示"))
                                    .size(10.0)
                                    .color(theme::faint()),
                            );
                        }
                    });
                });
            });
        if upload_picker {
            if let Some(paths) = rfd::FileDialog::new()
                .set_title(i18n::tr("选择要上传的文件"))
                .pick_files()
            {
                self.upload_paths(sftp, &paths);
            }
        }
        if download_clicked {
            if let Some(entry) = &selected {
                self.download_entry(sftp, entry);
            }
        }
        if refresh_clicked {
            self.refresh(sftp);
        }
        if new_dir_clicked {
            self.edit = Some(EditState {
                rename_from: None,
                input: String::new(),
            });
            self.delete = None;
        }
        if rename_clicked {
            if let Some(entry) = &selected {
                self.edit = Some(EditState {
                    rename_from: Some(entry.path.clone()),
                    input: entry.name.clone(),
                });
                self.delete = None;
            }
        }
        if delete_clicked {
            if let Some(entry) = &selected {
                self.delete = Some(DeleteRequest {
                    path: entry.path.clone(),
                    name: entry.name.clone(),
                    is_dir: entry.is_dir,
                });
                self.edit = None;
            }
        }
        if let Some(path) = copy_path {
            ui.ctx().copy_text(path);
            self.message = Some(i18n::tr("已复制远端路径").into());
        }
        if open_download_folder {
            let dir = self.download_dir.clone();
            let _ = std::fs::create_dir_all(&dir);
            #[cfg(target_os = "windows")]
            {
                let _ = std::process::Command::new("explorer").arg(&dir).spawn();
            }
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("open").arg(&dir).spawn();
            }
            #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
            {
                let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
            }
        }
        display_mode_action
    }

    fn draw_table(
        &mut self,
        ui: &mut Ui,
        sftp: Option<&SftpClient>,
        width: f32,
        table_height: f32,
    ) {
        let rows = self.visible_rows();
        let expanded_root = self.expanded.contains("/");
        let root_selected = self.selected.is_none() && self.current_dir == "/";
        ui.allocate_ui_with_layout(
            Vec2::new(width, table_height),
            Layout::top_down(Align::Min),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("remote-files-tree")
                    .auto_shrink([false, false])
                    .max_height(table_height)
                    .min_scrolled_height(table_height)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        let row_width = ui.available_width();
                        let mut action: Option<TreeAction> = None;
                        if self.ready {
                            let (root, _) = tree_row(
                                ui,
                                row_width,
                                "/",
                                0,
                                true,
                                expanded_root,
                                true,
                                "—",
                                i18n::tr("文件夹"),
                                "—",
                                "",
                                root_selected,
                                i18n::tr("根目录 /"),
                            );
                            let pointer = ui.ctx().pointer_interact_pos();
                            let chevron_right = root.rect.left() + 22.0;
                            if root.double_clicked()
                                || (root.clicked()
                                    && pointer
                                        .map(|position| position.x <= chevron_right)
                                        .unwrap_or(false))
                            {
                                action = Some(TreeAction::Toggle("/".to_string()));
                            } else if root.clicked() {
                                action = Some(TreeAction::SelectRoot);
                            }
                            root.context_menu(|ui| {
                                if ui.button(i18n::tr("在根目录新建文件夹")).clicked() {
                                    action = Some(TreeAction::NewFolder);
                                    ui.close_menu();
                                }
                                if ui.button(i18n::tr("设为上传目标")).clicked() {
                                    action = Some(TreeAction::SetUploadDir("/".to_string()));
                                    ui.close_menu();
                                }
                            });
                        } else {
                            files_empty_state(
                                ui,
                                if is_english() {
                                    "SFTP is connecting…"
                                } else {
                                    "SFTP 正在连接或尚未就绪…"
                                },
                                if is_english() {
                                    "Remote files will appear here once connected."
                                } else {
                                    "连接就绪后，远端文件会出现在这里。"
                                },
                            );
                        }
                        for row in &rows {
                            match row {
                                TreeRow::Loading(depth) => {
                                    tree_loading_row(ui, row_width, *depth, i18n::tr("正在读取…"));
                                }
                                TreeRow::Entry(entry, depth) => {
                                    let selected =
                                        self.selected.as_deref() == Some(entry.path.as_str());
                                    let is_expanded = self.expanded.contains(&entry.path);
                                    let time = if row_width >= 700.0 {
                                        format_time(entry.modified)
                                    } else {
                                        format_time_short(entry.modified)
                                    };
                                    let size = if entry.is_dir {
                                        "—".to_string()
                                    } else {
                                        format_bytes(entry.size)
                                    };
                                    let kind = file_type_label(entry);
                                    let permissions = permission_label(entry);
                                    let tooltip = entry_tooltip(entry);
                                    let (response, hover_action) = tree_row(
                                        ui,
                                        row_width,
                                        &entry.name,
                                        *depth,
                                        entry.is_dir,
                                        is_expanded,
                                        false,
                                        &size,
                                        kind,
                                        &permissions,
                                        &time,
                                        selected,
                                        &tooltip,
                                    );
                                    let pointer = ui.ctx().pointer_interact_pos();
                                    let chevron_right =
                                        response.rect.left() + 10.0 + *depth as f32 * INDENT + 22.0;
                                    let on_chevron = pointer
                                        .map(|position| position.x <= chevron_right)
                                        .unwrap_or(false);
                                    if hover_action {
                                        // Hover quick action: download a file,
                                        // or make a folder the upload target.
                                        action = Some(if entry.is_dir {
                                            TreeAction::SetUploadDir(entry.path.clone())
                                        } else {
                                            TreeAction::Download(entry.clone())
                                        });
                                    } else if response.double_clicked() {
                                        action = Some(if entry.is_dir {
                                            TreeAction::Toggle(entry.path.clone())
                                        } else {
                                            TreeAction::OpenFile(entry.clone())
                                        });
                                    } else if response.clicked() {
                                        action = Some(if entry.is_dir && on_chevron {
                                            TreeAction::Toggle(entry.path.clone())
                                        } else {
                                            TreeAction::SelectEntry(entry.clone())
                                        });
                                    }
                                    response.context_menu(|ui| {
                                        if entry.is_dir {
                                            if ui.button(i18n::tr("展开 / 收起")).clicked() {
                                                action =
                                                    Some(TreeAction::Toggle(entry.path.clone()));
                                                ui.close_menu();
                                            }
                                            if ui.button(i18n::tr("设为上传目标")).clicked() {
                                                action = Some(TreeAction::SetUploadDir(
                                                    entry.path.clone(),
                                                ));
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button(i18n::tr("重命名")).clicked() {
                                                action = Some(TreeAction::Rename(entry.clone()));
                                                ui.close_menu();
                                            }
                                            if ui.button(i18n::tr("删除")).clicked() {
                                                action = Some(TreeAction::Delete(entry.clone()));
                                                ui.close_menu();
                                            }
                                        } else {
                                            if ui.button(i18n::tr("打开（查看 / 编辑）")).clicked()
                                            {
                                                action = Some(TreeAction::OpenFile(entry.clone()));
                                                ui.close_menu();
                                            }
                                            if ui.button(i18n::tr("下载到默认文件夹")).clicked()
                                            {
                                                action = Some(TreeAction::Download(entry.clone()));
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button(i18n::tr("重命名")).clicked() {
                                                action = Some(TreeAction::Rename(entry.clone()));
                                                ui.close_menu();
                                            }
                                            if ui.button(i18n::tr("删除")).clicked() {
                                                action = Some(TreeAction::Delete(entry.clone()));
                                                ui.close_menu();
                                            }
                                        }
                                        if ui.button(i18n::tr("复制远端路径")).clicked() {
                                            action = Some(TreeAction::CopyPath(entry.path.clone()));
                                            ui.close_menu();
                                        }
                                    });
                                }
                            }
                        }
                        if self.ready
                            && expanded_root
                            && rows.is_empty()
                            && self.dirs.get("/").is_some_and(|entries| entries.is_empty())
                        {
                            files_empty_state(
                                ui,
                                if is_english() {
                                    "This directory is empty"
                                } else {
                                    "此目录为空"
                                },
                                if is_english() {
                                    "Drop files here to upload, or create a folder."
                                } else {
                                    "拖入文件即可上传到当前目录，也可以新建文件夹。"
                                },
                            );
                            ui.vertical_centered(|ui| {
                                if widgets::small_button(ui, i18n::tr("新建文件夹"), Btn::Ghost)
                                    .clicked()
                                {
                                    action = Some(TreeAction::NewFolder);
                                }
                            });
                        }
                        if let Some(action) = action {
                            match action {
                                TreeAction::Toggle(path) => self.toggle_dir(sftp, &path),
                                TreeAction::SelectRoot => {
                                    self.selected = None;
                                    self.current_dir = "/".to_string();
                                }
                                TreeAction::SelectEntry(entry) => self.select_entry(&entry),
                                TreeAction::OpenFile(entry) => self.open_editor(sftp, &entry),
                                TreeAction::Download(entry) => {
                                    self.select_entry(&entry);
                                    self.download_entry(sftp, &entry);
                                }
                                TreeAction::Rename(entry) => {
                                    self.select_entry(&entry);
                                    self.edit = Some(EditState {
                                        rename_from: Some(entry.path),
                                        input: entry.name,
                                    });
                                    self.delete = None;
                                }
                                TreeAction::Delete(entry) => {
                                    self.select_entry(&entry);
                                    self.delete = Some(DeleteRequest {
                                        path: entry.path,
                                        name: entry.name,
                                        is_dir: entry.is_dir,
                                    });
                                    self.edit = None;
                                }
                                TreeAction::SetUploadDir(path) => {
                                    self.current_dir = path.clone();
                                    if let Some(entry) = self
                                        .dirs
                                        .values()
                                        .flatten()
                                        .find(|entry| entry.path == path)
                                        .cloned()
                                    {
                                        self.selected = Some(entry.path);
                                    }
                                    self.message = Some(if is_english() {
                                        format!("Upload target: {path}")
                                    } else {
                                        format!("上传目标：{path}")
                                    });
                                }
                                TreeAction::CopyPath(path) => {
                                    ui.ctx().copy_text(path);
                                    self.message = Some(i18n::tr("已复制远端路径").into());
                                }
                                TreeAction::NewFolder => {
                                    self.current_dir = "/".to_string();
                                    self.edit = Some(EditState {
                                        rename_from: None,
                                        input: String::new(),
                                    });
                                    self.delete = None;
                                }
                            }
                        }
                    });
            },
        );
    }

    fn draw_footer(&mut self, ui: &mut Ui, width: f32) {
        egui::Frame::none()
            .fill(theme::panel())
            .inner_margin(Margin::symmetric(10.0, 5.0))
            .show(ui, |ui| {
                ui.set_width((width - 20.0).max(120.0));
                ui.horizontal(|ui| {
                    ui.set_height(FOOTER_HEIGHT - 10.0);
                    let message = self.remote_error.clone().or_else(|| self.message.clone());
                    if let Some(message) = message {
                        let color = if self.remote_error.is_some() {
                            theme::danger()
                        } else {
                            theme::muted()
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(truncate_chars(&message, 120))
                                    .size(10.0)
                                    .color(color),
                            )
                            .truncate(),
                        )
                        .on_hover_text(message);
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new("双击文件可预览或编辑；拖入文件可上传到当前目录。")
                                    .size(10.0)
                                    .color(theme::faint()),
                            )
                            .truncate(),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("↓ {}", self.download_dir.display()))
                                    .size(10.0)
                                    .color(theme::faint()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(if is_english() {
                            format!("Default downloads folder: {}", self.download_dir.display())
                        } else {
                            format!("默认下载文件夹：{}", self.download_dir.display())
                        });
                    });
                });
            });
    }

    fn draw_queue(
        &mut self,
        ui: &mut Ui,
        sftp: Option<&SftpClient>,
        width: f32,
        queue_height: f32,
    ) {
        let mut action: Option<TransferAction> = None;
        let mut clear_done = false;
        egui::Frame::none()
            .fill(theme::panel_alt())
            .inner_margin(Margin::symmetric(10.0, 0.0))
            .show(ui, |ui| {
                ui.set_width((width - 20.0).max(120.0));
                ui.allocate_ui_with_layout(
                    Vec2::new((width - 20.0).max(120.0), queue_height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let running = self
                                .transfers
                                .iter()
                                .filter(|t| {
                                    matches!(
                                        t.state,
                                        TransferState::Running | TransferState::Paused
                                    )
                                })
                                .count();
                            let done = self
                                .transfers
                                .iter()
                                .filter(|t| matches!(t.state, TransferState::Done))
                                .count();
                            let failed = self
                                .transfers
                                .iter()
                                .filter(|t| {
                                    matches!(
                                        t.state,
                                        TransferState::Failed | TransferState::Cancelled
                                    )
                                })
                                .count();
                            let counts = transfer_summary(running, done, failed, is_english());
                            ui.label(
                                RichText::new(counts)
                                    .font(theme::heading_font(10.0))
                                    .color(theme::text_dim()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled_ui(done > 0, |ui| {
                                        widgets::small_button(
                                            ui,
                                            i18n::tr("清除已完成"),
                                            Btn::Ghost,
                                        )
                                    })
                                    .inner
                                    .clicked()
                                {
                                    clear_done = true;
                                }
                            });
                        });
                        ui.add_space(2.0);
                        let list_height = (queue_height - 29.0).max(18.0);
                        egui::ScrollArea::vertical()
                            .id_salt("transfer-queue")
                            .auto_shrink([false, false])
                            .max_height(list_height)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let row_width = ui.available_width();
                                for transfer in &self.transfers {
                                    if let Some(clicked) = transfer_row(ui, row_width, transfer) {
                                        action = Some(clicked);
                                    }
                                }
                            });
                    },
                );
            });
        if clear_done {
            self.transfers
                .retain(|transfer| !matches!(transfer.state, TransferState::Done));
        }
        if let Some(action) = action {
            self.apply_transfer_action(sftp, action);
        }
    }

    fn apply_transfer_action(&mut self, sftp: Option<&SftpClient>, action: TransferAction) {
        let Some(sftp) = sftp else {
            self.message = Some(i18n::tr("SFTP 未连接").into());
            return;
        };
        match action {
            TransferAction::Pause(id) => {
                sftp.pause(id);
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) {
                    transfer.state = TransferState::Paused;
                    transfer.speed_bps = 0.0;
                }
            }
            TransferAction::Resume(id) => {
                sftp.resume(id);
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) {
                    transfer.state = TransferState::Running;
                    transfer.last_at = Instant::now();
                    transfer.last_done = transfer.done;
                }
            }
            TransferAction::Cancel(id) => {
                // State flips to Cancelled when the core confirms via
                // SftpEvent::Cancelled (partial file kept for resume).
                sftp.cancel(id);
            }
            TransferAction::Retry(id) => {
                // Re-issue under a fresh id; core auto-resumes from the
                // partial destination file's size.
                let new_id = self.next_id();
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) {
                    transfer.id = new_id;
                    transfer.state = TransferState::Running;
                    transfer.speed_bps = 0.0;
                    transfer.last_done = transfer.done;
                    transfer.last_at = Instant::now();
                    transfer.started = Instant::now();
                    transfer.elapsed = None;
                    if transfer.upload {
                        if let Ok(meta) = std::fs::metadata(&transfer.local) {
                            transfer.total = meta.len();
                        }
                        sftp.upload(new_id, transfer.local.clone(), transfer.remote.clone());
                    } else {
                        sftp.download(new_id, transfer.remote.clone(), transfer.local.clone());
                    }
                }
            }
        }
    }

    fn draw_edit_bar(&mut self, ui: &mut Ui, sftp: Option<&SftpClient>, width: f32) {
        if let Some(mut edit) = self.edit.clone() {
            let mut apply = false;
            let mut cancel = false;
            egui::Frame::none()
                .fill(theme::panel_alt())
                .inner_margin(Margin::symmetric(10.0, 5.0))
                .show(ui, |ui| {
                    ui.set_width((width - 20.0).max(120.0));
                    ui.horizontal(|ui| {
                        let label = if edit.rename_from.is_some() {
                            "重命名"
                        } else {
                            "新建文件夹"
                        };
                        ui.label(RichText::new(label).size(11.0).color(theme::text_dim()));
                        let input_width = (width - 220.0).clamp(120.0, 320.0);
                        let response = widgets::text_input(
                            ui,
                            &mut edit.input,
                            i18n::tr("名称"),
                            input_width,
                            26.0,
                            true,
                        );
                        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            apply = true;
                        }
                        if widgets::small_button(
                            ui,
                            if edit.rename_from.is_some() {
                                i18n::tr("重命名")
                            } else {
                                i18n::tr("新建文件夹")
                            },
                            Btn::Primary,
                        )
                        .clicked()
                        {
                            apply = true;
                        }
                        if widgets::small_button(ui, i18n::tr("取消"), Btn::Ghost).clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply {
                self.edit = Some(edit);
                self.confirm_edit(sftp);
            } else if cancel {
                self.edit = None;
            } else {
                self.edit = Some(edit);
            }
        } else if let Some(delete) = self.delete.clone() {
            let mut confirm = false;
            let mut cancel = false;
            egui::Frame::none()
                .fill(theme::alpha(theme::warn(), 12))
                .inner_margin(Margin::symmetric(10.0, 5.0))
                .show(ui, |ui| {
                    ui.set_width((width - 20.0).max(120.0));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(delete_confirm_text(
                                    &delete.name,
                                    delete.is_dir,
                                    is_english(),
                                ))
                                .size(11.0)
                                .color(theme::warn()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(delete_confirm_text(
                            &delete.name,
                            delete.is_dir,
                            is_english(),
                        ));
                        if widgets::small_button(ui, i18n::tr("确认删除"), Btn::Danger).clicked()
                        {
                            confirm = true;
                        }
                        if widgets::small_button(ui, i18n::tr("取消"), Btn::Ghost).clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirm {
                self.delete = None;
                self.confirm_delete(sftp);
            } else if cancel {
                self.delete = None;
            }
        }
    }

    /// Remote file preview / editor modal; rendered by `App::windows` so it
    /// sits above the regular UI with the same modal order as other dialogs.
    pub fn draw_editor(&mut self, ctx: &egui::Context, sftp: Option<&SftpClient>) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let connected = sftp.is_some();
        let mut save_requested = false;
        let mut reload_requested = false;
        let mut close_requested = false;
        let mut discard_requested = false;
        let width = 860.0_f32.min((ctx.screen_rect().width() - 32.0).max(320.0));
        let max_body_height = (ctx.screen_rect().height() - 220.0).clamp(240.0, 640.0);
        if editor.dirty() {
            // A banner from a previous save is stale once editing continues.
            editor.notice = None;
        }
        let name = editor.name.clone();
        let path = editor.path.clone();
        if !ctx.memory(|memory| memory.any_popup_open())
            && ctx.input(|input| input.key_pressed(egui::Key::Escape))
        {
            if editor.dirty() {
                editor.confirm_discard = true;
            } else {
                close_requested = true;
            }
        }
        widgets::modal(ctx, "sftp-file-editor", width, |ui| {
            if modal_header(ui, "编辑远端文件", Some((&name, theme::muted())), width) {
                if editor.dirty() {
                    editor.confirm_discard = true;
                } else {
                    close_requested = true;
                }
            }
            if editor.loaded
                && !editor.saving
                && ui.input(|input| {
                    (input.modifiers.ctrl || input.modifiers.command)
                        && input.key_pressed(egui::Key::S)
                })
            {
                save_requested = true;
            }
            egui::Frame::none()
                .inner_margin(Margin {
                    left: 16.0,
                    right: 16.0,
                    top: 12.0,
                    bottom: 8.0,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&path)
                                    .font(theme::mono_font(10.0))
                                    .color(theme::muted()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&path);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if editor.loading {
                                ui.label(
                                    RichText::new("正在读取远端文件…")
                                        .size(10.0)
                                        .color(theme::warn()),
                                );
                            } else if editor.saving {
                                ui.label(
                                    RichText::new("正在写回服务器…")
                                        .size(10.0)
                                        .color(theme::warn()),
                                );
                            } else if editor.dirty() {
                                ui.label(
                                    RichText::new("● 有未保存的修改")
                                        .size(10.0)
                                        .color(theme::warn()),
                                );
                            } else if editor.loaded {
                                if editor.notice.is_some() {
                                    ui.label(
                                        RichText::new("已保存并生效").size(10.0).color(theme::ok()),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("未修改").size(10.0).color(theme::muted()),
                                    );
                                }
                            }
                        });
                    });
                    if editor.loaded {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(editor_stats_text(
                                editor.content.lines().count(),
                                editor.content.len(),
                                is_english(),
                            ))
                            .size(10.0)
                            .color(theme::faint()),
                        );
                    }
                    ui.add_space(7.0);
                    if let Some(error) = &editor.error {
                        egui::Frame::none()
                            .fill(theme::alpha(theme::danger(), 18))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(Margin::symmetric(10.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(error).size(11.0).color(theme::danger()),
                                    )
                                    .wrap(),
                                );
                            });
                        ui.add_space(6.0);
                    }
                    if let Some(notice) = &editor.notice {
                        egui::Frame::none()
                            .fill(theme::alpha(theme::ok(), 16))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(Margin::symmetric(10.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(notice).size(11.0).color(theme::ok()),
                                    )
                                    .wrap(),
                                );
                            });
                        ui.add_space(6.0);
                    }
                    if editor.loaded {
                        let edit_height = (max_body_height - 78.0).max(140.0);
                        egui::Frame::none()
                            .fill(theme::input_bg())
                            .stroke(Stroke::new(1.0_f32, theme::border()))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(Margin::symmetric(10.0, 8.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::ScrollArea::vertical()
                                    .id_salt("sftp-editor-scroll")
                                    .auto_shrink([false, false])
                                    .max_height(edit_height)
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.add_enabled(
                                            !editor.saving,
                                            egui::TextEdit::multiline(&mut editor.content)
                                                .frame(false)
                                                .lock_focus(true)
                                                .font(theme::mono_font(12.0))
                                                .margin(Margin::symmetric(0.0, 0.0))
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(20),
                                        );
                                    });
                            });
                    } else if editor.loading {
                        ui.add_space(22.0);
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("正在从服务器读取文件…")
                                    .size(11.0)
                                    .color(theme::muted()),
                            );
                        });
                        ui.add_space(22.0);
                    } else {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(if connected {
                                "文件暂未加载，可点击「重新读取」重试。"
                            } else {
                                "SFTP 已断开，无法读取或保存该文件。"
                            })
                            .size(11.0)
                            .color(theme::muted()),
                        );
                        ui.add_space(12.0);
                    }
                });
            modal_footer(ui, width, |ui| {
                ui.horizontal(|ui| {
                    if editor.confirm_discard {
                        ui.label(
                            RichText::new("有未保存的修改。放弃后这些修改不会写入服务器。")
                                .size(11.0)
                                .color(theme::warn()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::small_button(ui, i18n::tr("放弃修改并关闭"), Btn::Danger)
                                .clicked()
                            {
                                discard_requested = true;
                            }
                            if widgets::small_button(ui, i18n::tr("继续编辑"), Btn::Primary)
                                .clicked()
                            {
                                editor.confirm_discard = false;
                            }
                        });
                    } else {
                        ui.label(
                            RichText::new("Ctrl+S 保存；保存后会写回服务器并读回校验。")
                                .size(10.0)
                                .color(theme::faint()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let can_save =
                                connected && editor.loaded && editor.dirty() && !editor.saving;
                            if ui
                                .add_enabled_ui(can_save, |ui| {
                                    widgets::small_button(
                                        ui,
                                        i18n::tr("保存并写回服务器"),
                                        Btn::Primary,
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                save_requested = true;
                            }
                            if ui
                                .add_enabled_ui(
                                    connected && editor.loaded && !editor.saving,
                                    |ui| {
                                        widgets::small_button(ui, i18n::tr("重新读取"), Btn::Ghost)
                                    },
                                )
                                .inner
                                .clicked()
                            {
                                reload_requested = true;
                            }
                            if widgets::small_button(ui, i18n::tr("关闭"), Btn::Ghost).clicked() {
                                if editor.dirty() {
                                    editor.confirm_discard = true;
                                } else {
                                    close_requested = true;
                                }
                            }
                        });
                    }
                });
            });
        });
        if save_requested {
            if let Some(sftp) = sftp {
                sftp.write_text(editor.path.clone(), editor.content.clone());
                editor.saving = true;
                editor.error = None;
                editor.notice = None;
                editor.confirm_discard = false;
            } else {
                editor.error = Some(i18n::tr("SFTP 连接已断开，无法写入远端文件").into());
                editor.notice = None;
            }
        }
        if reload_requested {
            if let Some(sftp) = sftp {
                editor.loading = true;
                editor.loaded = false;
                editor.error = None;
                editor.notice = None;
                editor.confirm_discard = false;
                sftp.read_text(editor.path.clone());
            } else {
                editor.error = Some(i18n::tr("SFTP 连接已断开，无法重新读取").into());
            }
        }
        if discard_requested {
            close_requested = true;
        }
        if close_requested {
            self.editor = None;
        } else {
            self.editor = Some(editor);
        }
    }
}

fn collect_tree_rows(
    dirs: &HashMap<String, Vec<RemoteEntry>>,
    expanded: &HashSet<String>,
    path: &str,
    depth: usize,
    rows: &mut Vec<TreeRow>,
    budget: &mut usize,
) {
    if depth > 24 || *budget == 0 {
        return;
    }
    let Some(entries) = dirs.get(path) else {
        rows.push(TreeRow::Loading(depth));
        return;
    };
    for entry in entries {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let is_dir = entry.is_dir;
        let child_path = entry.path.clone();
        rows.push(TreeRow::Entry(entry.clone(), depth));
        if is_dir && expanded.contains(&child_path) {
            collect_tree_rows(dirs, expanded, &child_path, depth + 1, rows, budget);
        }
    }
}

#[derive(Clone, Copy)]
struct FileColumns {
    x0: f32,
    name_right: f32,
    size_right: f32,
    kind_right: f32,
    permissions_right: f32,
    time_right: f32,
    show_details: bool,
}

impl FileColumns {
    fn new(rect: Rect) -> Self {
        let x0 = rect.left() + 10.0;
        let usable = (rect.width() - 20.0).max(60.0);
        // Keep the full five-column layout on the normal workspace / dock
        // width; on narrow docks fall back to name/size/time and expose the
        // full metadata in the row tooltip instead of overlapping columns.
        let show_details = usable >= 680.0;
        let (name_right, size_right, kind_right, permissions_right) = if show_details {
            (
                x0 + usable * 0.43,
                x0 + usable * 0.565,
                x0 + usable * 0.69,
                x0 + usable * 0.835,
            )
        } else {
            (
                x0 + usable * 0.56,
                x0 + usable * 0.72,
                x0 + usable * 0.72,
                x0 + usable * 0.72,
            )
        };
        Self {
            x0,
            name_right,
            size_right,
            kind_right,
            permissions_right,
            time_right: x0 + usable,
            show_details,
        }
    }
}

/// Render a POSIX mode the way `ls -l` does, e.g. `drwxr-xr-x` or `-rw-r--r--`.
fn permission_string(mode: u32, is_dir: bool) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        0o100000 => '-',
        _ if is_dir => 'd',
        _ => '-',
    };
    let mut text = String::with_capacity(10);
    text.push(kind);
    for (shift, special) in [(6u32, 0o4000u32), (3, 0o2000), (0, 0o1000)] {
        text.push(if mode & (4 << shift) != 0 { 'r' } else { '-' });
        text.push(if mode & (2 << shift) != 0 { 'w' } else { '-' });
        let executable = mode & (1 << shift) != 0;
        let special_bit = mode & special != 0;
        text.push(match (executable, special_bit) {
            (true, true) if special == 0o1000 => 't',
            (true, true) => 's',
            (false, true) if special == 0o1000 => 'T',
            (false, true) => 'S',
            (true, false) => 'x',
            (false, false) => '-',
        });
    }
    text
}

fn permission_label(entry: &RemoteEntry) -> String {
    entry
        .permissions
        .map(|mode| permission_string(mode, entry.is_dir))
        .unwrap_or_else(|| "—".into())
}

fn pick_lang(language: UiLanguage, zh: &'static str, en: &'static str) -> &'static str {
    if language == UiLanguage::En {
        en
    } else {
        zh
    }
}

/// Human-readable kind, derived from the SFTP `is_dir` flag, POSIX type bits
/// (when present) and the filename extension.
fn file_type_label(entry: &RemoteEntry) -> &'static str {
    file_type_label_for(entry, i18n::language())
}

fn file_type_label_for(entry: &RemoteEntry, language: UiLanguage) -> &'static str {
    if entry
        .permissions
        .is_some_and(|mode| mode & 0o170000 == 0o120000)
    {
        return pick_lang(language, "符号链接", "Symlink");
    }
    if entry.is_dir {
        return pick_lang(language, "文件夹", "Folder");
    }
    let lower = entry.name.to_ascii_lowercase();
    let extension = lower
        .rsplit_once('.')
        .and_then(|(stem, extension)| (!stem.is_empty()).then_some(extension))
        .unwrap_or("");
    match extension {
        "md" | "markdown" => "Markdown",
        "txt" => pick_lang(language, "文本", "Text"),
        "log" => pick_lang(language, "日志", "Log"),
        "json" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "ini" | "conf" | "cfg" | "config" => pick_lang(language, "配置", "Config"),
        "xml" => "XML",
        "csv" => "CSV",
        "rs" => "Rust",
        "py" => "Python",
        "js" => "JS",
        "ts" => "TS",
        "sh" | "bash" | "zsh" => "Shell",
        "html" | "htm" => "HTML",
        "css" => "CSS",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => {
            pick_lang(language, "图片", "Image")
        }
        "zip" | "gz" | "tgz" | "tar" | "bz2" | "xz" | "7z" | "rar" | "jar" => {
            pick_lang(language, "压缩包", "Archive")
        }
        "pdf" => "PDF",
        "doc" | "docx" => pick_lang(language, "文档", "Document"),
        "xls" | "xlsx" => pick_lang(language, "表格", "Spreadsheet"),
        "ppt" | "pptx" => pick_lang(language, "演示文稿", "Presentation"),
        _ => pick_lang(language, "文件", "File"),
    }
}

fn entry_tooltip(entry: &RemoteEntry) -> String {
    entry_tooltip_for(entry, i18n::language())
}

fn entry_tooltip_for(entry: &RemoteEntry, language: UiLanguage) -> String {
    let size = if entry.is_dir {
        "—".to_string()
    } else {
        format_bytes(entry.size)
    };
    let permissions = match entry.permissions {
        Some(mode) if language == UiLanguage::En => format!(
            "{} ({:04o})",
            permission_string(mode, entry.is_dir),
            mode & 0o7777
        ),
        Some(mode) => format!(
            "{}（{:04o}）",
            permission_string(mode, entry.is_dir),
            mode & 0o7777
        ),
        None => pick_lang(language, "未知", "Unknown").to_string(),
    };
    if language == UiLanguage::En {
        format!(
            "{}\nType: {}\nPermissions: {}\nSize: {}\nModified: {}",
            entry.path,
            file_type_label_for(entry, language),
            permissions,
            size,
            format_time(entry.modified)
        )
    } else {
        format!(
            "{}\n类型：{}\n权限：{}\n大小：{}\n修改：{}",
            entry.path,
            file_type_label_for(entry, language),
            permissions,
            size,
            format_time(entry.modified)
        )
    }
}

fn format_time_short(epoch_secs: Option<u64>) -> String {
    let Some(secs) = epoch_secs else {
        return "—".into();
    };
    Local
        .timestamp_opt(secs as i64, 0)
        .single()
        .map(|dt| dt.format("%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
}

fn file_header(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TABLE_HEADER_HEIGHT), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::panel_alt());
    let columns = FileColumns::new(rect);
    let font = FontId::proportional(10.0);
    let paint = |x: f32, align: Align2, label: &str| {
        ui.painter().text(
            Pos2::new(x, rect.center().y),
            align,
            label,
            font.clone(),
            theme::faint(),
        );
    };
    paint(columns.x0, Align2::LEFT_CENTER, i18n::tr("名称"));
    paint(columns.size_right, Align2::RIGHT_CENTER, i18n::tr("大小"));
    if columns.show_details {
        paint(columns.kind_right, Align2::RIGHT_CENTER, i18n::tr("类型"));
        paint(
            columns.permissions_right,
            Align2::RIGHT_CENTER,
            i18n::tr("权限"),
        );
    }
    paint(
        columns.time_right,
        Align2::RIGHT_CENTER,
        i18n::tr("修改时间"),
    );
    let line = Rect::from_min_size(
        Pos2::new(rect.left(), rect.bottom() - 1.0),
        Vec2::new(rect.width(), 1.0),
    );
    ui.painter().rect_filled(line, 0.0, theme::soft());
}

#[allow(clippy::too_many_arguments)]
fn tree_row(
    ui: &mut Ui,
    width: f32,
    name: &str,
    depth: usize,
    is_dir: bool,
    expanded: bool,
    is_root: bool,
    size: &str,
    kind: &str,
    permissions: &str,
    time: &str,
    selected: bool,
    tooltip: &str,
) -> (Response, bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::click());
    let hovered = response.hovered();
    // Row list, not cards: an inset rounded 明度 wash for hover/selected,
    // plus a slim accent tick on the selected row. No borders, no zebra.
    let wash = rect.shrink2(Vec2::new(6.0, 1.0));
    if selected {
        ui.painter()
            .rect_filled(wash, Rounding::same(6.0), theme::selection());
        let tick = Rect::from_min_size(
            Pos2::new(wash.left() + 2.0, rect.center().y - 7.0),
            Vec2::new(2.0, 14.0),
        );
        ui.painter()
            .rect_filled(tick, Rounding::same(1.0), theme::accent());
    } else if hovered {
        ui.painter()
            .rect_filled(wash, Rounding::same(6.0), theme::hover_bg());
    }
    let columns = FileColumns::new(rect);
    let indent = depth as f32 * INDENT;
    let x0 = rect.left() + 10.0 + indent;
    let center_y = rect.center().y;
    let right_name = columns.name_right.max(x0 + 38.0);
    let icon_center = Pos2::new(x0 + 20.0, center_y);
    let fg = if selected {
        theme::text()
    } else {
        theme::text_soft()
    };
    if is_dir {
        widgets::paint_triangle(
            ui.painter(),
            Pos2::new(x0 + 5.0, center_y),
            2.9,
            expanded,
            if hovered {
                theme::text()
            } else {
                theme::faint()
            },
        );
        widgets::paint_folder(
            ui.painter(),
            Rect::from_center_size(icon_center, Vec2::new(13.0, 13.0)),
            if is_root {
                theme::alpha(theme::accent(), 200)
            } else {
                theme::muted()
            },
        );
    } else {
        widgets::paint_file(
            ui.painter(),
            Rect::from_center_size(icon_center, Vec2::new(12.0, 12.0)),
            file_icon_color(name),
        );
    }
    let name_left = x0 + 34.0;
    let name_clip = Rect::from_min_max(
        Pos2::new(name_left, rect.top()),
        Pos2::new(right_name.max(name_left + 8.0), rect.bottom()),
    );
    ui.painter().with_clip_rect(name_clip).text(
        Pos2::new(name_left, center_y),
        Align2::LEFT_CENTER,
        name,
        if is_root {
            theme::mono_font(11.0)
        } else if is_dir {
            FontId::proportional(11.0)
        } else {
            theme::mono_font(11.0)
        },
        fg,
    );
    ui.painter().text(
        Pos2::new(columns.size_right, center_y),
        Align2::RIGHT_CENTER,
        size,
        theme::mono_font(10.0),
        if selected {
            theme::text_dim()
        } else {
            theme::muted()
        },
    );
    if columns.show_details {
        let detail_color = if selected {
            theme::text_dim()
        } else {
            theme::muted()
        };
        ui.painter().text(
            Pos2::new(columns.kind_right, center_y),
            Align2::RIGHT_CENTER,
            kind,
            FontId::proportional(10.0),
            detail_color,
        );
        ui.painter().text(
            Pos2::new(columns.permissions_right, center_y),
            Align2::RIGHT_CENTER,
            permissions,
            theme::mono_font(9.0),
            detail_color,
        );
    }
    let show_hover_action = hovered && !is_root && rect.width() >= 320.0;
    if !show_hover_action {
        ui.painter().text(
            Pos2::new(columns.time_right, center_y),
            Align2::RIGHT_CENTER,
            time,
            theme::mono_font(10.0),
            if selected {
                theme::text_dim()
            } else {
                theme::faint()
            },
        );
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, selected, name)
    });
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(ui.painter(), wash, Rounding::same(6.0));
    }
    // Hover quick action replaces the time column: 下载 for files,
    // 设为上传目标 for folders. The caller maps it to the same actions as
    // the context menu; clicking it must not also select/toggle the row.
    let mut hover_action = false;
    if show_hover_action {
        let label = if is_dir {
            i18n::tr("设为上传目标")
        } else {
            i18n::tr("下载")
        };
        let chip_w = if is_dir { 84.0 } else { 52.0 };
        let chip = Rect::from_min_size(
            Pos2::new(columns.time_right - chip_w, center_y - 10.0),
            Vec2::new(chip_w, 20.0),
        );
        ui.painter()
            .rect_filled(chip, Rounding::same(6.0), theme::input_bg());
        ui.painter().text(
            chip.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.0),
            theme::accent_text(),
        );
        let chip_response = ui
            .interact(
                chip,
                ui.id().with(("file-hover-action", tooltip)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        chip_response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        if enabled && chip_response.has_focus() {
            crate::ui::components::focus_ring(ui.painter(), chip, Rounding::same(6.0));
        }
        hover_action = chip_response.clicked();
    }
    if hovered && !hover_action {
        (response.on_hover_text(tooltip), hover_action)
    } else {
        (response, hover_action)
    }
}

/// Unified empty state: line folder icon + one line + hint. The caller adds
/// the primary action button (if any) right below, centred the same way.
fn files_empty_state(ui: &mut Ui, title: &str, hint: &str) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
        ui.painter().rect_stroke(
            rect,
            Rounding::same(12.0),
            Stroke::new(1.0_f32, theme::alpha(theme::accent(), 90)),
        );
        widgets::paint_folder(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::new(18.0, 18.0)),
            theme::alpha(theme::accent(), 200),
        );
        ui.add_space(12.0);
        ui.label(
            RichText::new(title)
                .font(theme::heading_font(13.0))
                .color(theme::text_soft()),
        );
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(hint).size(11.0).color(theme::muted())).wrap());
    });
    ui.add_space(12.0);
}

fn tree_loading_row(ui: &mut Ui, width: f32, depth: usize, label: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 23.0), Sense::hover());
    let x = rect.left() + 10.0 + depth as f32 * INDENT + 34.0;
    ui.painter().text(
        Pos2::new(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(10.0),
        theme::faint(),
    );
}

fn file_icon_color(name: &str) -> Color32 {
    let lower = name.to_lowercase();
    if [".jar", ".zip", ".gz", ".tgz", ".tar", ".bz2", ".xz", ".7z"]
        .iter()
        .any(|extension| lower.ends_with(extension))
    {
        theme::alpha(theme::warn(), 190)
    } else if [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".svg"]
        .iter()
        .any(|extension| lower.ends_with(extension))
    {
        theme::alpha(theme::cyan(), 190)
    } else {
        theme::muted()
    }
}

fn transfer_progress_fraction(transfer: &Transfer) -> f32 {
    if transfer.total > 0 {
        (transfer.done as f32 / transfer.total as f32).clamp(0.0, 1.0)
    } else if matches!(transfer.state, TransferState::Done) {
        1.0
    } else {
        0.0
    }
}

fn transfer_detail_text(transfer: &Transfer) -> String {
    let done = format_bytes(transfer.done);
    let total = format_bytes(transfer.total.max(transfer.done));
    if matches!(transfer.state, TransferState::Running) {
        let speed = if transfer.speed_bps > 0.0 {
            format!("{}/s", format_bytes(transfer.speed_bps as u64))
        } else {
            "—".to_string()
        };
        format!("{done} / {total} · {speed}")
    } else if matches!(transfer.state, TransferState::Done) {
        match transfer.elapsed {
            Some(elapsed) => format!("{total} · {:.1}s", elapsed.as_secs_f32()),
            None => total,
        }
    } else {
        format!("{done} / {total}")
    }
}

fn transfer_row(ui: &mut Ui, width: f32, transfer: &Transfer) -> Option<TransferAction> {
    let height = TRANSFER_ROW_HEIGHT;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if response.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(6.0, 1.0)),
            Rounding::same(6.0),
            theme::hover_bg(),
        );
    }
    let running = matches!(transfer.state, TransferState::Running);
    let paused = matches!(transfer.state, TransferState::Paused);
    let failed = matches!(transfer.state, TransferState::Failed);
    let cancelled = matches!(transfer.state, TransferState::Cancelled);
    let done = matches!(transfer.state, TransferState::Done);
    // Reserve a right-hand strip for pause/resume/cancel/retry buttons.
    let action_w = if running || paused {
        140.0
    } else if failed || cancelled {
        72.0
    } else {
        0.0
    };
    let content_right = rect.right() - action_w;
    let top_y = rect.top() + 11.0;
    let bottom_y = rect.top() + 25.0;
    let (arrow, arrow_color) = if failed {
        ("!", theme::danger())
    } else if cancelled {
        ("×", theme::muted())
    } else if paused {
        ("‖", theme::warn())
    } else if done {
        ("√", theme::faint())
    } else if transfer.upload {
        ("↑", theme::accent())
    } else {
        ("↓", theme::accent())
    };
    ui.painter().text(
        Pos2::new(rect.left() + 6.0, top_y),
        Align2::CENTER_CENTER,
        arrow,
        theme::mono_font(11.0),
        arrow_color,
    );
    let name_x = rect.left() + 18.0;
    let status_w = 60.0;
    let name_clip = Rect::from_min_max(
        Pos2::new(name_x, rect.top()),
        Pos2::new(
            (content_right - status_w - 4.0).max(name_x + 20.0),
            rect.bottom(),
        ),
    );
    let direction = i18n::tr(if transfer.upload { "上传" } else { "下载" });
    let name_text = format!("{direction}  {} → {}", transfer.name, transfer.dest);
    ui.painter().with_clip_rect(name_clip).text(
        Pos2::new(name_x, top_y),
        Align2::LEFT_CENTER,
        name_text,
        theme::mono_font(10.0),
        if done {
            theme::muted()
        } else {
            theme::text_dim()
        },
    );
    let fraction = transfer_progress_fraction(transfer);
    let (status_text, status_color) = if running {
        (format!("{:.0}%", fraction * 100.0), theme::text_dim())
    } else if paused {
        (i18n::tr("已暂停").to_string(), theme::warn())
    } else if done {
        (i18n::tr("完成").to_string(), theme::muted())
    } else if cancelled {
        (i18n::tr("已取消").to_string(), theme::muted())
    } else {
        (i18n::tr("失败").to_string(), theme::danger())
    };
    ui.painter().text(
        Pos2::new(content_right, top_y),
        Align2::RIGHT_CENTER,
        status_text,
        theme::mono_font(11.0),
        status_color,
    );
    let info_w = (rect.width() * 0.5).clamp(140.0, 250.0);
    let bar_w = (content_right - name_x - 8.0 - info_w).max(48.0);
    // Thin 3px progress bar; colour only carries state, at reduced alpha.
    let bar_bg = Rect::from_min_size(Pos2::new(name_x, bottom_y - 1.5), Vec2::new(bar_w, 3.0));
    ui.painter()
        .rect_filled(bar_bg, Rounding::same(1.5), theme::soft());
    if fraction > 0.0 {
        let fill = Rect::from_min_size(bar_bg.min, Vec2::new((bar_w * fraction).max(3.0), 3.0));
        let color = if failed {
            theme::alpha(theme::danger(), 210)
        } else if cancelled || paused {
            theme::muted()
        } else if done {
            theme::alpha(theme::ok(), 180)
        } else {
            theme::alpha(theme::accent(), 220)
        };
        ui.painter().rect_filled(fill, Rounding::same(1.5), color);
    }
    ui.painter().text(
        Pos2::new(content_right, bottom_y),
        Align2::RIGHT_CENTER,
        transfer_detail_text(transfer),
        theme::mono_font(9.0),
        if running {
            theme::text_dim()
        } else {
            theme::faint()
        },
    );
    if action_w <= 0.0 {
        return None;
    }
    let mut action = None;
    let strip = Rect::from_min_max(
        Pos2::new(content_right + 6.0, rect.top()),
        Pos2::new(rect.right(), rect.bottom()),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(strip), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if running || paused {
                if widgets::small_button(ui, i18n::tr("取消"), Btn::Ghost).clicked() {
                    action = Some(TransferAction::Cancel(transfer.id));
                }
                if running && widgets::small_button(ui, i18n::tr("暂停"), Btn::Ghost).clicked() {
                    action = Some(TransferAction::Pause(transfer.id));
                }
                if paused && widgets::small_button(ui, i18n::tr("继续"), Btn::Ghost).clicked() {
                    action = Some(TransferAction::Resume(transfer.id));
                }
            } else if (failed || cancelled)
                && widgets::small_button(ui, i18n::tr("重试"), Btn::Ghost).clicked()
            {
                action = Some(TransferAction::Retry(transfer.id));
            }
        });
    });
    action
}

fn format_time(epoch_secs: Option<u64>) -> String {
    let Some(secs) = epoch_secs else {
        return "—".into();
    };
    Local
        .timestamp_opt(secs as i64, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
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

fn modal_header(ui: &mut Ui, title: &str, badge: Option<(&str, Color32)>, width: f32) -> bool {
    let mut close = false;
    egui::Frame::none()
        .fill(theme::bg())
        .rounding(Rounding {
            nw: 12.0,
            ne: 12.0,
            sw: 0.0,
            se: 0.0,
        })
        .inner_margin(Margin::symmetric(16.0, 11.0))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .font(theme::heading_font(13.0))
                        .color(theme::text()),
                );
                if let Some((text, color)) = badge {
                    let _ = widgets::badge(
                        ui,
                        text,
                        color,
                        theme::alpha(color, 14),
                        theme::alpha(color, 70),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, widgets::ButtonIcon::Close, i18n::tr("关闭"))
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::border());
    close
}

fn modal_footer(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(theme::panel_alt())
        .rounding(Rounding {
            nw: 0.0,
            ne: 0.0,
            sw: 12.0,
            se: 12.0,
        })
        .inner_margin(Margin::symmetric(16.0, 9.0))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            add(ui);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool, permissions: Option<u32>) -> RemoteEntry {
        RemoteEntry {
            name: name.into(),
            path: format!("/{name}"),
            is_dir,
            size: 1024,
            modified: Some(0),
            permissions,
        }
    }

    fn transfer(
        upload: bool,
        done: u64,
        total: u64,
        state: TransferState,
        speed_bps: f64,
        elapsed: Option<Duration>,
    ) -> Transfer {
        Transfer {
            id: 1,
            name: "file.bin".into(),
            dest: if upload {
                "/srv/file.bin".into()
            } else {
                "C:/Downloads/file.bin".into()
            },
            local: PathBuf::from("file.bin"),
            remote: "/srv/file.bin".into(),
            upload,
            done,
            total,
            state,
            speed_bps,
            last_done: 0,
            last_at: Instant::now(),
            started: Instant::now(),
            elapsed,
        }
    }

    #[test]
    fn transfer_progress_helpers_cover_running_done_and_failed() {
        let mut item = transfer(
            false,
            1024 * 1024,
            4 * 1024 * 1024,
            TransferState::Running,
            512.0 * 1024.0,
            None,
        );
        assert!((transfer_progress_fraction(&item) - 0.25).abs() < 0.001);
        assert_eq!(transfer_detail_text(&item), "1.0 MB / 4.0 MB · 512.0 KB/s");

        item.done = 4 * 1024 * 1024;
        item.state = TransferState::Done;
        item.elapsed = Some(Duration::from_secs_f32(2.0));
        assert_eq!(transfer_progress_fraction(&item), 1.0);
        assert_eq!(transfer_detail_text(&item), "4.0 MB · 2.0s");

        item.done = 1024 * 1024;
        item.state = TransferState::Failed;
        assert_eq!(transfer_detail_text(&item), "1.0 MB / 4.0 MB");
    }

    #[test]
    fn transfer_queue_height_grows_for_progress_rows() {
        let mut panel = FilesPanel::default();
        assert_eq!(panel.queue_height(true, 600.0), 0.0);
        panel
            .transfers
            .push(transfer(true, 0, 1024, TransferState::Running, 0.0, None));
        assert!(panel.queue_height(true, 600.0) >= TRANSFER_ROW_HEIGHT + 28.0);
        // With far more transfers than fit, the queue grows with spare
        // height instead of staying at a fixed two rows.
        for _ in 0..40 {
            panel
                .transfers
                .push(transfer(true, 0, 1024, TransferState::Running, 0.0, None));
        }
        let short = panel.queue_height(true, 300.0);
        let tall = panel.queue_height(true, 900.0);
        assert!(
            tall > short,
            "queue should use spare height: {short} -> {tall}"
        );
        assert!(tall <= 900.0 * 0.45 + TRANSFER_ROW_HEIGHT);
    }

    #[test]
    fn transfer_queue_renders_direction_percent_and_bytes() {
        let ctx = egui::Context::default();
        theme::install_fonts(
            &ctx,
            rs_shell_core::config::UiFont::System,
            rs_shell_core::config::TerminalFont::Consolas,
        );
        let mut panel = FilesPanel::default();
        panel.transfers.push(transfer(
            true,
            2 * 1024 * 1024,
            8 * 1024 * 1024,
            TransferState::Running,
            512.0 * 1024.0,
            None,
        ));
        panel.transfers.push(transfer(
            false,
            1024 * 1024,
            4 * 1024 * 1024,
            TransferState::Running,
            256.0 * 1024.0,
            None,
        ));
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 560.0)));
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                panel.draw(ui, None, false);
            });
        });
        fn collect_texts(shape: &egui::epaint::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect_texts(shape, texts);
                    }
                }
                egui::epaint::Shape::Text(text) => texts.push(text.galley.text().to_string()),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        let all = texts.join("\n");
        assert!(all.contains("file.bin → /srv/file.bin"), "{all}");
        assert!(all.contains("file.bin → C:/Downloads/file.bin"), "{all}");
        assert!(all.contains("25%"), "{all}");
        assert!(all.contains("2.0 MB / 8.0 MB · 512.0 KB/s"), "{all}");
        assert!(all.contains("1.0 MB / 4.0 MB · 256.0 KB/s"), "{all}");
    }

    #[test]
    fn sftp_rows_show_posix_permissions_and_file_types() {
        assert_eq!(permission_string(0o040755, true), "drwxr-xr-x");
        assert_eq!(permission_string(0o100644, false), "-rw-r--r--");
        assert_eq!(permission_string(0o100755, false), "-rwxr-xr-x");
        assert_eq!(permission_string(0o104755, false), "-rwsr-xr-x");
        assert_eq!(permission_string(0o041777, true), "drwxrwxrwt");
        assert_eq!(permission_string(0o120777, false), "lrwxrwxrwx");
        assert_eq!(permission_label(&entry("x", false, None)), "—");

        let zh = UiLanguage::ZhCn;
        assert_eq!(
            file_type_label_for(&entry("config", true, None), zh),
            "文件夹"
        );
        assert_eq!(
            file_type_label_for(&entry("nginx.conf", false, None), zh),
            "配置"
        );
        assert_eq!(
            file_type_label_for(&entry("README.MD", false, None), zh),
            "Markdown"
        );
        assert_eq!(
            file_type_label_for(&entry("bundle.tar.gz", false, None), zh),
            "压缩包"
        );
        assert_eq!(
            file_type_label_for(&entry("photo.webp", false, None), zh),
            "图片"
        );
        assert_eq!(
            file_type_label_for(&entry("Makefile", false, None), zh),
            "文件"
        );
        assert_eq!(
            file_type_label_for(&entry("link", false, Some(0o120777)), zh),
            "符号链接"
        );

        let tooltip = entry_tooltip_for(&entry("notes.md", false, Some(0o100640)), zh);
        assert!(tooltip.contains("/notes.md"));
        assert!(tooltip.contains("类型：Markdown"));
        assert!(tooltip.contains("权限：-rw-r-----（0640）"));
    }

    #[test]
    fn english_file_types_tooltips_and_dynamic_messages() {
        let en = UiLanguage::En;
        assert_eq!(
            file_type_label_for(&entry("config", true, None), en),
            "Folder"
        );
        assert_eq!(
            file_type_label_for(&entry("nginx.conf", false, None), en),
            "Config"
        );
        assert_eq!(
            file_type_label_for(&entry("app.log", false, None), en),
            "Log"
        );
        assert_eq!(
            file_type_label_for(&entry("notes.txt", false, None), en),
            "Text"
        );
        assert_eq!(
            file_type_label_for(&entry("bundle.tar.gz", false, None), en),
            "Archive"
        );
        assert_eq!(
            file_type_label_for(&entry("photo.webp", false, None), en),
            "Image"
        );
        assert_eq!(
            file_type_label_for(&entry("report.docx", false, None), en),
            "Document"
        );
        assert_eq!(
            file_type_label_for(&entry("sheet.xlsx", false, None), en),
            "Spreadsheet"
        );
        assert_eq!(
            file_type_label_for(&entry("slides.pptx", false, None), en),
            "Presentation"
        );
        assert_eq!(
            file_type_label_for(&entry("Makefile", false, None), en),
            "File"
        );
        assert_eq!(
            file_type_label_for(&entry("link", false, Some(0o120777)), en),
            "Symlink"
        );
        assert_eq!(
            file_type_label_for(&entry("README.MD", false, None), en),
            "Markdown"
        );

        let tooltip = entry_tooltip_for(&entry("notes.md", false, Some(0o100640)), en);
        assert!(tooltip.contains("/notes.md"));
        assert!(tooltip.contains("Type: Markdown"));
        assert!(tooltip.contains("Permissions: -rw-r----- (0640)"));
        assert!(tooltip.contains("Size: "));
        assert!(tooltip.contains("Modified: "));
        assert!(!tooltip.contains("类型："));

        let unknown = entry_tooltip_for(&entry("Makefile", false, None), en);
        assert!(unknown.contains("Permissions: Unknown"));
        let folder = entry_tooltip_for(&entry("config", true, None), en);
        assert!(folder.contains("Type: Folder"));

        assert_eq!(
            upload_summary(0, 0, "/srv", true),
            "Nothing uploaded: folders cannot be uploaded yet."
        );
        assert_eq!(
            upload_summary(1, 0, "/srv", true),
            "Queued 1 upload task → /srv"
        );
        assert_eq!(
            upload_summary(2, 1, "/srv", true),
            "Queued 2 upload tasks to /srv; skipped 1 folder or unreadable item"
        );
        assert_eq!(
            upload_summary(1, 2, "/srv", true),
            "Queued 1 upload task to /srv; skipped 2 folders or unreadable items"
        );
        assert_eq!(
            upload_summary(1, 2, "/srv", false),
            "已加入 1 个上传任务到 /srv；忽略 2 个目录或不可读项"
        );
        assert_eq!(
            upload_summary(0, 0, "/srv", false),
            "未上传：暂不支持上传文件夹。"
        );

        assert_eq!(
            delete_confirm_text("logs", true, true),
            "Delete remote folder 'logs'? (Empty folders only)"
        );
        assert_eq!(
            delete_confirm_text("a.txt", false, true),
            "Delete remote file 'a.txt'?"
        );
        assert_eq!(
            delete_confirm_text("logs", true, false),
            "确认删除远端文件夹「logs」？（仅空目录）"
        );
        assert_eq!(
            delete_confirm_text("a.txt", false, false),
            "确认删除远端文件「a.txt」？"
        );

        assert_eq!(
            editor_stats_text(1, 1, true),
            "1 line · 1 byte · Saving overwrites the file of the same name on the server"
        );
        assert_eq!(
            editor_stats_text(20, 1024, true),
            "20 lines · 1024 bytes · Saving overwrites the file of the same name on the server"
        );
        assert_eq!(
            editor_stats_text(1, 1, false),
            "1 行 · 1 字节 · 保存会直接覆盖服务器上的同名文件"
        );

        assert_eq!(
            transfer_summary(1, 2, 0, true),
            "Transfers  1 running · 2 done"
        );
        assert_eq!(
            transfer_summary(1, 2, 3, true),
            "Transfers  1 running · 2 done · 3 failed"
        );
        assert_eq!(transfer_summary(1, 2, 0, false), "传输  1 进行中 · 2 完成");
        assert_eq!(
            transfer_summary(1, 2, 3, false),
            "传输  1 进行中 · 2 完成 · 3 失败"
        );
    }

    #[test]
    fn core_sftp_notices_are_localized_without_changing_payloads() {
        assert_eq!(
            localize_sftp_text("已创建目录 /srv/app", true),
            "Created folder /srv/app"
        );
        assert_eq!(
            localize_sftp_text("已删除文件 /tmp/a.txt", true),
            "Deleted file /tmp/a.txt"
        );
        assert_eq!(
            localize_sftp_text("已删除目录 /tmp/old", true),
            "Deleted folder /tmp/old"
        );
        assert_eq!(
            localize_sftp_text("已重命名 /a → /b", true),
            "Renamed /a → /b"
        );
        assert_eq!(
            localize_sftp_text("无法读取远端文件：permission denied", true),
            "Could not read the remote file: permission denied"
        );
        assert_eq!(
            localize_sftp_text("SFTP 不可用：connection reset", true),
            "SFTP is unavailable: connection reset"
        );
        assert_eq!(
            localize_sftp_text("这看起来是二进制文件，不能作为文本编辑", true),
            "This looks like a binary file and cannot be edited as text"
        );
        assert_eq!(
            localize_sftp_text("保存后读回的内容与编辑器不一致，文件可能未生效", true),
            "The content read back after saving does not match the editor; the file may not have taken effect"
        );
        assert_eq!(
            localize_sftp_text("raw backend error: timed out", true),
            "raw backend error: timed out"
        );
        // Chinese mode keeps every core notice exactly as authored.
        assert_eq!(
            localize_sftp_text("已创建目录 /srv/app", false),
            "已创建目录 /srv/app"
        );
    }

    #[test]
    fn file_columns_keep_five_columns_on_normal_width() {
        let wide = FileColumns::new(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 27.0)));
        assert!(wide.show_details);
        assert!(wide.name_right < wide.size_right);
        assert!(wide.size_right < wide.kind_right);
        assert!(wide.kind_right < wide.permissions_right);
        assert!(wide.permissions_right < wide.time_right);

        let narrow = FileColumns::new(Rect::from_min_size(Pos2::ZERO, Vec2::new(520.0, 27.0)));
        assert!(!narrow.show_details);
        assert!(narrow.name_right < narrow.size_right);
        assert!(narrow.size_right < narrow.time_right);
    }
}
