<p align="center">
  <a href="README.en.md">English</a> ·
  <b>简体中文</b>
</p>

<h1 align="center">rs-shell</h1>

<p align="center"><b>纯 Rust 原生 SSH / SFTP 终端 · 原生可审计 AI Agent</b></p>

<p align="center">
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/version-1.1.0-blue.svg" alt="version"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust" alt="Rust"></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20x64%20%2F%20macOS%20Universal-lightgrey.svg" alt="platform">
</p>

<p align="center">
  <img src="docs/images/screenshots/rs-shell-home-zh.png" alt="rs-shell 主界面" width="820">
</p>

rs-shell 是一个用 Rust 从零编写的桌面 SSH / SFTP 终端与运维工作台。SSH 会话由 `russh` 驱动，终端由 `vt100` 解析并用 `egui` 原生绘制，内嵌的 AI Agent 运行在同一个进程里——围绕你正在使用的那个 SSH 终端，读取 → 分析 → 审批 → 执行 → 回读。

## 核心能力

- **🦀 Rust 原生**：`russh` + `russh-sftp` + `vt100` + `tokio` + `eframe/egui`，从协议栈到界面一整套原生实现，不携带浏览器内核或 Node.js 运行时。
- **🤖 Agent 就在终端里**：OpenAI 兼容、工具调用、流式输出、上下文压缩；命令真正送进你选中的 SSH 终端。
- **🔐 权限由 Rust / UI 强制执行**：终端逐条审批，高危技能隔离，凭据用 Windows DPAPI / macOS Keychain 加密。
- **📁 SFTP 文件传输**：树形浏览、拖拽上传、下载到默认文件夹；上传 / 下载显示实时百分比、大小与速度。
- **📦 双平台发行**：Windows x64 便携 zip + macOS Universal `.app`（Apple Silicon + Intel，arm64 + x86_64）。

## 快速开始

从 [Releases](https://github.com/xyaodu/rs-shell/releases/latest) 下载对应平台的安装包，或从源码构建：

```sh
git clone https://github.com/xyaodu/rs-shell.git
cd rs-shell

cargo test --workspace -j 1          # 全部测试
cargo build --release -p rs-shell -j 1
```

构建后运行：Windows 执行 `.\target\release\rs-shell.exe`，macOS 执行 `./target/release/rs-shell`。

> **Windows**：10/11 x64 + Rust stable（已在 1.100.1 验证）；GNU 目标需要 `gcc` 与 `dlltool` 在 `PATH`。也可用 `.\scripts\cargo.ps1` 包装脚本（自动探测 Rust / MinGW 路径）。
>
> **Windows 云主机 / RDP**：若双击 `rs-shell.exe` 没有反应，通常是云主机 / 远程会话的 OpenGL 版本不足；请使用 Release 中带 `-cloud` 的 Windows 包（内置 Mesa3D 软件 OpenGL），详见 [Windows 云主机 / RDP 启动说明](docs/windows-cloud-startup.md)。
>
> **macOS**：下载 `.dmg` / `.zip` 安装包。当前为 ad-hoc 签名、未公证，首次启动若被系统拦截，请在「系统设置 → 隐私与安全性」中允许打开。

## 上手提示

- **模型**：设置里填 Base URL / 模型 / API Key，可「获取模型」拉取并多选 / 全选；AI 面板底部菜单快捷切换模型、上下文预算与思考强度。
- **技能**：内置排障技能 + 自定义 `SKILL.md`，支持 ZIP / 单文件 / 文件夹 / 链接导入（隔离 + 静态扫描 + 审核）与软删除 / 恢复。
- **语言**：简体中文 / English 即时切换，默认简体中文。

## 安全

权限由 Rust / UI 强制执行，不是靠提示词；终端默认仅查看，写入 / 执行需逐条审批；Skill 先静态扫描后启用，静态扫描只能降低风险、不能证明安全。详见 [SECURITY.md](SECURITY.md)。

## 配置目录

- 本地配置：Windows `%APPDATA%\rs-shell\config.json`，macOS `~/Library/Application Support/rs-shell/config.json`；审批记录 `approvals.json`。
- 凭据：Windows 用 DPAPI 加密为密文写入同目录 `secrets.json`；macOS 存入系统 Keychain，`secrets.json` 仅保存指向 Keychain 条目的随机索引。
- 下载目录：SFTP 下载默认保存到桌面上的 `rs-shell` 文件夹（首次启动时自动创建）；可在「设置 → 窗口与布局 → SFTP 与布局 → 下载文件夹」配置自定义路径，留空恢复默认。
- 升级兼容：大小写敏感系统上，若新 `rs-shell/config.json` 尚不存在但旧 `RS-shell/config.json` 存在，程序会回退使用旧目录；两者同时存在时以新目录为准，旧目录不合并、不删除。`RS_SHELL_CONFIG_DIR` / `RS_SHELL_AI_KEY` 环境变量名保留不变。

## 开发与贡献

- 欢迎修复缺陷、补充测试、完善文档或提出界面建议。开发环境：Rust stable（已在 1.100.1 验证）；Windows 10/11 x64 或 macOS 11+。构建与测试命令见[快速开始](#快速开始)。
- 项目结构：`crates/core` 负责 SSH/SFTP、Agent、技能与知识库；`crates/app` 是 egui 桌面界面；`crates/dpapi` 封装 Windows DPAPI / macOS Keychain 凭据。
- 提交前运行 `cargo fmt --all -- --check`、`cargo check --workspace --tests` 和 `cargo test --workspace`；界面改动请附隔离配置下的截图，不要包含真实主机、账号或凭据。
- 分支模型：`dev` 为集成分支，功能分支以 `dev` 为目标；`main` 为稳定发布分支，仅接受 `dev` → `main` 合并（禁止直接提交 `main`）；`dev` 不发正式包，在 `main` 推送 `vX.Y.Z` 标签才会触发 Release。提交信息建议使用 `feat:` / `fix:` / `docs:` / `test:`。
- 安全相关改动先读 [SECURITY.md](SECURITY.md) 与 [AGENTS.md](AGENTS.md)；完整流程、代码约定与提交许可见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 文档与许可证

- [更新日志](CHANGELOG.md) · [v1.1.0 发版说明](docs/release-notes-v1.1.0.md) · [贡献指南](CONTRIBUTING.md) · [安全策略](SECURITY.md)
- 许可证：[MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可，任选其一。
