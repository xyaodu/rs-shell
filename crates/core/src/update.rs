//! Release checking and in-app self-update for the portable Windows build.
//!
//! The update source is this repository's public GitHub Releases feed.
//! Checking is read-only. Updating downloads the portable zip, verifies the
//! SHA-256 listed in the release's `SHA256SUMS.txt`, extracts `rs-shell.exe`
//! and hands off to a short-lived PowerShell helper that waits for this
//! process to exit, swaps the executable and starts the new build.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const REPOSITORY: &str = "xyaodu/rs-shell";
pub const RELEASES_PAGE_URL: &str = "https://github.com/xyaodu/rs-shell/releases/latest";
const RELEASES_API: &str = "https://api.github.com/repos/xyaodu/rs-shell/releases/latest";
const USER_AGENT: &str = concat!("rs-shell-updater/", env!("CARGO_PKG_VERSION"));

/// Information about a release that is newer than this build.
#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    /// Normalized version without the leading `v`, e.g. `1.4.0`.
    pub version: String,
    pub tag: String,
    pub name: String,
    pub page_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksums_url: Option<String>,
}

/// Result of a version check. `release` is `Some` only when the published
/// version is strictly newer than this build.
#[derive(Clone, Debug)]
pub struct CheckResult {
    pub current: String,
    pub latest: String,
    pub release: Option<ReleaseInfo>,
}

/// A verified `rs-shell.exe` written next to the running executable, ready for
/// the restart helper to swap in.
#[derive(Clone, Debug)]
pub struct StagedUpdate {
    pub version: String,
    pub exe_path: PathBuf,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Parse `v1.4.0`, `1.4.0`, `1.4` or `1.4.0-beta.1` into a numeric key.
fn version_key(text: &str) -> Option<(u64, u64, u64)> {
    let trimmed = text.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Compare two versions numerically. A pre-release suffix is ignored for the
/// comparison, which matches the stable-only release feed used here.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (version_key(candidate), version_key(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct ReleasePayload {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

fn is_cloud_install_dir(dir: &Path) -> bool {
    dir.join("opengl32.dll").is_file() && dir.join("libgallium_wgl.dll").is_file()
}

fn is_cloud_install() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(is_cloud_install_dir))
        .unwrap_or(false)
}

#[cfg(windows)]
fn pick_asset_for<'a>(
    version: &str,
    assets: &'a [ReleaseAsset],
    is_cloud: bool,
) -> Option<&'a ReleaseAsset> {
    let cloud_exact = format!("rs-shell-v{version}-windows-x64-portable-cloud.zip");
    let exact = format!("rs-shell-v{version}-windows-x64-portable.zip");
    if is_cloud {
        assets
            .iter()
            .find(|asset| asset.name == cloud_exact)
            .or_else(|| {
                assets
                    .iter()
                    .find(|asset| asset.name.ends_with("-windows-x64-portable-cloud.zip"))
            })
            .or_else(|| assets.iter().find(|asset| asset.name == exact))
            .or_else(|| {
                assets
                    .iter()
                    .find(|asset| asset.name.ends_with("-windows-x64-portable.zip"))
            })
    } else {
        assets
            .iter()
            .find(|asset| asset.name == exact)
            .or_else(|| {
                assets.iter().find(|asset| {
                    asset.name.ends_with("-windows-x64-portable.zip")
                        && !asset.name.ends_with("-cloud.zip")
                })
            })
            .or_else(|| {
                assets.iter().find(|asset| {
                    asset.name.contains("windows")
                        && asset.name.ends_with(".zip")
                        && !asset.name.contains("cloud")
                })
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|asset| asset.name.contains("windows") && asset.name.ends_with(".zip"))
            })
    }
}

#[cfg(windows)]
fn pick_asset<'a>(version: &str, assets: &'a [ReleaseAsset]) -> Option<&'a ReleaseAsset> {
    pick_asset_for(version, assets, is_cloud_install())
}

#[cfg(target_os = "macos")]
fn pick_asset<'a>(_version: &str, assets: &'a [ReleaseAsset]) -> Option<&'a ReleaseAsset> {
    assets
        .iter()
        .find(|asset| asset.name.ends_with("-macos-universal.zip"))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn pick_asset<'a>(_version: &str, _assets: &'a [ReleaseAsset]) -> Option<&'a ReleaseAsset> {
    None
}

fn parse_release_json(body: &str, current: &str) -> Result<CheckResult, String> {
    let payload: ReleasePayload =
        serde_json::from_str(body).map_err(|error| format!("发布信息格式无法解析：{error}"))?;
    let tag = payload.tag_name.trim().to_string();
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    if version_key(&latest).is_none() || version_key(current).is_none() {
        return Err(format!("无法比较版本号：当前 {current}，最新 {tag}"));
    }
    let page_url = payload.html_url.unwrap_or_else(|| {
        format!("https://github.com/{REPOSITORY}/releases/tag/{tag}")
    });
    let mut release = None;
    if is_newer(&latest, current) {
        let asset = pick_asset(&latest, &payload.assets).ok_or_else(|| {
            if cfg!(windows) {
                "最新版本没有提供 Windows 便携版安装包".to_string()
            } else if cfg!(target_os = "macos") {
                "最新版本没有提供 macOS 安装包".to_string()
            } else {
                "最新版本没有提供适合当前系统的安装包".to_string()
            }
        })?;
        let checksums_url = payload
            .assets
            .iter()
            .find(|asset| asset.name == "SHA256SUMS.txt")
            .map(|asset| asset.browser_download_url.clone());
        release = Some(ReleaseInfo {
            version: latest.clone(),
            tag: tag.clone(),
            name: payload.name.unwrap_or_default(),
            page_url,
            asset_name: asset.name.clone(),
            asset_url: asset.browser_download_url.clone(),
            asset_size: asset.size,
            checksums_url,
        });
    }
    Ok(CheckResult {
        current: current.to_string(),
        latest,
        release,
    })
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("无法启动检查更新任务：{error}"))
}

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()
        .map_err(|error| format!("无法创建网络客户端：{error}"))
}

async fn get_with_retry(
    client: &reqwest::Client,
    url: &str,
    accept: Option<&str>,
    api_version: Option<&str>,
    attempts: usize,
) -> Result<reqwest::Response, String> {
    let mut last_err = String::new();
    for attempt in 0..attempts {
        let mut req = client.get(url);
        if let Some(accept) = accept {
            req = req.header(reqwest::header::ACCEPT, accept);
        }
        if let Some(ver) = api_version {
            req = req.header("X-GitHub-Api-Version", ver);
        }
        match req.send().await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                if matches!(code, 500 | 502 | 503 | 504) && attempt + 1 < attempts {
                    last_err = format!("HTTP {code}");
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
                return Ok(resp);
            }
            Err(error) => {
                last_err = error.to_string();
                if attempt + 1 < attempts {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                }
            }
        }
    }
    Err(last_err)
}

/// Ask GitHub Releases for the latest version and compare it with this build.
pub fn check_for_update() -> Result<CheckResult, String> {
    let runtime = runtime()?;
    runtime.block_on(async {
        let client = http_client(Duration::from_secs(20))?;
        let response = get_with_retry(
            &client,
            RELEASES_API,
            Some("application/vnd.github+json"),
            Some("2022-11-28"),
            2,
        )
        .await
        .map_err(|error| {
            format!("无法连接 GitHub（{error}）；可检查网络/代理或前往 {RELEASES_PAGE_URL} 手动查看")
        })?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| format!("读取发布信息失败：{error}"))?;
        if !status.is_success() {
            return Err(match status.as_u16() {
                403 => format!(
                    "GitHub 接口触发访问限流或暂不可用（HTTP 403），请稍后再试或打开 {RELEASES_PAGE_URL}"
                ),
                404 => format!("没有找到 GitHub 发布信息（HTTP 404）：{RELEASES_PAGE_URL}"),
                code => format!("GitHub 返回 HTTP {code}"),
            });
        }
        parse_release_json(&body, current_version())
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Find the expected SHA-256 for `asset_name` in a `SHA256SUMS.txt` body.
fn checksum_for<'a>(sums: &'a str, asset_name: &str) -> Option<&'a str> {
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        if name.trim_start_matches('*') == asset_name {
            return Some(hash);
        }
    }
    None
}

/// Extract the root `rs-shell.exe` from a portable release zip.
fn extract_exe(zip_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let reader = Cursor::new(zip_bytes);
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|error| format!("更新包不是有效的 zip：{error}"))?;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| format!("读取更新包失败：{error}"))?;
        let name = file
            .name()
            .map_err(|error| format!("读取更新包文件名失败：{error}"))?
            .replace('\\', "/");
        let base = name.rsplit('/').next().unwrap_or("");
        if base.eq_ignore_ascii_case("rs-shell.exe") {
            let mut buffer = Vec::new();
            file.read_to_end(&mut buffer)
                .map_err(|error| format!("解压 rs-shell.exe 失败：{error}"))?;
            if buffer.len() < 1024 * 1024 {
                return Err("更新包里的 rs-shell.exe 不完整，已取消更新".into());
            }
            return Ok(buffer);
        }
    }
    Err("更新包里没有找到 rs-shell.exe".into())
}

/// Download the portable zip with streaming progress updates, verify SHA-256
/// and place the new executable next to the running one as `rs-shell.exe.new`.
pub fn download_and_stage_with_progress<F>(
    release: &ReleaseInfo,
    mut on_progress: F,
) -> Result<StagedUpdate, String>
where
    F: FnMut(u64, Option<u64>),
{
    if !cfg!(windows) {
        return Err(format!(
            "当前平台暂不支持应用内自动更新，请前往 {} 手动下载安装包。",
            release.page_url
        ));
    }
    let runtime = runtime()?;
    let zip_bytes = runtime.block_on(async {
        let client = http_client(Duration::from_secs(180))?;
        let response = get_with_retry(&client, &release.asset_url, None, None, 2)
            .await
            .map_err(|error| {
                format!(
                    "下载更新包失败（{error}）；可前往 {} 手动下载",
                    release.page_url
                )
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("下载更新包失败：HTTP {status}"));
        }
        let total = response
            .content_length()
            .or_else(|| (release.asset_size > 0).then_some(release.asset_size));
        let mut stream = response.bytes_stream();
        let mut buffer = Vec::with_capacity(total.unwrap_or(0).min(64 * 1024 * 1024) as usize);
        let mut last_reported = 0u64;
        on_progress(0, total);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| format!("读取更新包失败：{error}"))?;
            buffer.extend_from_slice(&chunk);
            let done = buffer.len() as u64;
            if done.saturating_sub(last_reported) >= 256 * 1024 {
                last_reported = done;
                on_progress(done, total);
            }
        }
        on_progress(buffer.len() as u64, total);
        Ok::<Vec<u8>, String>(buffer)
    })?;
    if zip_bytes.len() < 1024 {
        return Err("下载到的更新包为空，已取消更新".into());
    }

    let checksums_url = release.checksums_url.as_deref().ok_or_else(|| {
        "发布中没有 SHA256SUMS.txt，无法校验更新包完整性，已取消自动更新".to_string()
    })?;
    let checksums = runtime.block_on(async {
        let client = http_client(Duration::from_secs(25))?;
        let response = get_with_retry(&client, checksums_url, None, None, 2)
            .await
            .map_err(|error| format!("下载校验文件失败：{error}"))?;
        if !response.status().is_success() {
            return Err(format!("下载校验文件失败：HTTP {}", response.status()));
        }
        response
            .text()
            .await
            .map_err(|error| format!("读取校验文件失败：{error}"))
    })?;
    let expected = checksum_for(&checksums, &release.asset_name)
        .ok_or_else(|| "校验文件里没有本次更新包的 SHA-256，已取消更新".to_string())?;
    let actual = sha256_hex(&zip_bytes);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "更新包校验失败（SHA-256 不匹配），已取消更新：期望 {expected}，实际 {actual}"
        ));
    }

    let exe = extract_exe(&zip_bytes)?;
    let current_exe =
        std::env::current_exe().map_err(|error| format!("找不到当前程序路径：{error}"))?;
    let dir = current_exe
        .parent()
        .ok_or_else(|| "找不到当前程序所在目录".to_string())?;
    let staged_path = dir.join("rs-shell.exe.new");
    let _ = std::fs::remove_file(&staged_path);
    std::fs::write(&staged_path, &exe).map_err(|error| {
        format!(
            "写入更新文件失败（{}）：{error}。请确认 rs-shell 所在目录可写（不要放在受保护的系统目录）。",
            staged_path.display()
        )
    })?;
    Ok(StagedUpdate {
        version: release.version.clone(),
        exe_path: staged_path,
    })
}

/// Download the portable zip, verify its SHA-256 and place the new executable
/// next to the running one as `rs-shell.exe.new`.
#[allow(dead_code)]
pub fn download_and_stage(release: &ReleaseInfo) -> Result<StagedUpdate, String> {
    download_and_stage_with_progress(release, |_, _| {})
}

/// Remove stale `.old` / `.new` files left behind by a previous update.
pub fn cleanup_stale_files() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else { return };
    for name in ["rs-shell.exe.old", "rs-shell.exe.new"] {
        let path = dir.join(name);
        if path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn consume_update_logs_in(dir: &Path) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut latest_msg = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("rs-shell-update-") || !name.ends_with(".log") {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            let trimmed = text.trim().trim_start_matches('\u{feff}').to_string();
            if !trimmed.is_empty() {
                latest_msg = Some(trimmed);
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    latest_msg
}

/// Read and clear any failure log written by a previous detached update helper
/// so the user learns why the restart did not apply the new binary.
pub fn consume_last_update_failure() -> Option<String> {
    consume_update_logs_in(&std::env::temp_dir())
}

#[cfg(windows)]
fn ps_quote(value: &str) -> String {
    value.replace('\'', "''")
}

/// Build the detached Windows PowerShell update script with a UTF-8 BOM so
/// Windows PowerShell 5.1 preserves non-ASCII (e.g. Chinese) paths, and uses
/// atomic move-swap retries with rollback if replacement fails.
#[cfg(windows)]
fn build_windows_update_script(
    pid: u32,
    log_path: &Path,
    staged_path: &Path,
    target_path: &Path,
    dir_path: &Path,
    script_path: &Path,
) -> String {
    let backup_path = target_path.with_file_name("rs-shell.exe.old");
    format!(
        "\u{FEFF}$ErrorActionPreference = 'Stop'\r\n\
         $log = '{log}'\r\n\
         $staged = '{staged}'\r\n\
         $target = '{target}'\r\n\
         $backup = '{backup}'\r\n\
         $dir = '{dir}'\r\n\
         $self = '{script}'\r\n\
         try {{\r\n\
           $deadline = (Get-Date).AddSeconds(40)\r\n\
           while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{ Start-Sleep -Milliseconds 200 }}\r\n\
           Start-Sleep -Milliseconds 400\r\n\
           $swapped = $false\r\n\
           $lastErr = ''\r\n\
           for ($i = 0; $i -lt 15; $i++) {{\r\n\
             try {{\r\n\
               if (Test-Path -LiteralPath $backup) {{ Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue }}\r\n\
               if (Test-Path -LiteralPath $target) {{ Move-Item -LiteralPath $target -Destination $backup -Force }}\r\n\
               Move-Item -LiteralPath $staged -Destination $target -Force\r\n\
               $swapped = $true\r\n\
               break\r\n\
             }} catch {{\r\n\
               $lastErr = $_.Exception.Message\r\n\
               if ((-not (Test-Path -LiteralPath $target)) -and (Test-Path -LiteralPath $backup)) {{\r\n\
                 Move-Item -LiteralPath $backup -Destination $target -Force -ErrorAction SilentlyContinue\r\n\
               }}\r\n\
               Start-Sleep -Milliseconds 400\r\n\
             }}\r\n\
           }}\r\n\
           if (-not $swapped) {{ throw \"无法替换程序文件：$lastErr\" }}\r\n\
           Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue\r\n\
           Start-Process -FilePath $target -WorkingDirectory $dir\r\n\
         }} catch {{\r\n\
           try {{ ('rs-shell 更新失败：' + $_.Exception.Message) | Out-File -FilePath $log -Encoding utf8 }} catch {{}}\r\n\
         }} finally {{\r\n\
           Remove-Item -LiteralPath $self -Force -ErrorAction SilentlyContinue\r\n\
         }}\r\n",
        log = ps_quote(&log_path.to_string_lossy()),
        staged = ps_quote(&staged_path.to_string_lossy()),
        target = ps_quote(&target_path.to_string_lossy()),
        backup = ps_quote(&backup_path.to_string_lossy()),
        dir = ps_quote(&dir_path.to_string_lossy()),
        script = ps_quote(&script_path.to_string_lossy()),
        pid = pid,
    )
}

/// Start a detached PowerShell helper that waits for this process to exit,
/// replaces the executable with the staged one and launches the new build.
#[cfg(windows)]
pub fn apply_update_and_restart(staged: &StagedUpdate) -> Result<(), String> {
    let current_exe =
        std::env::current_exe().map_err(|error| format!("找不到当前程序路径：{error}"))?;
    let dir = current_exe
        .parent()
        .ok_or_else(|| "找不到当前程序所在目录".to_string())?;
    let temp = std::env::temp_dir();
    let pid = std::process::id();
    let script_path = temp.join(format!("rs-shell-update-{pid}.ps1"));
    let log_path = temp.join(format!("rs-shell-update-{pid}.log"));
    let script = build_windows_update_script(
        pid,
        &log_path,
        &staged.exe_path,
        &current_exe,
        dir,
        &script_path,
    );
    std::fs::write(&script_path, script.as_bytes())
        .map_err(|error| format!("无法写入更新脚本：{error}"))?;
    use std::os::windows::process::CommandExt;
    std::process::Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script_path)
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|error| format!("无法启动更新助手：{error}"))?;
    Ok(())
}

#[cfg(not(windows))]
pub fn apply_update_and_restart(_staged: &StagedUpdate) -> Result<(), String> {
    Err("当前平台暂不支持应用内自动更新，请前往 GitHub Releases 手动下载安装包。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("1.4.0", "1.3.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("1.3.0", "1.3.0"));
        assert!(!is_newer("1.2.9", "1.3.0"));
        assert!(!is_newer("not-a-version", "1.3.0"));
        assert_eq!(version_key("v1.4.0-beta.1"), Some((1, 4, 0)));
        assert_eq!(version_key("1.4"), Some((1, 4, 0)));
    }

    #[test]
    fn equal_latest_version_means_up_to_date() {
        let body = r#"{"tag_name":"v1.3.0","name":"rs-shell v1.3.0","html_url":"https://github.com/xyaodu/rs-shell/releases/tag/v1.3.0","assets":[]}"#;
        let result = parse_release_json(body, "1.3.0").unwrap();
        assert_eq!(result.current, "1.3.0");
        assert_eq!(result.latest, "1.3.0");
        assert!(result.release.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn newer_release_selects_portable_asset_and_checksums() {
        let body = r#"{"tag_name":"v1.4.0","name":"rs-shell v1.4.0","html_url":"https://github.com/xyaodu/rs-shell/releases/tag/v1.4.0","assets":[
            {"name":"rs-shell-v1.4.0-macos-universal.zip","browser_download_url":"https://example.test/mac.zip","size":1},
            {"name":"rs-shell-v1.4.0-windows-x64-portable-cloud.zip","browser_download_url":"https://example.test/cloud.zip","size":2},
            {"name":"rs-shell-v1.4.0-windows-x64-portable.zip","browser_download_url":"https://example.test/portable.zip","size":3},
            {"name":"SHA256SUMS.txt","browser_download_url":"https://example.test/SHA256SUMS.txt","size":4}
        ]}"#;
        let result = parse_release_json(body, "1.3.0").unwrap();
        assert_eq!(result.latest, "1.4.0");
        let release = result.release.expect("newer release must be reported");
        assert_eq!(release.version, "1.4.0");
        assert_eq!(release.tag, "v1.4.0");
        assert_eq!(release.asset_name, "rs-shell-v1.4.0-windows-x64-portable.zip");
        assert_eq!(release.asset_url, "https://example.test/portable.zip");
        assert_eq!(
            release.checksums_url.as_deref(),
            Some("https://example.test/SHA256SUMS.txt")
        );
    }

    #[cfg(windows)]
    #[test]
    fn cloud_variant_selects_cloud_asset_and_script_uses_utf8_bom() {
        let assets = vec![
            ReleaseAsset {
                name: "rs-shell-v1.4.0-windows-x64-portable.zip".into(),
                browser_download_url: "https://example.test/std.zip".into(),
                size: 1,
            },
            ReleaseAsset {
                name: "rs-shell-v1.4.0-windows-x64-portable-cloud.zip".into(),
                browser_download_url: "https://example.test/cloud.zip".into(),
                size: 2,
            },
        ];
        assert_eq!(
            pick_asset_for("1.4.0", &assets, true).unwrap().name,
            "rs-shell-v1.4.0-windows-x64-portable-cloud.zip"
        );
        assert_eq!(
            pick_asset_for("1.4.0", &assets, false).unwrap().name,
            "rs-shell-v1.4.0-windows-x64-portable.zip"
        );
        let script = build_windows_update_script(
            123,
            Path::new(r"C:\Temp\rs-shell-update-123.log"),
            Path::new(r"D:\工具'目录\rs-shell.exe.new"),
            Path::new(r"D:\工具'目录\rs-shell.exe"),
            Path::new(r"D:\工具'目录"),
            Path::new(r"C:\Temp\rs-shell-update-123.ps1"),
        );
        assert!(script.starts_with('\u{FEFF}'), "UTF-8 BOM required for PS 5.1");
        assert!(script.contains(r"D:\工具''目录\rs-shell.exe"));
        assert!(script.contains("Move-Item"));
    }

    #[test]
    fn consume_update_logs_reads_and_deletes_failure_file() {
        let dir = std::env::temp_dir().join(format!("rs-shell-upd-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("rs-shell-update-42.log");
        std::fs::write(&log, "\u{FEFF}rs-shell 更新失败：拒绝访问").unwrap();
        assert_eq!(
            consume_update_logs_in(&dir).as_deref(),
            Some("rs-shell 更新失败：拒绝访问")
        );
        assert!(!log.exists());
        assert_eq!(consume_update_logs_in(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checksum_lookup_and_zip_extraction_work() {
        let sums = "abc123  rs-shell-v1.4.0-windows-x64-portable.zip\nfff999  other.zip\n";
        assert_eq!(
            checksum_for(sums, "rs-shell-v1.4.0-windows-x64-portable.zip"),
            Some("abc123")
        );
        assert_eq!(checksum_for(sums, "missing.zip"), None);

        let mut buffer = Vec::new();
        {
            use std::io::Write;
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buffer));
            writer
                .start_file(
                    "rs-shell.exe",
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            writer.write_all(&vec![7u8; 1024 * 1024 + 1]).unwrap();
            writer
                .start_file(
                    "README.md",
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            writer.write_all(b"docs").unwrap();
            writer.finish().unwrap();
        }
        let exe = extract_exe(&buffer).unwrap();
        assert_eq!(exe.len(), 1024 * 1024 + 1);
        assert!(extract_exe(b"not a zip").is_err());
    }

    #[test]
    #[ignore = "requires network access to GitHub"]
    fn live_check_reaches_github_and_compares_current_version() {
        let result = check_for_update().expect("live update check failed");
        assert_eq!(result.current, current_version());
        assert!(!result.latest.is_empty());
    }
}
