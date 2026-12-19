# 更新日志

本项目的显著变更记录在此文件中。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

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
