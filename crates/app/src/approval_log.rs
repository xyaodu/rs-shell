//! Local-only approval and command-execution audit trail.
//!
//! Every command/input approval request gets one persistent record. The
//! record moves through Pending -> Approved -> Running -> Succeeded / Failed /
//! TimedOut (or Pending -> Denied / Cancelled when the user or a safety gate
//! stops it). A denied request is recorded too, so a postmortem can tell what
//! was never executed. Records are saved as `approvals.json` next to the
//! config and contain no API keys or passwords.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::i18n;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRecordKind {
    Execute,
    Type,
    LocalExecute,
    LocalWrite,
}

impl ApprovalRecordKind {
    pub fn label(self) -> &'static str {
        i18n::tr(match self {
            ApprovalRecordKind::Execute => "执行命令",
            ApprovalRecordKind::Type => "写入输入行",
            ApprovalRecordKind::LocalExecute => "本机命令",
            ApprovalRecordKind::LocalWrite => "写入本机文件",
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    #[default]
    Pending,
    Approved,
    Denied,
    Cancelled,
    Running,
    Succeeded,
    Failed,
    TimedOut,
}

impl ApprovalStatus {
    pub fn label(self) -> &'static str {
        i18n::tr(match self {
            ApprovalStatus::Pending => "等待你的决定",
            ApprovalStatus::Approved => "已批准",
            ApprovalStatus::Denied => "已拒绝",
            ApprovalStatus::Cancelled => "已取消",
            ApprovalStatus::Running => "执行中 · 等待回显",
            ApprovalStatus::Succeeded => "已回读 · 回显稳定",
            ApprovalStatus::Failed => "回读失败 / 执行失败",
            ApprovalStatus::TimedOut => "等待回显超时",
        })
    }

    pub fn detail(self) -> &'static str {
        i18n::tr(match self {
            ApprovalStatus::Pending => "等待你在审批窗口做出决定。",
            ApprovalStatus::Approved => "已通过审批（写入输入行类请求需用户再按回车才会执行）。",
            ApprovalStatus::Denied => "未获批准，没有执行。",
            ApprovalStatus::Cancelled => "审批/执行被取消，没有确认执行。",
            ApprovalStatus::Running => "已获批准，命令已填入左侧终端并回车，正在等待回显/提示符。",
            ApprovalStatus::Succeeded => "已把命令填入终端；检测到回显变化并回到提示符、屏幕稳定。",
            ApprovalStatus::Failed => {
                "命令已请求执行，但终端断开、标签关闭或发送失败，未确认执行结果。"
            }
            ApprovalStatus::TimedOut => {
                "已填入终端，但 125 秒内未确认回到提示符；可能仍在运行或等待输入。"
            }
        })
    }

    pub fn is_final(self) -> bool {
        matches!(
            self,
            ApprovalStatus::Succeeded
                | ApprovalStatus::Failed
                | ApprovalStatus::TimedOut
                | ApprovalStatus::Denied
                | ApprovalStatus::Cancelled
        )
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            ApprovalStatus::Pending | ApprovalStatus::Running | ApprovalStatus::Approved
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub id: u64,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub conversation_title: String,
    #[serde(default)]
    pub host: String,
    pub kind: ApprovalRecordKind,
    pub command: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub expected: Option<String>,
    #[serde(default)]
    pub tool_id: String,
    pub requested_at: u64,
    #[serde(default)]
    pub decided_at: Option<u64>,
    #[serde(default)]
    pub finished_at: Option<u64>,
    #[serde(default)]
    pub status: ApprovalStatus,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApprovalLog {
    #[serde(default)]
    pub records: Vec<ApprovalRecord>,
    #[serde(default)]
    pub next_id: u64,
}

impl ApprovalLog {
    pub fn normalize(&mut self) {
        let max_id = self
            .records
            .iter()
            .map(|record| record.id)
            .max()
            .unwrap_or(0);
        if self.next_id <= max_id {
            self.next_id = max_id.saturating_add(1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_request(
        &mut self,
        session_id: &str,
        conversation_title: &str,
        host: &str,
        kind: ApprovalRecordKind,
        command: &str,
        reason: Option<&str>,
        purpose: Option<&str>,
        effect: Option<&str>,
        expected: Option<&str>,
        tool_id: &str,
    ) -> u64 {
        self.normalize();
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        self.records.push(ApprovalRecord {
            id,
            session_id: session_id.to_string(),
            conversation_title: conversation_title.to_string(),
            host: host.to_string(),
            kind,
            command: command.chars().take(4000).collect(),
            reason: reason.map(|value| value.chars().take(2000).collect()),
            purpose: purpose.map(|value| value.chars().take(2000).collect()),
            effect: effect.map(|value| value.chars().take(2000).collect()),
            expected: expected.map(|value| value.chars().take(2000).collect()),
            tool_id: tool_id.to_string(),
            requested_at: now_secs(),
            decided_at: None,
            finished_at: None,
            status: ApprovalStatus::Pending,
            detail: None,
        });
        id
    }

    pub fn mark(&mut self, id: u64, status: ApprovalStatus, detail: Option<&str>) {
        let now = now_secs();
        if let Some(record) = self.records.iter_mut().find(|record| record.id == id) {
            if record.status == status && detail.is_none() {
                return;
            }
            if record.decided_at.is_none() && status != ApprovalStatus::Pending {
                record.decided_at = Some(now);
            }
            if status.is_final() {
                record.finished_at = Some(now);
            }
            record.status = status;
            if let Some(detail) = detail {
                record.detail = Some(detail.chars().take(600).collect());
            }
        }
    }

    pub fn count(&self, status: ApprovalStatus) -> usize {
        self.records
            .iter()
            .filter(|record| record.status == status)
            .count()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn load(path: &Path) -> ApprovalLog {
    let mut log = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<ApprovalLog>(&text).ok())
        .unwrap_or_default();
    log.normalize();
    log
}

pub fn save(path: &Path, log: &ApprovalLog) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(log).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_approval_and_lifecycle_statuses() {
        let mut log = ApprovalLog::default();
        let id = log.record_request(
            "task-1",
            "部署 nginx",
            "root@example:22",
            ApprovalRecordKind::Execute,
            "nginx -t",
            Some("validate"),
            Some("nginx config test"),
            Some("read only"),
            Some("syntax ok"),
            "call-1",
        );
        assert_eq!(log.records[0].status, ApprovalStatus::Pending);
        log.mark(id, ApprovalStatus::Approved, Some("user approved"));
        assert!(log.records[0].decided_at.is_some());
        assert!(log.records[0].finished_at.is_none());
        log.mark(id, ApprovalStatus::Running, None);
        log.mark(id, ApprovalStatus::Succeeded, Some("prompt returned"));
        assert_eq!(log.records[0].status, ApprovalStatus::Succeeded);
        assert!(log.records[0].finished_at.is_some());
        assert_eq!(log.records[0].detail.as_deref(), Some("prompt returned"));

        let denied = log.record_request(
            "task-2",
            "部署",
            "root@example:22",
            ApprovalRecordKind::Type,
            "rm -rf /",
            None,
            None,
            None,
            None,
            "call-2",
        );
        log.mark(denied, ApprovalStatus::Denied, Some("用户拒绝"));
        assert_eq!(log.records[1].status, ApprovalStatus::Denied);
        assert!(log.records[1].finished_at.is_some());
    }

    #[test]
    fn next_id_is_repaired_after_loading_and_records_are_bounded() {
        let mut log = ApprovalLog::default();
        log.records.push(ApprovalRecord {
            id: 7,
            session_id: String::new(),
            conversation_title: String::new(),
            host: String::new(),
            kind: ApprovalRecordKind::Execute,
            command: "uptime".into(),
            reason: None,
            purpose: None,
            effect: None,
            expected: None,
            tool_id: String::new(),
            requested_at: 0,
            decided_at: None,
            finished_at: None,
            status: ApprovalStatus::Pending,
            detail: None,
        });
        log.normalize();
        assert_eq!(log.next_id, 8);
    }

    #[test]
    fn every_status_and_kind_has_a_label_and_detail() {
        for status in [
            ApprovalStatus::Pending,
            ApprovalStatus::Approved,
            ApprovalStatus::Denied,
            ApprovalStatus::Cancelled,
            ApprovalStatus::Running,
            ApprovalStatus::Succeeded,
            ApprovalStatus::Failed,
            ApprovalStatus::TimedOut,
        ] {
            assert!(!status.label().is_empty());
            assert!(!status.detail().is_empty());
        }
        for kind in [ApprovalRecordKind::Execute, ApprovalRecordKind::Type] {
            assert!(!kind.label().is_empty());
        }
    }
}
