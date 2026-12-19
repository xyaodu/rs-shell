---
name: network-triage
description: Diagnose remote server connectivity problems: DNS resolution, routing, listening ports, firewall rules, and upstream reachability. Use when the user reports timeouts, connection refused, or unreachable services.
---

# 网络连通性排查

远端命令通过 `terminal_execute` 执行；只读模式下被拒绝时仅输出命令建议。

## 检查顺序

1. 本机监听与端口：`ss -lntup`，确认目标端口是否在监听、绑定地址是否正确。
2. 本机防火墙：`iptables -S 2>/dev/null | head -n 40` 或 `nft list ruleset 2>/dev/null | head -n 60` 或 `ufw status verbose 2>/dev/null`。
3. 路由与网关：`ip addr show`、`ip route show`。
4. DNS：`cat /etc/resolv.conf`；`getent hosts <name>`。
5. 上游连通性：`curl -sS -o /dev/null -w '%{http_code} %{time_total}s\n' --max-time 5 http://<host>:<port>/`。

## 注意

- 不要主动修改防火墙或路由；确需改动（如 `ufw allow`）时先说明风险并等待审批。
- 区分「connection refused」（端口没监听或被拒绝）与「timeout」（路由/防火墙丢包），并据此下结论。
- 只读模式下给出可直接复制执行的单行命令。
