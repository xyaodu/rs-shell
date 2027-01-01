<p align="center">
  <a href="README.en.md">English</a> ·
  <b>简体中文</b>
</p>

<h1 align="center">rs-shell</h1>

<p align="center"><b>纯 Rust 原生 SSH / SFTP 工作台 · 内嵌可审计 AI Agent</b></p>

<p align="center">
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/version-1.5.0-blue.svg" alt="version"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust" alt="Rust"></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20x64%20%2F%20macOS%20Universal-lightgrey.svg" alt="platform">
</p>

<p align="center">
  <img src="docs/images/screenshots/rs-shell-home-zh.png" alt="rs-shell 主界面" width="820">
</p>

rs-shell 是一个从协议栈到界面都用 Rust 原生编写的桌面 SSH / SFTP 工作台，并把可审计的 AI Agent 直接放进同一个进程、同一个终端工作流：选目标终端 → 模型读取 → 审批 → 执行 → 回读结果 → 产出可预览的文档。

它不依赖浏览器内核，也不启动 Node.js 子进程。SSH 由 `russh` 驱动，终端由 `vt100` 解析、`egui` 绘制，桌面窗口基于 `eframe`，异步运行时为 `tokio`。

## 为什么是 rs-shell

### 1. 纯 Rust 原生构建

- **协议到界面同一种语言**：`russh` / `russh-sftp` + `vt100` + `tokio` + `eframe/egui`，窗口、终端、Agent 和审批都在同一个 Rust 进程里。
- **没有随包的 Chromium 或 Node.js 运行时**：Windows 标准版是一个便携 zip，解压后运行单个 `rs-shell.exe`；macOS 是 Universal `.app`（Apple Silicon + Intel）。
- **构建直接、可复现**：workspace 只有 `crates/app`、`crates/core`、`crates/dpapi`；`cargo build --release -p rs-shell` 即可从源码产出桌面程序。
- **持续自动化验证**：Rust 单元 / 行为测试覆盖核心与界面，另有 mock LLM 回归测试；CI 在 Windows、macOS 与 Ubuntu 上运行。

### 2. 下载体积不到常见 Electron 终端的零头

下表只比较 **Windows 下载包体积**，数据来自各项目 GitHub Releases（2026-12-25）：

| 终端 | Windows 发布包体积 | rs-shell 约小多少 |
| --- | ---: | ---: |
| **rs-shell v1.3.2**（x64 便携 zip） | **3.7 MB** | 基准 |
| [WezTerm](https://github.com/wez/wezterm/releases)（Windows zip） | 66.2 MB | 约 **18 倍** |
| [Tabby](https://github.com/Eugeny/tabby/releases)（x64 安装包） | 169.7 MB | 约 **45 倍** |

口径说明：这是下载包大小，不是启动时间、内存占用或性能基准；Tabby 这里取的是安装包，WezTerm 是 zip，rs-shell 是便携 zip。三者打包方式、功能范围不同，比值只用于说明「不背浏览器或 Node 运行时」带来的体积差异。v1.4.0 的实际附件见 [最新 Release](https://github.com/xyaodu/rs-shell/releases/latest)。

### 3. Agent 直接操作你选中的终端

- **目标终端可控**：Agent 头部可多选当前已连接的终端；未勾选的终端对 Agent 不可见。新对话不会自动选中终端，运行中的目标会锁定。
- **多模型供应商**：设置里管理多个 DeepSeek / GLM / Kimi 或自定义 OpenAI 兼容供应商；每个供应商独立模型、上下文预算、API Key，输入区按供应商分组切换模型。
- **完整工作流**：流式回答、思考过程折叠、工具调用详情、上下文压缩、上下文用量 / 缓存命中率 / 输出速率提示、消息中的可点击产出文件链接，以及右侧的 Markdown 产出预览。
- **上下文与执行状态**：显示模型上报的 prompt / completion / total tokens；终端执行可核对回显、提示符返回与退出码。

### 4. 权限由 Rust 和 UI 强制，不靠提示词

- **终端权限**：默认仅查看；可选只读命令白名单、逐条审批、完全权限等档位。每条命令在执行前都以居中弹窗展示命令解析、写入影响、预期结果与风险。
- **目录权限**：仅可查看 / 工作区可写 / 完全权限分别限制本机文件与 PowerShell 能力；工作区写入与命令仍进入逐条审批。
- **可选能力默认关闭**：退出码哨兵（仅 POSIX shell）、本地知识库 `knowledge_search` 都需要你显式开启；知识库片段按不可信输入处理。
- **凭据与技能**：API Key 用 Windows DPAPI / macOS Keychain 加密，各供应商隔离；Skill 导入先隔离、静态扫描、人工确认，才可启用；审批记录损坏时保留备份，超时审批自动取消。

### 5. 一个窗口完成常用运维动作

- SSH 标签、分屏、OSC 7 工作目录显示、终端搜索、滚动回溯、字体 / 界面缩放。
- SFTP 文件树、拖拽上传、下载到默认目录，带实时大小、速度与进度。
- 本地知识库（白名单目录、离线词法索引、行号引用），以及可分类的技能中心、最近任务、审批记录和产出预览。
- 简体中文 / English 即时切换；浅色、深色主题；Windows x64 与 macOS Universal 双平台发布。

## v1.5.0 重点更新

- **连接器类型选择**：添加连接器先选类型——MCP+Skill / 仅 MCP / API+Skill / 仅 API；不选 Skill 时不显示绑定技能界面。
- **云原生 API 连接器**：首批支持 Kubernetes、Prometheus、Loki、Tempo 只读查询，带配置表单、连通性测试与 Agent 工具；凭据加密存本机，不进配置文件。
- **Agent 多选挂载**：对话中可多选连接器（MCP/API 混合），选中自动挂载工具，Agent 按需调用。
- **内置技能补全**：原有 5 个排查技能大幅扩充，新增 Prometheus / Loki / Tempo / 云原生四个独立查询技能。
- **全页面 UI 精细化**：图标全应用重绘、字号与按钮刻度统一、弹窗与滚动区响应式修复；新增「取消选中终端时清理 Agent 上下文」开关（默认保持原行为）。

完整说明见 [v1.5.0 发版说明](docs/release-notes-v1.5.0.md) 与 [CHANGELOG.md](CHANGELOG.md)。

## 快速开始

从 [Releases](https://github.com/xyaodu/rs-shell/releases/latest) 下载对应平台的包，或从源码构建：

```sh
git clone https://github.com/xyaodu/rs-shell.git
cd rs-shell

cargo test --workspace -j 1          # workspace 测试
cargo build --release -p rs-shell -j 1
```

构建后运行：Windows 执行 `.\target\release\rs-shell.exe`，macOS 执行 `./target/release/rs-shell`。

> **Windows**：10/11 x64 + Rust stable（已在 1.100.1 验证）；GNU 目标需要 `gcc` 与 `dlltool` 在 `PATH`。也可用 `.\scripts\cargo.ps1` 包装脚本（自动探测 Rust / MinGW 路径）。
>
> **Windows 云主机 / RDP**：若双击 `rs-shell.exe` 没有反应，通常是会话的 OpenGL 版本不足；请使用 Release 中带 `-cloud` 的 Windows 包（内置 Mesa3D 软件 OpenGL），详见 [Windows 云主机启动说明](docs/windows-cloud-startup.md)。
>
> **macOS**：下载 `.dmg` / `.zip`。当前为 ad-hoc 签名、未公证，首次启动若被系统拦截，请在「系统设置 → 隐私与安全性」中允许打开。

## 上手提示

- **开始对话**：在设置里添加模型供应商并测试连接；在 Agent 头部选择目标终端，在输入区选择模型与权限。Enter 发送，Ctrl+Enter 换行。
- **产出文件**：Agent 通过 `write_artifact` 生成的部署文档 / 操作手册会出现在右侧预览栏；左侧「产出文件」可以打开或收起它，预览跟随当前对话切换。`.md` 按 Markdown 渲染，`.txt` 保持等宽原文。
- **审批与技能**：终端命令逐条审批，`Esc` 或关闭即拒绝；技能从「技能中心」导入后先进隔离区，静态扫描通过并经你确认后才可启用。
- **语言与布局**：简体中文 / English 即时切换；窗口窄于 1440 px 时，产出预览占用右栏，收起后回到 Agent。支持中英文发版说明。

## 安全与数据

- 权限由 Rust / UI 强制执行，不依赖提示词；静态扫描只能降低风险，不能证明安全。详见 [SECURITY.md](SECURITY.md)。
- 本地配置：Windows `%APPDATA%\rs-shell\config.json`，macOS `~/Library/Application Support/rs-shell/config.json`；审批记录 `approvals.json`。
- 凭据：Windows 用 DPAPI 加密写入同目录 `secrets.json`；macOS 存入系统 Keychain，`secrets.json` 只保存指向钥匙串条目的随机索引。
- 下载目录：SFTP 下载默认保存到桌面上的 `rs-shell` 文件夹，可在「设置 → 窗口与布局 → SFTP 与布局 → 下载文件夹」修改，留空恢复默认。
- 升级兼容：`RS_SHELL_CONFIG_DIR` / `RS_SHELL_AI_KEY` 环境变量名保留；旧版本配置会在首次启动时迁移到多供应商模型列表。

## 开发与贡献

- 欢迎修复缺陷、补充测试、完善文档或提出界面建议。开发环境：Rust stable（已在 1.100.1 验证）；Windows 10/11 x64 或 macOS 11+。
- 项目结构：`crates/core` 负责 SSH/SFTP、Agent、技能与知识库；`crates/app` 是 egui 桌面界面；`crates/dpapi` 封装 Windows DPAPI / macOS Keychain。
- 提交前运行 `cargo fmt --all -- --check`、`cargo check --workspace --tests`、`cargo test --workspace`；界面改动请附隔离配置下的截图，不要包含真实主机、账号或凭据。
- 分支模型：`dev` 为集成分支，`main` 为稳定发布分支，仅接受 `dev` → `main` 合并；推送 `vX.Y.Z` 标签才触发 Release。提交信息建议使用 `feat:` / `fix:` / `docs:` / `test:`。
- 安全相关改动先读 [SECURITY.md](SECURITY.md) 与 [AGENTS.md](AGENTS.md)；完整流程、代码约定与贡献许可见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 文档与许可证

- [更新日志](CHANGELOG.md) · [v1.5.0 发版说明](docs/release-notes-v1.5.0.md) · [贡献指南](CONTRIBUTING.md) · [安全策略](SECURITY.md)
- 许可证：[MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可，任选其一。
