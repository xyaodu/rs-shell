//! Release checking and in-app self-update for the portable Windows build.
//!
//! The update source is this repository's public GitHub Releases feed.
//! Checking is read-only. Updating downloads the portable zip, verifies the
//! SHA-256 listed in the release's `SHA256SUMS.txt`, extracts `rs-shell.exe`
//! and hands off to a short-lived PowerShell helper that waits for this
//! process to exit, swaps the executable and starts the new build.

use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const REPOSITORY: &str = "xyaodu/rs-shell";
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

#[cfg(windows)]
fn pick_asset<'a>(version: &str, assets: &'a [ReleaseAsset]) -> Option<&'a ReleaseAsset> {
    let exact = format!("rs-shell-v{version}-windows-x64-portable.zip");
    assets
        .iter()
        .find(|asset| asset.name == exact)
        .or_else(|| {
            assets
                .iter()
                .find(|asset| asset.name.ends_with("-windows-x64-portable.zip"))
        })
        .or_else(|| {
            assets
                .iter()
                .find(|asset| asset.name.contains("windows") && asset.name.ends_with(".zip"))
        })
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

/// Ask GitHub Releases for the latest version and compare it with this build.
pub fn check_for_update() -> Result<CheckResult, String> {
    let runtime = runtime()?;
    runtime.block_on(async {
        let client = http_client(Duration::from_secs(25))?;
        let response = client
            .get(RELEASES_API)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|error| format!("无法连接 GitHub：{error}"))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| format!("读取发布信息失败：{error}"))?;
        if !status.is_success() {
            return Err(match status.as_u16() {
                403 => "GitHub 暂时不可用或触发了访问限流（HTTP 403），请稍后再试".to_string(),
                404 => "没有找到 GitHub 发布信息（HTTP 404）".to_string(),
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

/// Download the portable zip, verify its SHA-256 and place the new executable
/// next to the running one as `rs-shell.exe.new`.
pub fn download_and_stage(release: &ReleaseInfo) -> Result<StagedUpdate, String> {
    if !cfg!(windows) {
        return Err(format!(
            "当前平台暂不支持应用内自动更新，请前往 {} 手动下载安装包。",
            release.page_url
        ));
    }
    let runtime = runtime()?;
    let zip_bytes = runtime.block_on(async {
        let client = http_client(Duration::from_secs(180))?;
        let response = client
            .get(&release.asset_url)
            .send()
            .await
            .map_err(|error| format!("下载更新包失败：{error}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("下载更新包失败：HTTP {status}"));
        }
        response
            .bytes()
            .await
            .map_err(|error| format!("读取更新包失败：{error}"))
    })?;
    if zip_bytes.len() < 1024 {
        return Err("下载到的更新包为空，已取消更新".into());
    }

    let checksums_url = release.checksums_url.as_deref().ok_or_else(|| {
        "发布中没有 SHA256SUMS.txt，无法校验更新包完整性，已取消自动更新".to_string()
    })?;
    let checksums = runtime.block_on(async {
        let client = http_client(Duration::from_secs(25))?;
        let response = client
            .get(checksums_url)
            .send()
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
    std::fs::write(&staged_path, &exe).map_err(|error| {
        format!(
            "写入更新文件失败（{}）：{error}。请确认 rs-shell 所在目录可写。",
            staged_path.display()
        )
    })?;
    Ok(StagedUpdate {
        version: release.version.clone(),
        exe_path: staged_path,
    })
}

#[cfg(windows)]
fn ps_quote(value: &str) -> String {
    value.replace('\'', "''")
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
    let script = format!(
        "$ErrorActionPreference = 'Stop'\r\n\
         $log = '{log}'\r\n\
         try {{\r\n\
           $deadline = (Get-Date).AddSeconds(40)\r\n\
           while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{ Start-Sleep -Milliseconds 200 }}\r\n\
           Start-Sleep -Milliseconds 500\r\n\
           Copy-Item -LiteralPath '{staged}' -Destination '{target}' -Force\r\n\
           Start-Process -FilePath '{target}' -WorkingDirectory '{dir}'\r\n\
           Remove-Item -LiteralPath '{staged}' -Force -ErrorAction SilentlyContinue\r\n\
         }} catch {{\r\n\
           try {{ ('rs-shell update failed: ' + $_.Exception.Message) | Out-File -FilePath $log -Encoding utf8 }} catch {{}}\r\n\
         }}\r\n",
        log = ps_quote(&log_path.to_string_lossy()),
        pid = pid,
        staged = ps_quote(&staged.exe_path.to_string_lossy()),
        target = ps_quote(&current_exe.to_string_lossy()),
        dir = ps_quote(&dir.to_string_lossy()),
    );
    std::fs::write(&script_path, script)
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
