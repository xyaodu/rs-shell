---
name: docker-triage
description: Diagnose Docker problems on the remote SSH server: containers that exit or restart-loop, OOM kills, unhealthy status, port mapping issues, image pull failures, and disk growth from images, volumes, or container logs. Use when the user mentions containers, docker compose stacks, images failing to pull, or a containerized service being down.
---

# Docker 容器排查

所有远端命令通过 `terminal_execute` 执行，每次执行都会经过 rs-shell 审批。进入排查后，先用 `session_info` 确认当前模式与目标主机；纯问候或尚未进入排查时不要调用工具。

## 触发条件

### 适用

- 用户说容器起不来、反复重启、Exited、unhealthy、compose 部署失败；镜像拉取失败、pull 超时、仓库连接不上、镜像不存在。
- 容器化服务外网访问不了、端口映射不生效、容器占满磁盘。

### 不适用

- 非容器化的 systemd 服务故障：转 service-triage；Kubernetes 等编排平台的问题：本技能只覆盖单机 Docker/Compose，先向用户确认部署方式。
- 容器内应用代码逻辑错误且容器运行健康：先证明容器层无异常，再按应用问题处理。

## 工作原则

- 先只读采集，后下结论；没有真实输出支撑的判断只能标为「待验证」；证据驱动：结论引用 ps 状态、inspect 的 ExitCode/OOMKilled、日志原文。
- 一次一条命令：先看容器列表定位目标，再逐层查状态、日志、配置；先确认目标容器：名称相近的容器很多，列出候选让证据说话，不要猜。
- 区分容器层故障（镜像、挂载、网络、资源）与应用层故障（配置、依赖、代码）；输出量有界：日志带 --tail，inspect 只取需要的字段，不整段倾倒。

## 分步排查

### 第 1 步：确认 Docker 守护进程与容器列表

- 命令：`docker ps -a --format 'table {{.Names}}\t{{.Status}}\t{{.Image}}\t{{.Ports}}' | head -n 30`
- 解读：看目标容器 Status 是 Up、Exited (code)、Restarting 还是 Created；记录退出码与端口映射。
- 分支：命令报 Cannot connect to the Docker daemon 时，先查守护进程：`systemctl status docker --no-pager -l`，转 service-triage 处理守护进程本身。
- 分支：列表里没有目标容器，确认是否用了 compose 项目名或容器已被删除，不要直接重建。

### 第 2 步：看容器日志找直接报错

- 命令：`docker logs --tail 80 <container> 2>&1`
- 解读：从末尾找第一条明确报错（配置缺失、依赖连接被拒、端口占用、权限拒绝、文件不存在）。
- 分支：日志为空且容器秒退，扩大范围并带时间戳：`docker logs --tail 200 -t <container> 2>&1 | tail -n 100`。
- 分支：日志显示应用正常启动但健康检查失败，转第 3 步看 Health 状态与检查命令结果。

### 第 3 步：inspect 关键状态字段

- 命令：`docker inspect <container> --format '{{json .State}}'`
- 解读：关注 ExitCode、OOMKilled、Error、Restarting、StartedAt/FinishedAt；退出码 137 多为被 kill，0 为正常退出，1 为应用报错。
- 命令：`docker inspect <container> --format 'Restart={{.HostConfig.RestartPolicy.Name}} Restarts={{.RestartCount}} Image={{.Config.Image}}'`
- 解读：RestartCount 持续增长说明在重启循环；对照重启策略判断是预期行为还是故障。
- 需要核对挂载与环境变量名时只取字段名清单，不回显敏感值：`docker inspect <container> --format '{{range .Mounts}}{{.Source}} -> {{.Destination}}{{"\n"}}{{end}}' | head -n 20`。

### 第 4 步：资源与空间核查

- 命令：`docker stats --no-stream <container>`
- 解读：看 CPU/内存占用与上限，内存贴近上限且 OOMKilled 为 true 时，根因在资源限制或内存泄漏。
- 命令：`docker system df`
- 解读：分清镜像、容器可写层、卷、构建缓存各占多少；磁盘已满时联动 disk-triage。
- 分支：单个容器日志异常膨胀时，查其日志文件大小：`docker inspect <container> --format '{{.LogPath}}'` 后对该路径执行 `ls -lh <log_path>`。

### 第 5 步：端口映射与网络验证

- 命令：`docker port <container>`
- 解读：确认容器端口映射到宿主机哪个地址与端口；只绑 127.0.0.1 时外部访问不到属预期配置。
- 命令：`curl -sS -o /dev/null -w '%{http_code} %{time_total}s\n' --max-time 5 http://127.0.0.1:<host_port>/`
- 解读：宿主机本机通、外部不通转 network-triage 查防火墙；本机不通但容器 Up，看应用监听地址是否为 0.0.0.0。
- 容器间互通问题：`docker network ls | head -n 20` 核对双方是否在同一网络，服务名解析只在自定义网络内有效。

### 第 6 步：镜像拉取失败专项

- 命令：`docker pull <image>` 的失败原文先完整记录，区分 manifest unknown、denied、timeout、TLS 报错。
- 命令：`cat /etc/docker/daemon.json 2>/dev/null | head -n 30`，核对 registry mirror 等配置（文件不存在属正常）。
- 命令：`getent hosts <registry_host>` 与 `curl -sS -o /dev/null -w '%{http_code}\n' --max-time 5 https://<registry_host>/v2/`
- 解读：DNS 失败转 network-triage；401 是仓库要求认证的正常响应，不等于网络不通；超时多为出口或镜像源问题。

## 常见故障模式对照表

| 现象 | 可能根因 | 验证方法 |
| --- | --- | --- |
| Exited (1) 秒退 | 应用配置错误、依赖未就绪 | docker logs 看末尾报错 |
| Restarting 循环 | 启动即崩溃加重启策略 | RestartCount 与每次退出日志对照 |
| Exited (137) / OOMKilled | 内存超限被杀 | inspect 看 OOMKilled，stats 看内存上限 |
| Up 但 unhealthy | 健康检查命令或探针路径错误 | inspect 看 Health 日志与检查配置 |
| 端口映射了但访问不到 | 应用只绑容器内 127.0.0.1 或防火墙 | docker port 加宿主机 curl 对比 |
| pull 超时/失败 | DNS、出口、镜像源或认证问题 | getent 与 curl 仓库地址分层验证 |
| 磁盘被 Docker 占满 | 旧镜像、构建缓存、容器日志 | docker system df 分项核对 |
| compose 服务起不来 | 依赖服务未健康、卷权限问题 | 逐个容器 logs，核对挂载路径权限 |

## 修复动作分级

### 只读动作（仍逐条走审批执行）

- ps、logs、inspect、stats、system df、port、network ls 等采集命令。

### 需审批的写操作（先说明影响，再逐条执行）

- `docker restart <container>` / `docker compose restart <service>`：说明中断范围与预计恢复时间。
- `docker compose up -d`（含重建容器）：说明会重建哪些服务、数据卷是否保留。
- 拉取新镜像并更新服务：先确认镜像标签与回滚方式，再逐条执行。
- 清理明确范围的悬空镜像或构建缓存：先展示 docker system df 数字与预计释放量。

### 高风险动作（禁止擅自做，必须用户明确批准）

- 删除不确定用途的容器、镜像，尤其是删除任何数据卷。
- 对全部资源做无差别清理（包括未使用的卷），不逐项确认范围。
- 强制删除运行中容器、杀掉不确定归属的容器腾资源。
- 修改守护进程配置、防火墙或路由来绕开拉取/访问问题。

## 修复后验证

1. `docker ps -a --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}' | head -n 20` 确认目标容器 Up 且状态稳定。
2. `docker logs --tail 30 <container> 2>&1` 确认无新的报错行。
3. 有端口映射的用宿主机 curl 复测，记录状态码与耗时。
4. 等待一段时间后复查 RestartCount 未继续增长、健康状态转 healthy（如配置了健康检查）。
5. 把验证输出要点汇报给用户；未通过回到分步排查，不反复重启碰运气。

## 安全边界

- 远端命令一律走 `terminal_execute` 逐条审批，一次一条，不拼长链命令掩盖意图；只读模式被拒时：停止重试，只在回答中给出可复制的单行命令，并提示用户切到「读写」模式或手动执行后贴回输出。
- 不声称未执行的命令已执行；没有工具返回的真实输出，就明确说尚未执行；不删除不确定用途的数据、容器或卷；删除前列出精确名称、大小与影响，等用户确认。
- 不改防火墙或路由，除非用户明确批准并说明风险；inspect 输出可能含环境变量等敏感信息，只取必要字段，不整段回显或外传。
