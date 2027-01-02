//! SSH transport: interactive PTY shell, host-key trust-on-first-use,
//! monitoring probes, and wiring to the SFTP channel.
//!
//! Deliberate omissions: there is no `exec` API for the UI and no path from
//! [`crate::ai`] to a session. AI text can only arrive through
//! [`SshSession::insert_text`], which sanitizes a single line and never presses
//! Enter. Keystrokes use [`SshSession::send_key`] and come from the terminal
//! widget, i.e. from the human.

use crate::config::{TunnelKind, TunnelRule};
use crate::monitor::{
    parse_probe, parse_system_info, CpuNetSample, Metrics, SystemInfo, PROBE_SCRIPT,
    SYSTEM_INFO_SCRIPT,
};
use crate::safety::{sanitize_for_insert, InsertError};
use crate::sftp::{self, SftpClient};
use anyhow::Context;
use crossbeam_channel::{Receiver, Sender};
use russh::client::{self, Handle};
use russh::keys::{load_secret_key, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::sync::watch;

#[derive(Clone)]
pub enum AuthMaterial {
    Password(String),
    PrivateKey {
        path: PathBuf,
        passphrase: Option<String>,
    },
}

/// One ProxyJump hop. Auth material is resolved by the UI (from the jump
/// profile's stored credential, or the same material as the target for a
/// literal `user@host` hop); core never reads config or secrets itself.
#[derive(Clone)]
pub struct ProxyJump {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: AuthMaterial,
    pub known_host_key: Option<String>,
}

#[derive(Clone)]
pub struct ConnectRequest {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: AuthMaterial,
    /// Previously trusted fingerprint, if any. `None` means TOFU.
    pub known_host_key: Option<String>,
    pub cols: u16,
    pub rows: u16,
    /// SFTP-only sessions authenticate, open the SFTP subsystem and never
    /// request a PTY or a shell.
    pub sftp_only: bool,
    /// Optional single ProxyJump hop; the target connection is tunnelled
    /// through a direct-tcpip channel on the authenticated jump session.
    pub proxy_jump: Option<Box<ProxyJump>>,
}

impl ConnectRequest {
    pub fn new(host: impl Into<String>, port: u16, username: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port,
            username: username.into(),
            auth: AuthMaterial::Password(String::new()),
            known_host_key: None,
            cols: 120,
            rows: 30,
            sftp_only: false,
            proxy_jump: None,
        }
    }
}

pub enum SessionEvent {
    Connected {
        fingerprint: String,
        new_host_key: bool,
        sftp: SftpClient,
    },
    Data(Vec<u8>),
    Metrics(Metrics),
    /// Result of the fixed read-only `SessionCommand::SystemInfo` query.
    SystemInfo {
        request_id: u64,
        result: Result<SystemInfo, String>,
    },
    Notice(String),
    /// Result of an approved `exec` request (stdout + stderr merged).
    ExecResult {
        id: u64,
        output: String,
        exit_status: Option<u32>,
    },
    Closed {
        exit_status: Option<u32>,
        message: String,
    },
    Error(String),
    Tunnel {
        rule_id: String,
        state: TunnelRunState,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunnelRunState {
    Starting,
    Running,
    Stopped,
    Failed,
}

enum SessionCommand {
    /// Human keystrokes. May contain Enter.
    Key(Vec<u8>),
    /// AI/assistant text: single line, never executes.
    Insert(String),
    Resize {
        cols: u16,
        rows: u16,
    },
    Probe,
    /// Fixed read-only OS / host metadata query (used by the Agent tool).
    SystemInfo {
        request_id: u64,
    },
    /// Execute an approved command on a separate channel. Only the UI's
    /// approval flow emits this; the agent has no handle to SSH.
    Exec {
        id: u64,
        command: String,
    },
    StartTunnel(TunnelRule),
    StopTunnel(String),
    StopAllTunnels,
    Close,
}

pub struct SshSession {
    pub events: Receiver<SessionEvent>,
    commands: UnboundedSender<SessionCommand>,
    _task: tokio::task::JoinHandle<()>,
}

impl SshSession {
    pub fn start(rt: &tokio::runtime::Handle, request: ConnectRequest) -> Self {
        let (cmd_tx, cmd_rx) = unbounded_channel();
        let (ev_tx, ev_rx) = crossbeam_channel::unbounded();
        let task = rt.spawn(run(request, cmd_rx, ev_tx));
        Self {
            events: ev_rx,
            commands: cmd_tx,
            _task: task,
        }
    }

    /// Type text into the remote input line without executing it.
    pub fn insert_text(&self, text: &str) -> Result<(), InsertError> {
        let safe = sanitize_for_insert(text)?;
        let _ = self.commands.send(SessionCommand::Insert(safe));
        Ok(())
    }

    /// Raw keystrokes from the terminal widget (the human).
    pub fn send_key(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let _ = self.commands.send(SessionCommand::Key(bytes.to_vec()));
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.commands.send(SessionCommand::Resize { cols, rows });
    }

    pub fn probe(&self) {
        let _ = self.commands.send(SessionCommand::Probe);
    }

    /// Ask for fixed, read-only server metadata (OS, kernel, hostname, CPU,
    /// memory, uptime). No caller-provided command is ever sent here.
    pub fn request_system_info(&self, request_id: u64) {
        let _ = self
            .commands
            .send(SessionCommand::SystemInfo { request_id });
    }

    /// Ask the remote host to run `command` on a fresh exec channel. Callers
    /// must have obtained explicit human approval (read-write mode only).
    pub fn exec(&self, id: u64, command: &str) {
        let _ = self.commands.send(SessionCommand::Exec {
            id,
            command: command.to_string(),
        });
    }

    /// Start (or replace) a port-forwarding rule on this authenticated SSH
    /// session. The caller keeps the rule in configuration; this handle only
    /// owns the live listener/channel side.
    pub fn start_tunnel(&self, rule: TunnelRule) {
        let _ = self.commands.send(SessionCommand::StartTunnel(rule));
    }

    pub fn stop_tunnel(&self, rule_id: &str) {
        let _ = self
            .commands
            .send(SessionCommand::StopTunnel(rule_id.to_string()));
    }

    pub fn stop_all_tunnels(&self) {
        let _ = self.commands.send(SessionCommand::StopAllTunnels);
    }

    pub fn close(&self) {
        let _ = self.commands.send(SessionCommand::Close);
    }
}

impl Drop for SshSession {
    fn drop(&mut self) {
        let _ = self.commands.send(SessionCommand::Close);
    }
}

#[derive(Clone)]
struct HostKeyHandler {
    known: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    remote_routes: Arc<Mutex<Vec<RemoteForwardRoute>>>,
}

#[derive(Clone)]
struct RemoteForwardRoute {
    rule_id: String,
    bind_port: u16,
    target_host: String,
    target_port: u16,
    cancel: watch::Receiver<bool>,
}

fn fingerprint(key: &PublicKeyOrCertificate) -> String {
    let public_key = key.public_key();
    let encoded = public_key.to_openssh().unwrap_or_default();
    let digest = Sha256::digest(encoded.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!("SHA256:{hex}")
}

impl client::Handler for HostKeyHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fp = fingerprint(server_public_key);
        *self.seen.lock().expect("host key mutex") = Some(fp.clone());
        Ok(match &self.known {
            Some(expected) => expected == &fp,
            // First contact: accept and let the app pin the fingerprint.
            None => true,
        })
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let target = self.remote_routes.lock().ok().and_then(|routes| {
            routes
                .iter()
                .find(|route| route.bind_port as u32 == connected_port)
                .map(|route| {
                    (
                        route.rule_id.clone(),
                        route.target_host.clone(),
                        route.target_port,
                        route.cancel.clone(),
                    )
                })
        });
        let Some((rule_id, target_host, target_port, mut cancel)) = target else {
            // Dropping the reply without accepting rejects the forwarded
            // channel. A stopped/unknown rule is never used as an open relay.
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut tcp = match TcpStream::connect((target_host.as_str(), target_port)).await {
                Ok(tcp) => tcp,
                Err(error) => {
                    eprintln!("rs-shell tunnel {rule_id}: target connect failed: {error}");
                    return;
                }
            };
            let mut stream = channel.into_stream();
            tokio::select! {
                _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream) => {}
                _ = cancel.changed() => {}
            }
        });
        Ok(())
    }
}

async fn open_handle(
    request: &ConnectRequest,
    seen: Arc<Mutex<Option<String>>>,
    remote_routes: Arc<Mutex<Vec<RemoteForwardRoute>>>,
) -> anyhow::Result<(Handle<HostKeyHandler>, Option<Handle<HostKeyHandler>>)> {
    let config = Arc::new(client::Config {
        // Multi-terminal work often leaves a host idle for >10 minutes while
        // the user works in another tab. The old inactivity_timeout dropped
        // those healthy sessions (4→3→2 online in the real Docker lab).
        // Keep the session alive with SSH keepalives instead; only a host
        // that misses several keepalives gets closed.
        inactivity_timeout: None,
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 4,
        ..Default::default()
    });
    let handler = HostKeyHandler {
        known: request.known_host_key.clone(),
        seen,
        remote_routes: Arc::clone(&remote_routes),
    };
    if let Some(jump) = &request.proxy_jump {
        // Jump hop: its own host-key check (separate seen slot, discarded)
        // and authentication, then a direct-tcpip channel to the target.
        let jump_handler = HostKeyHandler {
            known: jump.known_host_key.clone(),
            seen: Arc::new(Mutex::new(None)),
            remote_routes,
        };
        let mut jump_handle = client::connect(
            Arc::clone(&config),
            (jump.host.as_str(), jump.port),
            jump_handler,
        )
        .await
        .with_context(|| format!("无法连接跳板机 {}:{}", jump.host, jump.port))?;
        authenticate(&mut jump_handle, &jump.username, &jump.auth)
            .await
            .context("跳板机认证失败")?;
        let channel = jump_handle
            .channel_open_direct_tcpip(request.host.clone(), request.port as u32, "127.0.0.1", 0)
            .await
            .with_context(|| format!("跳板机无法转发到目标 {}:{}", request.host, request.port))?;
        let handle = client::connect_stream(config, channel.into_stream(), handler)
            .await
            .with_context(|| format!("经跳板机连接 {}:{} 失败", request.host, request.port))?;
        return Ok((handle, Some(jump_handle)));
    }
    let handle = client::connect(config, (request.host.as_str(), request.port), handler)
        .await
        .with_context(|| format!("无法连接 {}:{}", request.host, request.port))?;
    Ok((handle, None))
}

async fn authenticate(
    handle: &mut Handle<HostKeyHandler>,
    username: &str,
    auth: &AuthMaterial,
) -> anyhow::Result<()> {
    let result = match auth {
        AuthMaterial::Password(password) => {
            handle
                .authenticate_password(username.to_string(), password.clone())
                .await?
        }
        AuthMaterial::PrivateKey { path, passphrase } => {
            let key = load_secret_key(path, passphrase.as_deref())
                .with_context(|| format!("无法读取私钥 {}", path.display()))?;
            let hash = handle.best_supported_rsa_hash().await?.flatten();
            handle
                .authenticate_publickey(
                    username.to_string(),
                    PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                )
                .await?
        }
    };
    if !result.success() {
        anyhow::bail!("认证失败：用户名、密码或私钥不被服务器接受");
    }
    Ok(())
}

async fn exec_capture(
    handle: &Handle<HostKeyHandler>,
    command: &str,
) -> anyhow::Result<(String, Option<u32>)> {
    let mut channel = handle.channel_open_session().await?;
    channel.exec(true, command).await?;
    let mut out: Vec<u8> = Vec::new();
    let mut exit_status = None;
    const LIMIT: usize = 256 * 1024;
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::Data { data } => {
                let room = LIMIT.saturating_sub(out.len());
                out.extend_from_slice(&data[..data.len().min(room)]);
            }
            ChannelMsg::ExtendedData { data, .. } => {
                let room = LIMIT.saturating_sub(out.len());
                out.extend_from_slice(&data[..data.len().min(room)]);
            }
            ChannelMsg::ExitStatus { exit_status: code } => exit_status = Some(code),
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    let text = String::from_utf8_lossy(&out).into_owned();
    Ok((text, exit_status))
}

async fn probe_once(handle: &Handle<HostKeyHandler>) -> anyhow::Result<String> {
    let mut channel = handle.channel_open_session().await?;
    channel.exec(true, PROBE_SCRIPT).await?;
    let mut out = Vec::new();
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::Data { data } => out.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, .. } => out.extend_from_slice(&data),
            ChannelMsg::ExitStatus { .. } | ChannelMsg::Close => break,
            _ => {}
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn send_tunnel_state(
    ev_tx: &Sender<SessionEvent>,
    rule_id: &str,
    state: TunnelRunState,
    message: impl Into<String>,
) {
    let _ = ev_tx.send(SessionEvent::Tunnel {
        rule_id: rule_id.to_string(),
        state,
        message: message.into(),
    });
}

async fn wait_tunnel_cancel(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow() {
            return;
        }
        if cancel.changed().await.is_err() {
            return;
        }
    }
}

async fn relay_tcp_channel(
    mut tcp: TcpStream,
    channel: russh::Channel<client::Msg>,
    mut cancel: watch::Receiver<bool>,
) {
    let mut stream = channel.into_stream();
    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream) => {}
        _ = cancel.changed() => {}
    }
}

async fn socks5_reply(tcp: &mut TcpStream, code: u8) -> std::io::Result<()> {
    tcp.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

/// Minimal no-auth SOCKS5 CONNECT handshake used by `-D` dynamic forwarding.
/// Only CONNECT is supported; the target is opened as an SSH direct-tcpip
/// channel on the existing authenticated session.
async fn serve_socks5(
    mut tcp: TcpStream,
    peer: std::net::SocketAddr,
    handle: Arc<Handle<HostKeyHandler>>,
    mut cancel: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let mut greeting = [0u8; 2];
    tcp.read_exact(&mut greeting).await?;
    if greeting[0] != 5 || greeting[1] == 0 {
        return Ok(());
    }
    let mut methods = vec![0u8; greeting[1] as usize];
    tcp.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        tcp.write_all(&[5, 0xff]).await?;
        return Ok(());
    }
    tcp.write_all(&[5, 0]).await?;

    let mut request = [0u8; 4];
    tcp.read_exact(&mut request).await?;
    if request[0] != 5 {
        return Ok(());
    }
    if request[1] != 1 {
        socks5_reply(&mut tcp, 7).await?; // command not supported
        return Ok(());
    }
    let target_host = match request[3] {
        1 => {
            let mut addr = [0u8; 4];
            tcp.read_exact(&mut addr).await?;
            std::net::Ipv4Addr::from(addr).to_string()
        }
        3 => {
            let mut length = [0u8; 1];
            tcp.read_exact(&mut length).await?;
            let mut name = vec![0u8; length[0] as usize];
            tcp.read_exact(&mut name).await?;
            match String::from_utf8(name) {
                Ok(name) if !name.is_empty() => name,
                _ => {
                    socks5_reply(&mut tcp, 8).await?;
                    return Ok(());
                }
            }
        }
        4 => {
            let mut addr = [0u8; 16];
            tcp.read_exact(&mut addr).await?;
            std::net::Ipv6Addr::from(addr).to_string()
        }
        _ => {
            socks5_reply(&mut tcp, 8).await?; // address type not supported
            return Ok(());
        }
    };
    let mut port_bytes = [0u8; 2];
    tcp.read_exact(&mut port_bytes).await?;
    let port = u16::from_be_bytes(port_bytes);
    if port == 0 {
        socks5_reply(&mut tcp, 1).await?;
        return Ok(());
    }
    let channel = match handle
        .channel_open_direct_tcpip(
            target_host,
            port as u32,
            peer.ip().to_string(),
            peer.port() as u32,
        )
        .await
    {
        Ok(channel) => channel,
        Err(_) => {
            socks5_reply(&mut tcp, 5).await?; // connection refused
            return Ok(());
        }
    };
    socks5_reply(&mut tcp, 0).await?;
    let mut stream = channel.into_stream();
    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream) => {}
        _ = cancel.changed() => {}
    }
    Ok(())
}

fn spawn_tunnel(
    rule: TunnelRule,
    handle: Arc<Handle<HostKeyHandler>>,
    ev_tx: Sender<SessionEvent>,
    remote_routes: Arc<Mutex<Vec<RemoteForwardRoute>>>,
    mut cancel: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let rule_id = rule.id.clone();
        if let Err(error) = rule.validate() {
            send_tunnel_state(
                &ev_tx,
                &rule_id,
                TunnelRunState::Failed,
                format!("配置无效：{error:#}"),
            );
            return;
        }
        match rule.kind {
            TunnelKind::Local | TunnelKind::Dynamic => {
                let listener =
                    match TcpListener::bind((rule.bind_host.as_str(), rule.bind_port)).await {
                        Ok(listener) => listener,
                        Err(error) => {
                            send_tunnel_state(
                                &ev_tx,
                                &rule_id,
                                TunnelRunState::Failed,
                                format!("监听 {}:{} 失败：{error}", rule.bind_host, rule.bind_port),
                            );
                            return;
                        }
                    };
                let running_message = if rule.kind == TunnelKind::Dynamic {
                    format!(
                        "SOCKS5 本地代理 {}:{}（无认证；建议仅绑定回环地址）",
                        rule.bind_host, rule.bind_port
                    )
                } else {
                    format!(
                        "本地监听 {}:{} → {}:{}",
                        rule.bind_host, rule.bind_port, rule.target_host, rule.target_port
                    )
                };
                send_tunnel_state(&ev_tx, &rule_id, TunnelRunState::Running, running_message);
                let accept_cancel = cancel.clone();
                let mut failed = false;
                loop {
                    tokio::select! {
                        _ = wait_tunnel_cancel(&mut cancel) => break,
                        accepted = listener.accept() => {
                            match accepted {
                                Ok((tcp, peer)) => {
                                    if rule.kind == TunnelKind::Dynamic {
                                        let handle = Arc::clone(&handle);
                                        let cancel_conn = accept_cancel.clone();
                                        tokio::spawn(async move {
                                            let _ = tokio::time::timeout(
                                                Duration::from_secs(15),
                                                serve_socks5(tcp, peer, handle, cancel_conn),
                                            ).await;
                                        });
                                    } else {
                                        let handle = Arc::clone(&handle);
                                        let host = rule.target_host.clone();
                                        let port = rule.target_port;
                                        let ev_client = ev_tx.clone();
                                        let cancel_conn = cancel.clone();
                                        let rid = rule_id.clone();
                                        tokio::spawn(async move {
                                            match handle.channel_open_direct_tcpip(
                                                host.clone(),
                                                port as u32,
                                                peer.ip().to_string(),
                                                peer.port() as u32,
                                            ).await {
                                                Ok(channel) => {
                                                    relay_tcp_channel(tcp, channel, cancel_conn).await;
                                                }
                                                Err(error) => {
                                                    let _ = ev_client.send(SessionEvent::Notice(format!(
                                                        "隧道 {rid} 连接目标 {host}:{port} 失败：{error}"
                                                    )));
                                                }
                                            }
                                        });
                                    }
                                }
                                Err(error) => {
                                    send_tunnel_state(
                                        &ev_tx,
                                        &rule_id,
                                        TunnelRunState::Failed,
                                        format!("接受本地连接失败：{error}"),
                                    );
                                    failed = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                if !failed {
                    send_tunnel_state(&ev_tx, &rule_id, TunnelRunState::Stopped, "已停止");
                }
            }
            TunnelKind::Remote => {
                let route = RemoteForwardRoute {
                    rule_id: rule_id.clone(),
                    bind_port: rule.bind_port,
                    target_host: rule.target_host.clone(),
                    target_port: rule.target_port,
                    cancel: cancel.clone(),
                };
                if let Ok(mut routes) = remote_routes.lock() {
                    routes.retain(|item| item.rule_id != rule_id);
                    routes.push(route);
                }
                match handle
                    .tcpip_forward(rule.bind_host.clone(), rule.bind_port as u32)
                    .await
                {
                    Ok(actual_port) => {
                        if let Ok(mut routes) = remote_routes.lock() {
                            if let Some(route) =
                                routes.iter_mut().find(|item| item.rule_id == rule_id)
                            {
                                route.bind_port = actual_port as u16;
                            }
                        }
                        send_tunnel_state(
                            &ev_tx,
                            &rule_id,
                            TunnelRunState::Running,
                            format!(
                                "远端监听 {}:{} → 本地 {}:{}",
                                rule.bind_host, actual_port, rule.target_host, rule.target_port
                            ),
                        );
                        wait_tunnel_cancel(&mut cancel).await;
                        if let Ok(mut routes) = remote_routes.lock() {
                            routes.retain(|item| item.rule_id != rule_id);
                        }
                        let _ = handle
                            .cancel_tcpip_forward(rule.bind_host.clone(), actual_port)
                            .await;
                        send_tunnel_state(&ev_tx, &rule_id, TunnelRunState::Stopped, "已停止");
                    }
                    Err(error) => {
                        if let Ok(mut routes) = remote_routes.lock() {
                            routes.retain(|item| item.rule_id != rule_id);
                        }
                        send_tunnel_state(
                            &ev_tx,
                            &rule_id,
                            TunnelRunState::Failed,
                            format!("远端监听请求失败：{error}"),
                        );
                    }
                }
            }
        }
    });
}

async fn run(
    request: ConnectRequest,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<SessionCommand>,
    ev_tx: Sender<SessionEvent>,
) {
    let seen = Arc::new(Mutex::new(None));
    let remote_routes: Arc<Mutex<Vec<RemoteForwardRoute>>> = Arc::new(Mutex::new(Vec::new()));
    let (mut handle, _jump_handle) = match open_handle(
        &request,
        seen.clone(),
        Arc::clone(&remote_routes),
    )
    .await
    {
        Ok(pair) => pair,
        Err(e) => {
            let seen_now = seen.lock().ok().and_then(|g| g.clone());
            let message = match (&request.known_host_key, seen_now) {
                (Some(known), Some(now)) if known != &now => format!(
                    "主机密钥已变化，连接被阻止。\n已信任: {known}\n本次: {now}\n如确认服务器重装过，请在连接编辑里清除指纹后重试。"
                ),
                _ => format!("{e:#}"),
            };
            let _ = ev_tx.send(SessionEvent::Error(message));
            return;
        }
    };

    if let Err(e) = authenticate(&mut handle, &request.username, &request.auth).await {
        let _ = ev_tx.send(SessionEvent::Error(format!("{e:#}")));
        let _ = handle
            .disconnect(Disconnect::ByApplication, "auth failed", "zh-CN")
            .await;
        return;
    }

    let handle = std::sync::Arc::new(handle);
    let mut tunnel_cancels: std::collections::HashMap<String, watch::Sender<bool>> =
        std::collections::HashMap::new();

    let fingerprint = seen
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| "SHA256:unknown".to_string());

    if request.sftp_only {
        let sftp = sftp::spawn(std::sync::Arc::clone(&handle));
        let _ = ev_tx.send(SessionEvent::Connected {
            fingerprint,
            new_host_key: request.known_host_key.is_none(),
            sftp,
        });
        loop {
            match cmd_rx.recv().await {
                None | Some(SessionCommand::Close) => break,
                Some(SessionCommand::StartTunnel(rule)) => {
                    send_tunnel_state(
                        &ev_tx,
                        &rule.id,
                        TunnelRunState::Failed,
                        "仅 SFTP 会话不运行终端隧道；请用 SSH 终端打开此连接",
                    );
                }
                // A file-only session has no terminal input, prompt or probe.
                Some(_) => {}
            }
        }
        let _ = handle
            .disconnect(Disconnect::ByApplication, "bye", "zh-CN")
            .await;
        let _ = ev_tx.send(SessionEvent::Closed {
            exit_status: None,
            message: "已断开".to_string(),
        });
        return;
    }

    let mut channel = match handle.channel_open_session().await {
        Ok(c) => c,
        Err(e) => {
            let _ = ev_tx.send(SessionEvent::Error(format!("无法打开会话通道：{e}")));
            return;
        }
    };
    if let Err(e) = channel
        .request_pty(
            false,
            "xterm-256color",
            request.cols as u32,
            request.rows as u32,
            0,
            0,
            &[],
        )
        .await
    {
        let _ = ev_tx.send(SessionEvent::Error(format!("申请 PTY 失败：{e}")));
        return;
    }
    if let Err(e) = channel.request_shell(true).await {
        let _ = ev_tx.send(SessionEvent::Error(format!("启动 shell 失败：{e}")));
        return;
    }

    let sftp = sftp::spawn(std::sync::Arc::clone(&handle));
    let _ = ev_tx.send(SessionEvent::Connected {
        fingerprint: fingerprint.clone(),
        new_host_key: request.known_host_key.is_none(),
        sftp,
    });

    let mut exit_status: Option<u32> = None;
    let mut monitor_prev: Option<CpuNetSample> = None;
    let mut monitor_last: Option<Instant> = None;
    let mut disconnect_message = String::from("连接已关闭");

    loop {
        tokio::select! {
            command = cmd_rx.recv() => {
                match command {
                    None | Some(SessionCommand::Close) => {
                        let _ = channel.eof().await;
                        let _ = handle
                            .disconnect(Disconnect::ByApplication, "bye", "zh-CN")
                            .await;
                        disconnect_message = "已断开".to_string();
                        break;
                    }
                    Some(SessionCommand::Key(bytes)) => {
                        if let Err(e) = channel.data(&bytes[..]).await {
                            let _ = ev_tx.send(SessionEvent::Error(format!("发送按键失败：{e}")));
                            break;
                        }
                    }
                    Some(SessionCommand::Insert(text)) => {
                        // Defense in depth: sanitize again right before writing.
                        match sanitize_for_insert(&text) {
                            Ok(safe) => {
                                if let Err(e) = channel.data(safe.as_bytes()).await {
                                    let _ = ev_tx.send(SessionEvent::Error(format!("写入输入行失败：{e}")));
                                    break;
                                }
                            }
                            Err(e) => {
                                let _ = ev_tx.send(SessionEvent::Notice(format!("插入被拒绝：{e}")));
                            }
                        }
                    }
                    Some(SessionCommand::Resize { cols, rows }) => {
                        let _ = channel.window_change(cols as u32, rows as u32, 0, 0).await;
                    }
                    Some(SessionCommand::Exec { id, command }) => {
                        let handle = std::sync::Arc::clone(&handle);
                        let ev_tx = ev_tx.clone();
                        tokio::spawn(async move {
                            let result = tokio::time::timeout(
                                Duration::from_secs(120),
                                exec_capture(&handle, &command),
                            )
                            .await;
                            let (output, exit_status) = match result {
                                Ok(Ok((output, exit_status))) => (output, exit_status),
                                Ok(Err(e)) => (format!("执行失败：{e}"), None),
                                Err(_) => ("执行超时（120 秒），已放弃等待".to_string(), None),
                            };
                            let _ = ev_tx.send(SessionEvent::ExecResult {
                                id,
                                output,
                                exit_status,
                            });
                        });
                    }
                    Some(SessionCommand::StartTunnel(rule)) => {
                        if let Some(old) = tunnel_cancels.remove(&rule.id) {
                            let _ = old.send(true);
                        }
                        let (cancel_tx, cancel_rx) = watch::channel(false);
                        tunnel_cancels.insert(rule.id.clone(), cancel_tx);
                        send_tunnel_state(
                            &ev_tx,
                            &rule.id,
                            TunnelRunState::Starting,
                            "正在启动…",
                        );
                        spawn_tunnel(
                            rule,
                            Arc::clone(&handle),
                            ev_tx.clone(),
                            Arc::clone(&remote_routes),
                            cancel_rx,
                        );
                    }
                    Some(SessionCommand::StopTunnel(rule_id)) => {
                        if let Some(cancel) = tunnel_cancels.remove(&rule_id) {
                            let _ = cancel.send(true);
                        }
                    }
                    Some(SessionCommand::StopAllTunnels) => {
                        for (_, cancel) in tunnel_cancels.drain() {
                            let _ = cancel.send(true);
                        }
                    }
                    Some(SessionCommand::Probe) => {
                        let elapsed = monitor_last
                            .map(|t| t.elapsed().as_secs_f64())
                            .unwrap_or(0.0);
                        let probe_started = Instant::now();
                        match tokio::time::timeout(Duration::from_secs(5), probe_once(&handle)).await {
                            Ok(Ok(output)) => {
                                match parse_probe(&output, monitor_prev.as_ref(), elapsed) {
                                    Ok((mut metrics, sample)) => {
                                        monitor_prev = Some(sample);
                                        monitor_last = Some(Instant::now());
                                        metrics.probe_latency_ms = Some(
                                            probe_started
                                                .elapsed()
                                                .as_millis()
                                                .min(u32::MAX as u128)
                                                as u32,
                                        );
                                        let _ = ev_tx.send(SessionEvent::Metrics(metrics));
                                    }
                                    Err(e) => {
                                        let _ = ev_tx.send(SessionEvent::Notice(format!("监控解析失败：{e}")));
                                    }
                                }
                            }
                            Ok(Err(e)) => {
                                let _ = ev_tx.send(SessionEvent::Notice(format!("监控探测失败：{e}")));
                            }
                            Err(_) => {
                                let _ = ev_tx.send(SessionEvent::Notice("监控探测超时".into()));
                            }
                        }
                    }
                    Some(SessionCommand::SystemInfo { request_id }) => {
                        let handle = std::sync::Arc::clone(&handle);
                        let ev_tx = ev_tx.clone();
                        tokio::spawn(async move {
                            let result = match tokio::time::timeout(
                                Duration::from_secs(12),
                                exec_capture(&handle, SYSTEM_INFO_SCRIPT),
                            )
                            .await
                            {
                                Ok(Ok((output, _exit_status))) => parse_system_info(&output)
                                    .map_err(|error| format!("系统信息解析失败：{error}")),
                                Ok(Err(error)) => Err(format!("系统信息探测失败：{error}")),
                                Err(_) => Err("系统信息探测超时（12 秒）".to_string()),
                            };
                            let _ = ev_tx.send(SessionEvent::SystemInfo {
                                request_id,
                                result,
                            });
                        });
                    }
                }
            }
            message = channel.wait() => {
                match message {
                    Some(ChannelMsg::Data { data }) => {
                        let _ = ev_tx.send(SessionEvent::Data(data.to_vec()));
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        let _ = ev_tx.send(SessionEvent::Data(data.to_vec()));
                    }
                    Some(ChannelMsg::ExitStatus { exit_status: code }) => {
                        exit_status = Some(code);
                    }
                    Some(ChannelMsg::ExitSignal { signal_name, .. }) => {
                        disconnect_message = format!("远端进程被信号终止：{signal_name:?}");
                    }
                    Some(ChannelMsg::Close) => {
                        disconnect_message = "远端关闭了会话".to_string();
                        break;
                    }
                    None => {
                        disconnect_message = "服务器断开了连接".to_string();
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    tunnel_cancels.clear();
    let _ = handle
        .disconnect(Disconnect::ByApplication, "closed", "zh-CN")
        .await;
    let _ = ev_tx.send(SessionEvent::Closed {
        exit_status,
        message: disconnect_message,
    });
}
