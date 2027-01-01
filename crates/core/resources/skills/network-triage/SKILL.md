---
name: network-triage
description: Diagnose connectivity problems involving the remote SSH server: listening ports and bind addresses, local firewall rules, routing and gateways, DNS resolution, and upstream reachability. Use when the user reports timeouts, connection refused, unreachable services, a port that works locally but not externally, or DNS failures.
---

# 网络连通性排查

所有远端命令通过 `terminal_execute` 执行，每次执行都会经过 rs-shell 审批。进入排查后，先用 `session_info` 确认当前模式与目标主机；纯问候或尚未进入排查时不要调用工具。

## 触发条件

### 适用

- 用户报告连接超时、connection refused、服务外网访问不了、端口不通；本机能访问、外部不能访问，或反过来；新部署的服务端口打不开。
- 域名解析失败、解析结果不对、上游接口连不上、curl 请求超时。

### 不适用

- 服务进程本身没起来：先转 service-triage 或 docker-triage，进程存活后再查网络；云厂商安全组、负载均衡、CDN 等平台侧配置：本机命令查不到，只能给出本机证据并提示用户去平台控制台核对。
- 应用层协议错误（如 HTTP 500、证书校验失败）：网络层通了之后转对应排查（如 nginx-triage）。

## 工作原则

- 先只读采集，后下结论；没有真实输出支撑的判断只能标为「待验证」；证据驱动：结论引用 ss、ip、getent、curl 的实际输出，写明地址、端口与错误类型。
- 一次一条命令：按「监听 → 本机连通 → 防火墙 → 路由 → DNS → 上游」的顺序逐层排除；先分清错误类型：refused、timeout、DNS 失败指向完全不同的层，不要混为一谈。
- 明确排查视角：当前命令都在服务器本机执行，外部网络路径（运营商、云安全组）只能靠证据推断并标注；输出量有界：防火墙规则、路由表都带 head 截断，探测命令都带超时。

## 分步排查

### 第 1 步：确认目标端口在本机监听且绑定正确

- 命令：`ss -lntup | head -n 40`，或定向查 `ss -lntp | grep <port>`。
- 解读：无监听行说明服务没起来或监听了别的端口，转 service-triage/docker-triage。
- 解读：绑定 127.0.0.1 只能本机访问，外部必然不通；绑定 0.0.0.0 或具体网卡 IP 才对外。
- 分支：监听的进程名与预期服务不一致，记录 PID 与进程名，先向用户确认归属。

### 第 2 步：本机自连验证服务响应

- 命令：`curl -sS -o /dev/null -w '%{http_code} %{time_total}s\n' --max-time 5 http://127.0.0.1:<port>/`
- 解读：本机通说明服务与监听正常，问题在防火墙、路由或外部路径，转第 3 步。
- 解读：本机 refused 说明监听与实际端口不一致；本机超时说明服务接受连接但不响应，转服务日志排查。
- 非 HTTP 端口改用：`timeout 5 bash -c 'cat < /dev/null > /dev/tcp/127.0.0.1/<port>' && echo open || echo closed`，只判断端口开闭。

### 第 3 步：查看本机防火墙规则

- 命令（按系统实际存在的工具选一条）：`iptables -S 2>/dev/null | head -n 40`、`nft list ruleset 2>/dev/null | head -n 60`、`ufw status verbose 2>/dev/null`、`firewall-cmd --list-all 2>/dev/null`。
- 解读：看默认策略（DROP/REJECT/ACCEPT）与目标端口是否有放行规则，注意规则顺序与来源网段限制。
- 分支：本机无防火墙拦截但外部仍超时，提示用户核对云安全组/上游防火墙，本机侧证据到此为止并如实说明。
- 注意：只看不改；任何放行、删除规则的动作都属于需审批写操作。

### 第 4 步：核对地址、路由与网关

- 命令：`ip addr show | head -n 40`
- 命令：`ip route show | head -n 20`
- 解读：确认网卡有预期 IP 且状态 UP；默认路由存在且网关正确；多网卡时注意回程路由是否对称。
- 分支：无默认路由或网关不可达时，执行 `ping -c 3 -W 2 <gateway>` 验证网关连通性（ICMP 可能被禁，失败不必然等于不通，需结合其他证据）。

### 第 5 步：DNS 解析排查（涉及域名时）

- 命令：`cat /etc/resolv.conf`
- 命令：`getent hosts <name>`
- 解读：getent 无输出或结果 IP 与预期不符，说明解析层有问题；对照 resolv.conf 里的 nameserver 是否可达。
- 分支：解析正常但连接失败，回到第 2 步用 IP 直连对比，区分 DNS 问题与连接问题。
- 注意：不要擅自改 resolv.conf 或 hosts 文件，先把证据给用户确认。

### 第 6 步：上游连通性验证（服务器访问外部时）

- 命令：`curl -sS -o /dev/null -w '%{http_code} %{time_total}s\n' --max-time 5 http://<host>:<port>/`
- 解读：区分 DNS 失败、连接超时、连接被拒、TLS 报错、HTTP 状态码异常，分别对应不同层。
- 分支：只有特定域名失败而其他正常，多为对方服务或解析问题；全部外部访问失败，查默认路由与出口防火墙。
- 需要看连接细节时：`curl -v --max-time 5 http://<host>:<port>/ 2>&1 | head -n 30`，引用关键行汇报。

## 常见故障模式对照表

| 现象 | 可能根因 | 验证方法 |
| --- | --- | --- |
| connection refused | 端口无监听或被 REJECT 拒绝 | ss 查监听，防火墙看 REJECT 规则 |
| 连接 timeout | 防火墙 DROP、路由不通、安全组未放行 | 本机自连对比，查本机规则与默认路由 |
| 本机通、外部不通 | 绑定 127.0.0.1 或防火墙未放行 | ss 看绑定地址，查放行规则 |
| 域名解析失败 | DNS 服务器不可达或记录不存在 | cat resolv.conf，getent hosts 验证 |
| 解析到错误 IP | hosts 覆盖或解析记录过期 | getent 结果与预期 IP 对照 |
| 能连上但响应极慢 | 上游慢、丢包、MTU 问题 | curl 记录 time_total，ping 看延迟丢包 |
| 只有某个上游不通 | 对方故障或对方封禁来源 IP | 换其他目标对比，curl -v 看失败阶段 |
| 重启后端口不通 | 防火墙规则未持久化、服务未自启 | 查规则现状与服务自启状态 |

## 修复动作分级

### 只读动作（仍逐条走审批执行）

- ss、ip addr/route、防火墙规则查看、getent、ping、curl 探测等采集命令。

### 需审批的写操作（先说明风险与影响，再逐条执行）

- 防火墙放行单个端口（如 `ufw allow <port>/tcp`）：写明端口、协议、来源范围与生效范围。
- 修改服务监听绑定地址：通常要改服务配置并重启，说明中断影响。
- 修改 DNS 配置或 hosts 记录：先展示拟改内容与备份方式。
- 重启网络相关服务：明确可能影响当前 SSH 连接的风险。

### 高风险动作（禁止擅自做，必须用户明确批准）

- 关闭防火墙、清空全部规则、把默认策略改成全放行。
- 修改默认路由、网关、网卡 IP 等可能导致 SSH 断连的配置。
- 删除不确定用途的防火墙规则或路由条目。
- 为图省事把仅本机服务直接暴露到公网而不说明风险。

## 修复后验证

1. 重跑第 1、2 步命令，确认监听绑定与本机响应符合预期。
2. 防火墙改动后重新查看规则列表，确认新规则已生效且位置正确。
3. 请用户从外部实际访问一次目标端口/域名，回收结果再下最终结论。
4. 涉及 DNS 的改动，用 getent hosts 复测解析结果。
5. 把改动内容、验证输出与仍未覆盖的外部因素（安全组等）一并汇报。

## 安全边界

- 远端命令一律走 `terminal_execute` 逐条审批，一次一条，不拼长链命令掩盖意图；只读模式被拒时：停止重试，只在回答中给出可复制的单行命令，并提示用户切到「读写」模式或手动执行后贴回输出。
- 不声称未执行的命令已执行；没有工具返回的真实输出，就明确说尚未执行；不改防火墙或路由，除非用户明确批准；批准后也只做最小范围改动。
- 不删除不确定用途的数据、容器或卷；网络排查不顺带做清理类变更；以当前登录用户权限为准；查看规则权限不足时如实汇报，不尝试提权手段。
