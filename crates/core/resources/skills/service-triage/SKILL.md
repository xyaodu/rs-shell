---
name: service-triage
description: Diagnose a systemd service on the remote SSH server that is down, failed, restart-looping, slow to start, or broken after a deployment. Covers unit status, journal logs, unit definition, dependencies, ports, and resource limits. Use when the user says a service will not start, keeps restarting, exited unexpectedly, or a deploy left the service broken.
---

# systemd 服务排查

所有远端操作都必须通过 `terminal_execute` 工具完成，每次执行都会经过 rs-shell 审批。进入排查后，先用 `session_info` 确认当前模式与目标主机；纯问候或尚未进入排查时不要调用工具。

## 触发条件

### 适用

- 用户说某个服务起不来、挂了、反复重启、部署后异常；用户提到 `systemctl`、systemd unit、服务日志、开机自启失败。
- 其他排查（Nginx 上游、网络端口）最终指向某个本机服务进程时。

### 不适用

- 容器内进程异常且由 Docker 管理：转用 docker-triage；纯粹的应用代码逻辑问题、且服务本身运行正常：先说明服务层无异常，再按应用问题处理。
- 非 systemd 系统（如容器内、Alpine/OpenRC）：先确认 init 系统，不要硬套 systemctl 命令。

## 工作原则

- 先只读采集，后下结论；没有真实输出支撑的判断只能标为「待验证」；证据驱动：结论必须引用实际输出中的关键行（状态、退出码、日志原文片段）。
- 一次一条命令：等上一条结果返回、解读后再决定下一条，不批量连发；先确认服务名：用户给的可能是别名或应用名，先列出匹配的 unit 再继续。
- 区分「服务本身故障」与「依赖故障」（数据库、网络、磁盘满），不要一上来就重启；输出量有界：日志和状态都带行数上限与 `--no-pager`，避免刷屏和分页卡住。

## 分步排查

### 第 1 步：确认 unit 存在与当前状态

- 命令：`systemctl status <service> --no-pager -l`
- 解读：看 `Active:` 行的 ActiveState/SubState（如 active/running、failed、activating/auto-restart）、`Main PID`、退出码与最近几行日志。
- 分支：提示 unit not found 时，先执行 `systemctl list-units --type=service --all --no-pager | grep -i <keyword> | head -n 20` 找准确名称，不要猜。
- 分支：状态为 active/running 但用户说不可用，转第 5 步查端口与依赖，问题可能不在进程存活。

### 第 2 步：看最近日志找直接报错

- 命令：`journalctl -u <service> -n 80 --no-pager`
- 解读：从最后一行往前找第一条明确报错（配置错误、端口占用、权限拒绝、文件不存在、连接被拒）。
- 分支：日志太少或为空，扩大到本次启动周期：`journalctl -u <service> -b -n 120 --no-pager`。
- 分支：日志显示反复启动-退出，记录每次退出的间隔与退出码，判断是崩溃循环还是被资源限制杀掉。

### 第 3 步：看 unit 定义与重启策略

- 命令：`systemctl show <service> -p ExecStart -p Restart -p RestartSec -p User -p WorkingDirectory -p MainPID -p MemoryMax -p NRestarts --no-pager`
- 解读：确认实际执行的命令、工作目录、运行用户、重启策略与已重启次数；`NRestarts` 持续增长说明在循环重启。
- 分支：ExecStart 路径与用户预期不一致时，先向用户确认部署方式，不要直接改 unit 文件。
- 需要看完整 unit 文件时：`systemctl cat <service> --no-pager | head -n 80`。

### 第 4 步：按日志线索定向验证

- 端口占用：`ss -lntp | grep <port>`，确认占用进程是不是该服务自身或旧进程残留。
- 文件/目录权限：`ls -ld <path>` 与 `ls -l <path> | head -n 20`，对照 unit 的 User 判断是否有读写权限。
- 依赖服务：`systemctl status <dependency> --no-pager -l`，如数据库、缓存未启动，先处理依赖再看本服务。
- 磁盘或内存：日志出现 No space left 或被 kill 时，分别转 disk-triage，或执行 `free -h` 与 `journalctl -k -n 50 --no-pager | grep -i -E 'oom|killed process' | tail -n 10`。
- 配置文件：用服务自带的校验命令（如有）验证，校验命令本身也走审批逐条执行。

### 第 5 步：服务在跑但不可用时

- 命令：`ss -lntp | grep <port>`，确认监听地址是 0.0.0.0、127.0.0.1 还是特定网卡。
- 命令：`curl -sS -o /dev/null -w '%{http_code} %{time_total}s\n' --max-time 5 http://127.0.0.1:<port>/`，从本机验证响应。
- 解读：本机通、外网不通转 network-triage；本机不通但进程在跑，看日志是否有请求处理报错或线程卡死迹象。

## 常见故障模式对照表

| 现象 | 可能根因 | 验证方法 |
| --- | --- | --- |
| status 为 failed，退出码 1 | 配置错误、文件缺失、权限不足 | journalctl 看最后报错行，逐项核对路径与权限 |
| activating (auto-restart) 循环 | 启动即崩溃、依赖未就绪 | 看 NRestarts 与每次退出间隔，查依赖服务状态 |
| 退出码 137 或日志有 killed | 内存不足或 MemoryMax 限制 | free -h、内核日志查 OOM、show 看 MemoryMax |
| Address already in use | 端口被旧进程或其他服务占用 | ss -lntp 查占用 PID，再确认进程归属 |
| Permission denied | 运行用户无权读配置/写目录 | 对照 User 与 ls -ld 输出 |
| ExecStart 路径不存在 | 部署未完成、二进制被移动 | ls -l 核对 ExecStart 指向的文件 |
| active 但接口无响应 | 监听地址不对、应用层卡死 | ss 看绑定地址，本机 curl 验证 |
| 开机后没起来 | 未 enable 或依赖顺序问题 | systemctl is-enabled <service>，查 After/Wants |

## 修复动作分级

### 只读动作（仍逐条走审批执行）

- status、show、cat、journalctl、ss、ls、curl 本机探测等采集命令。
- 服务自带的配置校验命令（只校验、不落盘修改的那种）。

### 需审批的写操作（先说明影响，再逐条执行）

- `systemctl restart <service>` / `start` / `stop`：说明预计中断时长与影响的业务。
- `systemctl daemon-reload`：改过 unit 文件后才需要，说明改了什么。
- 修改 unit 文件或服务配置文件：先展示拟改内容与备份方式，用户确认后再改。
- 清理残留 PID 文件、锁文件：先确认进程确实不在运行，再删单个明确路径。

### 高风险动作（禁止擅自做，必须用户明确批准）

- 删除不确定用途的数据文件、目录或整个部署目录。
- 修改文件权限与属主、放宽目录权限来「先跑起来」。
- 关闭或禁用其他服务、杀掉不确定归属的进程腾端口。
- 改防火墙、路由或监听绑定来绕开连通性问题。

## 修复后验证

1. `systemctl status <service> --no-pager -l` 确认 active/running 且 Main PID 稳定。
2. `journalctl -u <service> -n 30 --no-pager` 确认无新的报错行。
3. 有端口的服务用本机 curl 复测，记录状态码与耗时。
4. 等待至少一个 RestartSec 周期或约 30 秒后复查 NRestarts 未继续增长。
5. 把验证结果原文要点汇报给用户；未通过就回到分步排查，不要反复重启碰运气。

## 安全边界

- 远端命令一律走 `terminal_execute` 逐条审批，一次一条，不拼长链命令掩盖意图；只读模式被拒时：停止重试，只在回答中给出可复制的单行命令，并提示用户切到「读写」模式或手动执行后贴回输出。
- 不声称未执行的命令已执行；没有工具返回的真实输出，就明确说尚未执行；不删除不确定用途的数据、容器或卷；删除前列出精确路径、大小与影响。
- 不改防火墙或路由，除非用户明确批准并说明风险；以当前登录用户权限为准；权限不足时如实汇报，请用户确认账号权限，不尝试提权手段。
