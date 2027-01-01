//! Server monitoring: one fixed, read-only probe over a separate SSH exec
//! channel, parsed locally. No shell from the UI, no AI involvement.
//!
//! Supported targets: Linux with `/proc`. Other systems report a friendly error
//! instead of pretending to have data.

use anyhow::{anyhow, Result};
use std::time::Instant;

/// Read-only. Every section is delimited so a missing file cannot shift fields.
pub const PROBE_SCRIPT: &str = concat!(
    "export LC_ALL=C; ",
    "echo '###UPTIME'; cat /proc/uptime 2>/dev/null; ",
    "echo '###LOAD'; cat /proc/loadavg 2>/dev/null; ",
    "echo '###CPU'; head -n 1 /proc/stat 2>/dev/null; ",
    "echo '###CORES'; grep -c '^cpu[0-9]' /proc/stat 2>/dev/null; ",
    "echo '###MEM'; cat /proc/meminfo 2>/dev/null; ",
    "echo '###DISK'; df -P -k 2>/dev/null | head -n 80; ",
    "echo '###NET'; cat /proc/net/dev 2>/dev/null; ",
    "echo '###END'"
);

/// Read-only server metadata probe. It is intentionally fixed and uses only
/// standard POSIX tools / procfs; it does not accept model-provided commands.
pub const SYSTEM_INFO_SCRIPT: &str = concat!(
    "export LC_ALL=C; ",
    "echo '###HOSTNAME'; (hostname 2>/dev/null || uname -n 2>/dev/null); ",
    "echo '###OS_RELEASE'; cat /etc/os-release 2>/dev/null; ",
    "echo '###UNAME'; uname -srm 2>/dev/null; ",
    "echo '###ARCH'; uname -m 2>/dev/null; ",
    "echo '###CPU'; grep -m1 -i 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2-; ",
    "echo '###CORES'; grep -c '^processor' /proc/cpuinfo 2>/dev/null; ",
    "echo '###MEMTOTAL'; grep -m1 '^MemTotal:' /proc/meminfo 2>/dev/null; ",
    "echo '###UPTIME'; cat /proc/uptime 2>/dev/null; ",
    "echo '###SHELL'; printf '%s\\n' \"${SHELL:-}\"; ",
    "echo '###END'"
);

/// Structured, read-only facts about the active SSH server. These are fetched
/// through a fresh SSH exec channel using [`SYSTEM_INFO_SCRIPT`], never by
/// letting the model compose arbitrary commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemInfo {
    pub hostname: String,
    pub os_name: String,
    pub os_version: String,
    pub os_pretty: String,
    pub kernel: String,
    pub arch: String,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub memory_total_kb: u64,
    pub uptime_secs: u64,
    pub shell: String,
}

fn unquote_value(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1].to_string()
    } else {
        value.to_string()
    }
}

/// Parse the fixed `SYSTEM_INFO_SCRIPT` output into OS / kernel / hardware
/// facts. On non-Linux hosts the os-release sections may be absent, so the
/// fallback is the `uname` text we did receive.
pub fn parse_system_info(output: &str) -> Result<SystemInfo> {
    if !output.contains("###END") {
        return Err(anyhow!("系统信息探测输出不完整"));
    }
    let hostname = section(output, "HOSTNAME")
        .and_then(|text| text.lines().next())
        .unwrap_or("")
        .trim()
        .to_string();
    let uname = section(output, "UNAME").unwrap_or("").trim().to_string();
    let mut os_name = String::new();
    let mut os_version = String::new();
    let mut os_pretty = String::new();
    if let Some(release) = section(output, "OS_RELEASE") {
        for line in release.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = unquote_value(value);
            match key.trim() {
                "NAME" => os_name = value,
                "VERSION" | "VERSION_ID" if os_version.is_empty() => os_version = value,
                "PRETTY_NAME" => os_pretty = value,
                _ => {}
            }
        }
    }
    if os_name.is_empty() {
        os_name = uname
            .split_whitespace()
            .next()
            .unwrap_or("Unknown")
            .to_string();
    }
    if os_pretty.is_empty() {
        os_pretty = format!("{} {}", os_name, os_version).trim().to_string();
    }
    let arch = section(output, "ARCH").unwrap_or("").trim().to_string();
    let kernel = if uname.is_empty() {
        section(output, "KERNEL").unwrap_or("").trim().to_string()
    } else {
        uname.clone()
    };
    let cpu_model = section(output, "CPU")
        .and_then(|text| text.lines().next())
        .unwrap_or("")
        .trim()
        .to_string();
    let cpu_cores = section(output, "CORES")
        .unwrap_or("")
        .trim()
        .parse()
        .unwrap_or(0);
    let memory_total_kb = section(output, "MEMTOTAL")
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let uptime_secs = section(output, "UPTIME")
        .unwrap_or("")
        .split_whitespace()
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    let shell = section(output, "SHELL").unwrap_or("").trim().to_string();
    if hostname.is_empty() && uname.is_empty() && os_name == "Unknown" {
        return Err(anyhow!("服务器没有返回可识别的系统信息"));
    }
    Ok(SystemInfo {
        hostname,
        os_name,
        os_version,
        os_pretty,
        kernel,
        arch,
        cpu_model,
        cpu_cores,
        memory_total_kb,
        uptime_secs,
        shell,
    })
}

#[derive(Debug, Clone, Default)]
pub struct Metrics {
    pub uptime_secs: u64,
    pub load1: f32,
    pub load5: f32,
    pub load15: f32,
    pub cpu_percent: Option<f32>,
    /// Number of logical CPUs, when the target reports it via `/proc/stat`.
    pub cores: u32,
    pub mem_total: u64,
    pub mem_available: u64,
    pub swap_total: u64,
    pub swap_free: u64,
    pub disk_total: u64,
    pub disk_used: u64,
    pub disk_available: u64,
    pub disk_mount: String,
    /// All real filesystems reported by `df -P -k` (pseudo FS filtered in the
    /// parser). The legacy disk_* fields above mirror the root mount.
    pub disks: Vec<DiskUsage>,
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
    pub net_rx_total: u64,
    pub net_tx_total: u64,
    /// Busiest non-loopback interface; informational only.
    pub net_iface: String,
    /// Round-trip duration of the last read-only monitor probe.
    pub probe_latency_ms: Option<u32>,
    /// Raw probe output for the monitor view (not persisted).
    pub raw_output: String,
    pub collected_at: Option<Instant>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskUsage {
    pub filesystem: String,
    pub mount: String,
    pub total: u64,
    pub used: u64,
    pub available: u64,
}

/// Percent at/above which CPU / memory / disk usage is highlighted as
/// critical in the UI.
pub const CRITICAL_PERCENT: f32 = 90.0;
/// Percent at/above which usage is highlighted as a warning.
pub const WARN_PERCENT: f32 = 75.0;
/// A sample older than this (with auto-refresh on) is shown as stale.
pub const STALE_AFTER_SECS: f32 = 10.0;
/// Default auto-refresh sampling interval.
pub const BASE_INTERVAL_SECS: f32 = 2.0;
/// Upper bound for the adaptive sampling interval after failures.
pub const MAX_INTERVAL_SECS: f32 = 30.0;

/// Adaptive sampling interval: `BASE_INTERVAL_SECS` normally, doubling per
/// consecutive probe failure (2s → 4s → 8s …) up to `MAX_INTERVAL_SECS`, so
/// a sick server or network is not hammered every 2 seconds. Resets to the
/// base interval on the first success (`consecutive_failures == 0`).
pub fn adaptive_interval_secs(consecutive_failures: u32) -> f32 {
    if consecutive_failures == 0 {
        return BASE_INTERVAL_SECS;
    }
    let scaled = BASE_INTERVAL_SECS * 2f32.powi(consecutive_failures.min(10) as i32);
    scaled.min(MAX_INTERVAL_SECS)
}

/// Whether a sample of `age_secs` should be flagged stale. Only meaningful
/// while auto-refresh is on; a deliberately paused view is not "stale".
pub fn is_stale(age_secs: f32, auto_refresh: bool) -> bool {
    auto_refresh && age_secs > STALE_AFTER_SECS
}

impl Metrics {
    pub fn mem_used(&self) -> u64 {
        self.mem_total.saturating_sub(self.mem_available)
    }

    pub fn mem_percent(&self) -> f32 {
        if self.mem_total == 0 {
            0.0
        } else {
            self.mem_used() as f32 * 100.0 / self.mem_total as f32
        }
    }

    pub fn disk_percent(&self) -> f32 {
        if self.disk_total == 0 {
            0.0
        } else {
            self.disk_used as f32 * 100.0 / self.disk_total as f32
        }
    }

    /// True when CPU, memory, or any reported disk is at/above
    /// [`CRITICAL_PERCENT`].
    pub fn has_critical_usage(&self) -> bool {
        self.cpu_percent.is_some_and(|cpu| cpu >= CRITICAL_PERCENT)
            || self.mem_percent() >= CRITICAL_PERCENT
            || self
                .disks
                .iter()
                .any(|disk| disk.percent() >= CRITICAL_PERCENT)
    }
}

impl DiskUsage {
    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.used as f32 * 100.0 / self.total as f32
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuNetSample {
    pub cpu_total: u64,
    pub cpu_idle: u64,
    pub net_rx: u64,
    pub net_tx: u64,
}

fn section<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    let start_marker = format!("###{name}");
    let start = output.find(&start_marker)? + start_marker.len();
    let rest = &output[start..];
    let end = rest.find("###").unwrap_or(rest.len());
    Some(rest[..end].trim())
}

fn parse_cpu_line(line: &str) -> Option<(u64, u64)> {
    let mut it = line.split_whitespace();
    if it.next()? != "cpu" {
        return None;
    }
    let fields: Vec<u64> = it.take(8).filter_map(|v| v.parse().ok()).collect();
    if fields.len() < 4 {
        return None;
    }
    let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
    Some((fields.iter().sum(), idle))
}

fn parse_meminfo(text: &str) -> (u64, u64, u64, u64) {
    let mut total = 0;
    let mut available = 0;
    let mut swap_total = 0;
    let mut swap_free = 0;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value: u64 = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let bytes = value * 1024;
        match key.trim() {
            "MemTotal" => total = bytes,
            "MemAvailable" => available = bytes,
            "SwapTotal" => swap_total = bytes,
            "SwapFree" => swap_free = bytes,
            _ => {}
        }
    }
    (total, available, swap_total, swap_free)
}

fn parse_netdev(text: &str) -> (u64, u64, String) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    let mut primary = String::new();
    let mut primary_total = 0u64;
    for line in text.lines() {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() < 9 {
            continue;
        }
        let iface_rx = fields[0].parse().unwrap_or(0);
        let iface_tx = fields[8].parse().unwrap_or(0);
        rx = rx.saturating_add(iface_rx);
        tx = tx.saturating_add(iface_tx);
        if iface_rx.saturating_add(iface_tx) > primary_total {
            primary_total = iface_rx.saturating_add(iface_tx);
            primary = iface.trim().to_string();
        }
    }
    (rx, tx, primary)
}

/// Parse the probe output. `prev` is needed for rates; on the first sample the
/// percentage/rate fields are `None` instead of a fake zero.
pub fn parse_probe(
    output: &str,
    prev: Option<&CpuNetSample>,
    elapsed_secs: f64,
) -> Result<(Metrics, CpuNetSample)> {
    let uptime_section = section(output, "UPTIME").unwrap_or("");
    let load_section = section(output, "LOAD").unwrap_or("");
    let cpu_section = section(output, "CPU").unwrap_or("");
    let cores_section = section(output, "CORES").unwrap_or("");
    let mem_section = section(output, "MEM").unwrap_or("");
    let disk_section = section(output, "DISK").unwrap_or("");
    let net_section = section(output, "NET").unwrap_or("");

    if cpu_section.is_empty() && mem_section.is_empty() {
        return Err(anyhow!(
            "未读取到 /proc，监控仅支持 Linux（或该账户无权读取 /proc）"
        ));
    }

    let (cpu_total, cpu_idle) =
        parse_cpu_line(cpu_section).ok_or_else(|| anyhow!("无法解析 /proc/stat"))?;

    let mut metrics = Metrics::default();
    metrics.raw_output = output.to_string();
    metrics.cores = cores_section
        .split_whitespace()
        .next()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    metrics.uptime_secs = uptime_section
        .split_whitespace()
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|v| v as u64)
        .unwrap_or(0);
    let loads: Vec<f32> = load_section
        .split_whitespace()
        .take(3)
        .filter_map(|v| v.parse().ok())
        .collect();
    if loads.len() == 3 {
        metrics.load1 = loads[0];
        metrics.load5 = loads[1];
        metrics.load15 = loads[2];
    }
    let (mem_total, mem_available, swap_total, swap_free) = parse_meminfo(mem_section);
    metrics.mem_total = mem_total;
    metrics.mem_available = mem_available;
    metrics.swap_total = swap_total;
    metrics.swap_free = swap_free;

    for line in disk_section.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 6 || fields[0].eq_ignore_ascii_case("Filesystem") {
            continue;
        }
        let filesystem = fields[0];
        let mount = fields[fields.len() - 1];
        let lower_fs = filesystem.to_ascii_lowercase();
        let pseudo_fs = [
            "tmpfs",
            "devtmpfs",
            "udev",
            "shm",
            "none",
            "efivarfs",
            "cgroup",
            "pstore",
            "debugfs",
            "tracefs",
            "securityfs",
            "mqueue",
            "hugetlbfs",
            "fusectl",
            "configfs",
            "binfmt_misc",
        ];
        if pseudo_fs.iter().any(|name| lower_fs == *name)
            || ["/run", "/sys", "/proc", "/dev", "/snap"]
                .iter()
                .any(|prefix| mount.starts_with(prefix))
        {
            continue;
        }
        let total_kb = fields[1].parse::<u64>().unwrap_or(0);
        if total_kb == 0 {
            continue;
        }
        metrics.disks.push(DiskUsage {
            filesystem: filesystem.to_string(),
            mount: mount.to_string(),
            total: total_kb * 1024,
            used: fields[2].parse::<u64>().unwrap_or(0) * 1024,
            available: fields[3].parse::<u64>().unwrap_or(0) * 1024,
        });
    }
    // Preserve the legacy root/primary disk for the full monitor cards. Prefer
    // the exact `/` mount; fall back to the first reported real filesystem.
    if let Some(disk) = metrics
        .disks
        .iter()
        .find(|disk| disk.mount == "/")
        .or_else(|| metrics.disks.first())
    {
        metrics.disk_total = disk.total;
        metrics.disk_used = disk.used;
        metrics.disk_available = disk.available;
        metrics.disk_mount = disk.mount.clone();
    }

    let (net_rx, net_tx, net_iface) = parse_netdev(net_section);
    metrics.net_rx_total = net_rx;
    metrics.net_tx_total = net_tx;
    metrics.net_iface = net_iface;

    if let Some(prev) = prev {
        let total_delta = cpu_total.saturating_sub(prev.cpu_total);
        let idle_delta = cpu_idle.saturating_sub(prev.cpu_idle);
        if total_delta > 0 {
            metrics.cpu_percent = Some(
                (100.0 * (1.0 - idle_delta as f64 / total_delta as f64)).clamp(0.0, 100.0) as f32,
            );
        }
        if elapsed_secs > 0.05 {
            metrics.net_rx_bps = Some(net_rx.saturating_sub(prev.net_rx) as f64 / elapsed_secs);
            metrics.net_tx_bps = Some(net_tx.saturating_sub(prev.net_tx) as f64 / elapsed_secs);
        }
    }
    metrics.collected_at = Some(Instant::now());

    Ok((
        metrics,
        CpuNetSample {
            cpu_total,
            cpu_idle,
            net_rx,
            net_tx,
        },
    ))
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn format_rate(bps: f64) -> String {
    format!("{}/s", format_bytes(bps.max(0.0) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
###UPTIME
12345.67 98765.43
###LOAD
0.52 0.61 0.44 2/321 4567
###CPU
cpu  100 0 50 800 50 0 0 0 0 0
###MEM
MemTotal:       16384000 kB
MemFree:         2048000 kB
MemAvailable:    8192000 kB
Buffers:          100000 kB
Cached:          2000000 kB
SwapTotal:       2048000 kB
SwapFree:        1024000 kB
###DISK
/dev/sda1      104857600  41943040  62914560      40% /
###NET
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000000    1000    0    0    0     0          0         0  1000000    1000    0    0    0     0       0          0
  eth0: 5000000    4000    0    0    0     0          0         0  2000000    2000    0    0    0     0       0          0
  eth1: 1000000    1000    0    0    0     0          0         0   500000     500    0    0    0     0       0          0
###END
"#;

    #[test]
    fn parses_first_sample_without_fake_rates() {
        let (m, sample) = parse_probe(SAMPLE, None, 2.0).unwrap();
        assert_eq!(m.uptime_secs, 12345);
        assert!((m.load1 - 0.52).abs() < f32::EPSILON);
        assert_eq!(m.mem_total, 16_384_000 * 1024);
        assert_eq!(m.mem_used(), (16_384_000 - 8_192_000) * 1024);
        assert!((m.mem_percent() - 50.0).abs() < 0.1);
        assert_eq!(m.disk_total, 104_857_600 * 1024);
        assert!((m.disk_percent() - 40.0).abs() < 0.1);
        assert_eq!(m.disk_mount, "/");
        // lo is excluded; eth0 + eth1
        assert_eq!(m.net_rx_total, 6_000_000);
        assert_eq!(m.net_tx_total, 2_500_000);
        assert!(m.cpu_percent.is_none());
        assert!(m.net_rx_bps.is_none());
        assert_eq!(sample.cpu_total, 1000);
        assert_eq!(sample.cpu_idle, 850);
    }

    #[test]
    fn computes_cpu_and_network_deltas() {
        let (_, first) = parse_probe(SAMPLE, None, 1.0).unwrap();
        let second_text = SAMPLE
            .replace(
                "cpu  100 0 50 800 50 0 0 0 0 0",
                "cpu  200 0 50 1500 50 0 0 0 0 0",
            )
            .replace("eth0: 5000000", "eth0: 7048576");
        let (m, _) = parse_probe(&second_text, Some(&first), 2.0).unwrap();
        // total delta 800, idle delta 700 -> 12.5% busy
        let cpu = m.cpu_percent.unwrap();
        assert!((cpu - 12.5).abs() < 0.1, "cpu={cpu}");
        // eth0 rx delta 2048576 bytes over 2s
        let rate = m.net_rx_bps.unwrap();
        assert!((rate - 1_024_288.0).abs() < 1.0, "rate={rate}");
    }

    #[test]
    fn refuses_non_linux_targets() {
        let err = parse_probe("###UPTIME\n1\n###END\n", None, 1.0).unwrap_err();
        assert!(err.to_string().contains("仅支持 Linux"));
    }

    #[test]
    fn adaptive_interval_backs_off_and_caps() {
        assert_eq!(adaptive_interval_secs(0), BASE_INTERVAL_SECS);
        assert_eq!(adaptive_interval_secs(1), 4.0);
        assert_eq!(adaptive_interval_secs(2), 8.0);
        assert_eq!(adaptive_interval_secs(3), 16.0);
        assert_eq!(adaptive_interval_secs(4), MAX_INTERVAL_SECS);
        assert_eq!(adaptive_interval_secs(100), MAX_INTERVAL_SECS);
        assert!(is_stale(STALE_AFTER_SECS + 0.1, true));
        assert!(!is_stale(STALE_AFTER_SECS + 0.1, false));
        assert!(!is_stale(1.0, true));
    }

    #[test]
    fn critical_usage_thresholds() {
        let mut m = Metrics {
            mem_total: 100,
            mem_available: 5,
            ..Metrics::default()
        };
        assert!(m.has_critical_usage()); // memory 95%
        m.mem_available = 50;
        assert!(!m.has_critical_usage());
        m.cpu_percent = Some(CRITICAL_PERCENT);
        assert!(m.has_critical_usage());
        m.cpu_percent = Some(10.0);
        m.disks.push(DiskUsage {
            filesystem: "/dev/sda1".into(),
            mount: "/data".into(),
            total: 200,
            used: 190,
            available: 10,
        });
        assert_eq!(m.disks[0].percent(), 95.0);
        assert!(m.has_critical_usage());
    }

    #[test]
    fn formats_human_sizes() {
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_rate(1024.0), "1.0 KB/s");
    }

    #[test]
    fn parses_multiple_disks_and_filters_pseudo_filesystems() {
        let multi = SAMPLE.replace(
            "###DISK\n/dev/sda1      104857600  41943040  62914560      40% /\n",
            "###DISK\nFilesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 104857600 41943040 62914560 40% /\n/dev/sdb1 524288000 176160768 347160576 34% /data\ntmpfs 1000 0 1000 0% /run/user/0\n",
        );
        let (m, _) = parse_probe(&multi, None, 2.0).unwrap();
        assert_eq!(m.disks.len(), 2);
        assert_eq!(m.disks[0].mount, "/");
        assert_eq!(m.disks[1].mount, "/data");
        assert_eq!(m.disks[1].available, 347_160_576 * 1024);
        assert_eq!(m.disk_mount, "/");
        assert_eq!(m.disk_total, 104_857_600 * 1024);
    }

    #[test]
    fn parses_fixed_server_system_info() {
        let sample = "###HOSTNAME\nedge-gateway-01\n###OS_RELEASE\nNAME=\"Ubuntu\"\nVERSION=\"24.04.1 LTS (Noble Numbat)\"\nVERSION_ID=\"24.04\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n###UNAME\nLinux 6.8.0-51-generic x86_64\n###ARCH\nx86_64\n###CPU\n  Intel(R) Xeon(R) Platinum 8259CL CPU @ 2.50GHz\n###CORES\n8\n###MEMTOTAL\nMemTotal:       16384000 kB\n###UPTIME\n128450.23 200000.00\n###SHELL\n/bin/bash\n###END\n";
        let info = parse_system_info(sample).unwrap();
        assert_eq!(info.hostname, "edge-gateway-01");
        assert_eq!(info.os_name, "Ubuntu");
        assert_eq!(info.os_pretty, "Ubuntu 24.04.1 LTS");
        assert_eq!(info.kernel, "Linux 6.8.0-51-generic x86_64");
        assert_eq!(info.arch, "x86_64");
        assert!(info.cpu_model.contains("Xeon"));
        assert_eq!(info.cpu_cores, 8);
        assert_eq!(info.memory_total_kb, 16_384_000);
        assert_eq!(info.uptime_secs, 128_450);
        assert_eq!(info.shell, "/bin/bash");
        assert!(parse_system_info("###HOSTNAME\nonly partial").is_err());
    }
}
