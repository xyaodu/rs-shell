---
name: disk-triage
description: Diagnose full disks, exhausted inodes, or oversized files and logs on the remote SSH server. Use when the user reports No space left on device, disk usage alerts, or writes failing.
---

# 磁盘与 inode 排查

所有远端命令通过 `terminal_execute` 执行（受 rs-shell 审批控制）；如果被只读模式拒绝，只输出建议命令让用户手动执行。

## 采集

1. `df -hP` 查看各挂载点容量；`df -iP` 查看 inode。
2. 对占用最高的挂载点：`du -x -h -d 1 <mount> 2>/dev/null | sort -h | tail -n 15`。
3. 常见日志大户：`journalctl --disk-usage`；`ls -lh /var/log/*.log 2>/dev/null | sort -k5 -h | tail`。
4. 如果是 inode 满：`find <mount> -xdev -type f 2>/dev/null | sed 's#/[^/]*$##' | sort | uniq -c | sort -n | tail`.

## 修复（需用户批准）

- 清理日志优先使用服务自带命令：`journalctl --vacuum-size=200M`、`logrotate -f /etc/logrotate.conf`。
- 删除文件前必须列出精确路径与大小，并说明影响；不要对不确定的目录使用通配符递归删除。
- 如果 `df` 显示已删除但空间未释放：`lsof +L1 2>/dev/null | head` 找持有句柄的进程，再与用户确认是否重启该进程。
