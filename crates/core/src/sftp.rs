//! SFTP file browser backend: list, upload, download, mkdir, rename, delete.
//!
//! Runs on its own channel, independent of the interactive shell. All requests
//! come from explicit human clicks in the UI; the AI layer cannot reach it.
//!
//! Transfers resume by size: when the destination already holds a partial
//! file (`0 < existing < total`), the transfer continues from that offset
//! instead of restarting. A destination at least as large as the source is
//! overwritten from scratch, preserving the previous replace semantics.
//! Running transfers can be paused / resumed / cancelled through
//! [`SftpClient::pause`], [`SftpClient::resume`] and [`SftpClient::cancel`];
//! cancelling keeps the partial file so a retry resumes from it. Requests
//! are processed sequentially on the one SFTP session, so a paused transfer
//! also holds up requests queued behind it.

use crossbeam_channel::{Receiver, Sender};
use russh::client;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileType, OpenFlags};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

const CHUNK: usize = 64 * 1024;
/// Report progress after every chunk so small files show intermediate progress
/// too, not only after the old 512 KiB threshold.
const PROGRESS_STEP_BYTES: u64 = CHUNK as u64;

#[derive(Debug, Clone)]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<u64>,
    pub permissions: Option<u32>,
}

#[derive(Debug)]
pub enum SftpRequest {
    List {
        path: String,
    },
    Download {
        id: u64,
        remote: String,
        local: PathBuf,
        /// Explicit resume offset; `None` auto-detects from the partial
        /// local file's size.
        resume_from: Option<u64>,
    },
    Upload {
        id: u64,
        local: PathBuf,
        remote: String,
        /// Explicit resume offset; `None` auto-detects from the partial
        /// remote file's size.
        resume_from: Option<u64>,
    },
    /// Download a remote file to a local temp file for external editing.
    /// Answered with [`SftpEvent::EditCopyReady`].
    DownloadForEdit {
        remote: String,
        local: PathBuf,
    },
    /// Upload an edited local temp file back over the remote original,
    /// verifying the remote size afterwards.
    /// Answered with [`SftpEvent::EditCopySaved`].
    UploadEdited {
        local: PathBuf,
        remote: String,
    },
    Mkdir {
        path: String,
    },
    RemoveFile {
        path: String,
    },
    RemoveDir {
        path: String,
    },
    Rename {
        from: String,
        to: String,
    },
    ReadText {
        path: String,
    },
    WriteText {
        path: String,
        content: String,
    },
    Close,
}

#[derive(Debug)]
pub enum SftpEvent {
    Ready,
    Listed {
        path: String,
        entries: Vec<RemoteEntry>,
    },
    Progress {
        id: u64,
        transferred: u64,
        total: u64,
    },
    Finished {
        id: u64,
        message: String,
    },
    /// A transfer was cancelled by the user. The partial destination file
    /// is kept, so retrying the same transfer resumes from `transferred`.
    Cancelled {
        id: u64,
        transferred: u64,
        total: u64,
    },
    /// Result of [`SftpRequest::DownloadForEdit`].
    EditCopyReady {
        remote: String,
        local: PathBuf,
        result: Result<u64, String>,
    },
    /// Result of [`SftpRequest::UploadEdited`] (bytes written back).
    EditCopySaved {
        remote: String,
        result: Result<u64, String>,
    },
    /// Result of reading a small remote text file for the preview/editor.
    FileText {
        path: String,
        result: Result<String, String>,
    },
    /// Result of writing + verifying an edited remote text file.
    FileSaved {
        path: String,
        result: Result<u64, String>,
    },
    Error(String),
}

const CONTROL_RUNNING: u8 = 0;
const CONTROL_PAUSED: u8 = 1;
const CONTROL_CANCELLED: u8 = 2;

/// Per-transfer pause/cancel flags shared between the UI thread (via
/// [`SftpClient`]) and the transfer loop. Keyed by transfer id.
type TransferControls = Arc<Mutex<HashMap<u64, Arc<AtomicU8>>>>;

pub struct SftpClient {
    pub events: Receiver<SftpEvent>,
    requests: UnboundedSender<SftpRequest>,
    controls: TransferControls,
}

impl SftpClient {
    pub fn list(&self, path: impl Into<String>) {
        let _ = self.requests.send(SftpRequest::List { path: path.into() });
    }

    pub fn download(&self, id: u64, remote: impl Into<String>, local: PathBuf) {
        self.download_resuming(id, remote, local, None);
    }

    /// Download, resuming from an explicit byte offset when given
    /// (`None` auto-detects a partial local file by size).
    pub fn download_resuming(
        &self,
        id: u64,
        remote: impl Into<String>,
        local: PathBuf,
        resume_from: Option<u64>,
    ) {
        self.register_control(id);
        let _ = self.requests.send(SftpRequest::Download {
            id,
            remote: remote.into(),
            local,
            resume_from,
        });
    }

    pub fn upload(&self, id: u64, local: PathBuf, remote: impl Into<String>) {
        self.upload_resuming(id, local, remote, None);
    }

    /// Upload, resuming from an explicit byte offset when given
    /// (`None` auto-detects a partial remote file by size).
    pub fn upload_resuming(
        &self,
        id: u64,
        local: PathBuf,
        remote: impl Into<String>,
        resume_from: Option<u64>,
    ) {
        self.register_control(id);
        let _ = self.requests.send(SftpRequest::Upload {
            id,
            local,
            remote: remote.into(),
            resume_from,
        });
    }

    fn register_control(&self, id: u64) {
        if let Ok(mut controls) = self.controls.lock() {
            controls.insert(id, Arc::new(AtomicU8::new(CONTROL_RUNNING)));
        }
    }

    fn set_control(&self, id: u64, state: u8) {
        if let Ok(controls) = self.controls.lock() {
            if let Some(control) = controls.get(&id) {
                control.store(state, Ordering::Relaxed);
            }
        }
    }

    /// Pause a queued or running transfer. It stops at the next chunk
    /// boundary and holds its place in the sequential queue until resumed
    /// or cancelled.
    pub fn pause(&self, id: u64) {
        self.set_control(id, CONTROL_PAUSED);
    }

    pub fn resume(&self, id: u64) {
        self.set_control(id, CONTROL_RUNNING);
    }

    /// Cancel a queued or running transfer. The partial destination file
    /// is kept for a later resume; [`SftpEvent::Cancelled`] reports how
    /// far it got.
    pub fn cancel(&self, id: u64) {
        self.set_control(id, CONTROL_CANCELLED);
    }

    /// Download `remote` to a local temp file for external editing.
    /// Answered with [`SftpEvent::EditCopyReady`].
    pub fn download_for_edit(&self, remote: impl Into<String>, local: PathBuf) {
        let _ = self.requests.send(SftpRequest::DownloadForEdit {
            remote: remote.into(),
            local,
        });
    }

    /// Write an edited local temp file back over `remote`, verifying the
    /// remote size afterwards. Answered with [`SftpEvent::EditCopySaved`].
    pub fn upload_edited(&self, local: PathBuf, remote: impl Into<String>) {
        let _ = self.requests.send(SftpRequest::UploadEdited {
            local,
            remote: remote.into(),
        });
    }

    pub fn mkdir(&self, path: impl Into<String>) {
        let _ = self.requests.send(SftpRequest::Mkdir { path: path.into() });
    }

    pub fn remove_file(&self, path: impl Into<String>) {
        let _ = self
            .requests
            .send(SftpRequest::RemoveFile { path: path.into() });
    }

    pub fn remove_dir(&self, path: impl Into<String>) {
        let _ = self
            .requests
            .send(SftpRequest::RemoveDir { path: path.into() });
    }

    pub fn rename(&self, from: impl Into<String>, to: impl Into<String>) {
        let _ = self.requests.send(SftpRequest::Rename {
            from: from.into(),
            to: to.into(),
        });
    }

    /// Read a UTF-8 text file (at most 512 KiB) for preview / editing.
    pub fn read_text(&self, path: impl Into<String>) {
        let _ = self
            .requests
            .send(SftpRequest::ReadText { path: path.into() });
    }

    /// Replace a remote text file and verify by reading it back.
    pub fn write_text(&self, path: impl Into<String>, content: String) {
        let _ = self.requests.send(SftpRequest::WriteText {
            path: path.into(),
            content,
        });
    }

    pub fn close(&self) {
        let _ = self.requests.send(SftpRequest::Close);
    }
}

pub fn spawn<H>(handle: std::sync::Arc<client::Handle<H>>) -> SftpClient
where
    H: client::Handler + Send + 'static,
{
    let (req_tx, mut req_rx) = unbounded_channel::<SftpRequest>();
    let (ev_tx, ev_rx) = crossbeam_channel::unbounded();
    let controls: TransferControls = Arc::new(Mutex::new(HashMap::new()));
    let task_controls = controls.clone();

    tokio::spawn(async move {
        let session = match open(handle).await {
            Ok(s) => s,
            Err(e) => {
                let _ = ev_tx.send(SftpEvent::Error(format!("SFTP 不可用：{e}")));
                return;
            }
        };
        let _ = ev_tx.send(SftpEvent::Ready);

        while let Some(req) = req_rx.recv().await {
            let closed = matches!(req, SftpRequest::Close);
            let transfer_id = match &req {
                SftpRequest::Download { id, .. } | SftpRequest::Upload { id, .. } => Some(*id),
                _ => None,
            };
            if let Err(e) = handle_request(&session, req, &ev_tx, &task_controls).await {
                let _ = ev_tx.send(SftpEvent::Error(e.to_string()));
            }
            if let Some(id) = transfer_id {
                if let Ok(mut controls) = task_controls.lock() {
                    controls.remove(&id);
                }
            }
            if closed {
                break;
            }
        }
        let _ = session.close().await;
    });

    SftpClient {
        events: ev_rx,
        requests: req_tx,
        controls,
    }
}

async fn open<H>(handle: std::sync::Arc<client::Handle<H>>) -> anyhow::Result<SftpSession>
where
    H: client::Handler + Send + 'static,
{
    let channel = handle.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    let stream = channel.into_stream();
    let sftp = SftpSession::new(stream).await?;
    sftp.set_timeout(30);
    Ok(sftp)
}

async fn remote_entries(sftp: &SftpSession, path: &str) -> anyhow::Result<Vec<RemoteEntry>> {
    let dir = sftp.read_dir(path).await?;
    let mut entries = Vec::new();
    for entry in dir {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let meta = entry.metadata();
        entries.push(RemoteEntry {
            name,
            path: entry.path(),
            is_dir: matches!(entry.file_type(), FileType::Dir),
            size: meta.size.unwrap_or(0),
            modified: meta.mtime.map(u64::from),
            permissions: meta.permissions,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// Decide the resume offset for a transfer: an explicit offset wins when it
/// is inside the file; otherwise a partial destination (`0 < existing <
/// total`) resumes from its size. Anything else restarts from zero (and the
/// caller truncates), preserving overwrite semantics for complete files.
fn resume_offset(explicit: Option<u64>, existing: u64, total: u64) -> u64 {
    if let Some(offset) = explicit {
        if offset > 0 && offset < total {
            return offset;
        }
        return 0;
    }
    if existing > 0 && existing < total {
        existing
    } else {
        0
    }
}

fn control_flag(controls: &TransferControls, id: u64) -> Option<Arc<AtomicU8>> {
    controls.lock().ok()?.get(&id).cloned()
}

/// Wait while paused; returns `false` when the transfer was cancelled.
/// Checked once per chunk, so pause/cancel latency is one chunk (64 KiB).
async fn wait_while_paused(control: &Option<Arc<AtomicU8>>) -> bool {
    loop {
        match control.as_ref().map(|c| c.load(Ordering::Relaxed)) {
            Some(CONTROL_CANCELLED) => return false,
            Some(CONTROL_PAUSED) => {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            }
            _ => return true,
        }
    }
}

fn report_progress(ev_tx: &Sender<SftpEvent>, id: u64, transferred: u64, total: u64) {
    let _ = ev_tx.send(SftpEvent::Progress {
        id,
        transferred,
        total,
    });
}

async fn download_transfer(
    sftp: &SftpSession,
    id: u64,
    remote: String,
    local: PathBuf,
    resume_from: Option<u64>,
    ev_tx: &Sender<SftpEvent>,
    controls: &TransferControls,
) -> anyhow::Result<()> {
    let total = sftp.metadata(&remote).await?.size.unwrap_or(0);
    if let Some(dir) = local.parent() {
        tokio::fs::create_dir_all(dir).await.ok();
    }
    let existing = tokio::fs::metadata(&local)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    let mut offset = resume_offset(resume_from, existing, total);

    let mut remote_file = sftp.open(remote.clone()).await?;
    if offset > 0
        && remote_file
            .seek(std::io::SeekFrom::Start(offset))
            .await
            .is_err()
    {
        // Server/session cannot seek: fall back to a full download.
        offset = 0;
        remote_file = sftp.open(remote.clone()).await?;
    }
    let mut local_file = if offset > 0 {
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&local)
            .await?;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        file
    } else {
        tokio::fs::File::create(&local).await?
    };

    let control = control_flag(controls, id);
    let mut buf = vec![0u8; CHUNK];
    let mut transferred = offset;
    let mut last_report = transferred;
    if offset > 0 {
        report_progress(ev_tx, id, transferred, total);
    }
    loop {
        if !wait_while_paused(&control).await {
            local_file.flush().await.ok();
            let _ = ev_tx.send(SftpEvent::Cancelled {
                id,
                transferred,
                total,
            });
            return Ok(());
        }
        let n = remote_file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        local_file.write_all(&buf[..n]).await?;
        transferred += n as u64;
        if transferred - last_report >= PROGRESS_STEP_BYTES {
            last_report = transferred;
            report_progress(ev_tx, id, transferred, total);
        }
    }
    local_file.flush().await?;
    report_progress(ev_tx, id, transferred, total.max(transferred));
    let resumed = if offset > 0 {
        format!("（断点续传自 {}）", crate::monitor::format_bytes(offset))
    } else {
        String::new()
    };
    let _ = ev_tx.send(SftpEvent::Finished {
        id,
        message: format!("已下载 {} → {}{resumed}", remote, local.display()),
    });
    Ok(())
}

async fn upload_transfer(
    sftp: &SftpSession,
    id: u64,
    local: PathBuf,
    remote: String,
    resume_from: Option<u64>,
    ev_tx: &Sender<SftpEvent>,
    controls: &TransferControls,
) -> anyhow::Result<()> {
    let total = tokio::fs::metadata(&local).await?.len();
    let existing = sftp
        .metadata(&remote)
        .await
        .ok()
        .and_then(|meta| meta.size)
        .unwrap_or(0);
    let mut offset = resume_offset(resume_from, existing, total);

    let mut local_file = tokio::fs::File::open(&local).await?;
    let mut remote_file = if offset > 0 {
        // Open without TRUNCATE so the partial remote file survives, then
        // seek both sides to the resume offset. If the server rejects the
        // seek/write-at-offset, fall back to a full upload below.
        match sftp
            .open_with_flags(remote.clone(), OpenFlags::WRITE | OpenFlags::CREATE)
            .await
        {
            Ok(mut file) => {
                if file.seek(std::io::SeekFrom::Start(offset)).await.is_ok()
                    && local_file
                        .seek(std::io::SeekFrom::Start(offset))
                        .await
                        .is_ok()
                {
                    file
                } else {
                    offset = 0;
                    local_file.seek(std::io::SeekFrom::Start(0)).await?;
                    sftp.create(remote.clone()).await?
                }
            }
            Err(_) => {
                offset = 0;
                sftp.create(remote.clone()).await?
            }
        }
    } else {
        sftp.create(remote.clone()).await?
    };

    let control = control_flag(controls, id);
    let mut buf = vec![0u8; CHUNK];
    let mut transferred = offset;
    let mut last_report = transferred;
    if offset > 0 {
        report_progress(ev_tx, id, transferred, total);
    }
    loop {
        if !wait_while_paused(&control).await {
            remote_file.flush().await.ok();
            let _ = ev_tx.send(SftpEvent::Cancelled {
                id,
                transferred,
                total,
            });
            return Ok(());
        }
        let n = local_file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        remote_file.write_all(&buf[..n]).await?;
        transferred += n as u64;
        if transferred - last_report >= PROGRESS_STEP_BYTES {
            last_report = transferred;
            report_progress(ev_tx, id, transferred, total);
        }
    }
    remote_file.flush().await?;
    report_progress(ev_tx, id, transferred, total.max(transferred));
    let resumed = if offset > 0 {
        format!("（断点续传自 {}）", crate::monitor::format_bytes(offset))
    } else {
        String::new()
    };
    let _ = ev_tx.send(SftpEvent::Finished {
        id,
        message: format!("已上传 {} → {}{resumed}", local.display(), remote),
    });
    Ok(())
}

/// Download a remote file to a local temp copy for external editing.
/// Returns bytes downloaded. No size limit (unlike the text editor path);
/// the caller owns the temp file and its cleanup.
async fn download_for_edit(
    sftp: &SftpSession,
    remote: &str,
    local: &PathBuf,
) -> Result<u64, String> {
    let mut remote_file = sftp
        .open(remote)
        .await
        .map_err(|error| format!("无法读取远端文件：{error}"))?;
    if let Some(dir) = local.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|error| format!("无法创建本地临时目录：{error}"))?;
    }
    let mut local_file = tokio::fs::File::create(local)
        .await
        .map_err(|error| format!("无法创建本地临时文件：{error}"))?;
    let mut buf = vec![0u8; CHUNK];
    let mut transferred = 0u64;
    loop {
        let n = remote_file
            .read(&mut buf)
            .await
            .map_err(|error| format!("读取远端文件中途失败：{error}"))?;
        if n == 0 {
            break;
        }
        local_file
            .write_all(&buf[..n])
            .await
            .map_err(|error| format!("写入本地临时文件失败：{error}"))?;
        transferred += n as u64;
    }
    local_file
        .flush()
        .await
        .map_err(|error| format!("写入本地临时文件失败：{error}"))?;
    Ok(transferred)
}

/// Write an edited local temp copy back over the remote original and verify
/// the remote size matches. Returns bytes written.
async fn upload_edited(sftp: &SftpSession, local: &PathBuf, remote: &str) -> Result<u64, String> {
    let total = tokio::fs::metadata(local)
        .await
        .map_err(|error| format!("无法读取本地临时文件：{error}"))?
        .len();
    let mut local_file = tokio::fs::File::open(local)
        .await
        .map_err(|error| format!("无法读取本地临时文件：{error}"))?;
    let mut remote_file = sftp
        .create(remote)
        .await
        .map_err(|error| format!("无法打开远端文件用于写入：{error}"))?;
    let mut buf = vec![0u8; CHUNK];
    let mut transferred = 0u64;
    loop {
        let n = local_file
            .read(&mut buf)
            .await
            .map_err(|error| format!("读取本地临时文件中途失败：{error}"))?;
        if n == 0 {
            break;
        }
        remote_file
            .write_all(&buf[..n])
            .await
            .map_err(|error| format!("写入远端文件失败：{error}"))?;
        transferred += n as u64;
    }
    remote_file
        .flush()
        .await
        .map_err(|error| format!("刷新远端文件失败：{error}"))?;
    drop(remote_file);
    let remote_size = sftp
        .metadata(remote)
        .await
        .map_err(|error| format!("回传后无法验证远端文件：{error}"))?
        .size
        .unwrap_or(0);
    if remote_size != total || transferred != total {
        return Err(format!(
            "回传后远端大小不一致（本地 {total} 字节，远端 {remote_size} 字节）"
        ));
    }
    Ok(transferred)
}

async fn handle_request(
    sftp: &SftpSession,
    req: SftpRequest,
    ev_tx: &Sender<SftpEvent>,
    controls: &TransferControls,
) -> anyhow::Result<()> {
    match req {
        SftpRequest::List { path } => {
            let entries = remote_entries(sftp, &path).await?;
            let _ = ev_tx.send(SftpEvent::Listed { path, entries });
        }
        SftpRequest::Download {
            id,
            remote,
            local,
            resume_from,
        } => {
            download_transfer(sftp, id, remote, local, resume_from, ev_tx, controls).await?;
        }
        SftpRequest::Upload {
            id,
            local,
            remote,
            resume_from,
        } => {
            upload_transfer(sftp, id, local, remote, resume_from, ev_tx, controls).await?;
        }
        SftpRequest::DownloadForEdit { remote, local } => {
            let result = download_for_edit(sftp, &remote, &local).await;
            let _ = ev_tx.send(SftpEvent::EditCopyReady {
                remote,
                local,
                result,
            });
        }
        SftpRequest::UploadEdited { local, remote } => {
            let result = upload_edited(sftp, &local, &remote).await;
            let _ = ev_tx.send(SftpEvent::EditCopySaved { remote, result });
        }
        SftpRequest::Mkdir { path } => {
            sftp.create_dir(path.clone()).await?;
            let _ = ev_tx.send(SftpEvent::Finished {
                id: 0,
                message: format!("已创建目录 {path}"),
            });
        }
        SftpRequest::RemoveFile { path } => {
            sftp.remove_file(path.clone()).await?;
            let _ = ev_tx.send(SftpEvent::Finished {
                id: 0,
                message: format!("已删除文件 {path}"),
            });
        }
        SftpRequest::RemoveDir { path } => {
            sftp.remove_dir(path.clone()).await?;
            let _ = ev_tx.send(SftpEvent::Finished {
                id: 0,
                message: format!("已删除目录 {path}"),
            });
        }
        SftpRequest::Rename { from, to } => {
            sftp.rename(from.clone(), to.clone()).await?;
            let _ = ev_tx.send(SftpEvent::Finished {
                id: 0,
                message: format!("已重命名 {from} → {to}"),
            });
        }
        SftpRequest::ReadText { path } => {
            let result = read_remote_text(sftp, &path).await;
            let _ = ev_tx.send(SftpEvent::FileText { path, result });
        }
        SftpRequest::WriteText { path, content } => {
            let result = write_remote_text(sftp, &path, &content).await;
            let _ = ev_tx.send(SftpEvent::FileSaved { path, result });
        }
        SftpRequest::Close => {}
    }
    Ok(())
}

const TEXT_FILE_LIMIT: u64 = 512 * 1024;

async fn read_remote_text(sftp: &SftpSession, path: &str) -> Result<String, String> {
    let meta = sftp
        .metadata(path)
        .await
        .map_err(|error| format!("无法读取远端文件信息：{error}"))?;
    if meta.size.unwrap_or(0) > TEXT_FILE_LIMIT {
        return Err("文件超过 512 KiB，暂不支持在文本编辑器中打开".into());
    }
    let mut file = sftp
        .open(path)
        .await
        .map_err(|error| format!("无法读取远端文件：{error}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .await
        .map_err(|error| format!("读取远端文件中途失败：{error}"))?;
    if bytes.len() as u64 > TEXT_FILE_LIMIT {
        return Err("文件超过 512 KiB，暂不支持在文本编辑器中打开".into());
    }
    if bytes.contains(&0) {
        return Err("这看起来是二进制文件，不能作为文本编辑".into());
    }
    String::from_utf8(bytes).map_err(|_| "文件不是有效的 UTF-8 文本，不能作为文本编辑".into())
}

async fn write_remote_text(sftp: &SftpSession, path: &str, content: &str) -> Result<u64, String> {
    if content.len() as u64 > TEXT_FILE_LIMIT * 4 {
        return Err("待保存内容过大，已拒绝写入".into());
    }
    {
        let mut file = sftp
            .create(path)
            .await
            .map_err(|error| format!("无法打开远端文件用于写入：{error}"))?;
        file.write_all(content.as_bytes())
            .await
            .map_err(|error| format!("写入远端文件失败：{error}"))?;
        file.flush()
            .await
            .map_err(|error| format!("刷新远端文件失败：{error}"))?;
    }
    // Read the file back from the server. A save is reported as successful
    // only when the remote copy matches the editor byte-for-byte.
    let mut verify = sftp
        .open(path)
        .await
        .map_err(|error| format!("保存后无法重新打开文件验证：{error}"))?;
    let mut bytes = Vec::new();
    verify
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| format!("保存后读回失败：{error}"))?;
    if bytes != content.as_bytes() {
        return Err("保存后读回的内容与编辑器不一致，文件可能未生效".into());
    }
    Ok(bytes.len() as u64)
}

pub fn join_remote(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir == "/" {
        format!("/{name}")
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

pub fn parent_remote(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    match trimmed.rsplit_once('/') {
        Some(("", _)) => "/".to_string(),
        Some((parent, _)) => parent.to_string(),
        None => ".".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_offset_rules() {
        // Partial destination resumes from its size.
        assert_eq!(resume_offset(None, 400, 1000), 400);
        // No partial / complete / oversized destination restarts (overwrite).
        assert_eq!(resume_offset(None, 0, 1000), 0);
        assert_eq!(resume_offset(None, 1000, 1000), 0);
        assert_eq!(resume_offset(None, 1500, 1000), 0);
        // Explicit offset wins when inside the file, ignored otherwise.
        assert_eq!(resume_offset(Some(250), 400, 1000), 250);
        assert_eq!(resume_offset(Some(1000), 400, 1000), 0);
        assert_eq!(resume_offset(Some(0), 400, 1000), 0);
    }

    #[test]
    fn remote_path_helpers() {
        assert_eq!(join_remote("/", "etc"), "/etc");
        assert_eq!(join_remote("/var", "log"), "/var/log");
        assert_eq!(join_remote(".", "a"), "./a");
        assert_eq!(parent_remote("/var/log"), "/var");
        assert_eq!(parent_remote("/var"), "/");
        assert_eq!(parent_remote("/"), "/");
        assert_eq!(parent_remote("rel"), ".");
    }
}
