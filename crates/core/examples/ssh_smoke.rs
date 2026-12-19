//! End-to-end smoke test against a real SSH server.
//!
//! Run:
//!   cargo run -p rs-shell-core --example ssh_smoke -- <host> <port> <user> <private_key_path>
//!
//! It verifies:
//!   1. key auth + PTY shell + command execution by a human keystroke
//!   2. `insert_text` writes into the input line but does NOT execute
//!   3. a later human Enter executes the inserted command
//!   4. SFTP list / upload / download / delete over the same connection

use crossbeam_channel::RecvTimeoutError;
use rs_shell_core::sftp::{SftpClient, SftpEvent};
use rs_shell_core::ssh::{AuthMaterial, ConnectRequest, SessionEvent, SshSession};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn pump(session: &SshSession, out: &mut String, others: &mut Vec<SessionEvent>, wait: Duration) {
    let deadline = Instant::now() + wait;
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        match session.events.recv_timeout(remaining) {
            Ok(SessionEvent::Data(bytes)) => out.push_str(&String::from_utf8_lossy(&bytes)),
            Ok(event) => others.push(event),
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn wait_for(
    session: &SshSession,
    out: &mut String,
    others: &mut Vec<SessionEvent>,
    needle: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if out.contains(needle) {
            return true;
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return out.contains(needle);
        };
        pump(
            session,
            out,
            others,
            remaining.min(Duration::from_millis(200)),
        );
    }
}

fn wait_sftp(
    sftp: &SftpClient,
    timeout: Duration,
    mut predicate: impl FnMut(&SftpEvent) -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err("等待 SFTP 事件超时".into());
        };
        match sftp.events.recv_timeout(remaining) {
            Ok(SftpEvent::Error(e)) => return Err(format!("SFTP 错误：{e}")),
            Ok(event) => {
                if predicate(&event) {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Timeout) => return Err("等待 SFTP 事件超时".into()),
            Err(RecvTimeoutError::Disconnected) => return Err("SFTP 通道已关闭".into()),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let host = args.get(1).cloned().unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = args.get(2).and_then(|p| p.parse().ok()).unwrap_or(2222);
    let user = args.get(3).cloned().unwrap_or_else(|| "yk".into());
    let key_path = args
        .get(4)
        .cloned()
        .unwrap_or_else(|| r"C:\Users\me\msys64\tmp\fs-sshd\client_key".into());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let mut request = ConnectRequest::new(host, port, user);
    request.auth = AuthMaterial::PrivateKey {
        path: PathBuf::from(key_path),
        passphrase: None,
    };
    request.cols = 120;
    request.rows = 32;

    let session = SshSession::start(rt.handle(), request);
    let mut out = String::new();
    let mut others: Vec<SessionEvent> = Vec::new();
    let mut sftp: Option<SftpClient> = None;
    let mut connected = false;

    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline && !connected {
        pump(&session, &mut out, &mut others, Duration::from_millis(200));
        for event in others.drain(..) {
            match event {
                SessionEvent::Connected {
                    fingerprint,
                    new_host_key,
                    sftp: client,
                } => {
                    println!("[ok] connected, host key {fingerprint} (new={new_host_key})");
                    sftp = Some(client);
                    connected = true;
                }
                SessionEvent::Error(e) => {
                    eprintln!("[fail] {e}");
                    std::process::exit(1);
                }
                SessionEvent::Closed { message, .. } => {
                    eprintln!("[fail] closed before connect: {message}");
                    std::process::exit(1);
                }
                _ => {}
            }
        }
    }
    if !connected {
        eprintln!("[fail] connect timeout");
        std::process::exit(1);
    }

    // Let the shell print its prompt.
    pump(&session, &mut out, &mut others, Duration::from_millis(600));

    // 1. Human keystrokes execute.
    out.clear();
    session.send_key(b"echo KEY_$((40+2))_OK\r");
    if wait_for(
        &session,
        &mut out,
        &mut others,
        "KEY_42_OK",
        Duration::from_secs(8),
    ) {
        println!("[ok] human keystrokes execute in the PTY shell");
    } else {
        eprintln!("[fail] shell did not execute typed command. output:\n{out}");
        std::process::exit(1);
    }

    // 2. insert_text must not execute.
    out.clear();
    let _ = out.len();
    out.clear();
    let command = "printf '%s_%s\\n' EXECUTED 42_MARKER";
    session.insert_text(command).expect("sanitize");
    pump(&session, &mut out, &mut others, Duration::from_millis(1200));
    if out.contains("EXECUTED_42_MARKER") {
        eprintln!("[fail] inserted text executed without Enter! output:\n{out}");
        std::process::exit(1);
    }
    if out.contains("EXECUTED") {
        println!("[ok] inserted text appeared in the input line, not executed");
    } else {
        println!(
            "[warn] server did not echo inserted text (output: {:?})",
            out.trim()
        );
    }

    // 3. Human presses Enter.
    session.send_key(b"\r");
    if wait_for(
        &session,
        &mut out,
        &mut others,
        "EXECUTED_42_MARKER",
        Duration::from_secs(8),
    ) {
        println!("[ok] human Enter executed the inserted command");
    } else {
        eprintln!("[fail] Enter did not execute inserted command. output:\n{out}");
        std::process::exit(1);
    }

    // 4. Multi-line / escape insertion is rejected before reaching the wire.
    assert!(session.insert_text("echo a\necho b").is_err());
    assert!(session.insert_text("echo \x1b[31mred").is_err());
    println!("[ok] newline / ESC insertion rejected");

    // 5. SFTP round trip.
    if let Some(sftp) = sftp {
        match sftp_smoke(&sftp) {
            Ok(()) => println!("[ok] SFTP list / upload / download / delete"),
            Err(e) => {
                eprintln!("[fail] sftp: {e}");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!("[fail] no SFTP client");
        std::process::exit(1);
    }

    session.close();
    let _ = rt.shutdown_timeout(Duration::from_secs(2));
    println!("SMOKE_OK");
}

fn sftp_smoke(sftp: &SftpClient) -> Result<(), String> {
    sftp.list(".");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut listed = false;
    while Instant::now() < deadline && !listed {
        match sftp.events.recv_timeout(Duration::from_millis(500)) {
            Ok(SftpEvent::Listed { entries, .. }) => {
                println!("[ok] sftp list: {} entries", entries.len());
                listed = true;
            }
            Ok(SftpEvent::Error(e)) => return Err(e),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("sftp closed".into()),
        }
    }
    if !listed {
        return Err("list timeout".into());
    }

    let tag = std::process::id();
    let local_src = std::env::temp_dir().join(format!("rs-shell-upload-{tag}.txt"));
    let local_dst = std::env::temp_dir().join(format!("rs-shell-download-{tag}.txt"));
    std::fs::write(&local_src, b"hello-from-rs-shell-sftp\n").map_err(|e| e.to_string())?;
    let remote = format!("fs-smoke-{tag}.txt");

    sftp.upload(1, local_src.clone(), remote.clone());
    wait_sftp(sftp, Duration::from_secs(15), |ev| {
        matches!(ev, SftpEvent::Finished { id: 1, .. })
    })?;

    sftp.download(2, remote.clone(), local_dst.clone());
    wait_sftp(sftp, Duration::from_secs(15), |ev| {
        matches!(ev, SftpEvent::Finished { id: 2, .. })
    })?;

    let got = std::fs::read_to_string(&local_dst).map_err(|e| e.to_string())?;
    if got != "hello-from-rs-shell-sftp\n" {
        return Err(format!("downloaded content mismatch: {got:?}"));
    }

    sftp.remove_file(remote);
    wait_sftp(sftp, Duration::from_secs(10), |ev| {
        matches!(ev, SftpEvent::Finished { id: 0, .. })
    })?;
    let _ = std::fs::remove_file(local_src);
    let _ = std::fs::remove_file(local_dst);
    Ok(())
}
