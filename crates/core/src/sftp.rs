//! SFTP file browser backend: list, upload, download, mkdir, rename, delete.
//!
//! Runs on its own channel, independent of the interactive shell. All requests
//! come from explicit human clicks in the UI; the AI layer cannot reach it.

use crossbeam_channel::{Receiver, Sender};
use russh::client;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::FileType;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
    },
    Upload {
        id: u64,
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

pub struct SftpClient {
    pub events: Receiver<SftpEvent>,
    requests: UnboundedSender<SftpRequest>,
}

impl SftpClient {
    pub fn list(&self, path: impl Into<String>) {
        let _ = self.requests.send(SftpRequest::List { path: path.into() });
    }

    pub fn download(&self, id: u64, remote: impl Into<String>, local: PathBuf) {
        let _ = self.requests.send(SftpRequest::Download {
            id,
            remote: remote.into(),
            local,
        });
    }

    pub fn upload(&self, id: u64, local: PathBuf, remote: impl Into<String>) {
        let _ = self.requests.send(SftpRequest::Upload {
            id,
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
            if let Err(e) = handle_request(&session, req, &ev_tx).await {
                let _ = ev_tx.send(SftpEvent::Error(e.to_string()));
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

async fn handle_request(
    sftp: &SftpSession,
    req: SftpRequest,
    ev_tx: &Sender<SftpEvent>,
) -> anyhow::Result<()> {
    match req {
        SftpRequest::List { path } => {
            let entries = remote_entries(sftp, &path).await?;
            let _ = ev_tx.send(SftpEvent::Listed { path, entries });
        }
        SftpRequest::Download { id, remote, local } => {
            let total = sftp.metadata(&remote).await?.size.unwrap_or(0);
            let mut remote_file = sftp.open(remote.clone()).await?;
            if let Some(dir) = local.parent() {
                tokio::fs::create_dir_all(dir).await.ok();
            }
            let mut local_file = tokio::fs::File::create(&local).await?;
            let mut buf = vec![0u8; CHUNK];
            let mut transferred = 0u64;
            let mut last_report = 0u64;
            loop {
                let n = remote_file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                local_file.write_all(&buf[..n]).await?;
                transferred += n as u64;
                if transferred - last_report >= PROGRESS_STEP_BYTES {
                    last_report = transferred;
                    let _ = ev_tx.send(SftpEvent::Progress {
                        id,
                        transferred,
                        total,
                    });
                }
            }
            local_file.flush().await?;
            let _ = ev_tx.send(SftpEvent::Progress {
                id,
                transferred,
                total: total.max(transferred),
            });
            let _ = ev_tx.send(SftpEvent::Finished {
                id,
                message: format!("已下载 {} → {}", remote, local.display()),
            });
        }
        SftpRequest::Upload { id, local, remote } => {
            let total = tokio::fs::metadata(&local).await?.len();
            let mut local_file = tokio::fs::File::open(&local).await?;
            let mut remote_file = sftp.create(remote.clone()).await?;
            let mut buf = vec![0u8; CHUNK];
            let mut transferred = 0u64;
            let mut last_report = 0u64;
            loop {
                let n = local_file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                remote_file.write_all(&buf[..n]).await?;
                transferred += n as u64;
                if transferred - last_report >= PROGRESS_STEP_BYTES {
                    last_report = transferred;
                    let _ = ev_tx.send(SftpEvent::Progress {
                        id,
                        transferred,
                        total,
                    });
                }
            }
            remote_file.flush().await?;
            let _ = ev_tx.send(SftpEvent::Progress {
                id,
                transferred,
                total: total.max(transferred),
            });
            let _ = ev_tx.send(SftpEvent::Finished {
                id,
                message: format!("已上传 {} → {}", local.display(), remote),
            });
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
