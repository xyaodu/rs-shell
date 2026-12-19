---
name: docker-triage
description: Diagnose Docker containers that exit, restart-loop, or misbehave on the remote SSH server (ps, inspect, logs, stats, images). Use when the user mentions containers, compose stacks, or image pull failures.
---

# Docker 容器排查

远端命令通过 `terminal_execute` 执行；只读模式下仅输出命令建议。

## 采集

1. `docker ps -a --format 'table {{.Names}}\t{{.Status}}\t{{.Image}}\t{{.Ports}}'`
2. `docker logs --tail 80 <container> 2>&1`
3. `docker inspect <container> --format '{{json .State}}'`；关注 OOMKilled、ExitCode、Error。
4. 资源：`docker stats --no-stream <container>`；空间：`docker system df`。
5. 镜像拉取失败时：检查 `/etc/docker/daemon.json` 的 registry 配置与 DNS，再测 `curl -I https://<registry>/v2/`。

## 修复（需审批）

- `docker restart <container>`、`docker compose up -d`、`docker system prune` 等都属于写操作，必须先说明影响并逐条获批。
- 不确定容器用途时不要删除容器或卷。
