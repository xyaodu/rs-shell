---
name: service-triage
description: Diagnose a failing or restarting systemd service on the remote SSH server (status, logs, unit definition, ports, resource limits). Use when the user says a service is down, restarting, slow, or a deployment failed.
---

# systemd 服务排查

所有远端操作都必须通过 `terminal_execute` 工具完成（每次执行都会经过 rs-shell 审批）。开始 systemd 服务排查时，先用 `session_info` 确认当前模式与目标主机；纯问候或尚未进入排查时不要调用工具。

## 只读排查（按顺序）

1. `systemctl status <service> --no-pager -l` 查看 ActiveState / SubState / 退出码。
2. `journalctl -u <service> -n 80 --no-pager` 查看最近日志。
3. `systemctl show <service> -p ExecStart -p Restart -p RestartSec -p User -p MainPID -p MemoryMax`。
4. 如果日志提到端口占用：`ss -lntp | grep <port>`；如果提到权限：`ls -ld <path>`。

## 结论与修复

- 先给出最可能的根因（按证据强弱排序），引用实际输出。
- 需要修复时（`systemctl restart`、改配置、清理 PID 文件等）先说明影响范围，再调用 `terminal_execute`；一次只执行一条命令，等结果后再继续。
- 如果 `terminal_execute` 返回「只读模式」拒绝：不要重复尝试执行，改为在回答中给出可复制的单行命令，并提示用户切到「读写」模式或手动执行。
- 永远不要声称命令已执行，除非工具返回了真实输出。
