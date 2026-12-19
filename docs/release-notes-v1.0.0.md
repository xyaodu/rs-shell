# rs-shell v1.0.0 — Windows x64 & macOS Universal

> ⚠️ **安全提示**：历史版本 v1.0.0 内置的 `zip` 2.6.1 存在已知漏洞（`GHSA-m665-v7pm-7grj` / `GHSA-q7v9-x93c-xqv3` / `GHSA-8hxf-qr8p-62x4`），请升级到 [v1.0.1](https://github.com/xyaodu/rs-shell/releases/tag/v1.0.1) 或更高版本。

`v1.0.0` 是 rs-shell 的首个公开发行版。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.0.0-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.0.0-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.0.0-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖上述全部安装包，下载后可据此校验文件完整性。

## 核心能力

- **Rust 原生 SSH / SFTP 终端**：`russh` + `russh-sftp` + `vt100` + `egui`，无浏览器内核或 Node.js 运行时。
- **可审计 AI Agent**：OpenAI 兼容、工具调用、流式输出、上下文压缩；终端写入 / 执行逐条审批。
- **技能中心**：内置排障技能 + 自定义 `SKILL.md`，导入（隔离 + 静态扫描 + 审核）与软删除 / 恢复。
- **本地知识库**：离线词法索引，带路径 / 行号 / SHA-256 引用。
- **凭据保护**：Windows DPAPI / macOS Keychain。
- **界面语言**：简体中文 / English。

## 许可证

rs-shell 采用 [MIT](https://github.com/xyaodu/rs-shell/blob/v1.0.0/LICENSE-MIT) 或 [Apache-2.0](https://github.com/xyaodu/rs-shell/blob/v1.0.0/LICENSE-APACHE) 双许可（任选其一）。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许。请勿关闭系统安全防护，也不要运行来源不明的命令绕过警告。
- 代码签名与静态扫描只能降低风险，不能证明安全；生产环境请先在测试主机评估。详见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.0.0/SECURITY.md)。

## 验证说明

- 本版本由 `main` 上的 `v1.0.0` 标签触发 GitHub Actions：Windows x64 在 `windows-latest` 上构建，macOS Universal 在 `macos-15-intel` 上编译 arm64 与 x86_64 后以 `lipo` 合成，并运行原生 runner 测试。
- Windows ZIP 内含 `rs-shell.exe`、README、CHANGELOG、`LICENSE-MIT` 与 `LICENSE-APACHE`；macOS `.app` 同时包含两份许可证文本。
- 三个安装包的 SHA-256 见 Release 资产 `SHA256SUMS.txt`，下载后可直接复核。
- Windows 安装包会用隔离配置实际启动确认；macOS 安装包由 GitHub Actions macOS runner 自动测试，**尚未在实体 Mac 上人工界面走查**；Apple Silicon 切片以编译与 `lipo` 合成为准。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.0.0/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.0.0/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.0.0/CONTRIBUTING.md)
