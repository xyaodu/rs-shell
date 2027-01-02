//! 巡检任务模型：定时在某台主机上跑一条**只读**命令并判定是否异常。
//!
//! 安全边界：巡检是无人值守的自动执行，因此命令必须通过
//! [`crate::safety::check_readonly_command`] 的只读白名单校验
//! （见 [`validate_inspection_command`]）。写命令、串联、重定向、
//! 包装器绕过等一律拒绝，巡检绝不执行写命令。执行本身（SSH 通道、
//! 调度循环）不在本模块，由上层负责，且执行前应再次调用校验，
//! 不能只依赖保存时的校验结果。

use serde::{Deserialize, Serialize};

use crate::safety::check_readonly_command;

/// 一条巡检任务。时间字段均为 Unix 秒。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectionTask {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// 目标主机配置 id（对应 `config::ServerProfile::id`）。
    pub profile_id: String,
    /// 只读巡检命令，必须能通过 [`validate_inspection_command`]。
    pub command: String,
    /// 巡检间隔（秒）。为 0 视为配置无效，永不到期。
    pub interval_secs: u64,
    #[serde(default)]
    pub enabled: bool,
    /// 上次运行的 Unix 秒；0 表示从未运行。
    #[serde(default)]
    pub last_run_at: u64,
    /// 上次运行状态的展示文本（如「正常」「异常：…」），由上层维护。
    #[serde(default)]
    pub last_status: String,
    /// 输出中命中任一关键词即判定异常（大小写不敏感的子串匹配）。
    #[serde(default)]
    pub abnormal_keywords: Vec<String>,
}

impl InspectionTask {
    pub fn new(
        name: impl Into<String>,
        profile_id: impl Into<String>,
        command: impl Into<String>,
        interval_secs: u64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            profile_id: profile_id.into(),
            command: command.into(),
            interval_secs,
            enabled: true,
            last_run_at: 0,
            last_status: String::new(),
            abnormal_keywords: Vec::new(),
        }
    }
}

/// 校验巡检命令：必须通过只读白名单，巡检绝不执行写命令。
///
/// 保存任务时与每次执行前都应调用本函数。
pub fn validate_inspection_command(cmd: &str) -> Result<(), String> {
    check_readonly_command(cmd)
        .map_err(|e| format!("巡检命令未通过只读校验（巡检只允许只读命令）：{e}"))
}

/// 任务在 `now_secs`（Unix 秒）时是否到期应运行。
///
/// 未启用、或 `interval_secs == 0`（配置无效）时永不到期；
/// 从未运行（`last_run_at == 0`）的已启用任务立即到期；
/// 否则当 `now_secs >= last_run_at + interval_secs` 时到期
/// （时钟回拨导致 `now_secs < last_run_at` 时不到期）。
pub fn is_due(task: &InspectionTask, now_secs: u64) -> bool {
    if !task.enabled || task.interval_secs == 0 {
        return false;
    }
    if task.last_run_at == 0 {
        return true;
    }
    now_secs >= task.last_run_at.saturating_add(task.interval_secs)
}

/// 一次巡检的判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectionOutcome {
    Ok,
    /// 异常，附原因（退出码或命中的关键词）。
    Abnormal(String),
}

impl InspectionOutcome {
    pub fn is_ok(&self) -> bool {
        matches!(self, InspectionOutcome::Ok)
    }
}

/// 根据退出码与输出判定巡检结果。
///
/// 以下任一情况判定为异常：
/// * 退出码为非 0；
/// * 没有退出码（`None`，如超时、通道中断——结果未知不能算正常）；
/// * 输出命中 `abnormal_keywords` 中任一非空关键词
///   （大小写不敏感的子串匹配）。
pub fn evaluate_output(
    exit_code: Option<i32>,
    output: &str,
    abnormal_keywords: &[String],
) -> InspectionOutcome {
    match exit_code {
        Some(0) => {}
        Some(code) => return InspectionOutcome::Abnormal(format!("退出码非 0（{code}）")),
        None => return InspectionOutcome::Abnormal("未取得退出码（可能超时或连接中断）".into()),
    }
    let lower_output = output.to_lowercase();
    for keyword in abnormal_keywords {
        let keyword = keyword.trim();
        if !keyword.is_empty() && lower_output.contains(&keyword.to_lowercase()) {
            return InspectionOutcome::Abnormal(format!("输出命中异常关键词「{keyword}」"));
        }
    }
    InspectionOutcome::Ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> InspectionTask {
        let mut task = InspectionTask::new("磁盘巡检", "profile-1", "df -h", 300);
        task.last_run_at = 1_000;
        task
    }

    #[test]
    fn validate_accepts_readonly_and_rejects_writes() {
        assert!(validate_inspection_command("df -h").is_ok());
        assert!(validate_inspection_command("systemctl status nginx --no-pager").is_ok());
        assert!(validate_inspection_command("ps aux | grep nginx").is_ok());

        for cmd in [
            "rm -rf /tmp/foo",
            "systemctl restart nginx",
            "echo hi > /tmp/a",
            "df -h; reboot",
            "sudo df -h",
            "",
        ] {
            assert!(
                validate_inspection_command(cmd).is_err(),
                "应拒绝巡检命令 `{cmd}`"
            );
        }
    }

    #[test]
    fn due_logic() {
        let mut task = task();
        assert!(!is_due(&task, 1_299));
        assert!(is_due(&task, 1_300));
        assert!(is_due(&task, 9_999));
        // 时钟回拨不到期。
        assert!(!is_due(&task, 500));

        // 从未运行：已启用则立即到期。
        task.last_run_at = 0;
        assert!(is_due(&task, 1));

        // 未启用永不到期。
        task.enabled = false;
        assert!(!is_due(&task, u64::MAX));

        // 间隔为 0 视为配置无效。
        task.enabled = true;
        task.interval_secs = 0;
        assert!(!is_due(&task, u64::MAX));
    }

    #[test]
    fn evaluate_exit_code_and_keywords() {
        let keywords = vec!["error".to_string(), "磁盘满".to_string()];
        assert_eq!(
            evaluate_output(Some(0), "all good", &keywords),
            InspectionOutcome::Ok
        );
        assert!(matches!(
            evaluate_output(Some(1), "all good", &keywords),
            InspectionOutcome::Abnormal(_)
        ));
        assert!(matches!(
            evaluate_output(None, "all good", &keywords),
            InspectionOutcome::Abnormal(_)
        ));
        // 关键词大小写不敏感。
        match evaluate_output(Some(0), "ERROR: boom", &keywords) {
            InspectionOutcome::Abnormal(reason) => assert!(reason.contains("error")),
            other => panic!("应为异常，得到 {other:?}"),
        }
        assert!(matches!(
            evaluate_output(Some(0), "警告：磁盘满", &keywords),
            InspectionOutcome::Abnormal(_)
        ));
        // 空关键词不参与匹配。
        assert_eq!(
            evaluate_output(Some(0), "anything", &["".to_string(), "  ".to_string()]),
            InspectionOutcome::Ok
        );
    }

    #[test]
    fn task_serde_roundtrip_with_defaults() {
        let mut task = task();
        task.abnormal_keywords = vec!["error".into()];
        let json = serde_json::to_string(&task).unwrap();
        let back: InspectionTask = serde_json::from_str(&json).unwrap();
        assert_eq!(back, task);

        let minimal: InspectionTask = serde_json::from_str(
            r#"{"name":"巡检","profile_id":"p1","command":"df -h","interval_secs":60}"#,
        )
        .unwrap();
        assert!(!minimal.enabled);
        assert_eq!(minimal.last_run_at, 0);
        assert!(minimal.abnormal_keywords.is_empty());
    }
}
