---
name: nginx-triage
description: Diagnose nginx reverse-proxy issues such as 502/504 responses, configuration errors, and TLS certificate problems on the remote SSH server. Use when nginx is mentioned or upstream gateway errors are reported.
---

# Nginx 排查

远端命令通过 `terminal_execute` 执行。

## 步骤

1. 配置语法：`nginx -t 2>&1`。
2. 错误日志最近 80 行：`tail -n 80 /var/log/nginx/error.log 2>/dev/null`；找不到路径时先看 `nginx -T 2>/dev/null | grep -E 'error_log|access_log|proxy_pass' | head -n 30`。
3. 上游服务：从 `proxy_pass` 提取上游地址，用 `curl -sS -o /dev/null -w '%{http_code}\n' --max-time 5 <upstream>` 验证。
4. 证书（如涉及 HTTPS）：`openssl s_client -connect 127.0.0.1:443 -servername <domain> </dev/null 2>/dev/null | openssl x509 -noout -dates -subject`。

## 修复

- `nginx -s reload` 属于写操作，需要用户批准；如果 `nginx -t` 不通过，先修复配置再 reload。
- 用户只读模式下：给出配置片段和命令，不要调用执行。
