# 更新日志

本项目的显著变更记录在此文件中。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### 变更

- SFTP 默认下载目录改为桌面上的 `rs-shell` 文件夹；首次启动时自动创建，设置中仍可配置自定义默认下载路径。
- SFTP 上传 / 下载进度更明显：传输卡片显示方向、百分比、已传 / 总大小与实时速度；进度每 64 KiB 更新一次，小文件也能看到中间进度。
- 修复模型设置：获取模型列表后，勾选模型也会把它设为当前模型并填入上方「模型」输入框；「全部选择」时若当前默认模型不在列表中，会切到列表第一个模型。
- Windows 云主机 / RDP 启动兼容：新增带 Mesa3D 软件 OpenGL 的 `-cloud` 便携包与启动说明 `docs/windows-cloud-startup.md`；启动失败时显示错误弹窗并写入 `startup-error.log`。
- 连接列表：在选中文件夹下点击「新建连接」会自动填入该文件夹；在「全部」下新建文件夹时可以选择上级文件夹，留空为顶层、不加入其他文件夹。
- 新建/编辑连接：新增密码与私钥口令输入（可切换显示），保存时通过本机凭据库（Windows DPAPI / macOS Keychain）加密写入 `secrets.json`；编辑连接会自动载入已保存凭据，清空字段后保存即删除加密凭据。
- 删除文件夹新增二次确认：文件夹里的连接和子文件夹不会被删除，会保留并移到上一级；弹窗会说明数量和去向，取消则不变。
- 连接列表改为左侧层级文件夹树：按父子关系缩进显示，支持箭头展开/收起子文件夹；点击文件夹筛选，搜索与当前文件夹操作移到右侧内容区。
- 连接列表排版重做：左右全高卡片式工作区，右侧整合路径、统计、搜索与文件夹操作；空状态提供新建连接、导入连接或新建子文件夹入口。
- 修复 Agent 工具卡片：从历史会话恢复的已完成工具不再用启动时间兜底显示、持续“读秒”；只显示当次真实测量的耗时。

## [1.0.2] - 2026-12-19

### 界面

- 短用户消息气泡按文本内容自适应宽度并右对齐（带引用时保持原状）。
- 只读工具卡片默认折叠，点击标题行展开 / 收起（▸ / ▾ 提示）。
- 写工具保持展开，修正其被误标「只读」的问题。

### 对话与工具使用

- 纯问候 / 感谢 / 确认 / 闲聊不再调用任何工具。
- 不再每轮例行调用 `session_info` / `terminal_list`。
- `session_info` 已包含目标终端列表。
- `service-triage` 技能仅在开始排查时调用 `session_info` 确认会话。

## [1.0.1] - 2026-12-19

### 安全修复

- **zip 依赖升级**：`zip` 从 2.6.1 升至 9.10.0，修复三个已知漏洞：
  - `GHSA-m665-v7pm-7grj`（critical，zip cloaking / 任意文件写）
  - `GHSA-q7v9-x93c-xqv3`（high，symlink target OOM / abort）
  - `GHSA-8hxf-qr8p-62x4`（medium，premature EOF 时 AES HMAC bypass）
- **影响范围**：技能导入的 ZIP 解析受上述漏洞影响，请升级到本版本。
- **新增 Dependabot 配置**：自动接收依赖安全更新。

## [1.0.0] - 2026-12-19

### 首个公开发行版

- **Rust 原生 SSH / SFTP 终端**：`russh` + `russh-sftp` + `vt100` + `tokio` + `eframe/egui`，从协议栈到界面一整套原生实现，不携带浏览器内核或 Node.js 运行时。
- **可审计 AI Agent 与逐条审批**：OpenAI 兼容、工具调用、流式输出、上下文压缩；终端写入 / 执行逐条审批，权限由 Rust / UI 强制执行。
- **技能中心**：内置排障技能 + 自定义 `SKILL.md`，支持导入（隔离 + 静态扫描 + 审核）与软删除 / 恢复。
- **本地知识库**：离线词法索引，结果带路径 / 行号 / SHA-256 引用，点击才引用到输入框。
- **凭据保护**：Windows DPAPI / macOS Keychain，凭据不写入 `config.json`。
- **界面语言**：简体中文 / English 即时切换。
- **跨平台打包**：Windows x64 便携 zip + macOS Universal `.app`（Apple Silicon + Intel）。
- **许可证**：[MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可（任选其一）。
- **发布流水线**：GitHub Actions 按 `v*` 标签自动构建、测试与发布。
