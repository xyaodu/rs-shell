---
name: nginx-triage
description: Diagnose Nginx problems on the remote SSH server: 502/503/504 gateway errors, configuration test failures, reload issues, upstream connection errors, and TLS certificate expiry or mismatch. Use when the user mentions Nginx, reverse proxy errors, a site returning gateway errors, or HTTPS certificate warnings.
---

# Nginx 排查

所有远端命令通过 `terminal_execute` 执行，每次执行都会经过 rs-shell 审批。进入排查后，先用 `session_info` 确认当前模式与目标主机；纯问候或尚未进入排查时不要调用工具。

## 触发条件

### 适用

- 用户报告网站 502/503/504、Nginx 起不来、reload 失败、改完配置不生效；反向代理不通、上游连接被拒或超时、域名访问到了错误的站点。
- HTTPS 证书过期、域名不匹配、浏览器报证书错误。

### 不适用

- 上游应用本身崩溃且 Nginx 只是如实返回 502：定位到上游后转 service-triage 或 docker-triage；域名解析、云安全组、CDN 回源等 Nginx 之外的问题：给出本机证据后转 network-triage 或提示用户查平台侧。
- 静态资源 404、应用路由问题：先看 error.log 区分是 Nginx 找不到文件还是上游返回。

## 工作原则

- 先只读采集，后下结论；没有真实输出支撑的判断只能标为「待验证」；证据驱动：结论引用 error.log 原文、nginx -t 输出与上游探测结果。
- 一次一条命令：先看配置语法与错误日志，再决定查上游还是查证书；先分清状态码来源：502/504 多为上游问题，403/404 多为配置或文件问题，不要一上来就 reload。
- 改配置前先确认当前生效配置（nginx -T），避免改了没被 include 的文件；输出量有界：日志带 tail 行数，配置输出带 grep 与 head 截断。

## 分步排查

### 第 1 步：确认 Nginx 进程与配置语法

- 命令：`nginx -t 2>&1`
- 解读：test is successful 说明语法无误；报错会指出文件与行号，先记录原文不要急着改。
- 命令：`systemctl status nginx --no-pager -l`（非 systemd 部署时改看进程：`ps aux | grep '[n]ginx' | head -n 10`）。
- 解读：确认 master/worker 进程在跑、启动时间是否为最近一次改配置之后；进程在跑但配置已改，说明还没 reload。

### 第 2 步：看错误日志定位直接原因

- 命令：`tail -n 80 /var/log/nginx/error.log 2>/dev/null`
- 解读：找与故障时间对应的行，重点看 connect() failed、upstream timed out、no live upstreams、permission denied、certificate 相关报错。
- 分支：文件不存在或为空时，先查实际日志路径：`nginx -T 2>/dev/null | grep -E 'error_log|access_log' | head -n 20`，再 tail 对应文件。
- 分支：多站点共用一个 error.log 时，按日志中的 server 字段或请求域名过滤，不要把其他站点的报错当成本站根因。

### 第 3 步：核对生效配置中的关键项

- 命令：`nginx -T 2>/dev/null | grep -E 'server_name|listen|proxy_pass|root|ssl_certificate ' | head -n 40`
- 解读：确认目标域名命中的 server 块、监听端口、proxy_pass 上游地址、静态 root 路径与证书路径。
- 分支：域名没命中预期 server 块时，多半是 server_name 写错或请求落到了 default_server，先把证据给用户确认。
- 注意：nginx -T 输出可能很长，只 grep 关键项；需要看某个 server 块全文时再定向截取。

### 第 4 步：验证上游服务是否可达（502/504 时）

- 从第 3 步的 proxy_pass 提取上游地址，执行：`curl -sS -o /dev/null -w '%{http_code} %{time_total}s\n' --max-time 5 <upstream>`
- 解读：连接被拒说明上游没监听对应端口；超时说明上游接受慢或不响应；返回正常状态码说明上游活着，问题可能在代理参数或路径改写。
- 分支：上游是 unix socket 时，执行 `ls -l <socket_path>` 确认 socket 文件存在及权限。
- 分支：确认上游故障后转 service-triage/docker-triage，不要靠反复 reload Nginx 碰运气。

### 第 5 步：证书问题专项（HTTPS 报错时）

- 命令：`openssl s_client -connect 127.0.0.1:443 -servername <domain> </dev/null 2>/dev/null | openssl x509 -noout -dates -subject -issuer`
- 解读：核对 notAfter 是否已过期、subject/SAN 是否包含目标域名、颁发者是否符合预期。
- 分支：本机证书正常但外部报错，可能是 CDN/负载均衡层证书问题，或域名解析到了别的机器，转 network-triage 核对解析。
- 注意：只读查看证书信息；续期、替换证书属于需审批写操作。

### 第 6 步：权限与文件问题（403/404 时）

- 命令：`ls -ld <root_path>` 与 `ls -l <root_path> | head -n 20`
- 解读：对照 Nginx worker 运行用户（nginx -T 中 user 指令）判断目录是否有执行/读权限、index 文件是否存在。
- 分支：error.log 出现 permission denied 且路径权限看似正常时，考虑 SELinux/AppArmor 拦截，只汇报证据不擅自关闭安全模块。

## 常见故障模式对照表

| 现象 | 可能根因 | 验证方法 |
| --- | --- | --- |
| 502 Bad Gateway | 上游未启动或端口写错 | error.log 看 connect() failed，本机 curl 上游 |
| 504 Gateway Timeout | 上游响应慢或 proxy 超时太短 | error.log 看 upstream timed out，测上游耗时 |
| 503 Service Unavailable | upstream 无可用节点或限流 | error.log 看 no live upstreams / limiting |
| nginx -t 报错 | 配置语法或引用文件缺失 | 按报错文件与行号逐项核对 |
| 改了配置不生效 | 未 reload 或改错文件 | 比对进程启动时间与 nginx -T 生效内容 |
| 403 Forbidden | 目录权限、index 缺失、规则拦截 | error.log 原文加 ls -ld 核对 |
| 证书过期/不匹配 | 续期失败或绑错证书 | openssl 查看有效期与域名 |
| 访问到别的站点 | server_name 未命中落到默认站 | nginx -T 核对 server 块与域名 |

## 修复动作分级

### 只读动作（仍逐条走审批执行）

- nginx -t、nginx -T、tail 日志、curl 上游探测、openssl 查看证书、ls 核对路径。

### 需审批的写操作（先说明影响，再逐条执行）

- `nginx -s reload` 或 `systemctl reload nginx`：前提是 nginx -t 已通过，说明为平滑重载、现有连接的影响。
- 修改站点配置：先展示拟改片段与备份方式，用户确认后再改，改完先 nginx -t 再 reload。
- 替换/续期证书文件：说明新证书来源、覆盖路径与 reload 计划。
- 重启上游服务：转对应排查技能的修复分级，不在 Nginx 侧顺带执行。

### 高风险动作（禁止擅自做，必须用户明确批准）

- nginx -t 未通过时强行 reload 或 restart。
- 删除站点配置、证书文件或网站根目录下不确定用途的文件。
- 关闭 SELinux/AppArmor、放宽目录权限来消除 403。
- 改防火墙、路由或监听端口来绕开访问问题。

## 修复后验证

1. `nginx -t 2>&1` 确认配置语法通过。
2. reload 后 `tail -n 30 /var/log/nginx/error.log 2>/dev/null` 确认无新的报错行。
3. 本机 curl 目标站点（带 Host 头或 --resolve 时写明），记录状态码与耗时。
4. 证书修复后重跑第 5 步命令，确认有效期与域名正确。
5. 请用户从外部浏览器实际访问一次，回收结果再下最终结论。

## 安全边界

- 远端命令一律走 `terminal_execute` 逐条审批，一次一条，不拼长链命令掩盖意图；只读模式被拒时：停止重试，只在回答中给出可复制的单行命令与配置片段，并提示用户切到「读写」模式或手动执行后贴回输出。
- 不声称未执行的命令已执行；没有工具返回的真实输出，就明确说尚未执行；不删除不确定用途的数据、容器或卷；站点文件与证书删除前列出精确路径与影响。
- 不改防火墙或路由，除非用户明确批准并说明风险；以当前登录用户权限为准；读不到日志或配置时如实汇报，不尝试提权手段。
